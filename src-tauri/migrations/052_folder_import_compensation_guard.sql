-- Ownership is reserved before import writes. User edits are sticky.
-- The author marker exists only INSIDE a single SQLite write transaction.
CREATE TABLE folder_import_owned_resources (
    operation_id TEXT NOT NULL REFERENCES folder_batch_import_operations(id) ON DELETE CASCADE,
    resource_kind TEXT NOT NULL CHECK (resource_kind IN ('shot', 'entity', 'asset')),
    resource_id TEXT NOT NULL,
    external_revision INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (resource_kind, resource_id)
);
CREATE INDEX folder_import_owner ON folder_import_owned_resources(operation_id);
CREATE TABLE folder_import_write_scope (
    slot INTEGER PRIMARY KEY CHECK (slot = 1),
    operation_id TEXT NOT NULL REFERENCES folder_batch_import_operations(id) ON DELETE CASCADE
);

CREATE TRIGGER folder_import_protect_shots_update
AFTER UPDATE ON shots
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.id, NEW.id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.id, NEW.id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_stage_prompts_insert
AFTER INSERT ON shot_stage_prompts
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_stage_prompts_update
AFTER UPDATE ON shot_stage_prompts
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id, NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id, NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_stage_prompts_delete
AFTER DELETE ON shot_stage_prompts
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_stage_configs_insert
AFTER INSERT ON shot_stage_configs
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_stage_configs_update
AFTER UPDATE ON shot_stage_configs
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id, NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id, NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_stage_configs_delete
AFTER DELETE ON shot_stage_configs
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_video_input_sets_insert
AFTER INSERT ON shot_video_input_sets
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_video_input_sets_update
AFTER UPDATE ON shot_video_input_sets
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id, NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id, NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_video_input_sets_delete
AFTER DELETE ON shot_video_input_sets
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_video_input_assets_insert
AFTER INSERT ON shot_video_input_assets
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_video_input_assets_update
AFTER UPDATE ON shot_video_input_assets
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id, NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id, NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_video_input_assets_delete
AFTER DELETE ON shot_video_input_assets
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_story_entity_bindings_insert
AFTER INSERT ON shot_story_entity_bindings
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_story_entity_bindings_update
AFTER UPDATE ON shot_story_entity_bindings
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id, NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id, NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_story_entity_bindings_delete
AFTER DELETE ON shot_story_entity_bindings
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_reference_assets_insert
AFTER INSERT ON shot_reference_assets
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_reference_assets_update
AFTER UPDATE ON shot_reference_assets
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id, NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id, NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_reference_assets_delete
AFTER DELETE ON shot_reference_assets
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_scene_assignments_insert
AFTER INSERT ON shot_scene_assignments
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_scene_assignments_update
AFTER UPDATE ON shot_scene_assignments
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id, NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id, NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_scene_assignments_delete
AFTER DELETE ON shot_scene_assignments
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_profile_bindings_insert
AFTER INSERT ON shot_profile_bindings
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_profile_bindings_update
AFTER UPDATE ON shot_profile_bindings
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id, NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id, NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_profile_bindings_delete
AFTER DELETE ON shot_profile_bindings
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_reference_set_bindings_insert
AFTER INSERT ON shot_reference_set_bindings
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_reference_set_bindings_update
AFTER UPDATE ON shot_reference_set_bindings
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id, NEW.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id, NEW.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_shot_reference_set_bindings_delete
AFTER DELETE ON shot_reference_set_bindings
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'shot' AND g.resource_id IN (OLD.shot_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'shot' AND resource_id IN (OLD.shot_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_story_entities_update
AFTER UPDATE ON story_entities
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'entity' AND g.resource_id IN (OLD.id, NEW.id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'entity' AND resource_id IN (OLD.id, NEW.id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_story_entity_images_insert
AFTER INSERT ON story_entity_images
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'entity' AND g.resource_id IN (NEW.entity_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'entity' AND resource_id IN (NEW.entity_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_story_entity_images_update
AFTER UPDATE ON story_entity_images
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'entity' AND g.resource_id IN (OLD.entity_id, NEW.entity_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'entity' AND resource_id IN (OLD.entity_id, NEW.entity_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

CREATE TRIGGER folder_import_protect_story_entity_images_delete
AFTER DELETE ON story_entity_images
BEGIN
    SELECT RAISE(ABORT, 'FOLDER_IMPORT_RESOURCE_CHANGED')
      WHERE EXISTS (
        SELECT 1 FROM folder_import_owned_resources g JOIN folder_import_write_scope s USING(operation_id)
        WHERE g.resource_kind = 'entity' AND g.resource_id IN (OLD.entity_id) AND g.external_revision > 0
      );
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'entity' AND resource_id IN (OLD.entity_id)
        AND operation_id IS NOT (SELECT operation_id FROM folder_import_write_scope WHERE slot = 1);
END;

-- Imported media and its user-applied metadata are not disposable after edits.
CREATE TRIGGER folder_import_protect_assets_update
AFTER UPDATE ON assets
BEGIN
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'asset' AND resource_id IN (OLD.id, NEW.id);
END;

-- Imported media and its user-applied metadata are not disposable after edits.
CREATE TRIGGER folder_import_protect_asset_tag_links_insert
AFTER INSERT ON asset_tag_links
BEGIN
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'asset' AND resource_id IN (NEW.asset_id);
END;

-- Imported media and its user-applied metadata are not disposable after edits.
CREATE TRIGGER folder_import_protect_asset_tag_links_update
AFTER UPDATE ON asset_tag_links
BEGIN
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'asset' AND resource_id IN (OLD.asset_id, NEW.asset_id);
END;

-- Imported media and its user-applied metadata are not disposable after edits.
CREATE TRIGGER folder_import_protect_asset_tag_links_delete
AFTER DELETE ON asset_tag_links
BEGIN
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'asset' AND resource_id IN (OLD.asset_id);
END;

-- Imported media and its user-applied metadata are not disposable after edits.
CREATE TRIGGER folder_import_protect_asset_favorites_insert
AFTER INSERT ON asset_favorites
BEGIN
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'asset' AND resource_id IN (NEW.asset_id);
END;

-- Imported media and its user-applied metadata are not disposable after edits.
CREATE TRIGGER folder_import_protect_asset_favorites_update
AFTER UPDATE ON asset_favorites
BEGIN
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'asset' AND resource_id IN (OLD.asset_id, NEW.asset_id);
END;

-- Imported media and its user-applied metadata are not disposable after edits.
CREATE TRIGGER folder_import_protect_asset_favorites_delete
AFTER DELETE ON asset_favorites
BEGIN
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'asset' AND resource_id IN (OLD.asset_id);
END;

-- Imported media and its user-applied metadata are not disposable after edits.
CREATE TRIGGER folder_import_protect_asset_video_prompts_insert
AFTER INSERT ON asset_video_prompts
BEGIN
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'asset' AND resource_id IN (NEW.asset_id);
END;

-- Imported media and its user-applied metadata are not disposable after edits.
CREATE TRIGGER folder_import_protect_asset_video_prompts_update
AFTER UPDATE ON asset_video_prompts
BEGIN
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'asset' AND resource_id IN (OLD.asset_id, NEW.asset_id);
END;

-- Imported media and its user-applied metadata are not disposable after edits.
CREATE TRIGGER folder_import_protect_asset_video_prompts_delete
AFTER DELETE ON asset_video_prompts
BEGIN
    UPDATE folder_import_owned_resources SET external_revision = external_revision + 1
      WHERE resource_kind = 'asset' AND resource_id IN (OLD.asset_id);
END;
