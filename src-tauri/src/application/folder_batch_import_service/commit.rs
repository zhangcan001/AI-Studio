//! Confirmed writes and compensating actions.
use super::*;
use crate::application::folder_import_journal::{as_import_author, OwnedImportResource};

impl FolderBatchImportService {
    pub fn with_commit_services(mut self, services: CommitServices) -> Self {
        self.commit_services = Some(services);
        self
    }
    pub(super) fn injection(&self, stage: &str) -> Result<(), ImportFailure> {
        #[cfg(test)]
        {
            let faults = self.faults.lock().unwrap_or_else(|e| e.into_inner());
            if stage == "B" && faults.contains("B_PANIC") {
                panic!("owned import panic fixture");
            }
            if faults.contains(stage) {
                return Err(stage_failure(
                    stage,
                    "INJECTED_FAILURE",
                    "隔离测试注入的失败",
                ));
            }
        }
        #[cfg(not(test))]
        let _ = stage;
        Ok(())
    }
    pub async fn commit(&self, mut request: CommitRequest) -> Result<ImportResult, ImportFailure> {
        request.include_row_keys.sort();
        let initial = self.session(&request.session_id).await?;
        let _guard = ProjectImportGuard::acquire(self.project_locks.clone(), &initial.project_id)?;
        let session = self.session(&request.session_id).await?;
        match &session.state {
            SessionState::Terminal(result) => {
                if session.commit_request.as_ref() != Some(&request) {
                    return Err(failure("SESSION_CONSUMED", "本会话已有不同选集的写入回执；请恢复原选择查看回执，或重新选择文件夹开始新导入"));
                }
                let mut result = (**result).clone();
                result
                    .warnings
                    .push("这次导入已经完成，以下是上次的结果，没有重复写入。".into());
                return Ok(result);
            }
            SessionState::Writing => {
                return Err(failure(
                    "SESSION_CONSUMED",
                    "上次写入未正常结案；不会再次执行，请检查残留后重新选择文件夹",
                ))
            }
            SessionState::Previewed => {}
        }
        let preview = &session.plan.view;
        if request.preview_version != preview.preview_version
            || request.manifest_sha256 != preview.manifest_sha256
            || request.name_suffix != preview.name_suffix
        {
            return Err(failure(
                "STALE_PREVIEW",
                "名称后缀或预览版本已变化，请重新校验",
            ));
        }
        let keys: BTreeSet<_> = request.include_row_keys.iter().cloned().collect();
        if keys.is_empty()
            || keys.len() != request.include_row_keys.len()
            || keys
                .iter()
                .any(|key| !preview.rows.iter().any(|r| r.row_key == *key))
        {
            return Err(failure("INVALID_MANIFEST", "必须选择有效且不重复的会话行"));
        }
        let rows: Vec<_> = preview
            .rows
            .iter()
            .filter(|r| keys.contains(&r.row_key))
            .cloned()
            .collect();
        if rows.iter().any(|r| !r.errors.is_empty()) {
            return Err(failure("INVALID_MANIFEST", "错误行不可提交"));
        }
        if request.auto_start && !request.create_queue {
            return Err(failure(
                "INVALID_MANIFEST",
                "自动开始需要先创建正式生产批次",
            ));
        }
        if request.create_queue
            && rows.len() > crate::application::shot_batch_service::MAX_SHOT_BATCH_ITEMS
        {
            return Err(failure(
                "REFERENCE_LIMIT",
                format!(
                    "正式单批上限为 {} 项；请选择更少镜头，或不创建队列",
                    crate::application::shot_batch_service::MAX_SHOT_BATCH_ITEMS
                ),
            ));
        }
        let files = selected_files(&session.plan, &rows)?;
        let root = session.root.clone();
        let format_source = preview.format_source.clone();
        let manifest_sha256 = preview.manifest_sha256.clone();
        let expected = session.plan.file_sha256.clone();
        let validation_files = files.clone();
        // The project import guard remains held by this async commit. Hashing
        // itself must not occupy a runtime thread while reading a slow disk.
        import_disk_work(move || {
            if format_source != "folder-auto" {
                let filename = match format_source.as_str() {
                    "h3-batch" => "h3-batch.json",
                    "h3-omni-batch" => "h3-omni-batch.json",
                    _ => "manifest.json",
                };
                if sha(&read_file(&root, filename, MAX_MANIFEST_BYTES)
                    .map_err(|_| failure("STALE_PREVIEW", "清单已丢失或无法安全读取"))?)
                    != manifest_sha256
                {
                    return Err(failure("STALE_PREVIEW", "清单已变化，请重新校验"));
                }
            }
            for file in &validation_files {
                let digest = match media_kind_for_path(file) {
                    Some(kind) => fingerprint_reference_media(&root, file, kind),
                    None => read_file(
                        &root,
                        file,
                        source_asset_import_service::MAX_SOURCE_IMAGE_BYTES,
                    )
                    .map(|bytes| sha(&bytes)),
                }
                .map_err(|_| failure("STALE_PREVIEW", "引用文件已丢失或无法安全读取"))?;
                if expected.get(file) != Some(&digest) {
                    return Err(failure("STALE_PREVIEW", "引用文件内容已变化，请重新校验"));
                }
            }
            Ok(())
        })
        .await?;
        let fresh = self
            .build(
                &session.project_id,
                &session.root,
                &request.session_id,
                preview.preview_version,
                &session.plan.options,
            )
            .await?;
        if fresh.view.manifest_sha256 != preview.manifest_sha256
            || files
                .iter()
                .any(|file| fresh.file_sha256.get(file) != session.plan.file_sha256.get(file))
        {
            return Err(failure(
                "STALE_PREVIEW",
                "重建预检时文件内容已变化，请重新校验并确认",
            ));
        }
        for row in &rows {
            let next = fresh
                .view
                .rows
                .iter()
                .find(|r| r.row_key == row.row_key)
                .ok_or_else(|| failure("STALE_PREVIEW", "镜头计划已变化"))?;
            if let Some(issue) = next.errors.first() {
                return Err(failure(&issue.code, issue.message.clone()));
            }
            if serde_json::to_value(row).ok() != serde_json::to_value(next).ok() {
                return Err(failure("STALE_PREVIEW", "镜头或实体计划已变化，请重新校验"));
            }
            let key = serde_json::to_string(
                row.generator
                    .as_ref()
                    .ok_or_else(|| failure("GENERATOR_UNAVAILABLE", "生成器不存在"))?,
            )
            .unwrap();
            if session.plan.fingerprints.get(&key) != fresh.fingerprints.get(&key) {
                return Err(failure("STALE_PREVIEW", "正式生成器版本内容已变化"));
            }
            for name in &row.entity_names {
                let old = session.plan.entities.iter().find(|e| e.name == *name);
                let new = fresh.entities.iter().find(|e| e.name == *name);
                if serde_json::to_value(old).ok() != serde_json::to_value(new).ok() {
                    return Err(failure("STALE_PREVIEW", "实体或参考图已被更新，请重新校验"));
                }
            }
        }
        let services = self
            .commit_services
            .as_ref()
            .ok_or_else(|| failure("IMPORT_UNAVAILABLE", "导入写入服务未配置"))?;
        {
            let mut sessions = self.sessions.lock().await;
            let live = sessions
                .get_mut(&request.session_id)
                .ok_or_else(|| failure("SESSION_CONSUMED", "会话已关闭"))?;
            if !matches!(live.state, SessionState::Previewed)
                || live.plan.view.preview_version != request.preview_version
            {
                return Err(failure("STALE_PREVIEW", "预览已更新"));
            }
            live.commit_request = Some(request.clone());
            live.state = SessionState::Writing;
        }
        let reserved = reserve_import(&fresh, &rows, &files, request.create_queue);
        if let Some(journal) = &self.journal {
            let scope = serde_json::to_vec(&(
                &request.include_row_keys,
                &request.name_suffix,
                request.create_queue,
                request.auto_start,
            ))
            .map_err(|_| journal_error())?;
            if journal
                .begin(
                    &session.project_id,
                    &request.session_id,
                    &preview.manifest_sha256,
                    &sha(&scope),
                    &reserved,
                )
                .await
                .is_err()
            {
                if let Some(live) = self.sessions.lock().await.get_mut(&request.session_id) {
                    live.state = SessionState::Previewed;
                    live.commit_request = None;
                }
                return Err(failure(
                    "IMPORT_REVIEW_REQUIRED",
                    "导入记录无法写入，或这份清单仍有未核对的中断记录。未写入新镜头。",
                ));
            }
        }
        let mut result = ImportResult {
            outcome: "completed".into(),
            ..Default::default()
        };
        let mut created_batch = None;
        let write = self.write(
            services,
            &session,
            &fresh,
            &rows,
            &files,
            &request,
            &reserved,
            &mut result,
            &mut created_batch,
        );
        let written = if self.journal.is_some() {
            as_import_author(&request.session_id, write).await
        } else {
            write.await
        };
        if let Err(error) = written {
            result.failure = Some(error);
            if let Some(journal) = &self.journal {
                let _ = journal
                    .advance(&session.project_id, &request.session_id, "compensating")
                    .await;
            }
            self.compensate(
                services,
                &session.project_id,
                &request.session_id,
                created_batch.as_ref(),
                &mut result,
            )
            .await;
        }
        // Finalize the import before optional production admission. A
        // crash never replays this one-shot opt-in from a receipt.
        if let Err(err) = self
            .save_receipt(&session.project_id, &request.session_id, &result)
            .await
        {
            result.outcome = "partial".into();
            result.failure.get_or_insert(err);
            result
                .warnings
                .push("导入记录未结案，已写入数据予以保留；没有启动生产。".into());
        } else if result.outcome == "completed" && request.auto_start {
            if let Some(batch_id) = &result.batch_id {
                match services.start.start(&session.project_id, batch_id).await {
                    Ok(ProductionStartDisposition::Started) => result.auto_started = true,
                    Ok(ProductionStartDisposition::Queued) => result.auto_queued = true,
                    Err(error) => result.warnings.push(error.to_string()),
                }
                if self
                    .save_receipt(&session.project_id, &request.session_id, &result)
                    .await
                    .is_err()
                {
                    result
                        .warnings
                        .push("导入已完成，追加的启动结果未能写入回执，请到运行页核对。".into());
                }
            }
        }
        tracing::debug!(outcome = %result.outcome, selected_rows = request.include_row_keys.len(),
            started = result.auto_started, queued_to_start = result.auto_queued,
            "folder import operation settled");
        if let Some(live) = self.sessions.lock().await.get_mut(&request.session_id) {
            live.state = SessionState::Terminal(Box::new(result.clone()));
        }
        Ok(result)
    }
    async fn write(
        &self,
        services: &CommitServices,
        session: &Session,
        plan: &Plan,
        rows: &[Row],
        files: &BTreeSet<String>,
        request: &CommitRequest,
        reserved: &ImportReservation,
        result: &mut ImportResult,
        created_batch: &mut Option<crate::domain::ProductionBatchDetail>,
    ) -> Result<(), ImportFailure> {
        use crate::application::generation_input_preparer::GenerationInputValue;
        use crate::application::ports::{
            ShotRowEditRecord, ShotStageConfigRecord, ShotStagePromptRecord, ShotVideoInputAsset,
            ShotVideoInputScope,
        };
        use crate::domain::{SeedValue, ShotStage};
        let project = &session.project_id;
        let mut assets = BTreeMap::new();
        self.record_stage(project, &request.session_id, "A").await?;
        for file in files {
            let expected_digest = plan
                .file_sha256
                .get(file)
                .ok_or_else(|| stage_failure("A", "STALE_PREVIEW", "缺少预览文件摘要"))?;
            let reserved_id = crate::domain::AssetId::parse(&reserved.assets[file])
                .map_err(|_| journal_error())?;
            if let Some(kind) = media_kind_for_path(file) {
                let asset = services
                    .source
                    .import_verified_folder_media_with_id(
                        project,
                        &session.root,
                        file,
                        kind,
                        expected_digest,
                        reserved_id,
                    )
                    .await
                    .map_err(|error| source_failure(result, error))?;
                let id = asset.id.to_string();
                assets.insert(file.clone(), id.clone());
                result.imported_asset_ids.push(id);
                continue;
            }
            let bytes = read_file(
                &session.root,
                file,
                source_asset_import_service::MAX_SOURCE_IMAGE_BYTES,
            )
            .map_err(|_| stage_failure("A", "STALE_PREVIEW", "素材已无法安全读取"))?;
            if *expected_digest != sha(&bytes) {
                return Err(stage_failure(
                    "A",
                    "STALE_PREVIEW",
                    "素材在导入期间发生变化",
                ));
            }
            let mut existing_cover = None;
            for entity in &plan.entities {
                if !plan
                    .view
                    .characters
                    .iter()
                    .any(|item| item.name == entity.name && item.action == "reuse")
                    || !declared_paths(&plan.manifest, &entity.name).contains(file)
                {
                    continue;
                }
                let Some(cover) = entity
                    .cover_asset_id
                    .as_ref()
                    .or_else(|| entity.image_asset_ids.first())
                else {
                    continue;
                };
                let asset_id = crate::domain::AssetId::parse(cover)
                    .map_err(|_| stage_failure("A", "IMAGE_INVALID", "既有封面标识无效"))?;
                if self
                    .assets
                    .find_by_id(&asset_id)
                    .await
                    .map_err(|_| stage_failure("A", "IMAGE_INVALID", "无法检查既有封面"))?
                    .is_some_and(|asset| asset.sha256 == sha(&bytes))
                {
                    existing_cover = Some(cover.clone());
                    break;
                }
            }
            if let Some(id) = existing_cover {
                assets.insert(file.clone(), id);
                continue;
            }
            let name = Path::new(file)
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or_else(|| stage_failure("A", "IMAGE_INVALID", "素材文件名无效"))?;
            let asset = services
                .source
                .import_bytes_with_id(project, name, &bytes, reserved_id)
                .await
                .map_err(|error| source_failure(result, error))?;
            let id = asset.id.to_string();
            assets.insert(file.clone(), id.clone());
            result.imported_asset_ids.push(id);
        }
        self.record_stage(project, &request.session_id, "B").await?;
        let mut entities = BTreeMap::new();
        for name in rows.iter().flat_map(|r| r.entity_names.iter()) {
            if entities.contains_key(name) {
                continue;
            }
            let entity = plan
                .entities
                .iter()
                .find(|e| e.name == *name)
                .ok_or_else(|| stage_failure("B", "ENTITY_NOT_FOUND", "实体不可用"))?;
            let entity = if plan
                .view
                .characters
                .iter()
                .any(|e| e.name == *name && e.action == "create")
            {
                let declaration = plan
                    .manifest
                    .characters
                    .iter()
                    .find(|e| e.name == *name)
                    .ok_or_else(|| stage_failure("B", "ENTITY_NOT_FOUND", "实体声明不可用"))?;
                let ids = declaration
                    .images
                    .iter()
                    .map(|p| {
                        assets
                            .get(p)
                            .cloned()
                            .ok_or_else(|| stage_failure("B", "IMAGE_INVALID", "实体图片尚未导入"))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let cover = declaration
                    .cover
                    .as_ref()
                    .and_then(|p| assets.get(p))
                    .cloned()
                    .or_else(|| ids.first().cloned());
                let id =
                    uuid::Uuid::parse_str(&reserved.entities[name]).map_err(|_| journal_error())?;
                let created = self
                    .entities
                    .create_with_id(
                        project,
                        entity.kind,
                        crate::domain::story_entity::StoryEntityUpsert {
                            name: name.clone(),
                            description: entity.description.clone(),
                            cover_asset_id: cover,
                            image_asset_ids: ids,
                        },
                        id,
                    )
                    .await
                    .map_err(|_| stage_failure("B", "ENTITY_CREATE_FAILED", "实体创建失败"))?;
                result.created_entity_ids.push(created.id.clone());
                created
            } else {
                if !result.reused_entity_ids.contains(&entity.id) {
                    result.reused_entity_ids.push(entity.id.clone());
                }
                // Existing entities are immutable during folder import.
                // This also eliminates snapshot rollback overwriting edits
                // made by another editor while a later stage fails.
                entity.clone()
            };
            entities.insert(name.clone(), entity);
        }
        self.record_stage(project, &request.session_id, "C1")
            .await?;
        let content = serde_json::json!({"schemaVersion":1,"shots":rows.iter().map(|r|serde_json::json!({"name":r.name,"description":format!("导入自 {}",plan.view.display_root_name),"videoPrompt":r.prompt})).collect::<Vec<_>>()});
        let created = services
            .bulk
            .commit_import_with_ids(
                &crate::application::shot_bulk_service::ShotBulkImportRequest {
                    project_id: project.clone(),
                    format: crate::application::shot_bulk_service::ShotBulkInputFormat::Json,
                    contents: content.to_string(),
                },
                Some(&reserved.shots),
            )
            .await
            .map_err(|_| {
                stage_failure(
                    "C1",
                    "SHOT_CREATE_FAILED",
                    "镜头创建失败；可能发生同名或并发编辑冲突",
                )
            })?;
        result.created_shot_ids = created.created.into_iter().map(|r| r.shot_id).collect();
        if result.created_shot_ids.len() != rows.len() {
            return Err(stage_failure(
                "C1",
                "SHOT_CREATE_FAILED",
                "镜头创建数量不一致，拒绝继续",
            ));
        }
        result.created_rows = rows
            .iter()
            .zip(&result.created_shot_ids)
            .map(|(row, id)| ImportedRowReceipt {
                row_key: row.row_key.clone(),
                shot_id: id.clone(),
                name: row.name.clone(),
            })
            .collect();
        self.record_stage(project, &request.session_id, "C2")
            .await?;
        let mut configs = Vec::new();
        let mut prompts = Vec::new();
        for (row, id) in rows.iter().zip(&result.created_shot_ids) {
            let pair = row
                .generator
                .as_ref()
                .ok_or_else(|| stage_failure("C2", "GENERATOR_UNAVAILABLE", "生成器不可用"))?;
            let definition = self
                .definitions
                .find_active(&pair.workflow_version_id, &pair.recipe_id)
                .await
                .map_err(|_| stage_failure("C2", "GENERATOR_UNAVAILABLE", "生成器无法读取"))?
                .ok_or_else(|| stage_failure("C2", "GENERATOR_UNAVAILABLE", "生成器不可用"))?;
            let mut values = BTreeMap::from([
                ("width".into(), GenerationInputValue::Integer(row.width)),
                ("height".into(), GenerationInputValue::Integer(row.height)),
                (
                    "duration_seconds".into(),
                    GenerationInputValue::Integer(row.duration_seconds),
                ),
            ]);
            if let Some(seed) = row.seed {
                values.insert(
                    "seed".into(),
                    GenerationInputValue::Seed(SeedValue::Fixed(seed)),
                );
            }
            let scalar_values = crate::application::shot_service::validate_stage_config_values(
                ShotStage::Video,
                &definition,
                &values,
            )
            .map_err(|_| stage_failure("C2", "INPUT_VALIDATION_FAILED", "阶段参数已不再有效"))?;
            configs.push(ShotStageConfigRecord {
                shot_id: id.clone(),
                stage: ShotStage::Video,
                workflow_version_id: pair.workflow_version_id.clone(),
                recipe_id: pair.recipe_id.clone(),
                scalar_values,
                updated_at: self.clock.now(),
            });
            prompts.push(ShotStagePromptRecord {
                shot_id: id.clone(),
                stage: ShotStage::Video,
                prompt_text: crate::application::prompt_library_service::canonical_prompt_text(
                    &row.prompt,
                )
                .map_err(|_| stage_failure("C3", "INVALID_PROMPT", "提示词不合法"))?,
                prompt_entry_id: None,
                prompt_version_id: None,
                updated_at: self.clock.now(),
            });
        }
        self.shots
            .upsert_stage_configs_atomic(project, &configs, &[])
            .await
            .map_err(|_| stage_failure("C2", "CONFIG_SAVE_FAILED", "阶段配置保存失败"))?;
        self.record_stage(project, &request.session_id, "C3")
            .await?;
        self.shots
            .update_stage_prompts_atomic(project, &prompts)
            .await
            .map_err(|_| stage_failure("C3", "PROMPT_SAVE_FAILED", "提示词保存失败"))?;
        self.record_stage(project, &request.session_id, "C4")
            .await?;
        for (row, id) in rows.iter().zip(&result.created_shot_ids) {
            let ids = row
                .entity_names
                .iter()
                .filter_map(|n| entities.get(n).map(|e| e.id.clone()))
                .collect();
            let usage_id = |name: &Option<String>| {
                name.as_ref()
                    .and_then(|n| entities.get(n))
                    .map(|e| e.id.clone())
            };
            let composition_usage = (row.opening_composition.is_some()
                || row.ending_composition.is_some())
            .then(|| crate::domain::story_entity::ShotCompositionUsage {
                opening_entity_id: usage_id(&row.opening_composition),
                ending_entity_id: usage_id(&row.ending_composition),
            });
            services
                .shots
                .save_row_atomic(ShotRowEditRecord {
                    project_id: project.clone(),
                    shot_id: id.clone(),
                    stage: ShotStage::Video,
                    name: None,
                    prompt_text: None,
                    config: None,
                    entity_ids: Some(ids),
                    composition_usage,
                    updated_at: self.clock.now(),
                })
                .await
                .map_err(|_| stage_failure("C4", "ENTITY_BIND_FAILED", "镜头实体绑定失败"))?;
            if !row.prompt_sections.is_empty() {
                self.entities
                    .set_prompt_sections(project, id, row.prompt_sections.clone())
                    .await
                    .map_err(|_| {
                        stage_failure(
                            "C4",
                            "PROMPT_SECTIONS_SAVE_FAILED",
                            "镜头提示词分段保存失败",
                        )
                    })?;
            }
        }
        self.record_stage(project, &request.session_id, "D").await?;
        for (row, id) in rows.iter().zip(&result.created_shot_ids) {
            let mut inputs = Vec::new();
            for (key, path) in [
                ("first_frame", row.first_frame.as_ref()),
                ("last_frame", row.last_frame.as_ref()),
            ] {
                if let Some(path) = path {
                    inputs.push(ShotVideoInputAsset {
                        input_key: key.into(),
                        ordinal: 0,
                        asset_id: assets
                            .get(path)
                            .cloned()
                            .ok_or_else(|| stage_failure("D", "IMAGE_INVALID", "图片未成功导入"))?,
                    });
                }
            }
            if row.mode == Mode::Reference {
                let mut refs: Vec<_> = row
                    .references
                    .iter()
                    .filter_map(|p| assets.get(p).cloned())
                    .collect();
                let bound: Vec<_> = entities.values().cloned().collect();
                for entity in
                    crate::application::shot_video_input_service::explicit_ref2va_entity_mentions(
                        &row.prompt,
                        &row.prompt_sections,
                        project,
                        &bound,
                    )
                    .map_err(|_| stage_failure("D", "ENTITY_REFERENCE_UNKNOWN", "实体引用不可用"))?
                {
                    let cover = entity
                        .cover_asset_id
                        .as_ref()
                        .or_else(|| entity.image_asset_ids.first())
                        .ok_or_else(|| stage_failure("D", "IMAGE_INVALID", "实体图片不可用"))?;
                    if !refs.contains(cover) {
                        refs.push(cover.clone());
                    }
                }
                let mut unique = Vec::new();
                for id in refs {
                    if !unique.contains(&id) {
                        unique.push(id);
                    }
                }
                inputs.extend(
                    unique
                        .into_iter()
                        .enumerate()
                        .map(|(i, id)| ShotVideoInputAsset {
                            input_key: "reference_images".into(),
                            ordinal: i as i64,
                            asset_id: id,
                        }),
                );
                inputs.extend(
                    row.reference_videos
                        .iter()
                        .filter_map(|p| assets.get(p).cloned())
                        .enumerate()
                        .map(|(i, id)| ShotVideoInputAsset {
                            input_key: "reference_videos".into(),
                            ordinal: i as i64,
                            asset_id: id,
                        }),
                );
                inputs.extend(
                    row.reference_audios
                        .iter()
                        .filter_map(|p| assets.get(p).cloned())
                        .enumerate()
                        .map(|(i, id)| ShotVideoInputAsset {
                            input_key: "reference_audios".into(),
                            ordinal: i as i64,
                            asset_id: id,
                        }),
                );
            }
            let pair = row
                .generator
                .as_ref()
                .ok_or_else(|| stage_failure("D", "GENERATOR_MISSING", "镜头缺少生成器绑定"))?;
            let input_scope = ShotVideoInputScope {
                project_id: project.clone(),
                shot_id: id.clone(),
                workflow_version_id: pair.workflow_version_id.clone(),
                recipe_id: pair.recipe_id.clone(),
            };
            #[cfg(test)]
            {
                let inject_occ = self
                    .faults
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .contains("D_OCC");
                if inject_occ {
                    services
                        .inputs
                        .save(&input_scope, None, &inputs[..1])
                        .await
                        .unwrap();
                }
            }
            let saved = services.inputs.save(&input_scope, None, &inputs).await;
            if let Err(error) = saved {
                if matches!(
                    error,
                    crate::application::shot_video_input_service::ShotVideoInputError::Conflict
                ) {
                    result.residual.shot_ids.push(id.clone());
                    return Err(stage_failure(
                        "D",
                        "INPUT_SAVE_CONFLICT",
                        "正式输入已被并发编辑；保留该镜头，请刷新后检查",
                    ));
                }
                return Err(stage_failure(
                    "D",
                    "INPUT_SAVE_FAILED",
                    &format!("正式输入保存失败：{error}"),
                ));
            }
        }
        self.record_stage(project, &request.session_id, "E").await?;
        if request.create_queue {
            let batch_plan = services
                .batch
                .plan_for_shots(project, ShotStage::Video, &result.created_shot_ids)
                .await
                .map_err(|e| {
                    stage_failure(
                        "E",
                        "BATCH_BLOCKED",
                        &format!("正式批量准备不可用：{}", batch_error_reason(&e)),
                    )
                })?;
            if let Some(row) = batch_plan
                .rows
                .iter()
                .find(|r| !r.blocking_reasons.is_empty() || !r.eligible)
            {
                let reason = if row.blocking_reasons.is_empty() {
                    "镜头暂不满足入队条件".to_owned()
                } else {
                    row.blocking_reasons.join("；")
                };
                return Err(stage_failure(
                    "E",
                    "BATCH_BLOCKED",
                    &format!(
                        "正式预检阻断了批次；未启动生产：{}",
                        chinese_reason(&reason)
                    ),
                ));
            }
            let batch = services
                .batch
                .create_named_with_id(
                    crate::application::shot_batch_service::CreateShotBatchRequest {
                        project_id: project.clone(),
                        stage: ShotStage::Video,
                        shot_ids: result.created_shot_ids.clone(),
                    },
                    plan.manifest.queue.name.clone(),
                    crate::domain::ProductionBatchId::parse(
                        reserved.batch_id.clone().ok_or_else(journal_error)?,
                    )
                    .map_err(|_| journal_error())?,
                )
                .await
                .map_err(|e| {
                    stage_failure(
                        "E",
                        "BATCH_BLOCKED",
                        &format!("批次创建失败，未启动生产：{}", batch_error_reason(&e)),
                    )
                })?;
            result.batch_id = Some(batch.batch.id.as_str().to_owned());
            result.item_count = batch.items.len();
            *created_batch = Some(batch.clone());
            if !batch.batch.continue_on_failure {
                return Err(stage_failure(
                    "E",
                    "BATCH_POLICY_MISMATCH",
                    "正式批次策略不匹配",
                ));
            }
            self.record_stage(project, &request.session_id, "E_AFTER")
                .await?;
        }
        Ok(())
    }
    async fn delete_import_resource(
        &self,
        project: &str,
        operation: &str,
        kind: OwnedImportResource,
        id: &str,
    ) -> bool {
        match &self.journal {
            Some(journal) => journal
                .delete_pristine(project, operation, kind, id)
                .await
                .unwrap_or(false),
            None => false,
        }
    }

    async fn compensate(
        &self,
        services: &CommitServices,
        project: &str,
        operation: &str,
        expected_batch: Option<&crate::domain::ProductionBatchDetail>,
        result: &mut ImportResult,
    ) {
        if let Some(batch) = &result.batch_id {
            let removed = match expected_batch {
                Some(expected) => services
                    .queue
                    .discard_unstarted_import(expected)
                    .await
                    .is_ok(),
                None => false,
            };
            if !removed {
                result.residual.batch_id = Some(batch.clone());
                result.compensation_errors.push(CompensationError {
                    target: "batch".into(),
                    id: batch.clone(),
                    message: "批次已发生变化或已有启动意图，已保留。".into(),
                });
            }
        }
        for id in result.created_shot_ids.iter().rev() {
            if result.residual.shot_ids.contains(id)
                || result.residual.batch_id.is_some()
                || !self
                    .delete_import_resource(project, operation, OwnedImportResource::Shot, id)
                    .await
            {
                if !result.residual.shot_ids.contains(id) {
                    result.residual.shot_ids.push(id.clone());
                }
                result.compensation_errors.push(CompensationError {
                    target: "shot".into(),
                    id: id.clone(),
                    message: "镜头已有后续编辑、任务关联或批次仍在，已保留。".into(),
                });
            }
        }
        for id in result.created_entity_ids.iter().rev() {
            if !result.residual.shot_ids.is_empty()
                || !self
                    .delete_import_resource(project, operation, OwnedImportResource::Entity, id)
                    .await
            {
                result.residual.entity_ids.push(id.clone());
                result.compensation_errors.push(CompensationError {
                    target: "entity".into(),
                    id: id.clone(),
                    message: "保留仍有关联或未能清理的实体".into(),
                });
            }
        }
        for id in result.imported_asset_ids.iter().rev() {
            if self.injection("DELETE_ASSET").is_err()
                || as_import_author(
                    operation,
                    services.deletion.delete(project, std::slice::from_ref(id)),
                )
                .await
                .is_err()
            {
                result.residual.asset_ids.push(id.clone());
                result.compensation_errors.push(CompensationError {
                    target: "asset".into(),
                    id: id.clone(),
                    message: "素材受保护或删除失败".into(),
                });
            }
        }
        result.outcome = if !result.residual.unverified_file_cleanup
            && result.residual.batch_id.is_none()
            && result.residual.shot_ids.is_empty()
            && result.residual.entity_ids.is_empty()
            && result.residual.asset_ids.is_empty()
        {
            "compensated"
        } else {
            "partial"
        }
        .into();
        tracing::warn!(outcome=%result.outcome,stage=?result.failure.as_ref().map(|e|&e.stage),"folder import compensation completed");
    }
}
