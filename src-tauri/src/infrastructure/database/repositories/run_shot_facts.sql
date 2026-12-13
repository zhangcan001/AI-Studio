-- Current storyboard page only: ?1 project id, ?2 JSON array of shot ids.
-- Position/layer/name never prove ownership. A malformed cross-project
-- reference is never surfaced as a valid locator.
WITH
requested_shots AS (
    SELECT s.id,s.updated_at,s.selected_video_asset_id FROM json_each(?2) proposed JOIN shots s ON s.id=proposed.value
    WHERE s.project_id=?1
),
active_items AS (
    SELECT i.id,i.task_id,i.status,i.updated_at,b.id AS batch_id,b.status AS batch_status,b.name AS title,
           COALESCE(b.status='READY' AND d.state='BLOCKED',0) AS start_blocked
    FROM production_batches b JOIN production_batch_items i ON i.batch_id=b.id
    LEFT JOIN production_deferred_starts d ON d.batch_id=b.id AND d.project_id=b.project_id
    WHERE b.project_id=?1 AND b.archived_at IS NULL AND b.history_hidden_at IS NULL
      AND b.status IN ('READY','RUNNING','PAUSED')
      AND i.status IN ('PENDING','DISPATCHING','DISPATCHED')
),
claims AS (
    SELECT i.id AS item_id,l.shot_id,l.stage
    FROM active_items i JOIN shot_generation_links l ON l.production_batch_item_id=i.id
    JOIN shots s ON s.id=l.shot_id AND s.project_id=?1
    UNION
    SELECT i.id,l.shot_id,l.stage FROM active_items i
    JOIN tasks t ON t.id=i.task_id AND t.project_id=?1
    JOIN shot_generation_links l ON l.task_id=t.id
    JOIN shots s ON s.id=l.shot_id AND s.project_id=?1
),
claim_counts AS (
    SELECT item_id, COUNT(*) AS owners, COUNT(CASE WHEN stage='video' THEN 1 END) AS video_owners
    FROM claims GROUP BY item_id
),
unlocated AS (
    SELECT COUNT(*) AS total FROM active_items i LEFT JOIN claim_counts c ON c.item_id=i.id
    WHERE c.item_id IS NULL AND NOT EXISTS (
        SELECT 1 FROM production_stages stage JOIN production_runs run ON run.id=stage.run_id
        WHERE stage.production_batch_id=i.batch_id AND run.project_id=?1 AND stage.ordinal=0
    )
),
active_candidates AS (
    SELECT c.shot_id,i.batch_id,i.title,i.status,i.batch_status,t.status AS task_status,i.task_id,
           i.updated_at,i.id,i.start_blocked,i.task_id IS NOT NULL AND t.id IS NULL AS task_wrong_scope,
           (counts.owners!=1) AS ambiguous,
           ROW_NUMBER() OVER(PARTITION BY c.shot_id ORDER BY i.updated_at DESC,i.id) AS ordinal,
           COUNT(*) OVER(PARTITION BY c.shot_id) AS active_count
    FROM claims c JOIN requested_shots s ON s.id=c.shot_id
    JOIN claim_counts counts ON counts.item_id=c.item_id
    JOIN active_items i ON i.id=c.item_id
    LEFT JOIN tasks t ON t.id=i.task_id AND t.project_id=?1
    WHERE c.stage='video'
),
latest_tasks AS (
    SELECT l.shot_id,t.id,t.status,t.finished_at,t.created_at,
           ROW_NUMBER() OVER (PARTITION BY l.shot_id ORDER BY l.created_at DESC,l.id DESC) AS ordinal
    FROM requested_shots s JOIN shot_generation_links l ON l.shot_id=s.id
    LEFT JOIN production_batch_items item ON item.id=l.production_batch_item_id
    LEFT JOIN production_batches batch ON batch.id=item.batch_id AND batch.project_id=?1
    JOIN tasks t ON t.id=COALESCE(l.task_id,CASE WHEN batch.id IS NOT NULL THEN item.task_id END)
          AND t.project_id=?1 AND t.hidden_at IS NULL
    WHERE l.stage='video'
), page_batches AS (
    SELECT DISTINCT batch_id FROM active_candidates WHERE ordinal=1 AND NOT ambiguous AND active_count=1
), batch_progress AS (
    SELECT i.batch_id,COUNT(*) AS total,
           SUM(i.status='SUCCEEDED') AS succeeded,SUM(i.status='FAILED') AS failed,
           SUM(i.status IN ('CANCELLED','SKIPPED')) AS cancelled
    FROM page_batches p JOIN production_batch_items i ON i.batch_id=p.batch_id
    WHERE NOT EXISTS (SELECT 1 FROM production_batch_items c WHERE c.batch_id=i.batch_id AND c.retry_of_item_id=i.id)
    GROUP BY i.batch_id
)
SELECT s.id AS shot_id,
       CASE WHEN a.ambiguous OR a.active_count>1 OR a.task_wrong_scope THEN NULL
            ELSE a.batch_id END AS batch_id,
       CASE WHEN a.ambiguous OR a.active_count>1 OR a.task_wrong_scope THEN NULL WHEN a.batch_id IS NOT NULL THEN a.task_id ELSE t.id END AS task_id,
       CASE WHEN a.ambiguous OR a.active_count>1 OR a.task_wrong_scope THEN 'UNKNOWN'
            WHEN a.batch_status='PAUSED' OR a.start_blocked THEN 'PAUSED'
            WHEN a.status IN ('PENDING','DISPATCHING') THEN 'QUEUED'
            WHEN a.batch_id IS NOT NULL AND a.task_status IS NULL THEN 'UNKNOWN'
            WHEN a.batch_id IS NOT NULL THEN a.task_status
            ELSE t.status END AS state,
       CASE WHEN a.ambiguous OR a.active_count>1 OR a.task_wrong_scope THEN 0 ELSE COALESCE(a.start_blocked,0) END AS start_blocked,
       s.updated_at||':'||COALESCE(s.selected_video_asset_id,'')||':'||COALESCE(t.id,'')||':'||COALESCE(t.finished_at,t.created_at,'') AS result_revision,
       COALESCE(a.title,'镜头运行') AS title,
       COALESCE(g.total,CASE WHEN t.id IS NOT NULL THEN 1 ELSE 0 END) AS progress_total,
       COALESCE(g.succeeded,t.status='SUCCEEDED',0) AS progress_succeeded,
       COALESCE(g.failed,t.status='FAILED',0) AS progress_failed,
       COALESCE(g.cancelled,t.status='CANCELLED',0) AS progress_cancelled,
       (SELECT total FROM unlocated) AS unlocated_active_count
FROM requested_shots s LEFT JOIN active_candidates a ON a.shot_id=s.id AND a.ordinal=1
LEFT JOIN latest_tasks t ON t.shot_id=s.id AND t.ordinal=1
LEFT JOIN batch_progress g ON g.batch_id=a.batch_id
ORDER BY s.id;

