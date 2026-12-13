//! Application ports are the boundary for infrastructure implementations.

pub mod artifact_repository;
pub mod asset_browse_repository;
pub mod asset_deletion_repository;
pub mod asset_repository;
pub mod asset_store;
pub mod asset_usage_repository;
pub mod asset_video_prompt_repository;
pub mod clock;
pub mod comfy_adapter;
pub mod consistency_profile_repository;
pub mod consistency_scope_repository;
pub mod database_health_probe;

/// External capacity is optional on platforms where the filesystem cannot
/// report it. Callers still handle write failures after a successful probe.
pub type DiskCapacityProbe = dyn Fn(&std::path::Path) -> Option<u64> + Send + Sync;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoggingStatus {
    pub available: bool,
    pub retention_days: u32,
}

pub type RecentLogReader = dyn Fn() -> Vec<(String, Vec<u8>)> + Send + Sync;
pub mod external_production_handoff_repository;
pub mod generation_definition_repository;
pub mod generation_snapshot_repository;
pub mod model_repository;
pub mod organization_repository;
pub mod preset_repository;
pub mod production_audit_repository;
pub mod production_orchestrator_repository;
pub mod production_queue_repository;
pub mod production_structure_repository;
pub mod project_backup_repository;
pub mod project_command_center_repository;
pub mod project_directory_store;
pub mod project_manifest_repository;
pub mod project_repository;
pub mod project_workflow_binding_repository;
pub mod prompt_library_repository;
pub mod provenance_lineage_repository;
pub mod recipe_history_query_repository;
pub mod reference_anchor_repository;
pub mod reference_set_repository;
pub mod repair_job_repository;
pub mod repository_error;
pub mod settings_store;
pub mod shot_batch_repository;
pub mod shot_bulk_repository;
pub mod shot_consistency_repository;
pub mod shot_repository;
pub mod shot_video_input_repository;
pub mod task_history_repository;
pub mod task_repository;
pub mod task_update_sink;
pub mod tool_repository;
pub mod workflow_benchmark_repository;
pub mod workflow_library_repository;
pub mod workflow_library_source;
pub mod workflow_package_store;
pub mod workflow_recipe_promotion_repository;
pub mod workflow_recipe_runtime_state_repository;
pub mod workflow_registry_repository;
pub mod workflow_run_repository;
pub mod workflow_runtime_artifact_repository;
pub mod workflow_runtime_repository;
pub mod workflow_runtime_state_repository;

pub use artifact_repository::{
    ArtifactRecord, ArtifactRepository, ArtifactReviewQueueFilter, ArtifactReviewQueuePage,
};
pub use asset_browse_repository::{
    AssetBrowseRepository, AssetCategoryFilter, AssetCreatedOrder, AssetLibraryQuery,
    AssetMediaTypeFilter, AssetSourceFilter,
};
pub use asset_deletion_repository::{AssetDeletionReferences, AssetDeletionRepository};
pub use asset_repository::{AssetRepository, ExternalAssetImportRecord, TaskOutputAssetMapping};
pub use asset_store::{
    inspect_asset_read_path, validate_asset_read_path, AssetReadInspection, AssetReadStream,
    AssetStore, AssetStoreError, AssetWriteSession, PendingAssetDeletion, StagedAssetFile,
    StoredAssetFile,
};
pub use asset_usage_repository::{
    AssetUsageItem, AssetUsageRepository, AssetUsageSummary, ProfileUsageSummary,
    ReferenceSetUsageSummary,
};
pub use asset_video_prompt_repository::{AssetVideoPromptRecord, AssetVideoPromptRepository};
pub use clock::{Clock, MonotonicEventClock};
#[allow(unused_imports)]
pub use comfy_adapter::ComfyUploadedImage;
pub use comfy_adapter::{
    CancelPromptResult, ComfyAdapter, ComfyAdapterError, ComfyAdapterFactory, ComfyAdapterHandle,
    ComfyConnectionConfig, ComfyEventSubscription, ComfyExecutionEvent, ComfyHealth, ComfyHistory,
    ComfyHistoryStatus, ComfyImageUpload, ComfyInputStream, ComfyInputUpload, ComfyNodeOutput,
    ComfyOutputData, ComfyOutputFile, ComfyOutputStream, ComfyQueueState, ComfySavedResult,
    ComfyUploadContext, ComfyUploadedInput, DeviceInfo, PromptSubmission, SystemStats,
};
pub use consistency_profile_repository::ConsistencyProfileRepository;
pub use consistency_scope_repository::ConsistencyScopeRepository;
pub use database_health_probe::DatabaseHealthProbe;
pub use external_production_handoff_repository::{
    ExternalProductionHandoffAssetReference, ExternalProductionHandoffEntityMapping,
    ExternalProductionHandoffEpisode, ExternalProductionHandoffImportPlan,
    ExternalProductionHandoffImportResult, ExternalProductionHandoffPrompt,
    ExternalProductionHandoffRecord, ExternalProductionHandoffRepository,
    ExternalProductionHandoffScene, ExternalProductionHandoffSceneAssignment,
    ExternalProductionHandoffSeries, ExternalProductionHandoffShot,
    ExternalProductionHandoffStageConfig,
};
pub use generation_definition_repository::{
    AvailableGenerationDefinition, GenerationDefinition, GenerationDefinitionRepository,
    SupersededGenerationPair,
};
pub use generation_snapshot_repository::GenerationSnapshotRepository;
pub use model_repository::ModelRepository;
pub use organization_repository::{
    AssetOrganization, AssetTag, NewProjectTemplate, OrganizationRepository, ProjectTemplate,
};
pub use preset_repository::PresetRepository;
pub use production_audit_repository::*;
pub use production_orchestrator_repository::*;
pub use production_queue_repository::{
    ActiveProductionItem, DeferredProductionStart, ProductionQueueRepository,
    TerminalItemTransition,
};
pub use production_structure_repository::{
    ProductionStructureRepository, ProductionStructureTreeData,
};
pub use project_backup_repository::{
    ProjectBackupAssetSource, ProjectBackupRepository, ProjectBackupRepositorySource,
    ProjectBackupRestorePlan, ProjectBackupRestoreResult, ProjectBackupSnapshot,
};
pub use project_command_center_repository::*;
pub use project_directory_store::{ProjectDirectoryStore, ProjectDirectoryStoreError};
pub use project_manifest_repository::*;
pub use project_repository::{ProjectRecord, ProjectRepository};
pub use project_workflow_binding_repository::{
    ProjectWorkflowBindingRecord, ProjectWorkflowBindingRepository,
};
pub use prompt_library_repository::{
    PromptEntryRecord, PromptLibraryQuery, PromptLibraryRepository, PromptVersionRecord,
};
pub use provenance_lineage_repository::ProvenanceLineageRepository;
pub use recipe_history_query_repository::*;
pub use reference_anchor_repository::{ReferenceAnchorRecord, ReferenceAnchorRepository};
pub use reference_set_repository::ReferenceSetRepository;
pub use repair_job_repository::{
    RepairJobRecord, RepairJobRepository, REPAIR_JOB_COMPLETED, REPAIR_JOB_FAILED,
    REPAIR_JOB_RUNNING, REPAIR_JOB_SKIPPED,
};
pub use repository_error::RepositoryError;
pub use settings_store::{
    AppSettings, ComfyEnvironmentProfile, ComfySettings, DesktopPreferences, LoadedSettings,
    RuntimeParameterProfile, SettingsStore, WindowGeometry, WorkspaceResume,
};
pub use shot_batch_repository::{
    ActiveShotBatchBinding, ProductionBatchShotLink, ShotBatchBinding, ShotBatchRepository,
};
pub use shot_bulk_repository::{ShotBulkData, ShotBulkRepository, ShotStagePromptRecord};
pub use shot_consistency_repository::ShotConsistencyRepository;
pub use shot_repository::{
    ShotData, ShotGenerationLinkRecord, ShotRecord, ShotReferenceAssetRecord, ShotRepository,
    ShotStageConfigRecord,
};
pub use shot_video_input_repository::{
    ShotVideoInputAsset, ShotVideoInputRepository, ShotVideoInputScope, ShotVideoInputSet,
    ShotVideoInputToken,
};
pub use task_history_repository::{
    TaskHistoryFilter, TaskHistoryQuery, TaskHistoryRecord, TaskHistoryRepository,
    TaskHistoryTimeFilter, TaskHistoryWorkflowOption,
};
pub use task_repository::{TaskDiagnosticFacts, TaskRepository};
pub use task_update_sink::{
    NoopTaskUpdateSink, TaskUpdatePayload, TaskUpdateSink, TASK_UPDATED_EVENT,
};
pub use tool_repository::ToolRepository;
pub use workflow_benchmark_repository::*;
pub use workflow_library_repository::{
    WorkflowLibraryRepository, WorkflowPackageRecord, WorkflowPackageRegistration,
};
pub use workflow_library_source::{
    WorkflowLibrarySource, WorkflowLibrarySourceError, WorkflowPackageFiles, WorkflowPackageLoad,
};
pub use workflow_package_store::{
    WorkflowPackageBytes, WorkflowPackageQuarantineResult, WorkflowPackageStore,
    WorkflowPackageStoreError, WorkflowPurgeOperationEntry, WorkflowPurgeOperationRecord,
};
pub use workflow_recipe_promotion_repository::{
    WorkflowRecipePromotionRecord, WorkflowRecipePromotionRepository,
};
pub use workflow_recipe_runtime_state_repository::{
    WorkflowRecipeRuntimeState, WorkflowRecipeRuntimeStateRepository,
};
pub use workflow_registry_repository::{
    RegistryRepairRepository, RegistryVersionStateRecord, WorkflowPurgeReferenceCounts,
    WorkflowRegistryRecord, WorkflowRegistryRepository, WORKFLOW_SOURCE_PRODUCT,
    WORKFLOW_SOURCE_USER, WORKFLOW_STATE_ACTIVE, WORKFLOW_STATE_REMOVED,
};
pub use workflow_run_repository::WorkflowRunRepository;
pub use workflow_runtime_artifact_repository::{
    WorkflowRuntimeArtifactRecord, WorkflowRuntimeArtifactRepository, RUNTIME_ARTIFACT_CONFLICT,
    RUNTIME_ARTIFACT_SOURCE_PRODUCT, RUNTIME_ARTIFACT_SOURCE_USER,
};
pub use workflow_runtime_repository::{
    RuntimeRecipeRecord, RuntimeWorkflowVersionRecord, WorkflowDeletionCounts,
    WorkflowRuntimeRepository, WorkflowVersionProvenanceRecord,
};
pub use workflow_runtime_state_repository::{WorkflowRuntimeState, WorkflowRuntimeStateRepository};

pub mod workflow_draft_store;

pub mod workflow_file_store;
pub use workflow_file_store::WorkflowFileStore;
// Inlined (no new backend source files under the frozen Phase2/3 aggregate).
pub mod story_entity_repository {
    use crate::application::ports::RepositoryError;
    use crate::domain::story_entity::{StoryEntity, StoryEntityKind, StoryEntityUpsert};
    use async_trait::async_trait;

    #[async_trait]
    pub trait StoryEntityRepository: Send + Sync {
        async fn list(
            &self,
            project_id: &str,
            kind: Option<StoryEntityKind>,
        ) -> Result<Vec<StoryEntity>, RepositoryError>;
        async fn get(
            &self,
            project_id: &str,
            id: &str,
        ) -> Result<Option<StoryEntity>, RepositoryError>;
        async fn create(
            &self,
            project_id: &str,
            kind: StoryEntityKind,
            input: StoryEntityUpsert,
        ) -> Result<StoryEntity, RepositoryError>;
        async fn create_with_id(
            &self,
            project_id: &str,
            kind: StoryEntityKind,
            input: StoryEntityUpsert,
            id: uuid::Uuid,
        ) -> Result<StoryEntity, RepositoryError> {
            let _ = (project_id, kind, input, id);
            Err(RepositoryError::integrity(
                "reserved entity IDs are not supported",
            ))
        }
        async fn update(
            &self,
            project_id: &str,
            id: &str,
            input: StoryEntityUpsert,
        ) -> Result<StoryEntity, RepositoryError>;
        async fn delete(&self, project_id: &str, id: &str) -> Result<(), RepositoryError>;
        async fn list_for_shot(
            &self,
            project_id: &str,
            shot_id: &str,
        ) -> Result<Vec<StoryEntity>, RepositoryError>;
        async fn replace_shot_bindings(
            &self,
            project_id: &str,
            shot_id: &str,
            entity_ids: &[String],
        ) -> Result<Vec<StoryEntity>, RepositoryError>;
        /// 构图用途 of one shot; repositories without the column report none.
        async fn composition_usage_for_shot(
            &self,
            _project_id: &str,
            _shot_id: &str,
        ) -> Result<crate::domain::story_entity::ShotCompositionUsage, RepositoryError> {
            Ok(Default::default())
        }
        async fn set_composition_usage(
            &self,
            _project_id: &str,
            _shot_id: &str,
            _usage: &crate::domain::story_entity::ShotCompositionUsage,
        ) -> Result<crate::domain::story_entity::ShotCompositionUsage, RepositoryError> {
            Err(RepositoryError::integrity("构图用途不可用"))
        }
        /// Writer prompt sections of one shot; repositories without the columns report none.
        async fn prompt_sections_for_shot(
            &self,
            _project_id: &str,
            _shot_id: &str,
        ) -> Result<crate::domain::story_entity::ShotPromptSections, RepositoryError> {
            Ok(Default::default())
        }
        async fn set_prompt_sections(
            &self,
            _project_id: &str,
            _shot_id: &str,
            _sections: &crate::domain::story_entity::ShotPromptSections,
        ) -> Result<crate::domain::story_entity::ShotPromptSections, RepositoryError> {
            Err(RepositoryError::integrity("镜头提示词分段不可用"))
        }
    }
}
pub use story_entity_repository::StoryEntityRepository;

// Atomic storyboard edits reuse existing Shot/StoryEntity persistence authorities.
pub mod shot_row_edit_repository {
    use super::{RepositoryError, ShotStageConfigRecord};
    use crate::domain::{story_entity::StoryEntity, ShotStage};
    use async_trait::async_trait;
    use chrono::{DateTime, Utc};
    pub struct ShotRowEditRecord {
        pub project_id: String,
        pub shot_id: String,
        pub stage: ShotStage,
        pub name: Option<String>,
        pub prompt_text: Option<String>,
        pub config: Option<ShotStageConfigRecord>,
        pub entity_ids: Option<Vec<String>>,
        /// None keeps the saved 构图用途 of still-bound entities.
        pub composition_usage: Option<crate::domain::story_entity::ShotCompositionUsage>,
        pub updated_at: DateTime<Utc>,
    }
    #[async_trait]
    pub trait ShotRowEditRepository: Send + Sync {
        async fn save_row_atomic(
            &self,
            request: &ShotRowEditRecord,
        ) -> Result<Vec<StoryEntity>, RepositoryError>;
    }
}
pub use shot_row_edit_repository::{ShotRowEditRecord, ShotRowEditRepository};
