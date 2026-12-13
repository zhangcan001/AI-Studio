//! Manifest-only repair of unavailable exact generator pins. Nothing is written
//! to the user's files or defaults. Commit rebuilds this plan with the same
//! session, source digest and explicitly chosen local selection references.
use super::*;
use crate::application::{
    ports::GenerationDefinition, product::selection_ref::ExactGeneratorSelection,
};

const STALE: &str = "原清单或生成器状态已变化，请清除本次替换并重新校验";
const RESELECT: &str = "请在本次导入中明确选择本机生成器，再重新校验。";

fn unavailable_reason(reasons: &[String]) -> &'static str {
    match reasons.first().map(String::as_str) {
        Some("WORKFLOW_VERSION_NOT_FOUND" | "WORKFLOW_NOT_FOUND") => {
            "本机库没有清单指定的工作流版本，清单可能来自另一资料库。"
        }
        Some("RECIPE_NOT_FOUND") => "本机该工作流版本没有清单指定的配方，可能来自另一资料库。",
        Some("VERSION_DISABLED") => "该工作流版本已停用，请先检查运行依赖和启用状态。",
        Some("VERSION_ARCHIVED" | "RECIPE_ARCHIVED") => "该工作流版本或配方已归档。",
        Some("WORKFLOW_REMOVED") => "该工作流已移除或退役。",
        Some("RUNTIME_ARTIFACT_MISSING" | "RUNTIME_PACKAGE_UNREADABLE") => {
            "本机工作流包缺失或无法读取，请检查工作流包。"
        }
        Some(code) if code.starts_with("RUNTIME_") => {
            "本机工作流包与配方未通过一致性检查，请核对工作流包。"
        }
        Some("MINIMAX_VIDEO_PRODUCT_REQUIRED") => "该配方未通过新视频生成的类型或来源检查。",
        _ => "本机找不到有效的工作流版本与配方组合。",
    }
}

impl PreviewOptions {
    pub(super) fn check_rebindings(&self, view: &Preview) -> Result<(), ImportFailure> {
        if self.generator_rebindings.is_empty() {
            return Ok(());
        }
        if view.format_source != "manifest"
            || self.legacy.is_some()
            || self.generator_rebindings.len() > MAX_SHOTS
        {
            return Err(failure(
                "INVALID_MANIFEST",
                "只可替换当前清单中不可用的生成器",
            ));
        }
        let offered: BTreeSet<_> = view
            .rows
            .iter()
            .filter_map(|row| row.rebind_key.as_deref())
            .collect();
        for (key, target) in &self.generator_rebindings {
            // The canonical decoder also bounds the encoded length and rejects aliases.
            if key.len() != 64 || ExactGeneratorSelection::decode(target).is_err() {
                return Err(failure(
                    "GENERATOR_UNAVAILABLE",
                    "无效的替换项，请从本机生成器列表重新选择",
                ));
            }
            if !offered.contains(key.as_str()) {
                return Err(failure("STALE_PREVIEW", STALE));
            }
        }
        Ok(())
    }
}

type CheckedPair = Result<Arc<GenerationDefinition>, &'static str>;

#[derive(Default)]
pub(super) struct GeneratorChecks {
    pairs: BTreeMap<String, CheckedPair>,
    current: Option<BTreeSet<(String, String)>>,
    used: BTreeSet<String>,
    pub(super) fingerprints: BTreeMap<String, String>,
}

impl GeneratorChecks {
    async fn check_pair(
        &mut self,
        service: &FolderBatchImportService,
        generator: &Generator,
    ) -> Result<CheckedPair, ImportFailure> {
        let pair = serde_json::to_string(generator).expect("serializable generator");
        if let Some(known) = self.pairs.get(&pair) {
            return Ok(known.clone());
        }
        let version = &generator.workflow_version_id;
        let recipe = &generator.recipe_id;
        let status = service
            .admission
            .inspect_for_new_generation(version, recipe)
            .await
            .map_err(|_| failure("GENERATOR_UNAVAILABLE", "无法检查生成器准入"))?;
        let checked = if !status.available {
            Err(unavailable_reason(&status.reasons))
        } else {
            service
                .definitions
                .find_active(version, recipe)
                .await
                .map_err(|_| failure("GENERATOR_UNAVAILABLE", "无法读取生成器"))?
                .filter(|def| def.workflow_version_id == *version && def.recipe_id == *recipe)
                .map(Arc::new)
                .ok_or_else(|| unavailable_reason(&[]))
        };
        // One scan can repeat the same graph hundreds of times; never retain an
        // unbounded number of distinct graph snapshots or reuse them across scans.
        if self.pairs.len() < 16 {
            self.pairs.insert(pair, checked.clone());
        }
        Ok(checked)
    }

    async fn current_choice(
        &mut self,
        service: &FolderBatchImportService,
        target: &Generator,
    ) -> Result<bool, ImportFailure> {
        if self.current.is_none() {
            self.current = Some(
                service
                    .definitions
                    .list_available()
                    .await
                    .map_err(|_| failure("GENERATOR_UNAVAILABLE", "无法读取本机可用生成器列表"))?
                    .into_iter()
                    .map(|d| (d.workflow_version_id, d.recipe_id))
                    .collect(),
            );
        }
        Ok(self.current.as_ref().is_some_and(|pairs| {
            pairs.contains(&(target.workflow_version_id.clone(), target.recipe_id.clone()))
        }))
    }

    pub(super) async fn validate_row(
        &mut self,
        service: &FolderBatchImportService,
        row: &mut Row,
        references: &[String],
        manifest_scope: Option<(&str, &str)>,
        options: &PreviewOptions,
    ) -> Result<(), ImportFailure> {
        let Some(original) = row.generator.clone() else {
            return Ok(());
        };
        let (generator, definition, replacement) = match self.check_pair(service, &original).await?
        {
            Ok(definition) => (original, definition, None),
            Err(reason) => {
                let Some((id, digest)) = manifest_scope else {
                    row_error(
                        row,
                        failure(
                            "GENERATOR_UNAVAILABLE",
                            format!("{reason}请重新选择可用生成器。"),
                        ),
                    );
                    return Ok(());
                };
                let group = sha(&serde_json::to_vec(&(id, digest, &row.mode, &original))
                    .expect("serializable manifest generator"));
                row.rebind_key = Some(group.clone());
                let Some(selection) = options.generator_rebindings.get(&group) else {
                    row_error(
                        row,
                        failure("GENERATOR_UNAVAILABLE", format!("{reason}{RESELECT}")),
                    );
                    return Ok(());
                };
                self.used.insert(group);
                let pair = ExactGeneratorSelection::decode(selection)
                    .map_err(|_| failure("GENERATOR_UNAVAILABLE", "请重新选择本机生成器"))?;
                let target = Generator {
                    workflow_version_id: pair.workflow_version_id,
                    recipe_id: pair.recipe_id,
                };
                let definition = match self.check_pair(service, &target).await? {
                    Ok(definition) => definition,
                    Err(why) => {
                        row_error(
                            row,
                            failure(
                                "GENERATOR_UNAVAILABLE",
                                format!("替换的生成器不可用：{why}"),
                            ),
                        );
                        return Ok(());
                    }
                };
                if !self.current_choice(service, &target).await? {
                    row_error(
                        row,
                        failure(
                            "GENERATOR_UNAVAILABLE",
                            "替换的生成器不是当前可选版本，请重新选择。",
                        ),
                    );
                    return Ok(());
                }
                (target, definition, Some(selection))
            }
        };
        if row.width > 0 && row.height > 0 {
            if let Err(error) = validate_definition(row, &definition, references) {
                row_error(row, error);
                return Ok(());
            }
        }
        self.fingerprints.insert(
            serde_json::to_string(&generator).expect("serializable generator"),
            format!(
                "{}:{}",
                definition.workflow_sha256, definition.recipe_sha256
            ),
        );
        if let Some(selection) = replacement {
            row.rebound_selection_ref = Some(selection.clone());
            row.generator_label = format!(
                "{} / {}",
                generator.workflow_version_id, generator.recipe_id
            );
            row.generator = Some(generator);
        }
        Ok(())
    }

    pub(super) fn finish(
        self,
        options: &PreviewOptions,
    ) -> Result<BTreeMap<String, String>, ImportFailure> {
        if self.used.len() != options.generator_rebindings.len() {
            return Err(failure("STALE_PREVIEW", STALE));
        }
        Ok(self.fingerprints)
    }
}
