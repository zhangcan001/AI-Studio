import { invokeCommand as invoke } from "./ipc";
import type { AppStatus } from "../types/app";
import type { CapabilitySummary, ComfyStatus } from "../types/comfy";
import type { GenerationValues } from "../types/generation";
import type {
  ShotView,
} from "../types/shot";
import type {
  ProjectPreparationView,
  ProjectProductionAdmissionResult,
  ProjectProductionAdmissionRequest,
  ProjectProductionPreflightRequest,
} from "../types/productionPreparation";
import type {
  ReusableGenerationDraft,
  TaskDetail,
  TaskHistoryPage,
  TaskHistoryQuery,
} from "../types/history";
import type { TaskView } from "../types/task";
import type {
  ProjectBackupExportView,
  ProjectBackupPreview,
  ProjectView,
  RestoredProjectView,
} from "../types/project";
import type {
  ProjectWorkflowBindingRemoveRequest,
  ProjectWorkflowBindingUpsertRequest,
  ProjectWorkflowConfigView,
} from "../types/projectWorkflow";
import type { WorkflowHistoryCursor, WorkflowRecipeHistoryView } from "../types/workflowHistory";
import type {
  ExternalProductionHandoffConfirmResult,
  ExternalProductionHandoffPreview,
} from "../types/externalProductionHandoff";
import type {
  AssetUsageSummary,
  CharacterProfileRequest,
  ConsistencyProfileView,
  CostumeVariantRequest,
  CostumeVariantUpdateRequest,
  CostumeVariantView,
  ProfileType,
  ProfileUsageSummary,
  PropProfileRequest,
  PropProfileUpdateRequest,
  ReferenceSetDetailView,
  ReferenceSetPurpose,
  ReferenceSetRequest,
  ReferenceSetSummary,
  ReferenceSetUpdateRequest,
  ReferenceSetView,
  ReferenceSetUsageSummary,
  SceneProfileRequest,
  SceneProfileUpdateRequest,
  StyleProfileRequest,
  StyleProfileUpdateRequest,
} from "../types/consistency";
import type {
  ScenePreparationView,
  SceneProductionAdmissionRequest,
  SceneProductionAdmissionResult,
  SceneProductionPreflightRequest,
  ShotProductionPlanDetail,
  ShotProductionPlanDetailRequest,
} from "../types/productionPreparation";
import type {
  ProductionBatchRunbookRequest,
  ProductionBatchRunbookView,
} from "../types/productionBatchRunbook";
import type {
  ProductionBatchDetail,
  ProductionAdmissionStatus,
} from "../types/productionQueue";
import type {
  ArtifactReviewResetRequest,
  ArtifactReviewDto,
} from "../types/artifact";

export function ping(): Promise<string> {
  return invoke<string>("ping");
}

export function getAppStatus(): Promise<AppStatus> {
  return invoke<AppStatus>("get_app_status");
}

export function getSceneProductionPreflight(request: SceneProductionPreflightRequest): Promise<ScenePreparationView> {
  return invoke<ScenePreparationView>("scene_production_preflight", { request });
}

export function getShotProductionPlanDetail(request: ShotProductionPlanDetailRequest): Promise<ShotProductionPlanDetail> {
  return invoke<ShotProductionPlanDetail>("shot_production_plan_detail", { request });
}

export function admitSceneProduction(request: SceneProductionAdmissionRequest): Promise<SceneProductionAdmissionResult> {
  return invoke<SceneProductionAdmissionResult>("scene_production_admit", { request });
}

export function getProjectProductionPreflight(request: ProjectProductionPreflightRequest): Promise<ProjectPreparationView> {
  return invoke<ProjectPreparationView>("project_production_preflight", { request });
}

export function admitProjectProduction(request: ProjectProductionAdmissionRequest): Promise<ProjectProductionAdmissionResult> {
  return invoke<ProjectProductionAdmissionResult>("project_production_admit", { request });
}

export function getProductionBatchRunbook(request: ProductionBatchRunbookRequest): Promise<ProductionBatchRunbookView> {
  return invoke<ProductionBatchRunbookView>("production_batch_runbook", { request });
}

export function getComfyStatus(): Promise<ComfyStatus> {
  return invoke<ComfyStatus>("comfy_get_status");
}

export function refreshComfyCapabilities(): Promise<CapabilitySummary> {
  return invoke<CapabilitySummary>("comfy_refresh_capabilities");
}

export {
  getComfySettings,
  testComfyConnection,
  saveComfyEndpoint,
  getDesktopPreferences,
  saveDesktopPreferences,
  setAppUnsavedDraft,
  getStorageSummary,
  pickAndSetDataRoot,
  resetDataRoot,
  cancelPendingDataRootMigration,
  openStorageDirectory,
  checkpointDatabaseWal,
  cleanupRejectedVideos,
  listComfyEnvironmentProfiles,
  saveComfyEnvironmentProfile,
  testComfyEnvironmentProfile,
  deleteComfyEnvironmentProfile,
  applyComfyEnvironmentProfile,
  getWorkspaceResume,
  saveWorkspaceResume,
  getComfyPreflight,
  freeComfyMemory,
  getRuntimeActivityStatus,
  getDiagnosticsSummary,
  getDiagnosticsExecutionHealth,
  getDiagnosticsRecentFailures,
  getDiagnosticsTaskTimeline,
  exportDiagnostics,
} from "./clients/desktopSettingsClient";

export function pickFolderImportFromPath(
  projectId: string,
  path: string,
): Promise<import("../types/folderBatchImport").FolderImportPreview> {
  return invoke<import("../types/folderBatchImport").FolderImportPreview>("folder_batch_import_pick_path", {
    projectId,
    path,
  });
}
export {
  type WorkflowSyncReport,
  pickApiWorkflow,
  importWorkflowFromPath,
  reanalyzeWorkflowImport,
  commitWorkflowImport,
  setOnboardingMetadata,
  setOnboardingInputMapping,
  setOnboardingOutputMapping,
  discardOnboarding,
  promoteWorkflowRecipe,
  clearWorkflowRecipePromotion,
  repairJobsStatus,
  archiveWorkflowRecipe,
  restoreWorkflowRecipe,
  removeWorkflow,
  restoreWorkflow,
  setWorkflowEnabled,
  listGenerationCatalog,
} from "./clients/workflowAdminClient";

export function submitGeneration(request: {
  projectId: string;
  workflowVersionId: string;
  recipeId: string;
  values: GenerationValues;
  modelVersionId?: string;
  promptVersionId?: string;
  toolInstanceId?: string;
  toolVersionId?: string;
  submissionIdempotencyKey?: string;
  parentTaskId?: string;
}): Promise<ProductionBatchDetail> {
  return invoke<ProductionBatchDetail>("generation_create", { request });
}

export function listShots(projectId: string): Promise<ShotView[]> {
  return invoke<ShotView[]>("shot_list", { projectId });
}

export function listConsistencyProfiles(
  projectId: string,
  profileType?: ProfileType,
): Promise<ConsistencyProfileView[]> {
  const args = profileType ? { projectId, profileType } : { projectId };
  return invoke<ConsistencyProfileView[]>("consistency_profile_list", args);
}

export function getConsistencyProfile(
  projectId: string,
  profileType: ProfileType,
  profileId: string,
): Promise<ConsistencyProfileView> {
  return invoke<ConsistencyProfileView>("consistency_profile_get", { projectId, profileType, profileId });
}

export function createCharacterProfile(request: CharacterProfileRequest): Promise<ConsistencyProfileView> {
  return invoke<ConsistencyProfileView>("character_profile_create", { request });
}

export function updateCharacterProfile(request: CharacterProfileRequest & { profileId: string }): Promise<ConsistencyProfileView> {
  return invoke<ConsistencyProfileView>("character_profile_update", { request });
}

export function createSceneProfile(request: SceneProfileRequest): Promise<ConsistencyProfileView> {
  return invoke<ConsistencyProfileView>("scene_profile_create", { request });
}

export function updateSceneProfile(request: SceneProfileUpdateRequest): Promise<ConsistencyProfileView> {
  return invoke<ConsistencyProfileView>("scene_profile_update", { request });
}

export function createPropProfile(request: PropProfileRequest): Promise<ConsistencyProfileView> {
  return invoke<ConsistencyProfileView>("prop_profile_create", { request });
}

export function updatePropProfile(request: PropProfileUpdateRequest): Promise<ConsistencyProfileView> {
  return invoke<ConsistencyProfileView>("prop_profile_update", { request });
}

export function createStyleProfile(request: StyleProfileRequest): Promise<ConsistencyProfileView> {
  return invoke<ConsistencyProfileView>("style_profile_create", { request });
}

export function updateStyleProfile(request: StyleProfileUpdateRequest): Promise<ConsistencyProfileView> {
  return invoke<ConsistencyProfileView>("style_profile_update", { request });
}

export function deleteConsistencyProfile(
  projectId: string,
  profileType: ProfileType,
  profileId: string,
): Promise<void> {
  return invoke<void>("consistency_profile_delete", { projectId, profileType, profileId });
}

export function listCostumeVariants(projectId: string, characterProfileId: string): Promise<CostumeVariantView[]> {
  return invoke<CostumeVariantView[]>("costume_variant_list", { projectId, characterProfileId });
}

export function getCostumeVariant(projectId: string, costumeVariantId: string): Promise<CostumeVariantView> {
  return invoke<CostumeVariantView>("costume_variant_get", { projectId, costumeVariantId });
}

export function createCostumeVariant(request: CostumeVariantRequest): Promise<CostumeVariantView> {
  return invoke<CostumeVariantView>("costume_variant_create", { request });
}

export function updateCostumeVariant(request: CostumeVariantUpdateRequest): Promise<CostumeVariantView> {
  return invoke<CostumeVariantView>("costume_variant_update", { request });
}

export function deleteCostumeVariant(projectId: string, costumeVariantId: string): Promise<void> {
  return invoke<void>("costume_variant_delete", { projectId, costumeVariantId });
}

export function listReferenceSets(
  projectId: string,
  purpose?: ReferenceSetPurpose,
): Promise<ReferenceSetSummary[]> {
  const args = purpose ? { projectId, purpose } : { projectId };
  return invoke<ReferenceSetSummary[]>("reference_set_list", args);
}

export function getReferenceSetDetail(projectId: string, referenceSetId: string): Promise<ReferenceSetDetailView> {
  return invoke<ReferenceSetDetailView>("reference_set_detail_get", { projectId, referenceSetId });
}

export function createReferenceSet(request: ReferenceSetRequest): Promise<ReferenceSetView> {
  return invoke<ReferenceSetView>("reference_set_create", { request });
}

export function updateReferenceSet(request: ReferenceSetUpdateRequest): Promise<ReferenceSetView> {
  return invoke<ReferenceSetView>("reference_set_update", { request });
}

export function deleteReferenceSet(projectId: string, referenceSetId: string): Promise<void> {
  return invoke<void>("reference_set_delete", { projectId, referenceSetId });
}

export function createReferenceSetFromAnchor(
  projectId: string,
  anchorId: string,
  newName?: string,
): Promise<ReferenceSetView> {
  return invoke<ReferenceSetView>("reference_set_create_from_anchor", {
    request: { projectId, anchorId, newName },
  });
}

export function getAssetUsage(projectId: string, assetId: string): Promise<AssetUsageSummary> {
  return invoke<AssetUsageSummary>("asset_usage_get", { projectId, assetId });
}

export function getProfileUsage(
  projectId: string,
  profileType: ProfileType,
  profileId: string,
): Promise<ProfileUsageSummary> {
  return invoke<ProfileUsageSummary>("profile_usage_get", { projectId, profileType, profileId });
}

export function getReferenceSetUsage(projectId: string, referenceSetId: string): Promise<ReferenceSetUsageSummary> {
  return invoke<ReferenceSetUsageSummary>("reference_set_usage_get", { projectId, referenceSetId });
}

export function createShot(projectId: string): Promise<ShotView> {
  return invoke<ShotView>("shot_create", { projectId });
}

export function updateShot(request: {
  projectId: string;
  shotId: string;
  name: string;
  promptText: string;
  promptEntryId?: string;
  promptVersionId?: string;
}): Promise<ShotView> {
  return invoke<ShotView>("shot_update", { request });
}

export function deleteShot(projectId: string, shotId: string): Promise<void> {
  return invoke<void>("shot_delete", { projectId, shotId });
}

export interface ShotBulkImportRowPreview {
  rowNumber: number;
  name: string;
  description: string;
  imagePrompt?: string;
  videoPrompt?: string;
  errors: Array<{ code: string; message: string; rowNumber?: number; shotId?: string }>;
  warnings: Array<{ code: string; message: string; rowNumber?: number; shotId?: string }>;
}

export interface ShotBulkImportPreview {
  total: number;
  valid: number;
  invalid: number;
  warnings: number;
  rows: ShotBulkImportRowPreview[];
}

export interface ShotBulkImportRequest {
  projectId: string;
  format: "tsv" | "json";
  content: string;
}

export function previewExternalProductionHandoff(request: {
  projectId: string;
  content: string;
}): Promise<ExternalProductionHandoffPreview> {
  return invoke<ExternalProductionHandoffPreview>("external_production_handoff_preview", { request });
}

export function confirmExternalProductionHandoff(request: {
  projectId: string;
  content: string;
  expectedDocumentSha256: string;
}): Promise<ExternalProductionHandoffConfirmResult> {
  return invoke<ExternalProductionHandoffConfirmResult>("external_production_handoff_confirm", { request });
}

export type BulkPromptSource =
  | { type: "text"; text: string }
  | { type: "promptLibraryVersion"; promptEntryId: string; promptVersionId: string }
  | { type: "clearProvenance" };

export interface GenerationBatchItemRequest {
  workflowVersionId: string;
  recipeId: string;
  values: GenerationValues;
  modelVersionId?: string;
  promptVersionId?: string;
  toolInstanceId?: string;
  toolVersionId?: string;
}

export function getProductionAdmissionStatus(): Promise<ProductionAdmissionStatus> {
  return invoke<ProductionAdmissionStatus>("production_queue_admission_status");
}

export function resetArtifactReview(request: ArtifactReviewResetRequest): Promise<ArtifactReviewDto> {
  return invoke<ArtifactReviewDto>("artifact_review_reset", { request });
}

export function startProductionQueue(projectId: string, batchId: string): Promise<ProductionBatchDetail> {
  return invoke<ProductionBatchDetail>("production_queue_start", { projectId, batchId });
}

export function listProjects(): Promise<ProjectView[]> {
  return invoke<ProjectView[]>("project_list");
}

export function createProject(name: string, description?: string): Promise<ProjectView> {
  return invoke<ProjectView>("project_create", { name, description });
}

export function updateProject(
  projectId: string,
  name: string,
  description?: string,
): Promise<ProjectView> {
  return invoke<ProjectView>("project_update", { projectId, name, description });
}

export function getProjectWorkflowConfig(projectId: string): Promise<ProjectWorkflowConfigView> {
  return invoke<ProjectWorkflowConfigView>("project_workflow_config_get", { projectId });
}

export function upsertProjectWorkflowBinding(
  projectId: string,
  request: ProjectWorkflowBindingUpsertRequest,
): Promise<ProjectWorkflowConfigView> {
  return invoke<ProjectWorkflowConfigView>("project_workflow_binding_upsert", { projectId, request });
}

export function removeProjectWorkflowBinding(
  projectId: string,
  request: ProjectWorkflowBindingRemoveRequest,
): Promise<ProjectWorkflowConfigView> {
  return invoke<ProjectWorkflowConfigView>("project_workflow_binding_remove", { projectId, request });
}

export function exportProjectBackup(projectId: string): Promise<ProjectBackupExportView | null> {
  return invoke<ProjectBackupExportView | null>("project_backup_export", { projectId });
}

export function inspectProjectBackup(): Promise<ProjectBackupPreview | null> {
  return invoke<ProjectBackupPreview | null>("project_backup_inspect");
}

export function restoreProjectBackup(inspectionId: string): Promise<RestoredProjectView> {
  return invoke<RestoredProjectView>("project_backup_restore", { inspectionId });
}

export function listRecentTasks(projectId: string, limit = 10): Promise<TaskView[]> {
  return invoke<TaskView[]>("task_list_recent", { projectId, limit });
}

export interface RecoveryReport {
  examined: number;
  succeeded: number;
  failed: number;
  deferred: number;
  unresolved: number;
}

export function reconcileActiveTasks(): Promise<RecoveryReport> {
  return invoke<RecoveryReport>("task_reconcile_active");
}
export {
  readAssetImage,
  readAssetThumbnail,
  getAssetMediaUrl,
  getAsset,
  getAssetVideoPrompt,
  setAssetVideoPrompt,
  getProductionAuditSummary,
  getProductionAuditRecentActivity,
  getProductionAuditLineage,
  getProductionAuditSnapshotDetail,
  getProductionAuditIntegrity,
  listAssetVersions,
  listAssetRelations,
  listGenerationToolUsages,
  listGenerationAssetVersionLinks,
  createAssetTag,
  assignAssetTag,
  removeAssetTag,
  setAssetFavorite,
  listProjectTemplates,
  updateProjectTemplate,
  deleteProjectTemplate,
  createProjectFromTemplate,
} from "./clients/assetAndLibraryClient";

export function taskHistoryPage(query: TaskHistoryQuery): Promise<TaskHistoryPage> {
  return invoke<TaskHistoryPage>("task_history_page", { query });
}

export function getWorkflowRecipeHistory(
  workflowVersionId: string,
  recipeId: string,
  taskCursor?: WorkflowHistoryCursor,
  taskLimit?: number,
  projectId?: string,
  statuses?: string[],
): Promise<WorkflowRecipeHistoryView> {
  return invoke<WorkflowRecipeHistoryView>("workflow_recipe_history_get", {
    workflowVersionId,
    recipeId,
    taskCursor,
    taskLimit,
    projectId,
    statuses,
  });
}

export function getTaskDetail(projectId: string, taskId: string): Promise<TaskDetail> {
  return invoke<TaskDetail>("task_get_detail", { projectId, taskId });
}

export function getReusableDraft(projectId: string, taskId: string): Promise<ReusableGenerationDraft> {
  return invoke<ReusableGenerationDraft>("task_get_reusable_draft", { projectId, taskId });
}

export function folderBatchImportPick(projectId: string): Promise<import("../types/folderBatchImport").FolderImportPreview | null> {
  return invoke("folder_batch_import_pick", { projectId });
}
export function folderBatchImportRescan(sessionId: string, options: import("../types/folderBatchImport").FolderImportPreviewOptions): Promise<import("../types/folderBatchImport").FolderImportPreview> {
  return invoke("folder_batch_import_rescan", { sessionId, options });
}
export function folderBatchImportDiscard(sessionId: string): Promise<void> {
  return invoke("folder_batch_import_discard", { sessionId });
}

export function folderBatchImportCommit(request:import("../types/folderBatchImport").FolderImportCommitRequest):Promise<import("../types/folderBatchImport").FolderImportResult>{
  return invoke("folder_batch_import_commit",{request});
}
