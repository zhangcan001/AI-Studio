import type { ProductCommands } from "./transport";
import { LAST_GENERATOR_SESSION_KEY } from "./types";
import { invalidateRuns } from "./runInvalidation";
import { emitStoryEntitiesChanged, emitGeneratorBindingsChanged } from "../services/appEvents";

type Change = { library: boolean; entities?: boolean; generators?: boolean };
const runOnly: Change = { library: false };
const media: Change = { library: true };
const entity: Change = { library: false, entities: true };

// Successful product mutations publish their affected projections in one place.
// Every command must explicitly declare whether it changes a projection.
const changes = {
  shot_list: null,
  shot_reorder: runOnly,
  bulk_assign_shot_prompt: runOnly,
  product_creation_inputs_get: null,
  product_story_entity_list: null,
  product_story_entity_get: null,
  product_story_entity_list_for_shot: null,
  product_story_entity_composition_usage_get: null,
  product_shot_prompt_sections_get: null,
  product_library_tags_list: null,
  product_library_image_get: null,
  product_library_media_verify: null,
  product_library_thumbnail_get: null,
  product_library_relations_get: null,
  product_library_versions_get: null,
  product_library_use_in_creation: null,
  product_library_deletion_inspect: null,
  product_library_list: null,
  product_library_get: null,
  product_run_results_get: null,
  product_asset_reveal: null,
  product_run_page: null,
  product_run_activity_summary: null,
  product_run_shot_states: null,
  product_creation_readiness_get: null,
  product_creation_get: null,
  product_selected_videos_export: null,
  product_creation_workbench_get: null,
  product_project_overview: null,
  product_project_integrity_page: null,
  product_generators_list: null,
  product_run_get: null,

  product_library_delete: media,
  product_library_resource_edit: media,
  product_story_entity_create: entity,
  product_story_entity_update: entity,
  product_story_entity_delete: entity,
  product_story_entity_bind_shot: entity,
  product_story_entity_composition_usage_set: entity,
  product_story_entity_images_import: media,
  product_creation_assets_import: media,
  product_creation_inputs_save: runOnly,
  product_shot_prompt_sections_set: runOnly,
  product_creation_generate: runOnly,
  product_creation_board_commit: { library: false },
  product_creation_board_receipt: null,
  product_creation_board_close_uncommitted: null,
  product_creation_board_receipts: null,
  product_creation_shot_create: runOnly,
  product_creation_shot_row_save: runOnly,
  product_creation_shot_update: runOnly,
  product_creation_shot_delete: runOnly,
  product_creation_shots_configure: runOnly,
  product_creation_references_set: runOnly,
  product_creation_result_select: runOnly,
  product_generator_binding_set: { library: false, generators: true },
  product_run_start: runOnly,
  product_run_pause: runOnly,
  product_run_cancel: runOnly,
  product_run_delete: media,
  product_run_retry: runOnly,
  product_run_result_review: media,
  product_run_result_review_reset: media,
} satisfies Record<keyof ProductCommands, Change | null>;

type Mutation = {
  [K in keyof typeof changes]: (typeof changes)[K] extends null ? never : K
}[keyof typeof changes];
const top = (args: { projectId: string }) => args.projectId;
const request = (args: { request: { projectId: string } }) => args.request.projectId;
const selection = (args: ProductCommands["product_creation_inputs_save"]["args"]) => args.request.selection.projectId;
const projectOf: { [K in Mutation]: (args: ProductCommands[K]["args"]) => string } = {
  shot_reorder: request,
  bulk_assign_shot_prompt: request,
  product_library_delete: top,
  product_library_resource_edit: top,
  product_story_entity_create: request,
  product_story_entity_update: request,
  product_story_entity_delete: top,
  product_story_entity_bind_shot: request,
  product_story_entity_composition_usage_set: request,
  product_story_entity_images_import: top,
  product_creation_assets_import: top,
  product_creation_inputs_save: selection,
  product_shot_prompt_sections_set: request,
  product_creation_generate: request,
  product_creation_board_commit: args => args.request.projectId,
  product_creation_shot_create: top,
  product_creation_shot_row_save: top,
  product_creation_shot_update: top,
  product_creation_shot_delete: top,
  product_creation_shots_configure: top,
  product_creation_references_set: top,
  product_creation_result_select: top,
  product_generator_binding_set: top,
  product_run_start: top,
  product_run_pause: top,
  product_run_cancel: top,
  product_run_delete: top,
  product_run_retry: top,
  product_run_result_review: top,
  product_run_result_review_reset: top,
};

const pending = new Map<string, Change>();
let scheduled = false;
export function publishProductChange<K extends keyof ProductCommands>(
  command: K, args: ProductCommands[K]["args"], result: ProductCommands[K]["result"],
): void {
  const change: Change | null = changes[command];
  if (!change) return;
  if (result && typeof result === "object" && "cancelled" in result && result.cancelled) return;
  // The generic key is the same key used to select its argument schema.
  const extract = projectOf[command as Mutation] as (value: ProductCommands[K]["args"]) => string;
  const projectId = extract(args);
  if (!projectId) return;
  const previous = pending.get(projectId);
  pending.set(projectId, {
    library: change.library || Boolean(previous?.library),
    entities: change.entities || previous?.entities,
    generators: change.generators || previous?.generators,
  });
  if (scheduled) return;
  scheduled = true;
  // Let callers consume successful receipts before refreshing their projections.
  setTimeout(() => {
    scheduled = false;
    const batch = [...pending];
    pending.clear();
    for (const [projectId, affected] of batch) {
      invalidateRuns(projectId, { library: affected.library });
      if (affected.entities) emitStoryEntitiesChanged(projectId);
      if (affected.generators) {
        try { sessionStorage.removeItem(`${LAST_GENERATOR_SESSION_KEY}:${projectId}:video`); } catch { /* storage unavailable */ }
        emitGeneratorBindingsChanged(projectId);
      }
    }
  }, 0);
}
