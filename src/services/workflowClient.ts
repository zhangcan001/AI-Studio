import { invokeCommand as invoke } from "./ipc";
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
