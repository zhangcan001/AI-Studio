-- Product run read model. Parameters:
-- ?1 project, ?2 root selection (0 historical, 1 active, >=2 unfiltered page lookahead),
-- ?3/?4/?5 last timestamp/rank/id. Active selection does not imply a count/top-three.
-- Input snapshots and raw error details do not leave SQLite.
WITH
own_batches AS (
    SELECT id, name, status, updated_at, archived_at, history_hidden_at
    FROM production_batches
    WHERE project_id = ?1
),
visible_batches AS (
    SELECT b.*, (SELECT r.id
                 FROM production_stages s JOIN production_runs r ON r.id = s.run_id
                 WHERE s.production_batch_id = b.id AND r.project_id = ?1
                 ORDER BY r.created_at DESC, r.id, s.ordinal LIMIT 1) AS parent_id
    FROM own_batches b WHERE b.archived_at IS NULL AND b.history_hidden_at IS NULL
),
recent_production AS (
    SELECT id FROM production_runs WHERE project_id = ?1
    ORDER BY created_at DESC, id LIMIT 50
),
production_root_ids AS (
    SELECT id FROM recent_production
    UNION SELECT parent_id FROM visible_batches WHERE parent_id IS NOT NULL
    UNION SELECT id FROM production_runs
          WHERE ?2 = 1 AND project_id = ?1 AND status NOT IN ('SUCCEEDED', 'FAILED', 'PARTIAL_FAILED', 'CANCELLED')
),
candidate_production_roots AS (
    SELECT r.id, r.name, r.status, r.updated_at,
           (SELECT s.id FROM production_stages s WHERE s.run_id = r.id AND s.ordinal != 1
            AND s.production_batch_id IS NOT NULL ORDER BY s.ordinal DESC LIMIT 1) AS last_stage
    FROM production_runs r JOIN production_root_ids roots ON roots.id = r.id
    WHERE r.project_id = ?1
),
recent_tasks AS (
    SELECT id FROM tasks WHERE project_id = ?1 AND hidden_at IS NULL
    ORDER BY created_at DESC, id DESC LIMIT 50
),
task_ids AS (
    SELECT id FROM recent_tasks
    UNION SELECT id FROM tasks WHERE ?2 = 1 AND project_id = ?1 AND hidden_at IS NULL
          AND status NOT IN ('SUCCEEDED', 'FAILED', 'CANCELLED')
),
candidate_task_roots AS (
    SELECT t.id, t.status, COALESCE(t.finished_at,t.started_at,t.queued_at,t.created_at) AS updated_at,
           t.error_code,
           COALESCE(t.error_code IN ('SUBMISSION_STATE_UNCERTAIN','QUEUE_DISPATCH_UNCERTAIN')
               OR (t.error_code = 'COMFY_OFFLINE'
                   AND t.error_message LIKE 'POST /prompt submission outcome is unknown for execution %'), 0) AS uncertain
    FROM task_ids ids JOIN tasks t ON t.id = ids.id AND t.project_id = ?1
    WHERE NOT EXISTS (
        SELECT 1 FROM production_batch_items i JOIN own_batches b ON b.id = i.batch_id
        WHERE i.task_id = t.id AND (b.archived_at IS NULL OR b.history_hidden_at IS NOT NULL)
    ) AND NOT EXISTS (
        SELECT 1 FROM production_stage_items i JOIN production_stages s ON s.id = i.stage_id
        JOIN candidate_production_roots r ON r.id = s.run_id WHERE i.task_id = t.id
    )
),
candidate_keys AS (
    SELECT 0 AS source_rank, r.id, r.updated_at
    FROM candidate_production_roots r
    -- A linked stage can override a terminal production status, so do not
    -- infer its final disposition from the parent row alone.
    WHERE ?2 != 1 OR r.last_stage IS NOT NULL OR r.status NOT IN ('SUCCEEDED','FAILED','PARTIAL_FAILED','CANCELLED')
    UNION ALL
    SELECT 1,b.id,b.updated_at FROM visible_batches b
    WHERE b.parent_id IS NULL AND (?2 != 1 OR b.status != 'COMPLETED' OR EXISTS (
        -- Keep completed batches which may project to "paused / review" due
        -- to an unknown item state or a damaged retry chain.
        SELECT 1 FROM production_batch_items i WHERE i.batch_id=b.id
        AND (i.retry_of_item_id IS NOT NULL OR i.status NOT IN ('PENDING','DISPATCHING','DISPATCHED','SUCCEEDED','FAILED','CANCELLED','SKIPPED'))
    ))
    UNION ALL
    SELECT 2,t.id,t.updated_at FROM candidate_task_roots t
    WHERE ?2 != 1 OR t.status NOT IN ('SUCCEEDED','FAILED','CANCELLED')
),
selected_keys AS MATERIALIZED (
    SELECT source_rank,id,updated_at FROM candidate_keys
    WHERE ?3 IS NULL OR updated_at < ?3 OR (updated_at = ?3 AND (source_rank > ?4 OR (source_rank = ?4 AND id > ?5)))
    ORDER BY updated_at DESC,source_rank,id
    LIMIT CASE WHEN ?2 >= 2 THEN ?2 ELSE -1 END
),
production_roots AS (
    SELECT r.* FROM selected_keys k JOIN candidate_production_roots r ON r.id=k.id WHERE k.source_rank=0
),
standalone_batches AS (
    SELECT b.* FROM selected_keys k JOIN visible_batches b ON b.id=k.id WHERE k.source_rank=1
),
task_roots AS (
    SELECT t.* FROM selected_keys k JOIN candidate_task_roots t ON t.id=k.id WHERE k.source_rank=2
),
last_production_stage AS (
    SELECT r.id AS root_id, s.ordinal, s.production_batch_id AS batch_id
    FROM production_roots r JOIN production_stages s ON s.id = r.last_stage
    WHERE r.status != 'CANCELLED'
),
batch_ids AS (
    SELECT id FROM standalone_batches
    UNION SELECT b.id FROM last_production_stage s JOIN own_batches b ON b.id = s.batch_id
),
batch_items AS (
    SELECT i.id, i.batch_id, i.ordinal, i.status, i.task_id, i.retry_of_item_id, i.error_code,
           COALESCE(i.error_code IN ('SUBMISSION_STATE_UNCERTAIN','QUEUE_DISPATCH_UNCERTAIN')
               OR (i.error_code = 'COMFY_OFFLINE'
                   AND i.error_message LIKE 'POST /prompt submission outcome is unknown for execution %'), 0) AS uncertain
    FROM batch_ids b JOIN production_batch_items i ON i.batch_id = b.id
),
batch_leaves AS (
    SELECT i.* FROM batch_items i
    WHERE NOT EXISTS (
        SELECT 1 FROM production_batch_items c WHERE c.retry_of_item_id = i.id AND c.batch_id = i.batch_id
    )
),
bad_batches AS (
    SELECT DISTINCT i.batch_id FROM batch_items i
    LEFT JOIN production_batch_items parent ON parent.id = i.retry_of_item_id
    WHERE i.status NOT IN ('PENDING','DISPATCHING','DISPATCHED','SUCCEEDED','FAILED','CANCELLED','SKIPPED')
       OR (i.retry_of_item_id IS NOT NULL AND (parent.id IS NULL OR parent.batch_id != i.batch_id OR parent.ordinal >= i.ordinal))
    UNION SELECT batch_id FROM batch_items WHERE retry_of_item_id IS NOT NULL
          GROUP BY batch_id,retry_of_item_id HAVING COUNT(*) > 1
),
batch_counts AS (
    SELECT i.batch_id, COUNT(*) AS total,
           SUM(i.status = 'SUCCEEDED') AS succeeded, SUM(i.status = 'FAILED') AS failed,
           SUM(i.status IN ('CANCELLED','SKIPPED')) AS cancelled,
           MAX(i.status = 'PENDING') AS pending,
           MAX(i.uncertain) AS uncertain,
           MAX(CASE WHEN i.status = 'FAILED' AND NOT i.uncertain AND i.error_code IN ('COMFY_STREAM_DISCONNECTED','COMFY_OFFLINE') THEN 1 ELSE 0 END) AS disconnected,
           CASE WHEN COUNT(DISTINCT CASE WHEN i.status = 'DISPATCHED' AND t.status NOT IN ('SUCCEEDED','FAILED','CANCELLED') THEN t.id END) = 1
                THEN MAX(CASE WHEN i.status = 'DISPATCHED' AND t.status NOT IN ('SUCCEEDED','FAILED','CANCELLED') THEN t.id END) END AS live_task_id
    FROM batch_leaves i LEFT JOIN tasks t ON t.id = i.task_id AND t.project_id = ?1
    GROUP BY i.batch_id
),
stage_leaves AS (
    SELECT r.id AS root_id, i.status, i.asset_id
    FROM production_roots r JOIN production_stages s ON s.run_id = r.id
    JOIN production_stage_items i ON i.stage_id = s.id
    WHERE NOT EXISTS (SELECT 1 FROM production_stage_items child WHERE child.stage_id = i.stage_id AND child.parent_stage_item_id = i.id)
),
stage_counts AS (
    SELECT i.root_id, COUNT(*) AS total, SUM(i.status = 'SUCCEEDED') AS succeeded,
           SUM(i.status = 'FAILED') AS failed, SUM(i.status IN ('CANCELLED','SKIPPED')) AS cancelled,
           COUNT(DISTINCT a.id) AS result_count
    FROM stage_leaves i LEFT JOIN assets a ON a.id = i.asset_id AND a.project_id = ?1 GROUP BY i.root_id
),
in_scope_output_tasks AS (
    SELECT id FROM task_roots
    UNION SELECT t.id FROM batch_leaves i JOIN tasks t ON t.id=i.task_id AND t.project_id=?1
),
mapped_assets AS (
    SELECT t.id AS task_id, a.id AS asset_id, a.project_id
    FROM in_scope_output_tasks t JOIN task_output_assets m ON m.task_id=t.id
    JOIN assets a ON a.id=m.asset_id
),
output_assets AS (
    SELECT task_id, asset_id FROM mapped_assets WHERE project_id=?1
    UNION SELECT t.id, a.id FROM in_scope_output_tasks t JOIN assets a ON a.source_task_id=t.id
          WHERE a.project_id=?1 AND NOT EXISTS (SELECT 1 FROM mapped_assets m WHERE m.task_id=t.id)
),
batch_results AS (
    SELECT i.batch_id, COUNT(DISTINCT a.asset_id) AS result_count
    FROM batch_leaves i JOIN output_assets a ON a.task_id=i.task_id GROUP BY i.batch_id
),
task_results AS (
    SELECT task_id, COUNT(DISTINCT asset_id) AS result_count FROM output_assets GROUP BY task_id
),
facts AS (
    SELECT 0 AS source_rank, r.id, r.name AS title, r.status AS raw_status,
           r.updated_at, b.status AS batch_status, s.ordinal AS batch_stage,
           d.state AS deferred_state, CAST(NULL AS TEXT) AS error_code,
           CASE WHEN s.batch_id IS NOT NULL THEN COALESCE(q.total,0) ELSE COALESCE(c.total,0) END AS total,
           CASE WHEN s.batch_id IS NOT NULL THEN COALESCE(q.succeeded,0) ELSE COALESCE(c.succeeded,0) END AS succeeded,
           CASE WHEN s.batch_id IS NOT NULL THEN COALESCE(q.failed,0) ELSE COALESCE(c.failed,0) END AS failed,
           CASE WHEN s.batch_id IS NOT NULL THEN COALESCE(q.cancelled,0) ELSE COALESCE(c.cancelled,0) END AS cancelled,
           COALESCE(c.result_count,0) AS result_count,
           COALESCE(q.uncertain,0) AS uncertain, COALESCE(q.disconnected,0) AS disconnected,
           (bad.batch_id IS NOT NULL OR (s.batch_id IS NOT NULL AND b.id IS NULL)) AS integrity_review,
           q.live_task_id,
           (r.status = 'READY' AND EXISTS (SELECT 1 FROM production_stages ready
              WHERE ready.run_id = r.id AND ready.ordinal = 0 AND ready.status = 'READY')) AS ready_for_user
    FROM production_roots r LEFT JOIN last_production_stage s ON s.root_id=r.id
    LEFT JOIN own_batches b ON b.id=s.batch_id LEFT JOIN batch_counts q ON q.batch_id=b.id
    LEFT JOIN stage_counts c ON c.root_id=r.id LEFT JOIN bad_batches bad ON bad.batch_id=b.id
    LEFT JOIN production_deferred_starts d ON d.batch_id=b.id AND d.project_id=?1
    UNION ALL
    SELECT 1,b.id,b.name,b.status,b.updated_at,NULL,NULL,d.state,NULL,
           COALESCE(c.total,0),COALESCE(c.succeeded,0),COALESCE(c.failed,0),COALESCE(c.cancelled,0),
           COALESCE(o.result_count,0),COALESCE(c.uncertain,0),COALESCE(c.disconnected,0),
           (bad.batch_id IS NOT NULL),c.live_task_id,COALESCE(c.pending,0)
    FROM standalone_batches b LEFT JOIN batch_counts c ON c.batch_id=b.id
    LEFT JOIN batch_results o ON o.batch_id=b.id LEFT JOIN bad_batches bad ON bad.batch_id=b.id
    LEFT JOIN production_deferred_starts d ON d.batch_id=b.id AND d.project_id=?1
    UNION ALL
    SELECT 2,t.id,'历史生成任务',t.status,t.updated_at,NULL,NULL,NULL,t.error_code,
           1,(t.status='SUCCEEDED'),(t.status='FAILED'),(t.status='CANCELLED'),
           COALESCE(o.result_count,0),t.uncertain,0,0,
           CASE WHEN t.status NOT IN ('CREATED','SUCCEEDED','FAILED','CANCELLED') THEN t.id END,0
    FROM task_roots t LEFT JOIN task_results o ON o.task_id=t.id
)
SELECT source_rank,id,title,raw_status,updated_at,batch_status,batch_stage,deferred_state,error_code,
       total,succeeded,failed,cancelled,result_count,uncertain,disconnected,integrity_review,live_task_id,ready_for_user
FROM facts
ORDER BY updated_at DESC,source_rank,id;

