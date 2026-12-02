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
const changes: Record<keyof ProductCommands, Change | null> = {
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
  product_run_list: null,
  product_creation_readiness_get: null,
  product_creation_get: null,
  product_selected_videos_export: null,
  product_creation_workbench_get: null,
  product_project_overview: null,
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
};

const pending = new Map<string, Change>();
let scheduled = false;
export function publishProductChange<K extends keyof ProductCommands>(
  command: K, args: ProductCommands[K]["args"], result: ProductCommands[K]["result"],
): void {
  const change = changes[command];
  if (!change) return;
  if (result && typeof result === "object" && "cancelled" in result && result.cancelled) return;
  const scope = "projectId" in args ? args : "request" in args ? args.request : undefined;
  if (!scope || typeof scope !== "object" || !("projectId" in scope) || typeof scope.projectId !== "string") return;
  const previous = pending.get(scope.projectId);
  pending.set(scope.projectId, {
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
