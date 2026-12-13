//! Case 9: actual query work, not repository invocation counts or timing limits.
use super::*;
use ai_studio_lib::application::{
    generation_input_preparer::GenerationInputValue,
    product::run_facade::*,
    production_queue_service::{CreateProductionBatchItem, CreateProductionBatchRequest},
};
use ai_studio_lib::domain::Task;
use std::collections::BTreeMap;
use tracing_subscriber::layer::SubscriberExt;
#[path = "phase12_query_counter.rs"]
mod query_counter;

#[tokio::test]
async fn phase12_case9_parent_queries_bounded_and_projection_preserved() {
    let counter = query_counter::Counter::default();
    tracing::subscriber::set_global_default(tracing_subscriber::registry().with(counter.clone()))
        .unwrap();
    let dir = project_database::ProjectDatabase::new("query-work.db").await;
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(dir.database_path())
                .thread_name(|_| "phase12-query-worker".into()),
        )
        .await
        .unwrap();
    seed_database(&pool, dir.path()).await;
    let (facade, queue) = phase12_read_facade(&pool, dir.path());
    let repo = SqliteTaskRepository::new(pool.clone());
    let mut first = None;
    let mut archived = None;
    let mut counts = Vec::new();
    for n in 0..55 {
        let task = Task::new(
            PROJECT_ID,
            WORKFLOW_ID,
            WORKFLOW_VERSION_ID,
            RECIPE_ID,
            Utc::now() + chrono::Duration::days(if n == 0 { 100 } else { 0 }),
        );
        repo.create(&task, &task.created_event()).await.unwrap();
        if n == 0 {
            first = Some(task.id.as_str().to_owned());
        }
        if n == 4 {
            for i in 0..3 {
                let batch = queue
                    .create(CreateProductionBatchRequest {
                        project_id: PROJECT_ID.into(),
                        name: format!("Parent read fixture {i}"),
                        continue_on_failure: true,
                        items: vec![CreateProductionBatchItem {
                            workflow_version_id: WORKFLOW_VERSION_ID.into(),
                            recipe_id: RECIPE_ID.into(),
                            values: BTreeMap::from([(
                                "prompt".into(),
                                GenerationInputValue::Text("fixture".into()),
                            )]),
                        }],
                    })
                    .await
                    .unwrap();
                if i == 2 {
                    archived = Some((batch.batch.id.clone(), batch.items[0].id.clone()));
                    // Archived parents remain discoverable; no executor is started.
                    sqlx::query("UPDATE production_batch_items SET task_id=? WHERE id=?")
                        .bind(first.as_ref().unwrap())
                        .bind(batch.items[0].id.as_str())
                        .execute(&pool)
                        .await
                        .unwrap();
                    sqlx::query("UPDATE production_batches SET archived_at=? WHERE id=?")
                        .bind(Utc::now().to_rfc3339())
                        .bind(batch.batch.id.as_str())
                        .execute(&pool)
                        .await
                        .unwrap();
                }
            }
        }
        if n == 4 || n == 54 {
            counter.begin();
            let page = facade
                .list(PROJECT_ID, RunListFilter::All, None)
                .await
                .unwrap();
            let measured = counter.end();
            assert!(
                measured["totalSql"].as_u64().unwrap() > 0,
                "no false zero capture"
            );
            counts.push(measured["categories"]["QUEUE"].as_u64().unwrap());
            for item in &page.items {
                let live = facade.get(PROJECT_ID, item.run_ref.clone()).await.unwrap();
                assert_eq!(
                    serde_json::to_value(item).unwrap(),
                    serde_json::to_value(live).unwrap(),
                    "list read reuse preserves live projection"
                );
            }
            let parent = page
                .items
                .iter()
                .find(|run| run.run_ref.id == *first.as_ref().unwrap())
                .unwrap();
            assert!(
                parent.preferred_parent.is_some(),
                "archived parent is retained"
            );
            assert!(facade
                .get("prj_other", parent.run_ref.clone())
                .await
                .is_err());
        }
    }
    assert_eq!(
        counts[0], counts[1],
        "queue parent lookup work must not scale with standalone tasks"
    );
    for (previous_count, target_count) in [(2, 10), (10, 100), (100, 1_000)] {
        for i in previous_count..target_count {
            queue
                .create(CreateProductionBatchRequest {
                    project_id: PROJECT_ID.into(),
                    name: format!("synthetic batch {i}"),
                    continue_on_failure: true,
                    items: vec![CreateProductionBatchItem {
                        workflow_version_id: WORKFLOW_VERSION_ID.into(),
                        recipe_id: RECIPE_ID.into(),
                        values: BTreeMap::from([(
                            "prompt".into(),
                            GenerationInputValue::Text("synthetic".into()),
                        )]),
                    }],
                })
                .await
                .unwrap();
        }
        counter.begin();
        let started = std::time::Instant::now();
        let list = facade
            .list(PROJECT_ID, RunListFilter::All, None)
            .await
            .unwrap();
        let elapsed = started.elapsed();
        let measured = counter.end();
        let queue_sql = measured["categories"]["QUEUE"].as_u64().unwrap();
        let batch_count = list
            .items
            .iter()
            .filter(|r| r.run_ref.source == RunSource::QueueBatch)
            .count();
        println!(
            "RUN_LIST batches={batch_count} queue_sql={queue_sql} total_sql={} elapsed_ms={:.1}",
            measured["totalSql"],
            elapsed.as_secs_f64() * 1000.0
        );
        assert_eq!(batch_count, target_count);
        assert!(
            queue_sql <= 8,
            "queue list and parent lookups must be set-based: {queue_sql}"
        );
    }
    let (batch_id, item_id) = archived.unwrap();
    let child = first.unwrap();
    sqlx::query("UPDATE production_batches SET status='COMPLETED' WHERE id=?")
        .bind(batch_id.as_str())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE production_batch_items SET status='CANCELLED' WHERE id=?")
        .bind(item_id.as_str())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE tasks SET status='CANCELLED', finished_at=created_at WHERE id=?")
        .bind(&child)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO production_item_reviews
         (id, project_id, production_batch_id, production_batch_item_id, task_id,
          review_status, review_note, version, lineage_key, created_at, updated_at)
         VALUES ('history-review', ?, ?, ?, ?, 'REJECTED', 'must survive', 1, 'fixture', '0', '0')",
    )
    .bind(PROJECT_ID)
    .bind(batch_id.as_str())
    .bind(item_id.as_str())
    .bind(&child)
    .execute(&pool)
    .await
    .unwrap();
    use ai_studio_lib::application::ports::production_queue_repository::{
        BatchDeletePolicy, ProductionQueueRepository,
    };
    let queues =
        ai_studio_lib::infrastructure::database::repositories::SqliteProductionQueueRepository::new(
            pool.clone(),
        );
    let detail = queues
        .find_detail(PROJECT_ID, &batch_id)
        .await
        .unwrap()
        .unwrap();
    assert!(queues
        .delete_batch(&detail, BatchDeletePolicy::HideTerminalHistory)
        .await
        .unwrap());
    let (reopened, _) = phase12_read_facade(&pool, dir.path());
    let list = reopened
        .list(PROJECT_ID, RunListFilter::All, None)
        .await
        .unwrap();
    assert!(!list
        .items
        .iter()
        .any(|r| r.run_ref.id == child || r.run_ref.id == batch_id.as_str()));
    let note: String = sqlx::query_scalar(
        "SELECT review_note FROM production_item_reviews WHERE id='history-review'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(note, "must survive");
    assert_eq!(
        queues
            .find_detail(PROJECT_ID, &batch_id)
            .await
            .unwrap()
            .unwrap()
            .items
            .len(),
        1
    );
    queues
        .set_archived_at(PROJECT_ID, &batch_id, None, Utc::now())
        .await
        .unwrap();
    assert!(reopened
        .list(PROJECT_ID, RunListFilter::All, None)
        .await
        .unwrap()
        .items
        .iter()
        .any(|r| r.run_ref.id == batch_id.as_str()));
    drop(reopened);
    drop(queues);
    pool.close().await;
    drop(facade);
    drop(queue);
    drop(repo);
    drop(pool);
    dir.close().await;
}

#[tokio::test]
async fn refactor_r05_same_audit_shape_old_list_vs_narrow_projection() {
    use ai_studio_lib::infrastructure::database::repositories::SqliteRunSummaryRepository;
    let dir = project_database::ProjectDatabase::new("refactor-audit-shape.db").await;
    let pool = dir.pool.clone();
    seed_database(&pool, dir.path()).await;
    let (facade, _) = phase12_read_facade(&pool, dir.path());
    let summary = SqliteRunSummaryRepository::new(pool.clone());
    let json = serde_json::json!({"prompt":{"type":"text","value":"x".repeat(2008)}}).to_string();
    assert_eq!(json.len(), 2045);
    let mut previous = 0;
    for total in [50_i64, 500, 2000] {
        sqlx::query("WITH RECURSIVE n(i) AS (VALUES (?1+1) UNION ALL SELECT i+1 FROM n WHERE i<?2) INSERT INTO production_batches(id,project_id,name,status,created_at,updated_at) SELECT printf('pbt_%032x',i),?3,'synthetic','COMPLETED',?4,?4 FROM n")
            .bind(previous).bind(total).bind(PROJECT_ID).bind(CREATED_AT).execute(&pool).await.unwrap();
        sqlx::query("WITH RECURSIVE n(i) AS (VALUES (?1*10) UNION ALL SELECT i+1 FROM n WHERE i+1<?2*10) INSERT INTO production_batch_items(id,batch_id,ordinal,workflow_version_id,recipe_id,values_json,status,created_at,updated_at,project_id) SELECT printf('pbi_%032x',i),printf('pbt_%032x',i/10+1),i%10,?3,?4,?5,'SUCCEEDED',?6,?6,?7 FROM n")
            .bind(previous).bind(total).bind(WORKFLOW_VERSION_ID).bind(RECIPE_ID).bind(&json)
            .bind(CREATED_AT).bind(PROJECT_ID).execute(&pool).await.unwrap();
        for filter in [RunListFilter::All, RunListFilter::Failed] {
            let mut original_times = Vec::new();
            let mut narrow_times = Vec::new();
            for run in 0..6 {
                let t = std::time::Instant::now();
                let original = facade.list(PROJECT_ID, filter, None).await.unwrap();
                if run > 0 {
                    original_times.push(t.elapsed().as_secs_f64() * 1000.0);
                }
                let t = std::time::Instant::now();
                let narrow = facade
                    .page(
                        &summary,
                        RunPageRequest {
                            project_id: PROJECT_ID.into(),
                            filter,
                            cursor: None,
                            keyword: None,
                            limit: None,
                        },
                    )
                    .await
                    .unwrap();
                if run > 0 {
                    narrow_times.push(t.elapsed().as_secs_f64() * 1000.0);
                }
                assert_eq!(
                    original
                        .items
                        .iter()
                        .take(30)
                        .map(|row| (&row.run_ref, row.status.as_str(), row.results_summary.len()))
                        .collect::<Vec<_>>(),
                    narrow
                        .items
                        .iter()
                        .map(|row| (&row.run_ref, row.status, row.result_count))
                        .collect::<Vec<_>>()
                );
            }
            original_times.sort_by(f64::total_cmp);
            narrow_times.sort_by(f64::total_cmp);
            println!("{total} batches {filter:?}: legacy median {:.2} ms, projected median {:.2} ms (SQLite + Rust, 1 warmup + 5 samples, {} legacy input bytes)",
                original_times[2],narrow_times[2],json.len()*total as usize*10);
        }
        previous = total;
    }
}
