
WITH
batch_items AS (
  SELECT i.id,i.project_id,i.batch_id,i.task_id,i.workflow_version_id,i.recipe_id,i.submission_idempotency_key,i.retry_of_item_id,i.ordinal,b.project_id AS owner FROM production_batch_items i
  JOIN production_batches b ON b.id=i.batch_id WHERE b.project_id=?1
),
owned_shots AS (
  SELECT id,selected_image_asset_id,selected_video_asset_id FROM shots WHERE project_id=?1
),
findings(kind,record_id) AS (
  SELECT 'BATCH_ITEM_PROJECT_LEGACY_NULL',i.id FROM batch_items i WHERE i.project_id IS NULL AND i.submission_idempotency_key IS NULL
  UNION ALL SELECT 'BATCH_ITEM_PROJECT_MISMATCH',i.id FROM batch_items i WHERE i.project_id IS NOT NULL AND i.project_id<>i.owner
  UNION ALL SELECT 'BATCH_ITEM_KEY_WITHOUT_PROJECT',i.id FROM batch_items i WHERE i.project_id IS NULL AND i.submission_idempotency_key IS NOT NULL
  UNION ALL SELECT 'BATCH_ITEM_TASK_SCOPE',i.id FROM batch_items i WHERE i.task_id IS NOT NULL
    AND NOT EXISTS(SELECT 1 FROM tasks t WHERE t.id=i.task_id AND t.project_id=i.owner)
  UNION ALL SELECT 'TASK_RECIPE_PAIR',t.id FROM tasks t WHERE t.project_id=?1
    AND NOT EXISTS(SELECT 1 FROM recipes r JOIN workflow_versions v ON v.id=r.workflow_version_id WHERE r.id=t.recipe_id AND v.id=t.workflow_version_id AND v.workflow_id=t.workflow_id)
  UNION ALL SELECT 'TASK_PAIR_UNAVAILABLE_FOR_NEW',t.id FROM tasks t
    JOIN recipes r ON r.id=t.recipe_id AND r.workflow_version_id=t.workflow_version_id
    JOIN workflow_versions v ON v.id=r.workflow_version_id AND v.workflow_id=t.workflow_id
    JOIN workflows w ON w.id=v.workflow_id
    LEFT JOIN workflow_runtime_states vs ON vs.workflow_version_id=v.id
    LEFT JOIN workflow_recipe_runtime_states rs ON rs.workflow_version_id=v.id AND rs.recipe_id=r.id
    WHERE t.project_id=?1 AND (w.library_state<>'ACTIVE' OR COALESCE(vs.enabled,1)=0
      OR COALESCE(vs.archived,0)=1 OR COALESCE(rs.archived,0)=1)
  UNION ALL SELECT 'BATCH_ITEM_RECIPE_PAIR',i.id FROM batch_items i WHERE NOT EXISTS(
    SELECT 1 FROM recipes r WHERE r.id=i.recipe_id AND r.workflow_version_id=i.workflow_version_id)
  UNION ALL SELECT 'BATCH_ITEM_KEY_REPEAT',first.id FROM batch_items first WHERE first.submission_idempotency_key IS NOT NULL AND EXISTS(
    SELECT 1 FROM batch_items sibling WHERE sibling.id<>first.id AND sibling.submission_idempotency_key=first.submission_idempotency_key)
  UNION ALL SELECT 'RETRY_PARENT_INVALID',i.id FROM batch_items i WHERE i.retry_of_item_id IS NOT NULL AND NOT EXISTS(
    SELECT 1 FROM production_batch_items parent WHERE parent.id=i.retry_of_item_id AND parent.batch_id=i.batch_id AND parent.ordinal<i.ordinal)
  UNION ALL SELECT 'RETRY_FORK',MIN(i.id) FROM batch_items i WHERE i.retry_of_item_id IS NOT NULL GROUP BY i.batch_id,i.retry_of_item_id HAVING COUNT(*)>1
  UNION ALL SELECT 'SHOT_CONFIG_RECIPE_PAIR',c.shot_id||':'||c.stage FROM shot_stage_configs c
    JOIN owned_shots sh ON sh.id=c.shot_id WHERE NOT EXISTS(
      SELECT 1 FROM recipes r WHERE r.id=c.recipe_id AND r.workflow_version_id=c.workflow_version_id)
  UNION ALL SELECT 'SHOT_INPUT_PAIR',s.shot_id||':'||s.instance_id FROM shot_video_input_sets s
    JOIN owned_shots sh ON sh.id=s.shot_id WHERE NOT EXISTS(
      SELECT 1 FROM recipes r WHERE r.id=s.recipe_id AND r.workflow_version_id=s.workflow_version_id)
  UNION ALL SELECT 'SHOT_INPUT_ASSET_SCOPE',s.shot_id||':'||i.input_key||':'||i.ordinal FROM shot_video_input_assets i
    JOIN shot_video_input_sets s USING(project_id,shot_id,workflow_version_id,recipe_id)
    JOIN owned_shots sh ON sh.id=s.shot_id
    WHERE s.project_id<>?1 OR NOT EXISTS(SELECT 1 FROM assets a WHERE a.id=i.asset_id AND a.project_id=?1)
  UNION ALL SELECT 'SHOT_TASK_SCOPE',l.id FROM shot_generation_links l JOIN owned_shots s ON s.id=l.shot_id
    WHERE l.task_id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM tasks t WHERE t.id=l.task_id AND t.project_id=?1)
  UNION ALL SELECT 'SHOT_QUEUE_ITEM_SCOPE',l.id FROM shot_generation_links l JOIN owned_shots s ON s.id=l.shot_id
    WHERE l.production_batch_item_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM batch_items i WHERE i.id=l.production_batch_item_id)
  UNION ALL SELECT 'SHOT_SELECTED_RESULT_SCOPE',s.id FROM owned_shots s
    WHERE (s.selected_image_asset_id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM assets a WHERE a.id=s.selected_image_asset_id AND a.project_id=?1))
       OR (s.selected_video_asset_id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM assets a WHERE a.id=s.selected_video_asset_id AND a.project_id=?1))
  UNION ALL SELECT 'SHOT_ENTITY_SCOPE',l.id FROM shot_story_entity_bindings l JOIN owned_shots s ON s.id=l.shot_id
    WHERE l.project_id<>?1 OR NOT EXISTS(SELECT 1 FROM story_entities e WHERE e.id=l.entity_id AND e.project_id=?1)
  UNION ALL SELECT 'SHOT_REFERENCE_SCOPE',r.shot_id||':'||r.stage||':'||r.ordinal FROM shot_reference_assets r
    JOIN owned_shots s ON s.id=r.shot_id WHERE NOT EXISTS(SELECT 1 FROM assets a WHERE a.id=r.asset_id AND a.project_id=?1)
)
SELECT DISTINCT kind,record_id FROM findings
WHERE (?2 IS NULL OR kind=?2) AND (?3 IS NULL OR (kind,record_id)>(?3,?4))
ORDER BY kind,record_id LIMIT ?5;

