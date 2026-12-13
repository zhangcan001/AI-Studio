import { invokeCommand as invoke } from "./ipc";
import type { WorkflowPackageInstallView, WorkflowReuseResultView } from "../types/workflowOnboarding";
import type {
  WorkflowWorkspaceQueryMode,
  WorkflowWorkspaceQueryResponse,
} from "../features/workflows/workflowWorkspaceAdapters";

/** The formal workspace is the single registry + runtime read model. */
export type { WorkflowWorkspaceQueryMode, WorkflowWorkspaceQueryResponse } from "../features/workflows/workflowWorkspaceAdapters";
export type { WorkflowHistoryCursor, WorkflowRecipeHistoryView } from "../types/workflowHistory";

export function queryWorkflowWorkspace(mode: WorkflowWorkspaceQueryMode): Promise<WorkflowWorkspaceQueryResponse> {
  return invoke<WorkflowWorkspaceQueryResponse>("workflow_workspace_query", { mode });
}

export function reuseWorkflowImport(draftId: string, workflowVersionId: string, recipeId: string): Promise<WorkflowReuseResultView> {
  return invoke<WorkflowReuseResultView>("workflow_reuse_import", { draftId, workflowVersionId, recipeId });
}

export function exportWorkflowRecipePackage(workflowVersionId: string, recipeId: string): Promise<{ fileName: string } | null> {
  return invoke<{ fileName: string } | null>("workflow_export_recipe_package", { workflowVersionId, recipeId });
}

export function installWorkflowPackage(): Promise<WorkflowPackageInstallView | null> {
  return invoke<WorkflowPackageInstallView | null>("workflow_install_package", {});
}

export function recheckInstalledWorkflowPackage(workflowVersionId: string, recipeId: string): Promise<WorkflowPackageInstallView> {
  return invoke<WorkflowPackageInstallView>("workflow_recheck_installed_package", { workflowVersionId, recipeId });
}

export {
  commitWorkflowImport,
  discardOnboarding,
  pickApiWorkflow,
  importWorkflowFromPath,
  removeWorkflow,
  reanalyzeWorkflowImport,
  restoreWorkflow,
  promoteWorkflowRecipe,
  clearWorkflowRecipePromotion,
  archiveWorkflowRecipe,
  restoreWorkflowRecipe,
  setWorkflowEnabled,
  setOnboardingInputMapping,
  setOnboardingMetadata,
  setOnboardingOutputMapping,
  getWorkflowRecipeHistory,
} from "./tauriClient";
