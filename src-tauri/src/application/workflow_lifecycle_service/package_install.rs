//! Direct install is not backup restore: check the exact pair, register only
//! this package, and never switch the current version or overwrite preferences.
use super::*;
use crate::application::ports::{WorkflowPackageFiles, WorkflowPackageRegistration};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowPackageInstallView {
    pub status: String,
    pub package_name: String,
    pub workflow_id: String,
    pub workflow_version_id: String,
    pub workflow_version: String,
    pub recipe_id: String,
    pub recipe_version: String,
    pub name: String,
    pub category: String,
    pub enabled: bool,
    pub runnable: bool,
    pub is_current: bool,
    pub can_recheck: bool,
    pub capability: String,
    pub issues: Vec<CapabilityIssueView>,
    #[serde(skip)]
    pub checked: CapabilityCheckView,
}

fn package_identity(package: &WorkflowPackageBytes, manifest: &WorkflowManifest) -> Value {
    // IDs assigned by the source database are not portable. The immutable
    // workflow ID, both version strings, and original file digests are.
    serde_json::json!({
        "format_version": 3,
        "workflowId": manifest.id,
        "workflowVersion": manifest.workflow_version,
        "recipeVersion": manifest.recipe_version,
        "manifestSha256": sha256(&package.manifest_yaml),
        "workflowSha256": sha256(&package.workflow_api_json),
        "recipeSha256": sha256(&package.recipe_yaml),
        "sourceSha256": package.source_workflow_json.as_deref().map(sha256),
        "recognitionSha256": package.recognition_metadata_json.as_deref().map(sha256),
    })
}

fn parse_install(
    bytes: &[u8],
) -> Result<(WorkflowPackageBytes, WorkflowManifest), WorkflowLifecycleError> {
    let (package, info) = parse_archive_contents(bytes)?;
    let manifest = parse_manifest_bytes(&package.manifest_yaml)?;
    if let Some(info) = info {
        let metadata: Value =
            serde_json::from_slice(&info).map_err(|_| archive_error("package_info.json 无效"))?;
        match metadata.get("format_version").and_then(Value::as_u64) {
            // Legacy backups did not carry digests. Their bytes still go through
            // validation and the same immutable registration conflict checks.
            Some(1 | 2) if metadata.as_object().is_some_and(|obj| obj.len() == 1) => {}
            Some(3) if metadata == package_identity(&package, &manifest) => {}
            Some(1..=3) => {
                return Err(WorkflowLifecycleError::new(
                    "PACKAGE_HASH_MISMATCH",
                    "工作流包的版本或文件校验值不一致，请重新导出。",
                ))
            }
            _ => return Err(archive_error("不支持此工作流包版本。")),
        }
    }
    read_back_and_validate_package(&package)
        .map_err(|error| WorkflowLifecycleError::new(error.code(), error.to_string()))?;
    Ok((package, manifest))
}

fn matches_identity(
    version: &RuntimeWorkflowVersionRecord,
    manifest: &WorkflowManifest,
    package: &WorkflowPackageBytes,
) -> Result<Option<RuntimeRecipeRecord>, WorkflowLifecycleError> {
    if version.workflow_id != manifest.id
        || version.workflow_version != manifest.workflow_version
        || version.workflow_sha256 != sha256(&package.workflow_api_json)
    {
        return Err(WorkflowLifecycleError::new(
            "PACKAGE_ID_CONFLICT",
            "同一工作流版本已有不同原图，未覆盖现有工作流。",
        ));
    }
    let recipe = version
        .recipes
        .iter()
        .find(|r| r.version == manifest.recipe_version);
    if recipe.is_some_and(|r| r.recipe_sha256 != sha256(&package.recipe_yaml)) {
        return Err(WorkflowLifecycleError::new(
            "RECIPE_VERSION_CONFLICT",
            "同一配方版本已有不同内容，未覆盖现有配方。",
        ));
    }
    Ok(recipe.cloned())
}

async fn check_dependencies(
    service: &WorkflowOnboardingService,
    package: &WorkflowPackageBytes,
) -> Result<CapabilityCheckView, WorkflowLifecycleError> {
    let graph = std::str::from_utf8(&package.workflow_api_json)
        .map_err(|_| invalid_error("工作流必须为 UTF-8"))?;
    let yaml =
        std::str::from_utf8(&package.recipe_yaml).map_err(|_| invalid_error("配方必须为 UTF-8"))?;
    let recipe = RecipeParser::parse(yaml).map_err(|e| invalid_error(e.to_string()))?;
    service
        .check_runtime_workflow_with_recipe(graph, &recipe)
        .await
        .map_err(|error| WorkflowLifecycleError::new(error.code(), error.to_string()))
}

impl WorkflowLifecycleService {
    pub fn with_install_registry(
        mut self,
        registry: Arc<crate::application::workflow_registry_service::WorkflowRegistryService>,
    ) -> Self {
        self.install_gate = registry.lifecycle_gate();
        self.install_registry = Some(registry);
        self
    }

    async fn exact_install_bytes(
        &self,
        version_id: &str,
        recipe_id: &str,
    ) -> Result<(String, WorkflowPackageBytes), WorkflowLifecycleError> {
        let version = self
            .runtime_repository
            .find_version(version_id)
            .await
            .map_err(db_error)?
            .ok_or_else(|| {
                WorkflowLifecycleError::new("WORKFLOW_VERSION_NOT_FOUND", "工作流版本不存在。")
            })?;
        let recipe = version
            .recipes
            .iter()
            .find(|r| r.recipe_id == recipe_id)
            .ok_or_else(|| {
                WorkflowLifecycleError::new("RECIPE_NOT_FOUND", "配方不属于所选工作流版本。")
            })?;
        let files = self.find_exact_package(&version, recipe).await?;
        let bytes = WorkflowPackageBytes::new(
            files.manifest_yaml.into_bytes(),
            files.recipe_yaml.into_bytes(),
            files.workflow_json.into_bytes(),
        )
        .with_recognition_data(
            files.source_workflow_json.map(String::into_bytes),
            files.recognition_metadata_json.map(String::into_bytes),
        );
        let manifest = parse_manifest_bytes(&bytes.manifest_yaml)?;
        if matches_identity(&version, &manifest, &bytes)?.is_none_or(|r| r.recipe_id != recipe_id) {
            return Err(invalid_error("运行包与所选配方不一致。"));
        }
        Ok((files.package_name, bytes))
    }

    pub async fn export_recipe_package(
        &self,
        version_id: &str,
        recipe_id: &str,
    ) -> Result<WorkflowExportView, WorkflowLifecycleError> {
        let (_, package) = self.exact_install_bytes(version_id, recipe_id).await?;
        let manifest = parse_manifest_bytes(&package.manifest_yaml)?;
        let metadata = serde_json::to_vec(&package_identity(&package, &manifest))
            .map_err(|e| archive_error(e.to_string()))?;
        let archive = build_archive_with_info(&package, &metadata)?;
        // Never offer a file the installer would refuse (including ZIP limits).
        parse_install(&archive)?;
        let stem = |s: &str| safe_file_stem(s).chars().take(48).collect::<String>();
        Ok(WorkflowExportView {
            file_name: format!(
                "{}-{}-recipe-{}.aistudio-workflow.zip",
                stem(&manifest.id),
                stem(&manifest.workflow_version),
                stem(&manifest.recipe_version)
            ),
            bytes: archive,
        })
    }

    async fn install_version(
        &self,
        manifest: &WorkflowManifest,
    ) -> Result<Option<RuntimeWorkflowVersionRecord>, WorkflowLifecycleError> {
        Ok(self
            .runtime_repository
            .list_versions_for_workflow(&manifest.id)
            .await
            .map_err(db_error)?
            .into_iter()
            .find(|v| {
                v.workflow_id == manifest.id && v.workflow_version == manifest.workflow_version
            }))
    }

    pub async fn install_package(
        &self,
        archive: Vec<u8>,
    ) -> Result<WorkflowPackageInstallView, WorkflowLifecycleError> {
        let (package, manifest) = parse_install(&archive)?;
        if let Some(version) = self.install_version(&manifest).await? {
            matches_identity(&version, &manifest, &package)?;
        }
        // Never hold the Registry/binding lifecycle gate during network IO.
        let checked = check_dependencies(&self.onboarding_service, &package).await?;
        let _guard = self.install_gate.lock().await;
        let mut status = "ALREADY_INSTALLED";
        let existing = self.install_version(&manifest).await?;
        let recipe = existing
            .as_ref()
            .map(|version| matches_identity(version, &manifest, &package))
            .transpose()?
            .flatten();
        if recipe.is_none() {
            if existing.is_some() && checked.state != CapabilityState::Ready {
                return Err(WorkflowLifecycleError::new(
                    "RECIPE_DEPENDENCIES_NOT_READY",
                    format!(
                        "{}：新配方未通过依赖检查，现有版本未改动。",
                        capability_state(&checked)
                    ),
                ));
            }
            if existing.as_ref().is_some_and(|v| v.library_removed) {
                return Err(WorkflowLifecycleError::new(
                    "WORKFLOW_ARCHIVED",
                    "工作流已移除，未追加配方。",
                ));
            }
            let ready = checked.state == CapabilityState::Ready
                && !crate::application::product_runtime_scope::is_retired_h3_workflow(&manifest.id);
            if self.publish_install(&package, ready).await? == WorkflowPackageRegistration::Inserted
            {
                status = "INSTALLED";
            }
        }
        let version = self
            .install_version(&manifest)
            .await?
            .ok_or_else(|| invalid_error("未找到新安装的工作流版本。"))?;
        let recipe = matches_identity(&version, &manifest, &package)?
            .ok_or_else(|| invalid_error("未找到新安装的配方。"))?;
        let (name, _) = self
            .exact_install_bytes(&version.workflow_version_id, &recipe.recipe_id)
            .await?;
        self.install_result(status, version, &recipe.recipe_id, name, checked, false)
            .await
    }

    async fn publish_install(
        &self,
        package: &WorkflowPackageBytes,
        ready: bool,
    ) -> Result<WorkflowPackageRegistration, WorkflowLifecycleError> {
        let staging_id = format!("onb_{}", Uuid::new_v4());
        let name = format!("ais_install_{}", Uuid::new_v4().simple());
        self.package_store
            .stage(&staging_id, package)
            .await
            .map_err(store_error)?;
        let publish = async {
            let staged = self
                .package_store
                .read_staging(&staging_id)
                .await
                .map_err(store_error)?;
            if &staged != package {
                return Err(WorkflowLifecycleError::new(
                    "PACKAGE_HASH_MISMATCH",
                    "临时工作流包与原件不一致。",
                ));
            }
            let text =
                |bytes: Vec<u8>| String::from_utf8(bytes).map_err(|e| invalid_error(e.to_string()));
            let files = WorkflowPackageFiles {
                package_name: name.clone(),
                package_source_path: None,
                manifest_yaml: text(staged.manifest_yaml)?,
                workflow_json: text(staged.workflow_api_json)?,
                recipe_yaml: text(staged.recipe_yaml)?,
                source_workflow_json: staged.source_workflow_json.map(text).transpose()?,
                recognition_metadata_json: staged
                    .recognition_metadata_json
                    .map(text)
                    .transpose()?,
            };
            self.package_store
                .publish_atomic(&staging_id, &name)
                .await
                .map_err(store_error)?;
            Ok(files)
        }
        .await;
        let files = match publish {
            Ok(files) => files,
            Err(error) => {
                let _ = self.package_store.remove_staging(&staging_id).await;
                return Err(error);
            }
        };
        match self.library_service.install_one(files, ready).await {
            Ok(registration) => Ok(registration),
            Err(error) => {
                let _ = self.package_store.remove_published(&name).await;
                let code = match error.code.as_str() {
                    "WORKFLOW_VERSION_CONFLICT" => "PACKAGE_ID_CONFLICT",
                    "RECIPE_VERSION_CONFLICT" => "RECIPE_VERSION_CONFLICT",
                    "DATABASE_ERROR" => "DATABASE_ERROR",
                    _ => "WORKFLOW_PACKAGE_INVALID",
                };
                Err(WorkflowLifecycleError::new(
                    code,
                    "工作流包注册失败，未替换已有版本。",
                ))
            }
        }
    }

    pub async fn recheck_installed_package(
        &self,
        version_id: &str,
        recipe_id: &str,
    ) -> Result<WorkflowPackageInstallView, WorkflowLifecycleError> {
        let (name, package) = self.exact_install_bytes(version_id, recipe_id).await?;
        let checked = check_dependencies(&self.onboarding_service, &package).await?;
        let _guard = self.install_gate.lock().await;
        let (current_name, current) = self.exact_install_bytes(version_id, recipe_id).await?;
        if name != current_name || current != package {
            return Err(WorkflowLifecycleError::new(
                "PACKAGE_HASH_MISMATCH",
                "复检期间工作流包已变化，请重试。",
            ));
        }
        let version = self
            .runtime_repository
            .find_version(version_id)
            .await
            .map_err(db_error)?
            .ok_or_else(|| {
                WorkflowLifecycleError::new("WORKFLOW_VERSION_NOT_FOUND", "工作流版本不存在。")
            })?;
        self.install_result("ALREADY_INSTALLED", version, recipe_id, name, checked, true)
            .await
    }

    async fn install_result(
        &self,
        status: &str,
        version: RuntimeWorkflowVersionRecord,
        recipe_id: &str,
        package_name: String,
        checked: CapabilityCheckView,
        explicit_enable: bool,
    ) -> Result<WorkflowPackageInstallView, WorkflowLifecycleError> {
        let id = &version.workflow_version_id;
        let recipe = version
            .recipes
            .iter()
            .find(|r| r.recipe_id == recipe_id)
            .ok_or_else(|| WorkflowLifecycleError::new("RECIPE_NOT_FOUND", "配方不存在。"))?;
        let state = self
            .state_repository
            .find_state(id)
            .await
            .map_err(db_error)?;
        let recipe_archived = match &self.recipe_state_repository {
            Some(repo) => repo
                .find_state(id, recipe_id)
                .await
                .map_err(db_error)?
                .is_some_and(|s| s.archived),
            None => false,
        };
        let can_recheck = !version.library_removed
            && !recipe_archived
            && !state.as_ref().is_some_and(|s| s.archived)
            && !crate::application::product_runtime_scope::is_retired_h3_workflow(
                &version.workflow_id,
            );
        let mut enabled = state.is_none_or(|s| s.enabled);
        let ready = checked.state == CapabilityState::Ready;
        if explicit_enable && !enabled && ready && can_recheck {
            self.set_enabled(id, true).await?;
            enabled = true;
        }
        // Dependency readiness is not permission to start new generations.
        // Match the exact live Registry/admission path used by the video catalog.
        let runnable = if let Some(registry) = &self.install_registry {
            enabled
                && ready
                && can_recheck
                && version.is_current
                && version.category.eq_ignore_ascii_case("video")
                && registry
                    .inspect_new_generation_availability(id, recipe_id)
                    .await
                    .is_ok_and(|result| result.available)
        } else {
            false
        };
        self.workspace_cache.write().await.remove(id);
        self.capability_cache.write().await.remove(id);
        Ok(WorkflowPackageInstallView {
            status: status.to_owned(),
            package_name,
            workflow_id: version.workflow_id,
            workflow_version_id: version.workflow_version_id,
            workflow_version: version.workflow_version,
            recipe_id: recipe.recipe_id.clone(),
            recipe_version: recipe.version.clone(),
            name: version.name,
            category: version.category,
            enabled,
            can_recheck,
            is_current: version.is_current,
            runnable,
            capability: capability_state(&checked),
            issues: checked.issues.clone(),
            checked,
        })
    }
}
