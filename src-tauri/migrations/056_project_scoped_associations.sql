-- Guard new associations only. Existing anomalies remain readable and diagnosable.
-- No historical row is rewritten by this migration.
-- UPDATE guards are by association, so unrelated legacy links cannot block
-- terminal status writes or an ON DELETE SET NULL on a different association.

CREATE TRIGGER new_task_exact_pair_insert BEFORE INSERT ON tasks
BEGIN
    SELECT RAISE(ABORT,'TASK_RECIPE_PAIR')
      WHERE NOT EXISTS (SELECT 1 FROM recipes r JOIN workflow_versions v ON v.id=r.workflow_version_id
      WHERE r.id=NEW.recipe_id AND v.id=NEW.workflow_version_id AND v.workflow_id=NEW.workflow_id);
END;

CREATE TRIGGER new_task_exact_pair_update BEFORE UPDATE OF workflow_id,workflow_version_id,recipe_id ON tasks
WHEN NEW.workflow_id IS NOT OLD.workflow_id OR NEW.workflow_version_id IS NOT OLD.workflow_version_id OR NEW.recipe_id IS NOT OLD.recipe_id
BEGIN
    SELECT RAISE(ABORT,'TASK_RECIPE_PAIR')
      WHERE NOT EXISTS (SELECT 1 FROM recipes r JOIN workflow_versions v ON v.id=r.workflow_version_id
      WHERE r.id=NEW.recipe_id AND v.id=NEW.workflow_version_id AND v.workflow_id=NEW.workflow_id);
END;

CREATE TRIGGER batch_item_scope_pair_insert BEFORE INSERT ON production_batch_items
BEGIN
    SELECT RAISE(ABORT,'BATCH_ITEM_PROJECT')
      WHERE NEW.project_id IS NOT NULL AND NOT EXISTS
      (SELECT 1 FROM production_batches b WHERE b.id=NEW.batch_id AND b.project_id=NEW.project_id);
    SELECT RAISE(ABORT,'BATCH_ITEM_KEY_PROJECT')
      WHERE NEW.submission_idempotency_key IS NOT NULL AND NEW.project_id IS NULL;
    SELECT RAISE(ABORT,'BATCH_ITEM_TASK_SCOPE')
      WHERE NEW.task_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM tasks t
      JOIN production_batches b ON b.project_id=t.project_id WHERE t.id=NEW.task_id AND b.id=NEW.batch_id);
    SELECT RAISE(ABORT,'BATCH_ITEM_RECIPE_PAIR')
      WHERE NOT EXISTS (SELECT 1 FROM recipes r WHERE r.id=NEW.recipe_id AND r.workflow_version_id=NEW.workflow_version_id);
    SELECT RAISE(ABORT,'RETRY_PARENT_INVALID')
      WHERE NEW.retry_of_item_id IS NOT NULL AND NOT EXISTS
      (SELECT 1 FROM production_batch_items p WHERE p.id=NEW.retry_of_item_id AND p.batch_id=NEW.batch_id AND p.ordinal<NEW.ordinal);
    SELECT RAISE(ABORT,'RETRY_FORK')
      WHERE NEW.retry_of_item_id IS NOT NULL AND EXISTS (SELECT 1 FROM production_batch_items c
      WHERE c.retry_of_item_id=NEW.retry_of_item_id AND c.batch_id=NEW.batch_id AND c.id<>NEW.id);
    SELECT RAISE(ABORT,'RETRY_CHILD_INVALID')
      WHERE EXISTS (SELECT 1 FROM production_batch_items c
      WHERE c.retry_of_item_id=NEW.id AND (c.batch_id<>NEW.batch_id OR c.ordinal<=NEW.ordinal));
END;

CREATE TRIGGER batch_item_scope_pair_update BEFORE UPDATE OF batch_id,project_id,task_id,workflow_version_id,recipe_id,retry_of_item_id,ordinal,submission_idempotency_key ON production_batch_items
WHEN NEW.batch_id IS NOT OLD.batch_id OR NEW.project_id IS NOT OLD.project_id OR NEW.task_id IS NOT OLD.task_id OR NEW.workflow_version_id IS NOT OLD.workflow_version_id OR NEW.recipe_id IS NOT OLD.recipe_id OR NEW.retry_of_item_id IS NOT OLD.retry_of_item_id OR NEW.ordinal IS NOT OLD.ordinal OR NEW.submission_idempotency_key IS NOT OLD.submission_idempotency_key
BEGIN
    SELECT RAISE(ABORT,'BATCH_ITEM_PROJECT')
      WHERE (NEW.project_id IS NOT OLD.project_id OR NEW.batch_id IS NOT OLD.batch_id) AND NEW.project_id IS NOT NULL AND NOT EXISTS
      (SELECT 1 FROM production_batches b WHERE b.id=NEW.batch_id AND b.project_id=NEW.project_id);
    SELECT RAISE(ABORT,'BATCH_ITEM_KEY_PROJECT')
      WHERE (NEW.project_id IS NOT OLD.project_id OR NEW.submission_idempotency_key IS NOT OLD.submission_idempotency_key) AND NEW.submission_idempotency_key IS NOT NULL AND NEW.project_id IS NULL;
    SELECT RAISE(ABORT,'BATCH_ITEM_TASK_SCOPE')
      WHERE (NEW.task_id IS NOT OLD.task_id OR NEW.batch_id IS NOT OLD.batch_id) AND NEW.task_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM tasks t
      JOIN production_batches b ON b.project_id=t.project_id WHERE t.id=NEW.task_id AND b.id=NEW.batch_id);
    SELECT RAISE(ABORT,'BATCH_ITEM_RECIPE_PAIR')
      WHERE (NEW.workflow_version_id IS NOT OLD.workflow_version_id OR NEW.recipe_id IS NOT OLD.recipe_id) AND NOT EXISTS (SELECT 1 FROM recipes r WHERE r.id=NEW.recipe_id AND r.workflow_version_id=NEW.workflow_version_id);
    SELECT RAISE(ABORT,'RETRY_PARENT_INVALID')
      WHERE (NEW.retry_of_item_id IS NOT OLD.retry_of_item_id OR NEW.batch_id IS NOT OLD.batch_id OR NEW.ordinal IS NOT OLD.ordinal) AND NEW.retry_of_item_id IS NOT NULL AND NOT EXISTS
      (SELECT 1 FROM production_batch_items p WHERE p.id=NEW.retry_of_item_id AND p.batch_id=NEW.batch_id AND p.ordinal<NEW.ordinal);
    SELECT RAISE(ABORT,'RETRY_FORK')
      WHERE (NEW.retry_of_item_id IS NOT OLD.retry_of_item_id OR NEW.batch_id IS NOT OLD.batch_id) AND NEW.retry_of_item_id IS NOT NULL AND EXISTS (SELECT 1 FROM production_batch_items c
      WHERE c.retry_of_item_id=NEW.retry_of_item_id AND c.batch_id=NEW.batch_id AND c.id<>NEW.id);
    SELECT RAISE(ABORT,'RETRY_CHILD_INVALID')
      WHERE (NEW.batch_id IS NOT OLD.batch_id OR NEW.ordinal IS NOT OLD.ordinal) AND EXISTS (SELECT 1 FROM production_batch_items c
      WHERE c.retry_of_item_id=NEW.id AND (c.batch_id<>NEW.batch_id OR c.ordinal<=NEW.ordinal));
END;

CREATE TRIGGER fill_new_batch_item_project AFTER INSERT ON production_batch_items
WHEN NEW.project_id IS NULL
BEGIN
    UPDATE production_batch_items SET project_id=(SELECT project_id FROM production_batches WHERE id=NEW.batch_id)
    WHERE id=NEW.id;
END;

CREATE TRIGGER immutable_task_project BEFORE UPDATE OF project_id ON tasks
WHEN NEW.project_id IS NOT OLD.project_id
BEGIN
    SELECT RAISE(ABORT,'IMMUTABLE_PROJECT_OWNERSHIP');
END;

CREATE TRIGGER immutable_batch_project BEFORE UPDATE OF project_id ON production_batches
WHEN NEW.project_id IS NOT OLD.project_id
BEGIN
    SELECT RAISE(ABORT,'IMMUTABLE_PROJECT_OWNERSHIP');
END;

CREATE TRIGGER immutable_shot_project BEFORE UPDATE OF project_id ON shots
WHEN NEW.project_id IS NOT OLD.project_id
BEGIN
    SELECT RAISE(ABORT,'IMMUTABLE_PROJECT_OWNERSHIP');
END;

CREATE TRIGGER immutable_asset_project BEFORE UPDATE OF project_id ON assets
WHEN NEW.project_id IS NOT OLD.project_id
BEGIN
    SELECT RAISE(ABORT,'IMMUTABLE_PROJECT_OWNERSHIP');
END;

CREATE TRIGGER immutable_entity_project BEFORE UPDATE OF project_id ON story_entities
WHEN NEW.project_id IS NOT OLD.project_id
BEGIN
    SELECT RAISE(ABORT,'IMMUTABLE_PROJECT_OWNERSHIP');
END;

CREATE TRIGGER immutable_used_recipe_version BEFORE UPDATE OF workflow_version_id ON recipes
WHEN NEW.workflow_version_id IS NOT OLD.workflow_version_id AND (EXISTS (SELECT 1 FROM tasks WHERE recipe_id=OLD.id) OR EXISTS (SELECT 1 FROM production_batch_items WHERE recipe_id=OLD.id) OR EXISTS (SELECT 1 FROM shot_stage_configs WHERE recipe_id=OLD.id) OR EXISTS (SELECT 1 FROM shot_video_input_sets WHERE recipe_id=OLD.id))
BEGIN
    SELECT RAISE(ABORT,'REFERENCED_WORKFLOW_PAIR');
END;

CREATE TRIGGER immutable_used_version_workflow BEFORE UPDATE OF workflow_id ON workflow_versions
WHEN NEW.workflow_id IS NOT OLD.workflow_id AND (EXISTS (SELECT 1 FROM tasks WHERE workflow_version_id=OLD.id) OR EXISTS (SELECT 1 FROM production_batch_items WHERE workflow_version_id=OLD.id) OR EXISTS (SELECT 1 FROM shot_stage_configs WHERE workflow_version_id=OLD.id) OR EXISTS (SELECT 1 FROM shot_video_input_sets WHERE workflow_version_id=OLD.id))
BEGIN
    SELECT RAISE(ABORT,'REFERENCED_WORKFLOW_PAIR');
END;

CREATE TRIGGER shot_config_exact_pair_insert BEFORE INSERT ON shot_stage_configs
BEGIN
    SELECT RAISE(ABORT,'SHOT_CONFIG_RECIPE_PAIR')
      WHERE NOT EXISTS (SELECT 1 FROM recipes r WHERE r.id=NEW.recipe_id AND r.workflow_version_id=NEW.workflow_version_id);
END;

CREATE TRIGGER shot_config_exact_pair_update BEFORE UPDATE OF workflow_version_id,recipe_id ON shot_stage_configs
WHEN NEW.workflow_version_id IS NOT OLD.workflow_version_id OR NEW.recipe_id IS NOT OLD.recipe_id
BEGIN
    SELECT RAISE(ABORT,'SHOT_CONFIG_RECIPE_PAIR')
      WHERE NOT EXISTS (SELECT 1 FROM recipes r WHERE r.id=NEW.recipe_id AND r.workflow_version_id=NEW.workflow_version_id);
END;

CREATE TRIGGER shot_input_exact_pair_insert BEFORE INSERT ON shot_video_input_sets
BEGIN
    SELECT RAISE(ABORT,'SHOT_INPUT_RECIPE_PAIR')
      WHERE NOT EXISTS (SELECT 1 FROM recipes r WHERE r.id=NEW.recipe_id AND r.workflow_version_id=NEW.workflow_version_id);
END;

CREATE TRIGGER shot_input_exact_pair_update BEFORE UPDATE OF workflow_version_id,recipe_id ON shot_video_input_sets
WHEN NEW.workflow_version_id IS NOT OLD.workflow_version_id OR NEW.recipe_id IS NOT OLD.recipe_id
BEGIN
    SELECT RAISE(ABORT,'SHOT_INPUT_RECIPE_PAIR')
      WHERE NOT EXISTS (SELECT 1 FROM recipes r WHERE r.id=NEW.recipe_id AND r.workflow_version_id=NEW.workflow_version_id);
END;

CREATE TRIGGER shot_input_asset_scope_insert BEFORE INSERT ON shot_video_input_assets
BEGIN
    SELECT RAISE(ABORT,'SHOT_INPUT_ASSET_SCOPE')
      WHERE NOT EXISTS (SELECT 1 FROM assets a WHERE a.id=NEW.asset_id AND a.project_id=NEW.project_id
      AND a.type=CASE WHEN NEW.input_key='reference_videos' THEN 'video'
        WHEN NEW.input_key='reference_audios' THEN 'audio' ELSE 'image' END);
END;

CREATE TRIGGER shot_input_asset_scope_update BEFORE UPDATE OF project_id,shot_id,input_key,asset_id ON shot_video_input_assets
WHEN NEW.project_id IS NOT OLD.project_id OR NEW.shot_id IS NOT OLD.shot_id OR NEW.input_key IS NOT OLD.input_key OR NEW.asset_id IS NOT OLD.asset_id
BEGIN
    SELECT RAISE(ABORT,'SHOT_INPUT_ASSET_SCOPE')
      WHERE NOT EXISTS (SELECT 1 FROM assets a WHERE a.id=NEW.asset_id AND a.project_id=NEW.project_id
      AND a.type=CASE WHEN NEW.input_key='reference_videos' THEN 'video'
        WHEN NEW.input_key='reference_audios' THEN 'audio' ELSE 'image' END);
END;

CREATE TRIGGER shot_generation_project_insert BEFORE INSERT ON shot_generation_links
BEGIN
    SELECT RAISE(ABORT,'SHOT_TASK_SCOPE')
      WHERE NEW.task_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM tasks t JOIN shots s ON s.project_id=t.project_id
      WHERE s.id=NEW.shot_id AND t.id=NEW.task_id);
    SELECT RAISE(ABORT,'SHOT_QUEUE_ITEM_SCOPE')
      WHERE NEW.production_batch_item_id IS NOT NULL AND NOT EXISTS (
      SELECT 1 FROM production_batch_items i JOIN production_batches b ON b.id=i.batch_id
      JOIN shots s ON s.id=NEW.shot_id AND s.project_id=b.project_id WHERE i.id=NEW.production_batch_item_id);
END;

CREATE TRIGGER shot_generation_project_update BEFORE UPDATE OF shot_id,task_id,production_batch_item_id ON shot_generation_links
WHEN NEW.shot_id IS NOT OLD.shot_id OR NEW.task_id IS NOT OLD.task_id OR NEW.production_batch_item_id IS NOT OLD.production_batch_item_id
BEGIN
    SELECT RAISE(ABORT,'SHOT_TASK_SCOPE')
      WHERE (NEW.task_id IS NOT OLD.task_id OR NEW.shot_id IS NOT OLD.shot_id) AND NEW.task_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM tasks t JOIN shots s ON s.project_id=t.project_id
      WHERE s.id=NEW.shot_id AND t.id=NEW.task_id);
    SELECT RAISE(ABORT,'SHOT_QUEUE_ITEM_SCOPE')
      WHERE (NEW.production_batch_item_id IS NOT OLD.production_batch_item_id OR NEW.shot_id IS NOT OLD.shot_id) AND NEW.production_batch_item_id IS NOT NULL AND NOT EXISTS (
      SELECT 1 FROM production_batch_items i JOIN production_batches b ON b.id=i.batch_id
      JOIN shots s ON s.id=NEW.shot_id AND s.project_id=b.project_id WHERE i.id=NEW.production_batch_item_id);
END;

CREATE TRIGGER shot_selected_result_scope_insert BEFORE INSERT ON shots
BEGIN
    SELECT RAISE(ABORT,'SHOT_IMAGE_RESULT_SCOPE')
      WHERE NEW.selected_image_asset_id IS NOT NULL AND NOT EXISTS (
      SELECT 1 FROM assets a WHERE a.id=NEW.selected_image_asset_id AND a.project_id=NEW.project_id AND a.type='image');
    SELECT RAISE(ABORT,'SHOT_VIDEO_RESULT_SCOPE')
      WHERE NEW.selected_video_asset_id IS NOT NULL AND NOT EXISTS (
      SELECT 1 FROM assets a WHERE a.id=NEW.selected_video_asset_id AND a.project_id=NEW.project_id AND a.type='video');
END;

CREATE TRIGGER shot_selected_result_scope_update BEFORE UPDATE OF selected_image_asset_id,selected_video_asset_id ON shots
WHEN NEW.selected_image_asset_id IS NOT OLD.selected_image_asset_id OR NEW.selected_video_asset_id IS NOT OLD.selected_video_asset_id
BEGIN
    SELECT RAISE(ABORT,'SHOT_IMAGE_RESULT_SCOPE')
      WHERE (NEW.selected_image_asset_id IS NOT OLD.selected_image_asset_id) AND NEW.selected_image_asset_id IS NOT NULL AND NOT EXISTS (
      SELECT 1 FROM assets a WHERE a.id=NEW.selected_image_asset_id AND a.project_id=NEW.project_id AND a.type='image');
    SELECT RAISE(ABORT,'SHOT_VIDEO_RESULT_SCOPE')
      WHERE (NEW.selected_video_asset_id IS NOT OLD.selected_video_asset_id) AND NEW.selected_video_asset_id IS NOT NULL AND NOT EXISTS (
      SELECT 1 FROM assets a WHERE a.id=NEW.selected_video_asset_id AND a.project_id=NEW.project_id AND a.type='video');
END;

CREATE TRIGGER shot_reference_project_insert BEFORE INSERT ON shot_reference_assets
BEGIN
    SELECT RAISE(ABORT,'SHOT_REFERENCE_SCOPE')
      WHERE NOT EXISTS (SELECT 1 FROM assets a JOIN shots s ON s.project_id=a.project_id
      WHERE s.id=NEW.shot_id AND a.id=NEW.asset_id);
END;

CREATE TRIGGER shot_reference_project_update BEFORE UPDATE OF shot_id,asset_id ON shot_reference_assets
WHEN NEW.shot_id IS NOT OLD.shot_id OR NEW.asset_id IS NOT OLD.asset_id
BEGIN
    SELECT RAISE(ABORT,'SHOT_REFERENCE_SCOPE')
      WHERE NOT EXISTS (SELECT 1 FROM assets a JOIN shots s ON s.project_id=a.project_id
      WHERE s.id=NEW.shot_id AND a.id=NEW.asset_id);
END;

CREATE TRIGGER shot_entity_project_insert BEFORE INSERT ON shot_story_entity_bindings
BEGIN
    SELECT RAISE(ABORT,'SHOT_ENTITY_SCOPE')
      WHERE NOT EXISTS (SELECT 1 FROM shots s JOIN story_entities e ON e.project_id=s.project_id
      WHERE s.project_id=NEW.project_id AND s.id=NEW.shot_id AND e.id=NEW.entity_id);
END;

CREATE TRIGGER shot_entity_project_update BEFORE UPDATE OF project_id,shot_id,entity_id ON shot_story_entity_bindings
WHEN NEW.project_id IS NOT OLD.project_id OR NEW.shot_id IS NOT OLD.shot_id OR NEW.entity_id IS NOT OLD.entity_id
BEGIN
    SELECT RAISE(ABORT,'SHOT_ENTITY_SCOPE')
      WHERE NOT EXISTS (SELECT 1 FROM shots s JOIN story_entities e ON e.project_id=s.project_id
      WHERE s.project_id=NEW.project_id AND s.id=NEW.shot_id AND e.id=NEW.entity_id);
END;
