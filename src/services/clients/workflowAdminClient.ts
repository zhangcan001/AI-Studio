import { invokeCommand as invoke } from "../ipc";
import type { RepairJobStatusView } from "../../types/repairJobs";
import type { RecipeViewModel } from "../../types/generation";
import type {
  WorkflowAutoOnboardingPlanView,
  WorkflowImportCommitRequest,
  WorkflowOnboardingDraftView,
  WorkflowOnboardingInputMappingRequest,
  WorkflowOnboardingMetadataRequest,
  WorkflowOnboardingOutputMappingRequest,
  WorkflowOnboardingPublishView,
  WorkflowRegistryMutationResult,
  WorkflowRegistryRestoreResult,
  WorkflowRegistryView,
} from "../../types/workflowOnboarding";

export interface WorkflowSyncReport {
  packagesFound: number;
  valid: number;
  invalid: number;
  inserted: number;
  reused: number;
  errors: Array<{ package: string; code: string; message: string }>;
}

export function pickApiWorkflow(existingWorkflowId?: string): Promise<WorkflowOnboardingDraftView | null> {
  return invoke<WorkflowOnboardingDraftView | null>("workflow_onboarding_pick_api_workflow", {
    existingWorkflowId,
  });
}

export function importWorkflowFromPath(
  path: string,
  existingWorkflowId?: string,
): Promise<WorkflowOnboardingDraftView> {
  return invoke<WorkflowOnboardingDraftView>("workflow_onboarding_import_path", {
    path,
    existingWorkflowId,
  });
}

export function reanalyzeWorkflowImport(draftId: string): Promise<WorkflowAutoOnboardingPlanView> {
  return invoke<WorkflowAutoOnboardingPlanView>("workflow_reanalyze_import", { draftId });
}

export function commitWorkflowImport(request: WorkflowImportCommitRequest): Promise<WorkflowOnboardingPublishView> {
  return invoke<WorkflowOnboardingPublishView>("workflow_commit_import", { request });
}

export function setOnboardingMetadata(
  draftId: string,
  request: WorkflowOnboardingMetadataRequest,
): Promise<WorkflowOnboardingDraftView> {
  return invoke<WorkflowOnboardingDraftView>("workflow_onboarding_set_metadata", { draftId, request });
}

export function setOnboardingInputMapping(
  draftId: string,
  request: WorkflowOnboardingInputMappingRequest,
): Promise<WorkflowOnboardingDraftView> {
  return invoke<WorkflowOnboardingDraftView>("workflow_onboarding_set_input_mapping", { draftId, request });
}

export function setOnboardingOutputMapping(
  draftId: string,
  request: WorkflowOnboardingOutputMappingRequest,
): Promise<WorkflowOnboardingDraftView> {
  return invoke<WorkflowOnboardingDraftView>("workflow_onboarding_set_output_mapping", { draftId, request });
}

export function discardOnboarding(draftId: string): Promise<void> {
  return invoke<void>("workflow_onboarding_discard", { draftId });
}

export function promoteWorkflowRecipe(workflowVersionId: string, recipeId: string): Promise<WorkflowRegistryView> {
  return invoke<WorkflowRegistryView>("workflow_promote_recipe", { workflowVersionId, recipeId });
}

export function clearWorkflowRecipePromotion(workflowVersionId: string, recipeId: string): Promise<WorkflowRegistryView> {
  return invoke<WorkflowRegistryView>("workflow_clear_recipe_promotion", { workflowVersionId, recipeId });
}

/** Read-only status of the application-level recipe repair jobs. */
export function repairJobsStatus(): Promise<RepairJobStatusView[]> {
  return invoke<RepairJobStatusView[]>("repair_jobs_status");
}

export function archiveWorkflowRecipe(workflowVersionId: string, recipeId: string): Promise<WorkflowRegistryView> {
  return invoke<WorkflowRegistryView>("workflow_archive_recipe", { workflowVersionId, recipeId });
}

export function restoreWorkflowRecipe(workflowVersionId: string, recipeId: string): Promise<WorkflowRegistryView> {
  return invoke<WorkflowRegistryView>("workflow_restore_recipe", { workflowVersionId, recipeId });
}

export function removeWorkflow(workflowId: string): Promise<WorkflowRegistryMutationResult> {
  return invoke<WorkflowRegistryMutationResult>("workflow_remove", { workflowId });
}

export function restoreWorkflow(workflowId: string): Promise<WorkflowRegistryRestoreResult> {
  return invoke<WorkflowRegistryRestoreResult>("workflow_restore", { workflowId });
}

export function setWorkflowEnabled(workflowVersionId: string, enabled: boolean): Promise<void> {
  return invoke<void>("workflow_set_enabled", { workflowVersionId, enabled });
}

export function listGenerationCatalog(): Promise<RecipeViewModel[]> {
  return invoke<RecipeViewModel[]>("generation_catalog_list");
}
