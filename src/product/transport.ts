import { publishProductChange } from "./productChanges";
import { commitWorkflowImport, discardOnboarding, importWorkflowFromPath, pickApiWorkflow, queryWorkflowWorkspace, reanalyzeWorkflowImport, removeWorkflow, restoreWorkflow, setOnboardingInputMapping, setOnboardingMetadata, setOnboardingOutputMapping, setWorkflowEnabled } from "../services/workflowClient";
export type { WorkflowWorkspaceQueryResponse } from "../services/workflowClient";

/** Restricted import/settings bridge; execution remains owned by Production Queue. */
export const customWorkflowTransport = { commitWorkflowImport, discardOnboarding, importWorkflowFromPath, pickApiWorkflow, queryWorkflowWorkspace, reanalyzeWorkflowImport, removeWorkflow, restoreWorkflow, setOnboardingInputMapping, setOnboardingMetadata, setOnboardingOutputMapping, setWorkflowEnabled };

import { invokeCommand } from "../services/ipc";
import { normalizeProductError } from "./errors";
import { buildAssetMediaUrl } from "../services/mediaUrl";
import { folderBatchImportPick, pickFolderImportFromPath, folderBatchImportRescan, folderBatchImportDiscard, folderBatchImportCommit } from "../services/tauriClient";

/** Product bridge reuses the exact typed Native commands; no feature gains legacy access. */
export const folderImportTransport = {
  pick: (projectId:string) => folderBatchImportPick(projectId),
  pickPath: (projectId:string, path:string) => pickFolderImportFromPath(projectId, path),
  rescan: (sessionId:string, options:import("../types/folderBatchImport").FolderImportPreviewOptions) => folderBatchImportRescan(sessionId,options),
  discard: (sessionId:string) => folderBatchImportDiscard(sessionId),
  commit: (request:import("../types/folderBatchImport").FolderImportCommitRequest) => folderBatchImportCommit(request),
};

export const productMediaUrl = buildAssetMediaUrl;
import type { CreationSubmission, CreationReadiness, CreationAccepted, CreationContext, CreationShot, CreationShotSummary, CreationShotUpdate, GeneratorBindingSetRequest, GeneratorBindingSummary, GeneratorOption, ProductRun, ProjectOverview, RunRef, RunRetryRequest, RunList, RunListFilter } from "./types";

export interface ProductCommands {
  product_creation_shots_configure: {args:{projectId:string;request:{shotIds:string[];selectionRef:string;values:import("../types/shot").ShotInputValues}};result:{projectId:string;stage:string;configuredShotIds:string[]}};
  product_creation_inputs_get: { args: { selection: import("../types/shotVideoInput").VideoInputSelection }; result: import("../types/shotVideoInput").VideoInputView };
  product_creation_inputs_save: { args: { request: import("../types/shotVideoInput").VideoInputSave }; result: import("../types/shotVideoInput").VideoInputView };
  product_creation_assets_import: { args: { projectId: string; folder: boolean }; result: import("../types/shotVideoInput").SourceInputImport };
    product_story_entity_list: { args: { projectId: string; kind: import("../types/storyEntity").StoryEntityKind | null }; result: import("../types/storyEntity").StoryEntity[] };
  product_story_entity_get: { args: { projectId: string; id: string }; result: import("../types/storyEntity").StoryEntity };
  product_story_entity_create: { args: { request: { projectId: string; kind: string; name: string; description: string; coverAssetId: string | null; imageAssetIds: string[] } }; result: import("../types/storyEntity").StoryEntity };
  product_story_entity_update: { args: { request: { projectId: string; id: string; name: string; description: string; coverAssetId: string | null; imageAssetIds: string[] } }; result: import("../types/storyEntity").StoryEntity };
  product_story_entity_delete: { args: { projectId: string; id: string }; result: void };
  product_story_entity_images_import: { args: { projectId: string }; result: import("../types/storyEntity").StoryEntityImageImportBatch };
  product_story_entity_list_for_shot: { args: { projectId: string; shotId: string }; result: import("../types/storyEntity").StoryEntity[] };
  product_story_entity_bind_shot: { args: { request: { projectId: string; shotId: string; entityIds: string[] } }; result: import("../types/storyEntity").StoryEntity[] };
  product_story_entity_composition_usage_get: { args: { projectId: string; shotId: string }; result: import("../types/storyEntity").ShotCompositionUsage };
  product_story_entity_composition_usage_set: { args: { request: { projectId: string; shotId: string; openingEntityId: string | null; endingEntityId: string | null } }; result: import("../types/storyEntity").ShotCompositionUsage };
  product_shot_prompt_sections_get: { args: { projectId: string; shotId: string }; result: import("../types/storyEntity").ShotPromptSections };
  product_shot_prompt_sections_set: { args: { request: { projectId: string; shotId: string; sections: import("../types/storyEntity").ShotPromptSections } }; result: import("../types/storyEntity").ShotPromptSections };
  product_library_tags_list: { args: { projectId: string }; result: import("./libraryTypes").LibraryTag[] };
  product_library_image_get: { args: { projectId: string; resource: import("./libraryTypes").ResourceRef }; result: import("./libraryTypes").BinaryMediaPayload };
  product_library_media_verify: { args: { projectId: string; resource: import("./libraryTypes").ResourceRef }; result: import("./libraryTypes").MediaIntegrityReport };
  product_library_thumbnail_get: { args: { projectId: string; resource: import("./libraryTypes").ResourceRef }; result: import("./libraryTypes").BinaryMediaPayload };
  product_library_relations_get: { args: { projectId: string; resource: import("./libraryTypes").ResourceRef }; result: import("./libraryTypes").LibraryRelation[] };
  product_library_versions_get: { args: { projectId: string; resource: import("./libraryTypes").ResourceRef }; result: import("./libraryTypes").LibraryVersions };
  product_library_use_in_creation: { args: { projectId: string; resource: import("./libraryTypes").ResourceRef }; result: import("./libraryTypes").LibraryCreateIntent };
  product_library_deletion_inspect: { args: { projectId: string; resource: import("./libraryTypes").ResourceRef }; result: import("./libraryTypes").LibraryDeletionInspection };
  product_library_delete: { args: { projectId: string; resource: import("./libraryTypes").ResourceRef; confirmed: boolean }; result: void };
  product_library_resource_edit: { args: { projectId: string; request: import("./libraryTypes").LibraryEditRequest }; result: import("./libraryTypes").LibraryDetail };
  product_library_list: { args: { projectId: string; query: import("./libraryTypes").LibraryQuery }; result: import("./libraryTypes").LibraryList };
  product_library_get: { args: { projectId: string; resource: import("./libraryTypes").ResourceRef }; result: import("./libraryTypes").LibraryDetail };
  product_run_results_get: { args: { projectId: string; runRef: RunRef }; result: import("./types").RunResult[] };
  product_run_result_review_reset: { args: { projectId: string; runRef: RunRef; assetId: string; expectedRevision: number }; result: void };
  product_asset_reveal: { args: { projectId: string; assetId: string }; result: void };
  product_run_result_review: { args: { projectId: string; request: import("./types").RunResultReviewRequest }; result: void };
  product_run_list: { args: { projectId: string; filter: RunListFilter; cursor: string | null }; result: RunList };
  product_run_start: { args: { projectId: string; runRef: RunRef }; result: ProductRun };
  product_run_pause: { args: { projectId: string; runRef: RunRef }; result: ProductRun };
  product_run_cancel: { args: { projectId: string; runRef: RunRef }; result: ProductRun };
  product_run_delete: { args: { projectId: string; runRef: RunRef }; result: void };
  product_creation_readiness_get: { args: { request: CreationSubmission }; result: CreationReadiness };
  product_creation_generate: { args: { request: CreationSubmission }; result: CreationAccepted };
  product_creation_get: { args: { projectId: string; shotId: string | null; stage: "image" | "video" }; result: CreationContext };
  product_selected_videos_export: { args: { projectId: string; openDirectory?: boolean; confirmedRejectedAssetIds?: string[]; concatVideo?: boolean; exportNleTimeline?: boolean }; result: import("./types").SelectedVideoExport | null };
  product_creation_workbench_get: { args: { projectId: string; stage: "image" | "video"; limit: number; offset?: number }; result: import("./types").CreationWorkbench };
  product_creation_shot_create: { args: { projectId: string; sourceShotId?: string }; result: CreationShotSummary };
  product_creation_shot_row_save: { args: { projectId: string; request: import("./types").CreationShotRowSave }; result: import("./types").CreationShotRowSaveResult };
  product_creation_shot_update: { args: { projectId: string; request: CreationShotUpdate }; result: CreationShotSummary };
  product_creation_shot_delete: { args: { projectId: string; shotId: string }; result: void };
  product_creation_references_set: { args: { projectId: string; shotId: string; stage: "image" | "video"; assetIds: string[] }; result: CreationShot };
  product_creation_result_select: { args: { projectId: string; shotId: string; stage: "image" | "video"; assetId: string }; result: CreationShot };
  product_project_overview: { args: { projectId: string }; result: ProjectOverview };
  product_generators_list: { args: { projectId: string; shotId: string | null; stage: "image" | "video" }; result: GeneratorOption[] };
  product_generator_binding_set: { args: { projectId: string; request: GeneratorBindingSetRequest }; result: GeneratorBindingSummary[] };
  product_run_get: { args: { projectId: string; runRef: RunRef }; result: ProductRun };
  product_run_retry: { args: { projectId: string; request: RunRetryRequest }; result: ProductRun };
}
export async function productRequest<K extends keyof ProductCommands>(command: K, args: ProductCommands[K]["args"]): Promise<ProductCommands[K]["result"]> {
  try {
    const result = await invokeCommand<ProductCommands[K]["result"]>(command, args);
    publishProductChange(command, args, result);
    return result;
  }
  catch (error) { throw normalizeProductError(error); }
}

/** Typed adapters to the existing Shot authority, not another ordering model. */
export const shotOrderTransport = {
  assignPrompt: (projectId: string, shotIds: string[], text: string) => invokeCommand<{projectId:string;stage:string;updatedShotIds:string[]}>("bulk_assign_shot_prompt", { request: {projectId,shotIds,stage:"video",source:{type:"text",text}} }),
  list: (projectId: string) => invokeCommand<import("../types/shot").ShotView[]>("shot_list", { projectId }),
  reorder: (projectId: string, orderedIds: string[]) => invokeCommand<import("../types/shot").ShotView[]>("shot_reorder", { request: { projectId, orderedIds } }),
};
