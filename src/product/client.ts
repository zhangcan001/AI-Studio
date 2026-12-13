import { productRequest, productMediaUrl, folderImportTransport, shotOrderTransport } from "./transport";
import type { CreationSubmission, CreationShotUpdate, GeneratorBindingSetRequest, RunRef, RunRetryRequest } from "./types";

export const productClient = {
  folderImport: folderImportTransport,
  storyEntities: {
    list: (projectId: string, kind: import("../types/storyEntity").StoryEntityKind | null = null) =>
      productRequest("product_story_entity_list", { projectId, kind }),
    get: (projectId: string, id: string) =>
      productRequest("product_story_entity_get", { projectId, id }),
    create: (request: { projectId: string; kind: import("../types/storyEntity").StoryEntityKind } & import("../types/storyEntity").StoryEntityUpsert) =>
      productRequest("product_story_entity_create", { request: {
        projectId: request.projectId, kind: request.kind, name: request.name, description: request.description,
        coverAssetId: request.coverAssetId ?? null, imageAssetIds: request.imageAssetIds,
      }}),
    update: (request: { projectId: string; id: string } & import("../types/storyEntity").StoryEntityUpsert) =>
      productRequest("product_story_entity_update", { request: {
        projectId: request.projectId, id: request.id, name: request.name, description: request.description,
        coverAssetId: request.coverAssetId ?? null, imageAssetIds: request.imageAssetIds,
      }}),
    delete: (projectId: string, id: string) => productRequest("product_story_entity_delete", { projectId, id }),
    importImages: (projectId: string) => productRequest("product_story_entity_images_import", { projectId }),
    listForShot: (projectId: string, shotId: string) => productRequest("product_story_entity_list_for_shot", { projectId, shotId }),
    bindShot: (projectId: string, shotId: string, entityIds: string[]) =>
      productRequest("product_story_entity_bind_shot", { request: { projectId, shotId, entityIds } }),
    compositionUsage: (projectId: string, shotId: string) =>
      productRequest("product_story_entity_composition_usage_get", { projectId, shotId }),
    setCompositionUsage: (projectId: string, shotId: string, usage: import("../types/storyEntity").ShotCompositionUsage) =>
      productRequest("product_story_entity_composition_usage_set", { request: { projectId, shotId, openingEntityId: usage.openingEntityId, endingEntityId: usage.endingEntityId } }),
    promptSections: (projectId: string, shotId: string) =>
      productRequest("product_shot_prompt_sections_get", { projectId, shotId }),
    setPromptSections: (projectId: string, shotId: string, sections: import("../types/storyEntity").ShotPromptSections) =>
      productRequest("product_shot_prompt_sections_set", { request: { projectId, shotId, sections } }),
  },
  library: {
    reveal: (projectId: string, assetId: string) => productRequest("product_asset_reveal", { projectId, assetId }),
    mediaVerify: (projectId: string, resource: import("./libraryTypes").ResourceRef) => productRequest("product_library_media_verify", { projectId, resource }),
    tagsList: (projectId: string) => productRequest("product_library_tags_list", { projectId }),
    imageGet: (projectId: string, resource: import("./libraryTypes").ResourceRef) => productRequest("product_library_image_get", { projectId, resource }),
    thumbnailGet: (projectId: string, resource: import("./libraryTypes").ResourceRef) => productRequest("product_library_thumbnail_get", { projectId, resource }),
    relationsGet: (projectId: string, resource: import("./libraryTypes").ResourceRef) => productRequest("product_library_relations_get", { projectId, resource }),
    versionsGet: (projectId: string, resource: import("./libraryTypes").ResourceRef) => productRequest("product_library_versions_get", { projectId, resource }),
    useInCreation: (projectId: string, resource: import("./libraryTypes").ResourceRef) => productRequest("product_library_use_in_creation", { projectId, resource }),
    deletionInspect: (projectId: string, resource: import("./libraryTypes").ResourceRef) => productRequest("product_library_deletion_inspect", { projectId, resource }),
    delete: (projectId: string, resource: import("./libraryTypes").ResourceRef, confirmed: boolean) => productRequest("product_library_delete", { projectId, resource, confirmed }),
    resourceEdit: (projectId: string, request: import("./libraryTypes").LibraryEditRequest) => productRequest("product_library_resource_edit", { projectId, request }),
    list: (projectId: string, query: import("./libraryTypes").LibraryQuery) => productRequest("product_library_list", { projectId, query }),
    get: (projectId: string, resource: import("./libraryTypes").ResourceRef) => productRequest("product_library_get", { projectId, resource }),
    mediaUrl: productMediaUrl,
  },
  project: {
    integrityPage: (projectId: string, kind?: string, cursor?: string | null) => productRequest("product_project_integrity_page", { request: { projectId, kind, cursor } }),
    getOverview: (projectId: string) => productRequest("product_project_overview", { projectId }),
    generatorBindingSet: (projectId: string, request: GeneratorBindingSetRequest) => productRequest("product_generator_binding_set", { projectId, request }),
  },
  creation: {
    shotsList: shotOrderTransport.list,
    shotsPromptAssign: shotOrderTransport.assignPrompt,
    shotsConfigure: (projectId:string,request:{shotIds:string[];selectionRef:string;values:import("../types/shot").ShotInputValues})=>productRequest("product_creation_shots_configure",{projectId,request}),
    shotsReorder: shotOrderTransport.reorder,
    exportSelected: (projectId: string, openDirectory = false, confirmedRejectedAssetIds?: string[], options?: { concatVideo?: boolean; exportNleTimeline?: boolean }) => productRequest("product_selected_videos_export", { projectId, ...(openDirectory ? {openDirectory} : {}), ...(confirmedRejectedAssetIds ? {confirmedRejectedAssetIds} : {}), ...(options?.concatVideo ? {concatVideo: options.concatVideo} : {}), ...(options?.exportNleTimeline !== undefined ? {exportNleTimeline: options.exportNleTimeline} : {}) }),
    inputsGet: (selection: import("../types/shotVideoInput").VideoInputSelection) => productRequest("product_creation_inputs_get", { selection }),
    inputsSave: (request: import("../types/shotVideoInput").VideoInputSave) => productRequest("product_creation_inputs_save", { request }),
    assetsImport: (projectId: string, folder = false) => productRequest("product_creation_assets_import", { projectId, folder }),
    mediaUrl: productMediaUrl,
    readinessGet: (request: CreationSubmission) => productRequest("product_creation_readiness_get", { request }),
    generate: (request: CreationSubmission) => productRequest("product_creation_generate", { request }),
    get: (projectId: string, shotId: string | null, stage: "image" | "video") => productRequest("product_creation_get", { projectId, shotId, stage }),
    workbench: (projectId: string, stage: "image" | "video", limit: number, offset?: number) => productRequest("product_creation_workbench_get", { projectId, stage, limit, ...(offset ? {offset} : {}) }),
    boardCommit: (request: import("./types").BoardCommitRequest) => productRequest("product_creation_board_commit", { request }),
    boardReceipt: (projectId: string, operationId: string) => productRequest("product_creation_board_receipt", { projectId, operationId }),
    boardCloseUncommitted: (projectId: string, operationId: string) => productRequest("product_creation_board_close_uncommitted", { projectId, operationId }),
    boardReceipts: (projectId: string, cursor: string | null = null) => productRequest("product_creation_board_receipts", { projectId, cursor }),
    createShot: (projectId: string) => productRequest("product_creation_shot_create", { projectId }),
    cloneShot: (projectId: string, sourceShotId: string) => productRequest("product_creation_shot_create", { projectId, sourceShotId }),
    saveShotRow: (projectId: string, request: import("./types").CreationShotRowSave) => productRequest("product_creation_shot_row_save", { projectId, request }),
    updateShot: (projectId: string, request: CreationShotUpdate) => productRequest("product_creation_shot_update", { projectId, request }),
    deleteShot: (projectId: string, shotId: string) => productRequest("product_creation_shot_delete", { projectId, shotId }),
    referencesSet: (projectId: string, shotId: string, stage: "image" | "video", assetIds: string[]) => productRequest("product_creation_references_set", { projectId, shotId, stage, assetIds }),
    selectResult: (projectId: string, shotId: string, stage: "image" | "video", assetId: string) => productRequest("product_creation_result_select", { projectId, shotId, stage, assetId }),
    generatorsList: (projectId: string, stage: "image" | "video", shotId: string | null = null) => productRequest("product_generators_list", { projectId, shotId, stage }),
  },
  run: {
    resultReviewReset: (projectId: string, runRef: RunRef, assetId: string, expectedRevision: number) => productRequest("product_run_result_review_reset", { projectId, runRef, assetId, expectedRevision }),
    resultsGet: (projectId: string, runRef: RunRef) => productRequest("product_run_results_get", { projectId, runRef }),
    resultReview: (projectId: string, request: import("./types").RunResultReviewRequest) => productRequest("product_run_result_review", { projectId, request }),
    page: (request: import("./types").RunPageRequest) => productRequest("product_run_page", { request }),
    shotStates: (projectId: string, shotIds: string[]) => productRequest("product_run_shot_states", { request: { projectId, shotIds } }),
    activitySummary: (projectId: string) => productRequest("product_run_activity_summary", { projectId }),
    start: (projectId: string, runRef: RunRef) => productRequest("product_run_start", { projectId, runRef }),
    pause: (projectId: string, runRef: RunRef) => productRequest("product_run_pause", { projectId, runRef }),
    cancel: (projectId: string, runRef: RunRef) => productRequest("product_run_cancel", { projectId, runRef }),
    delete: (projectId: string, runRef: RunRef) => productRequest("product_run_delete", { projectId, runRef }),
    get: (projectId: string, runRef: RunRef) => productRequest("product_run_get", { projectId, runRef }),
    retry: (projectId: string, request: RunRetryRequest) => productRequest("product_run_retry", { projectId, request }),
  },
};
