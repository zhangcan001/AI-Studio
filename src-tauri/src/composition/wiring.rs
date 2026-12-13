use crate::app_state::{
    AppState, AssetServices, CatalogServices, OrganizationServices, ProductionServices,
    ProjectServices, ShotServices, SystemServices, TaskServices, WorkflowServices,
};
use crate::application::{
    self,
    artifact_service::ArtifactService,
    asset_data_service::AssetDataService,
    asset_deletion_service::AssetDeletionService,
    asset_library_service::AssetLibraryService,
    asset_query_service::AssetQueryService,
    asset_usage_service::AssetUsageService,
    asset_video_prompt_service::AssetVideoPromptService,
    comfy_memory_service::ComfyMemoryService,
    comfy_preflight_service::ComfyPreflightService,
    comfy_service::{ComfyRuntime, ComfyService},
    consistency_profile_service::ConsistencyProfileService,
    diagnostics_service::DiagnosticsService,
    episode_production_service::EpisodeProductionService,
    external_production_handoff_service::ExternalProductionHandoffService,
    generation_catalog_service::GenerationCatalogService,
    generation_service::GenerationService,
    media_protocol::MediaProtocolService,
    organization_service::OrganizationService,
    ports::{
        AssetRepository, AssetStore, Clock, ComfyAdapterFactory, ComfyConnectionConfig,
        GenerationDefinitionRepository, GenerationSnapshotRepository, ProjectRepository,
        ProvenanceLineageRepository, SettingsStore, TaskRepository, WorkflowLibraryRepository,
        WorkflowLibrarySource, WorkflowRunRepository, WorkflowRuntimeRepository,
        WorkflowRuntimeStateRepository,
    },
    production_audit_service::ProductionAuditService,
    production_batch_runbook_service::ProductionBatchRunbookService,
    production_orchestrator_service::ProductionOrchestratorService,
    production_preparation_service::ProductionPreparationService,
    production_queue_service::ProductionQueueService,
    production_start_admission_service::ProductionStartAdmissionService,
    production_structure_service::ProductionStructureService,
    project_bootstrap::DefaultProjectBootstrap,
    project_template_service::ProjectTemplateService,
    project_workflow_binding_service::ProjectWorkflowBindingService,
    prompt_library_service::PromptLibraryService,
    provenance_lineage_service::ProvenanceLineageService,
    recipe_history_query_service::RecipeHistoryQueryService,
    repair_jobs::RepairJobRunner,
    scene_production_service::SceneProductionService,
    series_production_service::SeriesProductionService,
    settings_service::SettingsService,
    shot_batch_service::ShotBatchService,
    shot_bulk_service::ShotBulkService,
    shot_context_resolver::ShotContextResolver,
    shot_readiness_service::ShotReadinessService,
    shot_service::ShotService,
    source_asset_import_service::SourceAssetImportService,
    story_entity_service::StoryEntityService,
    task_cancellation_service::TaskCancellationService,
    task_execution_registry::TaskExecutionRegistry,
    task_history_service::TaskHistoryService,
    task_query_service::TaskQueryService,
    task_recovery_service::TaskRecoveryService,
    workflow_library_service::WorkflowLibraryService,
    workflow_lifecycle_coordinator::WorkflowLifecycleCoordinator,
    workflow_lifecycle_service::WorkflowLifecycleService,
    workflow_onboarding_service::WorkflowOnboardingService,
    workflow_registry_service::WorkflowRegistryService,
    workflow_workspace_query_service::WorkflowWorkspaceQueryService,
};
use crate::composition;
use crate::error::AppError;
use crate::infrastructure::{
    self,
    comfy::ComfyHttpAdapterFactory,
    database::{
        self, SqliteAssetDeletionRepository, SqliteAssetRepository,
        SqliteAssetVideoPromptRepository, SqliteGenerationSnapshotRepository,
        SqliteOrganizationRepository, SqliteProjectBackupRepository, SqliteProjectRepository,
        SqliteTaskRepository,
    },
    filesystem::{
        AppDataDirs, FileSystemAssetStore, FileSystemProjectDirectoryStore,
        FileSystemWorkflowLibrarySource, FileSystemWorkflowPackageStore,
    },
    logging::LoggingStatus,
    settings::JsonSettingsStore,
    tauri::TauriTaskUpdateSink,
    time::SystemClock,
};
use std::path::PathBuf;
use std::sync::Arc;

pub(crate) struct BootstrappedRuntime {
    pub(crate) state: AppState,
    pub(crate) media_protocol: Arc<MediaProtocolService>,
    pub(crate) repair_jobs: Arc<RepairJobRunner>,
    pub(crate) production_queue: Arc<ProductionQueueService>,
    pub(crate) start_admission: Arc<ProductionStartAdmissionService>,
    pub(crate) settings: Arc<SettingsService>,
}

pub(crate) fn build_runtime(
    app_handle: tauri::AppHandle,
    database_pool: sqlx::SqlitePool,
    data_dirs: AppDataDirs,
    default_data_root: PathBuf,
    logging_status: LoggingStatus,
) -> Result<BootstrappedRuntime, AppError> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let task_repository: Arc<dyn TaskRepository> =
        Arc::new(SqliteTaskRepository::new(database_pool.clone()));
    let snapshot_repository: Arc<dyn GenerationSnapshotRepository> = Arc::new(
        SqliteGenerationSnapshotRepository::new(database_pool.clone()),
    );
    let definition_repository: Arc<dyn GenerationDefinitionRepository> = Arc::new(
        infrastructure::database::SqliteGenerationDefinitionRepository::new(database_pool.clone()),
    );
    let project_repository: Arc<dyn ProjectRepository> =
        Arc::new(SqliteProjectRepository::new(database_pool.clone()));
    let asset_repository: Arc<dyn AssetRepository> =
        Arc::new(SqliteAssetRepository::new(database_pool.clone()));
    let production_structure_repository: Arc<
        dyn application::ports::ProductionStructureRepository,
    > = Arc::new(
        infrastructure::database::SqliteProductionStructureRepository::new(database_pool.clone()),
    );
    let external_production_handoff_repository: Arc<
        dyn application::ports::ExternalProductionHandoffRepository,
    > = Arc::new(
        infrastructure::database::SqliteExternalProductionHandoffRepository::new(
            database_pool.clone(),
        ),
    );
    let consistency_scope_repository: Arc<dyn application::ports::ConsistencyScopeRepository> =
        Arc::new(
            infrastructure::database::repositories::SqliteConsistencyScopeRepository::new(
                database_pool.clone(),
            ),
        );
    let consistency_profile_repository: Arc<dyn application::ports::ConsistencyProfileRepository> =
        Arc::new(
            infrastructure::database::SqliteConsistencyProfileRepository::new(
                database_pool.clone(),
            ),
        );
    let story_entity_repository: Arc<dyn application::ports::StoryEntityRepository> = Arc::new(
        infrastructure::database::repositories::story_entity::SqliteStoryEntityRepository::new(
            database_pool.clone(),
        ),
    );
    let reference_set_repository: Arc<dyn application::ports::ReferenceSetRepository> = Arc::new(
        infrastructure::database::SqliteReferenceSetRepository::new(database_pool.clone()),
    );
    let asset_usage_repository: Arc<dyn application::ports::AssetUsageRepository> = Arc::new(
        infrastructure::database::repositories::SqliteAssetUsageRepository::new(
            database_pool.clone(),
        ),
    );
    let shot_consistency_repository: Arc<dyn application::ports::ShotConsistencyRepository> =
        Arc::new(
            infrastructure::database::SqliteShotConsistencyRepository::new(database_pool.clone()),
        );
    let asset_deletion_repository: Arc<dyn application::ports::AssetDeletionRepository> =
        Arc::new(SqliteAssetDeletionRepository::new(database_pool.clone()));
    let asset_video_prompt_repository: Arc<dyn application::ports::AssetVideoPromptRepository> =
        Arc::new(SqliteAssetVideoPromptRepository::new(database_pool.clone()));
    let task_history_repository: Arc<dyn application::ports::TaskHistoryRepository> = Arc::new(
        infrastructure::database::SqliteTaskHistoryRepository::new(database_pool.clone()),
    );
    let asset_browse_repository: Arc<dyn application::ports::AssetBrowseRepository> = Arc::new(
        infrastructure::database::SqliteAssetBrowseRepository::new(database_pool.clone()),
    );
    let organization_repository: Arc<dyn application::ports::OrganizationRepository> =
        Arc::new(SqliteOrganizationRepository::new(database_pool.clone()));
    let asset_store: Arc<dyn AssetStore> = Arc::new(FileSystemAssetStore::new());
    let prompt_library_repository: Arc<dyn application::ports::PromptLibraryRepository> = Arc::new(
        infrastructure::database::SqlitePromptLibraryRepository::new(database_pool.clone()),
    );
    let model_repository: Arc<dyn application::ports::ModelRepository> = Arc::new(
        infrastructure::database::SqliteModelRepository::new(database_pool.clone()),
    );
    let tool_repository: Arc<dyn application::ports::ToolRepository> = Arc::new(
        infrastructure::database::SqliteToolRepository::new(database_pool.clone()),
    );
    let provenance_lineage_repository: Arc<dyn ProvenanceLineageRepository> = Arc::new(
        infrastructure::database::SqliteProvenanceLineageRepository::new(database_pool.clone()),
    );
    let provenance_lineage_service = Arc::new(ProvenanceLineageService::new(
        provenance_lineage_repository.clone(),
        task_repository.clone(),
        tool_repository.clone(),
        asset_repository.clone(),
        clock.clone(),
    ));
    let shot_repository_impl = Arc::new(infrastructure::database::SqliteShotRepository::new(
        database_pool.clone(),
    ));
    let shot_repository: Arc<dyn application::ports::ShotRepository> = shot_repository_impl.clone();
    let shot_bulk_repository: Arc<dyn application::ports::ShotBulkRepository> =
        shot_repository_impl.clone();
    let production_queue_repository_impl = Arc::new(
        infrastructure::database::SqliteProductionQueueRepository::new(database_pool.clone()),
    );
    let production_queue_repository: Arc<dyn application::ports::ProductionQueueRepository> =
        production_queue_repository_impl.clone();
    let artifact_repository: Arc<dyn application::ports::ArtifactRepository> = Arc::new(
        infrastructure::database::SqliteArtifactRepository::new(database_pool.clone()),
    );
    let shot_batch_repository: Arc<dyn application::ports::ShotBatchRepository> =
        production_queue_repository_impl.clone();
    let project_directory_store: Arc<dyn application::ports::ProjectDirectoryStore> = Arc::new(
        FileSystemProjectDirectoryStore::new(data_dirs.projects.clone()),
    );

    let project_bootstrap = DefaultProjectBootstrap::new(project_repository.clone(), clock.clone());
    tauri::async_runtime::block_on(project_bootstrap.ensure_default_project(&data_dirs.projects))
        .map_err(|_| AppError::initialization("default project initialization failed"))?;

    let workflow_library_repository: Arc<dyn WorkflowLibraryRepository> = Arc::new(
        infrastructure::database::SqliteWorkflowLibraryRepository::new(database_pool.clone()),
    );
    let workflow_registry_repository: Arc<dyn application::ports::WorkflowRegistryRepository> =
        Arc::new(
            infrastructure::database::SqliteWorkflowRegistryRepository::new(database_pool.clone()),
        );
    let workflow_recipe_promotion_repository: Arc<
        dyn application::ports::WorkflowRecipePromotionRepository,
    > = Arc::new(
        infrastructure::database::SqliteWorkflowRecipePromotionRepository::new(
            database_pool.clone(),
        ),
    );
    let workflow_recipe_runtime_state_repository: Arc<
        dyn application::ports::WorkflowRecipeRuntimeStateRepository,
    > = Arc::new(
        infrastructure::database::SqliteWorkflowRecipeRuntimeStateRepository::new(
            database_pool.clone(),
        ),
    );
    let workflow_library_source: Arc<dyn WorkflowLibrarySource> = Arc::new(
        FileSystemWorkflowLibrarySource::new(data_dirs.workflow_library.clone()),
    );
    let workflow_run_repository: Arc<dyn WorkflowRunRepository> = Arc::new(
        infrastructure::database::SqliteWorkflowRunRepository::new(database_pool.clone()),
    );
    let runtime_repository: Arc<dyn WorkflowRuntimeRepository> = Arc::new(
        infrastructure::database::SqliteWorkflowRuntimeRepository::new(database_pool.clone()),
    );
    let runtime_state_repository: Arc<dyn WorkflowRuntimeStateRepository> = Arc::new(
        infrastructure::database::SqliteWorkflowRuntimeStateRepository::new(database_pool.clone()),
    );
    let runtime_artifact_repository: Arc<
        dyn application::ports::WorkflowRuntimeArtifactRepository,
    > = Arc::new(
        infrastructure::database::SqliteWorkflowRuntimeArtifactRepository::new(
            database_pool.clone(),
        ),
    );
    let package_store: Arc<dyn application::ports::WorkflowPackageStore> =
        Arc::new(FileSystemWorkflowPackageStore::new(
            data_dirs.workflow_library.clone(),
            data_dirs.workflow_staging.clone(),
        ));
    let project_workflow_binding_repository: Arc<
        dyn application::ports::ProjectWorkflowBindingRepository,
    > = Arc::new(
        infrastructure::database::SqliteProjectWorkflowBindingRepository::new(
            database_pool.clone(),
        ),
    );
    let workflow_registry_service = Arc::new(
        WorkflowRegistryService::new(
            runtime_repository.clone(),
            runtime_state_repository.clone(),
            project_workflow_binding_repository.clone(),
            clock.clone(),
        )
        .with_registry_repository(workflow_registry_repository)
        .with_recipe_promotion_repository(workflow_recipe_promotion_repository.clone())
        .with_recipe_runtime_state_repository(workflow_recipe_runtime_state_repository.clone())
        .with_runtime_artifact_repository(runtime_artifact_repository.clone())
        .with_package_store(package_store.clone()),
    );
    let workflow_library_service = Arc::new(WorkflowLibraryService::new(
        workflow_library_source.clone(),
        workflow_library_repository,
        clock.clone(),
    ));
    if let Err(error) =
        tauri::async_runtime::block_on(workflow_registry_service.recover_pending_purges())
    {
        tracing::error!(
            error_type = "WORKFLOW_PURGE_RECOVERY_BLOCKED",
            error = %error,
            "workflow purge recovery blocked application startup"
        );
        return Err(AppError::initialization(
            "workflow purge recovery blocked application startup",
        ));
    }
    if let Err(error) =
        application::builtin_runtime_packages::ensure_installed(&data_dirs.workflow_library)
    {
        tracing::warn!(error_type = "builtin_runtime_package_install", %error, "some builtin runtime packages could not be installed or verified");
    }
    match tauri::async_runtime::block_on(workflow_library_service.sync()) {
        Ok(report) => tracing::info!(
            packages = report.packages_found,
            valid = report.valid,
            invalid = report.invalid,
            "runtime workflow library synchronized"
        ),
        Err(error) => tracing::warn!(
            error_type = std::any::type_name_of_val(&error),
            "runtime workflow library synchronization skipped"
        ),
    }

    let settings_store: Arc<dyn SettingsStore> =
        Arc::new(JsonSettingsStore::new(data_dirs.config.clone()));
    let mut loaded_settings = tauri::async_runtime::block_on(settings_store.load());
    let comfy_config =
        match ComfyConnectionConfig::from_endpoint(&loaded_settings.settings.comfy.endpoint) {
            Ok(config) => config
                .with_auth_header(loaded_settings.settings.comfy.auth_header.clone())
                .with_system_proxy(loaded_settings.settings.comfy.allow_system_proxy),
            Err(_error) => {
                tracing::warn!(
                    error_type = "invalid_persisted_endpoint",
                    "invalid persisted ComfyUI endpoint; using default"
                );
                loaded_settings.settings = application::ports::AppSettings::default();
                loaded_settings.warning = Some("设置文件无法读取，当前已使用默认配置。".to_owned());
                ComfyConnectionConfig::default()
            }
        };
    let adapter_factory = Arc::new(ComfyHttpAdapterFactory);
    let initial_adapter = adapter_factory
        .create(comfy_config.clone())
        .map_err(|_| AppError::initialization("ComfyUI HTTP client initialization failed"))?;
    let comfy_runtime = Arc::new(ComfyRuntime::new(initial_adapter, comfy_config));
    let comfy_adapter = comfy_runtime.adapter();
    let comfy_service = Arc::new(ComfyService::from_runtime(comfy_runtime.clone()));
    let comfy_memory_service = Arc::new(
        ComfyMemoryService::new(
            comfy_adapter.clone(),
            task_repository.clone(),
            production_queue_repository.clone(),
        )
        .with_runtime(comfy_runtime.clone()),
    );
    let project_workflow_binding_service = Arc::new(
        ProjectWorkflowBindingService::new(
            project_workflow_binding_repository.clone(),
            project_repository.clone(),
            runtime_repository.clone(),
            runtime_state_repository.clone(),
            clock.clone(),
        )
        .with_registry(workflow_registry_service.clone()),
    );
    let workflow_onboarding_service = Arc::new(
        WorkflowOnboardingService::new(
            workflow_library_source.clone(),
            comfy_adapter.clone(),
            workflow_library_service.clone(),
            workflow_run_repository,
            package_store.clone(),
            clock.clone(),
        )
        .with_runtime_state(runtime_repository.clone(), runtime_state_repository.clone())
        .with_registry_service(workflow_registry_service.clone())
        .with_draft_store(Arc::new(
            infrastructure::filesystem::FileSystemWorkflowDraftStore::new(
                data_dirs.root.join("drafts"),
            ),
        )),
    );
    let workflow_lifecycle_service = Arc::new(
        WorkflowLifecycleService::new(
            workflow_library_source.clone(),
            workflow_library_service.clone(),
            workflow_onboarding_service.clone(),
            runtime_repository.clone(),
            runtime_state_repository.clone(),
            package_store.clone(),
            clock.clone(),
        )
        .with_install_registry(workflow_registry_service.clone())
        .with_project_workflow_binding_repository(project_workflow_binding_repository.clone())
        .with_recipe_runtime_state_repository(workflow_recipe_runtime_state_repository.clone())
        .with_runtime_artifact_repository(runtime_artifact_repository.clone()),
    );
    let workflow_lifecycle_coordinator = Arc::new(WorkflowLifecycleCoordinator::new(
        workflow_registry_service.clone(),
        workflow_lifecycle_service.clone(),
    ));
    let workflow_workspace_query_service = Arc::new(WorkflowWorkspaceQueryService::new(
        workflow_registry_service.clone(),
        runtime_repository.clone(),
        runtime_state_repository.clone(),
        runtime_artifact_repository.clone(),
        package_store.clone(),
        workflow_onboarding_service.clone(),
        clock.clone(),
    ));
    let recipe_history_repository: Arc<dyn application::ports::RecipeHistoryQueryRepository> =
        Arc::new(
            infrastructure::database::SqliteRecipeHistoryQueryRepository::new(
                database_pool.clone(),
            ),
        );
    let recipe_history_query_service =
        Arc::new(RecipeHistoryQueryService::new(recipe_history_repository));
    let task_update_sink: Arc<dyn application::ports::TaskUpdateSink> =
        Arc::new(TauriTaskUpdateSink::new(app_handle.clone()));
    let execution_registry = TaskExecutionRegistry::default();
    let generation_service = Arc::new(
        GenerationService::new(
            task_repository.clone(),
            snapshot_repository.clone(),
            definition_repository.clone(),
            comfy_adapter.clone(),
            project_repository.clone(),
            asset_store.clone(),
            asset_repository.clone(),
            clock.clone(),
        )
        .with_workflow_compatibility_service(workflow_onboarding_service.clone())
        .with_new_generation_admission(workflow_registry_service.clone())
        .with_model_repository(model_repository.clone())
        .with_provenance_lineage_service(provenance_lineage_service.clone())
        .with_task_update_sink(task_update_sink.clone())
        .with_execution_registry(execution_registry.clone()),
    );
    let generation_catalog_service = Arc::new(
        GenerationCatalogService::new(definition_repository.clone())
            .with_new_generation_admission(workflow_registry_service.clone()),
    );
    let task_query_service = Arc::new(TaskQueryService::new(
        Arc::new(SqliteTaskRepository::new(database_pool.clone())),
        asset_repository.clone(),
        definition_repository.clone(),
    ));
    let asset_query_service = Arc::new(
        AssetQueryService::new(
            asset_repository.clone(),
            asset_store.clone(),
            project_repository.clone(),
        )
        .with_output_order_repositories(
            Arc::new(SqliteTaskRepository::new(database_pool.clone())),
            definition_repository.clone(),
        )
        .with_organization_repository(organization_repository.clone()),
    );
    let asset_library_service = Arc::new(AssetLibraryService::new(
        asset_browse_repository,
        organization_repository.clone(),
    ));
    let asset_data_service = Arc::new(AssetDataService::new(asset_repository.clone()));
    let consistency_profile_service = Arc::new(ConsistencyProfileService::new(
        consistency_profile_repository.clone(),
        reference_set_repository.clone(),
        project_repository.clone(),
        clock.clone(),
    ));
    let story_entity_service = Arc::new(StoryEntityService::new(story_entity_repository.clone()));
    let asset_usage_service = Arc::new(AssetUsageService::new(asset_usage_repository));
    let production_structure_service = Arc::new(ProductionStructureService::new(
        production_structure_repository.clone(),
        clock.clone(),
    ));
    let asset_deletion_service = Arc::new(AssetDeletionService::new(
        asset_repository.clone(),
        asset_deletion_repository,
        project_repository.clone(),
        asset_store.clone(),
    ));
    if let Err(error) =
        tauri::async_runtime::block_on(asset_deletion_service.recover_pending_deletions())
    {
        tracing::warn!(error = %error, "asset deletion recovery needs attention");
    }
    let asset_video_prompt_service = Arc::new(AssetVideoPromptService::new(
        asset_video_prompt_repository,
        asset_repository.clone(),
        clock.clone(),
    ));
    let task_history_service = Arc::new(TaskHistoryService::new(
        task_history_repository,
        snapshot_repository.clone(),
        definition_repository.clone(),
        asset_repository.clone(),
    ));
    let source_asset_import_service = Arc::new(SourceAssetImportService::new(
        project_repository.clone(),
        asset_store.clone(),
        asset_repository.clone(),
        clock.clone(),
    ));
    let task_cancellation_service = Arc::new(TaskCancellationService::new(
        task_repository.clone(),
        execution_registry.clone(),
        clock.clone(),
        task_update_sink.clone(),
    ));
    let task_recovery_service = Arc::new(
        TaskRecoveryService::new(
            task_repository.clone(),
            snapshot_repository.clone(),
            asset_repository.clone(),
            comfy_adapter.clone(),
            project_repository.clone(),
            asset_store.clone(),
            clock.clone(),
            task_update_sink,
        )
        .with_execution_registry(execution_registry),
    );
    let production_queue_service = Arc::new(
        ProductionQueueService::new(
            production_queue_repository.clone(),
            task_repository.clone(),
            definition_repository.clone(),
            generation_service.clone(),
            shot_batch_repository.clone(),
            task_recovery_service.clone(),
            clock.clone(),
        )
        .with_new_generation_admission(workflow_registry_service.clone())
        .with_task_cancellation(task_cancellation_service.clone()),
    );
    let production_start_admission_service = Arc::new(
        ProductionStartAdmissionService::new(
            production_queue_service.clone(),
            comfy_service.clone(),
            workflow_lifecycle_service.clone(),
        )
        .with_data_root(data_dirs.root.clone())
        .with_disk_capacity(crate::infrastructure::filesystem::available_disk_bytes),
    );
    let retry_admission: Arc<dyn application::production_queue_service::ProductionRetryAdmission> =
        production_start_admission_service.clone();
    production_queue_service.set_retry_admission(Arc::downgrade(&retry_admission));
    let artifact_service = Arc::new(ArtifactService::new(
        artifact_repository,
        project_repository.clone(),
        task_repository.clone(),
        production_queue_service.clone(),
        clock.clone(),
    ));
    let production_audit_service = Arc::new(ProductionAuditService::new(Arc::new(
        database::SqliteProductionAuditRepository::new(database_pool.clone()),
    )));
    let production_orchestrator_service = Arc::new(
        ProductionOrchestratorService::new(
            Arc::new(database::SqliteProductionOrchestratorRepository::new(
                database_pool.clone(),
            )),
            definition_repository.clone(),
            production_queue_service.clone(),
            task_cancellation_service.clone(),
            clock.clone(),
        )
        .with_start_admission_service(production_start_admission_service.clone()),
    );
    let diagnostics_service = Arc::new(DiagnosticsService::new(
        Arc::new(database::SqliteDatabaseHealthProbe::new(
            database_pool.clone(),
        )),
        task_repository.clone(),
        comfy_service.clone(),
        workflow_lifecycle_service.clone(),
        production_queue_service.clone(),
        {
            let logs = data_dirs.logs.clone();
            Arc::new(move || {
                crate::infrastructure::logging::read_recent_logs(
                    &logs,
                    crate::infrastructure::logging::DIAGNOSTIC_LOG_FILE_LIMIT,
                    crate::infrastructure::logging::DIAGNOSTIC_LOG_BYTES,
                )
            })
        },
        logging_status,
    ));
    let settings_service = Arc::new(SettingsService::new(
        settings_store,
        loaded_settings,
        comfy_runtime,
        comfy_service.clone(),
        diagnostics_service.clone(),
        production_queue_service.clone(),
        adapter_factory,
    ));
    {
        let pref_settings = settings_service.clone();
        production_queue_service.set_desktop_preferences_hook(
            comfy_memory_service.clone(),
            Arc::new(move || pref_settings.desktop_preferences()),
        );
    }
    let comfy_preflight_service = Arc::new(ComfyPreflightService::new(
        comfy_service.clone(),
        diagnostics_service.clone(),
        workflow_lifecycle_service.clone(),
    ));
    let video_input_preparer = Arc::new(
        application::generation_input_preparer::GenerationInputPreparer::new(
            asset_repository.clone(),
            asset_store.clone(),
            project_repository.clone(),
            comfy_adapter.clone(),
        ),
    );
    let shot_video_input_service = Arc::new(
        application::shot_video_input_service::ShotVideoInputService::new(
            asset_repository.clone(),
            Arc::new(database::repositories::SqliteShotVideoInputRepository::new(
                database_pool.clone(),
            )),
            shot_repository.clone(),
            definition_repository.clone(),
            workflow_registry_service.clone(),
            video_input_preparer,
            clock.clone(),
        )
        .with_story_entities(story_entity_repository.clone()),
    );
    let shot_context_resolver = Arc::new(
        ShotContextResolver::new(
            project_repository.clone(),
            production_structure_repository.clone(),
            shot_repository.clone(),
            consistency_scope_repository.clone(),
            consistency_profile_repository.clone(),
            reference_set_repository.clone(),
            shot_consistency_repository.clone(),
            asset_repository.clone(),
            clock.clone(),
        )
        .with_video_inputs(shot_video_input_service.clone()),
    );
    let shot_readiness_service = Arc::new(ShotReadinessService::new(
        shot_context_resolver.clone(),
        comfy_preflight_service.clone(),
        workflow_lifecycle_service.clone(),
        production_structure_repository.clone(),
    ));
    let project_context =
        ProjectServices::build(composition::project::ProjectContextDependencies {
            integrity: Arc::new(
                infrastructure::database::repositories::SqliteProjectIntegrityRepository::new(
                    database_pool.clone(),
                ),
            ),
            projects: project_repository.clone(),
            directories: project_directory_store,
            clock: clock.clone(),
            overview_query: Arc::new(database::SqliteProjectCommandCenterRepository::new(
                database_pool.clone(),
            )),
            manifest_query: Arc::new(database::SqliteProjectManifestRepository::new(
                database_pool.clone(),
            )),
            backup: Arc::new(SqliteProjectBackupRepository::new(database_pool.clone())),
            audit: production_audit_service.clone(),
            workflow_binding: project_workflow_binding_service.clone(),
            comfy_cache: Some((comfy_service.clone(), comfy_preflight_service.clone())),
            projects_dir: data_dirs.projects.clone(),
            cache_dir: data_dirs.cache.clone(),
        });
    if let Err(error) = tauri::async_runtime::block_on(
        project_context
            .backup
            .recover_interrupted_restores(project_repository.as_ref()),
    ) {
        tracing::warn!(error = %error, "project restore recovery needs attention");
    }
    let organization_service = Arc::new(OrganizationService::new(
        organization_repository.clone(),
        clock.clone(),
    ));
    let project_template_service = Arc::new(ProjectTemplateService::new(
        organization_repository,
        definition_repository.clone(),
        project_context.project.clone(),
        clock.clone(),
    ));
    let prompt_library_service = Arc::new(PromptLibraryService::new(
        prompt_library_repository.clone(),
        clock.clone(),
    ));
    let shot_bulk_service = Arc::new(ShotBulkService::new(
        shot_bulk_repository.clone(),
        definition_repository.clone(),
        prompt_library_repository.clone(),
        clock.clone(),
    ));
    let external_production_handoff_service = Arc::new(ExternalProductionHandoffService::new(
        external_production_handoff_repository,
        project_repository.clone(),
        asset_repository.clone(),
        definition_repository.clone(),
        clock.clone(),
    ));
    let shot_service = Arc::new(
        ShotService::new(
            shot_repository.clone(),
            task_repository.clone(),
            asset_repository.clone(),
            definition_repository.clone(),
            prompt_library_repository.clone(),
            task_query_service.clone(),
            shot_batch_repository.clone(),
            clock.clone(),
        )
        .with_row_edit_repository(Arc::new(
            infrastructure::database::repositories::story_entity::SqliteShotRowEditRepository::new(
                database_pool.clone(),
            ),
        ))
        .with_stage_prompt_repository(shot_bulk_repository.clone())
        .with_generation_snapshot_repository(snapshot_repository.clone())
        .with_video_inputs(shot_video_input_service.clone())
        .with_asset_query(asset_query_service.clone()),
    );
    let shot_batch_service = Arc::new(
        ShotBatchService::new(
            shot_repository,
            shot_batch_repository.clone(),
            task_repository.clone(),
            asset_repository.clone(),
            definition_repository.clone(),
            project_repository.clone(),
            clock.clone(),
        )
        .with_stage_prompt_repository(shot_bulk_repository.clone())
        .with_video_inputs(shot_video_input_service.clone())
        .with_new_generation_admission(workflow_registry_service.clone()),
    );
    let production_preparation_service = Arc::new(ProductionPreparationService::new(
        shot_batch_service.clone(),
        shot_batch_repository.clone(),
        shot_readiness_service.clone(),
        definition_repository.clone(),
        project_repository.clone(),
        clock.clone(),
    ));
    let scene_production_service = Arc::new(SceneProductionService::new(
        production_structure_service.clone(),
        shot_batch_service.clone(),
    ));
    let episode_production_service = Arc::new(EpisodeProductionService::new(
        production_structure_service.clone(),
        scene_production_service.clone(),
    ));
    let series_production_service = Arc::new(SeriesProductionService::new(
        production_structure_service.clone(),
        episode_production_service.clone(),
    ));
    let production_batch_runbook_service = Arc::new(ProductionBatchRunbookService::new(
        production_structure_service.clone(),
        production_queue_repository_impl.clone(),
        production_queue_service.clone(),
    ));
    let media_protocol = Arc::new(MediaProtocolService::new(
        asset_repository.clone(),
        asset_store.clone(),
        project_repository.clone(),
    ));
    let repair_job_runner = Arc::new(application::repair_jobs::RepairJobRunner::new(
        Arc::new(infrastructure::database::SqliteRepairJobRepository::new(
            database_pool.clone(),
        )),
        clock.clone(),
        {
            // W-03: un-strand versions first so the recipe jobs see
            // the restored versions.
            let mut jobs: Vec<Arc<dyn application::repair_jobs::RepairJob>> = vec![Arc::new(
                application::repair_jobs::registry_jobs::RegistryStrandedVersionsJob::new(
                    Arc::new(
                        infrastructure::database::SqliteWorkflowRegistryRepository::new(
                            database_pool.clone(),
                        ),
                    ),
                    clock.clone(),
                ),
            )];
            jobs.extend(application::repair_jobs::recipe_jobs::RecipeRepairJob::all(
                workflow_onboarding_service.clone(),
                Some(workflow_recipe_promotion_repository.clone()),
                Some(project_workflow_binding_repository.clone()),
                clock.clone(),
            ));
            jobs
        },
    ));
    let folder_import_service = Arc::new(
        application::folder_batch_import_service::FolderBatchImportService::new(
            definition_repository.clone(),
            workflow_registry_service.clone(),
            shot_bulk_repository.clone(),
            story_entity_service.clone(),
            asset_repository.clone(),
            project_repository.clone(),
            clock.clone(),
        )
        .with_project_workflow_bindings(project_workflow_binding_service.clone())
        .with_journal(Arc::new(infrastructure::database::repositories::folder_import_journal::SqliteFolderImportJournal(database_pool.clone())))
        .with_commit_services(application::folder_batch_import_service::CommitServices {
            bulk: shot_bulk_service.clone(),
            shots: shot_service.clone(),
            source: source_asset_import_service.clone(),
            inputs: shot_video_input_service.clone(),
            batch: shot_batch_service.clone(),
            queue: production_queue_service.clone(),
            deletion: asset_deletion_service.clone(),
            start: production_start_admission_service.clone(),
        }),
    );
    let startup_repair_jobs = repair_job_runner.clone();
    let startup_production_queue = production_queue_service.clone();
    let startup_start_admission = production_start_admission_service.clone();
    let state = AppState::new(
        ProductionServices {
            run_summaries: Arc::new(
                infrastructure::database::repositories::SqliteRunSummaryRepository::new(
                    database_pool.clone(),
                ),
            ),
            orchestrator: production_orchestrator_service,
            queue: production_queue_service,
            admission: production_start_admission_service,
            audit: production_audit_service,
            preparation: production_preparation_service,
            batch_runbook: production_batch_runbook_service,
            scene: scene_production_service,
            episode: episode_production_service,
            series: series_production_service,
            external_handoff: external_production_handoff_service,
        },
        WorkflowServices {
            files: Arc::new(
                application::workflow_file_service::WorkflowFileService::new(Arc::new(
                    infrastructure::filesystem::FileSystemWorkflowFileStore,
                )),
            ),
            registry: workflow_registry_service,
            workspace_query: workflow_workspace_query_service,
            recipe_history_query: recipe_history_query_service,
            onboarding: workflow_onboarding_service,
            lifecycle: workflow_lifecycle_service,
            lifecycle_coordinator: workflow_lifecycle_coordinator,
        },
        AssetServices {
            query: asset_query_service,
            library: asset_library_service,
            data: asset_data_service,
            usage: asset_usage_service,
            deletion: asset_deletion_service,
            video_prompt: asset_video_prompt_service,
            source_import: source_asset_import_service,
            artifact: artifact_service,
        },
        project_context,
        ShotServices {
            board: Arc::new(
                infrastructure::database::repositories::SqliteBoardRepository::new(
                    database_pool.clone(),
                ),
            ),
            folder_import: folder_import_service,
            shot: shot_service,
            video_inputs: shot_video_input_service,
            bulk: shot_bulk_service,
            readiness: shot_readiness_service,
            consistency_profile: consistency_profile_service,
            story_entities: story_entity_service,
        },
        CatalogServices {
            generation: generation_catalog_service,
            prompt_library: prompt_library_service,
        },
        TaskServices {
            query: task_query_service,
            history: task_history_service,
            cancellation: task_cancellation_service,
            recovery: task_recovery_service,
            provenance_lineage: provenance_lineage_service,
        },
        OrganizationServices {
            organization: organization_service,
            project_template: project_template_service,
            production_structure: production_structure_service,
        },
        SystemServices {
            data_dirs,
            default_data_root: Arc::new(default_data_root),
            unsaved_draft: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            comfy: comfy_service,
            comfy_memory: comfy_memory_service,
            comfy_preflight: comfy_preflight_service,
            diagnostics: diagnostics_service,
            settings: settings_service.clone(),
            repair_jobs: repair_job_runner.clone(),
        },
    );

    Ok(BootstrappedRuntime {
        state,
        media_protocol,
        repair_jobs: startup_repair_jobs,
        production_queue: startup_production_queue,
        start_admission: startup_start_admission,
        settings: settings_service,
    })
}
