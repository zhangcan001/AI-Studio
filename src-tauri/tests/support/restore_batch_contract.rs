use super::*;
use ai_studio_lib::application::{
    production_queue_service::{CreateDirectGenerationRequest, ExecutionType},
    project_backup_service::ProjectBackupService,
};
use ai_studio_lib::infrastructure::database::repositories::SqliteRunSummaryRepository;

async fn direct(
    queue: &ProductionQueueService,
    name: &str,
) -> ai_studio_lib::domain::ProductionBatchDetail {
    queue
        .create_direct_generation(CreateDirectGenerationRequest {
            project_id: PROJECT_ID.into(),
            name: name.into(),
            continue_on_failure: false,
            item: CreateProductionBatchItem {
                workflow_version_id: WORKFLOW_VERSION_ID.into(),
                recipe_id: RECIPE_ID.into(),
                values: BTreeMap::from([(
                    "prompt".into(),
                    GenerationInputValue::Text(name.into()),
                )]),
            },
            shot_id: None,
            stage: None,
            prompt_version_id: None,
            model_version_id: None,
            tool_instance_id: None,
            tool_version_id: None,
            execution_type: ExecutionType::Direct,
            submission_idempotency_key: Some(format!("before-restore-{name}")),
            parent_task_id: None,
            execution_input_sources: None,
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn direct_retry_preserves_original_inputs_and_one_new_identity() {
    let dir = project_database::ProjectDatabase::new("direct.db").await;
    let pool = &dir.pool;
    seed_database(pool, dir.path()).await;
    let comfy = Arc::new(ControlledComfy::new(ComfyBehavior::Offline));
    let services = build_services(pool, comfy.clone(), &dir.path().join("package"));
    let (facade, _) = run_facade(pool, services.queue.clone());
    let original = direct(&services.queue, "ordinary").await;
    let id = original.batch.id.as_str();
    sqlx::query("UPDATE production_batch_items SET status='FAILED',error_code='COMFY_TIMEOUT' WHERE batch_id=?")
        .bind(id).execute(pool).await.unwrap();
    sqlx::query("UPDATE production_batches SET status='COMPLETED' WHERE id=?")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
    let retry = RunRetryRequest {
        run_ref: RunRef {
            source: RunSource::QueueBatch,
            id: id.into(),
        },
        selected_item_ids: vec![original.items[0].id.as_str().into()],
    };
    let (a, b) = tokio::join!(
        facade.retry(PROJECT_ID, retry.clone()),
        facade.retry(PROJECT_ID, retry)
    );
    a.unwrap();
    b.unwrap();
    let batch = services.queue.get(PROJECT_ID, id).await.unwrap();
    assert_eq!(batch.items.len(), 2);
    assert_eq!(batch.batch.status, ProductionBatchStatus::Paused);
    assert_eq!(batch.items[0].values_json, original.items[0].values_json);
    let mut expected = original.items[0].values_json.clone();
    let new_key = format!("production-item:{}", batch.items[1].id.as_str());
    expected["__ai_studio_direct_generation_context"]["submissionIdempotencyKey"] = json!(new_key);
    assert_eq!(batch.items[1].values_json, expected);
    let keys:Vec<String> = sqlx::query_scalar("SELECT submission_idempotency_key FROM production_batch_items WHERE batch_id=? ORDER BY ordinal")
       .bind(id).fetch_all(pool).await.unwrap();
    assert_eq!(keys, vec!["before-restore-ordinary".to_owned(), new_key]);
    assert_eq!(comfy.submit_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn restored_queue_leaves_settle_before_listing_and_need_explicit_retry_then_start() {
    let dir = project_database::ProjectDatabase::new("restore.db").await;
    let pool = &dir.pool;
    let projects = dir.path().join("projects");
    let source = projects.join(PROJECT_ID);
    fs::create_dir_all(&source).unwrap();
    seed_database(pool, &source).await;
    let comfy = Arc::new(ControlledComfy::new(ComfyBehavior::Offline));
    let services = build_services(pool, comfy.clone(), &dir.path().join("package"));
    let (facade, _) = run_facade(pool, services.queue.clone());
    let summaries = SqliteRunSummaryRepository::new(pool.clone());
    let archives = ProjectBackupService::new(pool.clone(), projects, dir.path().join("cache"));

    // Freeze distinct lifecycle snapshots without submitting a real or mock prompt.
    for name in [
        "ready",
        "waiting",
        "running",
        "dispatching",
        "paused",
        "unknown",
        "done",
        "hidden",
    ] {
        let batch = direct(&services.queue, name).await;
        assert_eq!(batch.batch.status, ProductionBatchStatus::Ready);
    }
    sqlx::query("INSERT INTO tasks (id, project_id, workflow_id, workflow_version_id, recipe_id, status, created_at)
                 VALUES ('tsk_live_before_archive', ?, ?, ?, ?, 'RUNNING', ?)")
        .bind(PROJECT_ID).bind(WORKFLOW_ID).bind(WORKFLOW_VERSION_ID).bind(RECIPE_ID).bind(CREATED_AT)
        .execute(pool).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO production_deferred_starts(batch_id, project_id, requested_at, updated_at)
            SELECT id,project_id,created_at,updated_at FROM production_batches WHERE name='waiting';
         UPDATE production_batches SET status='RUNNING' WHERE name='running';
         UPDATE production_batches SET status='PAUSED' WHERE name IN ('paused','dispatching');
         UPDATE production_batch_items SET status='DISPATCHED',task_id='tsk_live_before_archive'
            WHERE batch_id=(SELECT id FROM production_batches WHERE name='running');
         UPDATE production_batch_items SET status='DISPATCHING',
            values_json=json_set(values_json,'$.__ai_studio_direct_generation_context.restoredPendingRetry',json('true'))
            WHERE batch_id=(SELECT id FROM production_batches WHERE name='dispatching');
         UPDATE production_batch_items SET execution_type=NULL
            WHERE batch_id=(SELECT id FROM production_batches WHERE name='unknown');
         UPDATE production_batches SET status='COMPLETED' WHERE name IN ('done','hidden');
         UPDATE production_batches SET archived_at=created_at,history_hidden_at=created_at WHERE name='hidden';
         UPDATE production_batch_items SET status='FAILED',error_code='ORIGINAL_FAILURE'
            WHERE batch_id IN (SELECT id FROM production_batches WHERE name IN ('done','hidden'));
         INSERT INTO production_batch_items
            (id,batch_id,ordinal,workflow_version_id,recipe_id,values_json,status,created_at,updated_at,retry_of_item_id)
            SELECT 'pbi_successful_retry',batch_id,1,workflow_version_id,recipe_id,'{}','SUCCEEDED',created_at,updated_at,id
            FROM production_batch_items WHERE batch_id=(SELECT id FROM production_batches WHERE name='done');"
    ).execute(pool).await.unwrap();

    let archive = dir.path().join("queue.aiarchive");
    let exported = archives.export(PROJECT_ID, archive.clone()).await.unwrap();
    assert_eq!(exported.active_tasks_excluded, 1);
    let preview = archives.inspect(archive).await.unwrap();
    let restored = archives.restore(&preview.inspection_id).await.unwrap().id;
    let page = facade
        .page(
            &summaries,
            RunPageRequest {
                project_id: restored.clone(),
                filter: RunListFilter::All,
                keyword: None,
                cursor: None,
                limit: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(page.items.len(), 7);
    let activity = facade.activity(&summaries, restored.clone()).await.unwrap();
    assert_eq!(activity.total, 0);
    assert!(activity.items.is_empty() && activity.primary_task_id.is_none());
    assert_eq!(comfy.submit_calls.load(Ordering::SeqCst), 0);
    for row in &page.items {
        assert_eq!(row.run_ref.source, RunSource::QueueBatch);
        assert!(row.live_task_id.is_none() && row.start_disposition.is_none());
        let view = facade.get(&restored, row.run_ref.clone()).await.unwrap();
        let batch = services
            .queue
            .get(&restored, &row.run_ref.id)
            .await
            .unwrap();
        assert_eq!(batch.batch.status, ProductionBatchStatus::Completed);
        assert_eq!(view.status, row.status);
        assert_eq!((view.progress.total, row.progress.total), (1, 1));
        assert!(!view
            .available_actions
            .iter()
            .any(|a| matches!(a.as_str(), "START" | "PAUSE" | "CANCEL")));
        if row.title == "done" {
            assert_eq!(row.status, "SUCCEEDED");
            assert_eq!(
                batch.items[0].error_code.as_deref(),
                Some("ORIGINAL_FAILURE")
            );
            assert_eq!(
                batch.items[1].retry_of_item_id.as_deref(),
                Some(batch.items[0].id.as_str())
            );
            continue;
        }
        assert_eq!(row.status, "FAILED");
        assert_eq!((view.progress.failed, row.progress.failed), (1, 1));
        assert!(row.error_summary.is_some() && view.error_summary.is_some());
        assert_eq!(
            batch.items[0].error_code.as_deref(),
            Some("RESTORED_INCOMPLETE_TASK")
        );
        assert!(batch.items[0].task_id.is_none());
        let can_retry = matches!(row.title.as_str(), "ready" | "waiting" | "paused");
        assert_eq!(
            view.available_actions.iter().any(|a| a == "RETRY"),
            can_retry,
            "{}",
            row.title
        );
        assert_eq!(
            view.recoverability.retry_item_ids.len(),
            usize::from(can_retry)
        );
        if !can_retry {
            assert!(services
                .queue
                .partial_resume(
                    &restored,
                    &row.run_ref.id,
                    &[batch.items[0].id.as_str().into()]
                )
                .await
                .is_err());
        }
    }
    let counts: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM tasks WHERE project_id=?1),
                (SELECT COUNT(*) FROM production_deferred_starts WHERE project_id=?1),
                (SELECT COUNT(*) FROM production_batches WHERE project_id=?1 AND archived_at IS NOT NULL AND history_hidden_at IS NOT NULL),
                (SELECT COUNT(*) FROM production_deferred_starts WHERE project_id=?2),
                (SELECT COUNT(*) FROM production_batches WHERE project_id=?2 AND status='RUNNING')"
    ).bind(&restored).bind(PROJECT_ID).fetch_one(pool).await.unwrap();
    assert_eq!(counts, (0, 0, 1, 1, 1));
    let ready = page.items.iter().find(|r| r.title == "ready").unwrap();
    let view = facade.get(&restored, ready.run_ref.clone()).await.unwrap();
    let retry = RunRetryRequest {
        run_ref: ready.run_ref.clone(),
        selected_item_ids: view.recoverability.retry_item_ids,
    };
    let prepared = facade.retry(&restored, retry.clone()).await.unwrap();
    facade.retry(&restored, retry).await.unwrap();
    assert!(prepared.available_actions.iter().any(|a| a == "START"));
    let batch = services
        .queue
        .get(&restored, &ready.run_ref.id)
        .await
        .unwrap();
    assert_eq!(batch.items.len(), 2);
    let ctx = "__ai_studio_direct_generation_context";
    assert_eq!(
        batch.items[0].values_json[ctx]["submissionIdempotencyKey"],
        "before-restore-ready"
    );
    assert_eq!(
        batch.items[1].values_json[ctx]["submissionIdempotencyKey"],
        format!("production-item:{}", batch.items[1].id.as_str())
    );
    assert!(batch.items[1].values_json[ctx]
        .get("restoredPendingRetry")
        .is_none());
    assert_eq!(
        batch.items[1].values_json["prompt"],
        batch.items[0].values_json["prompt"]
    );
    assert_eq!(batch.items[0].status, ProductionBatchItemStatus::Failed);
    assert_eq!(batch.items[1].status, ProductionBatchItemStatus::Pending);
    assert_eq!(
        batch.items[1].retry_of_item_id.as_deref(),
        Some(batch.items[0].id.as_str())
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM tasks WHERE project_id=?")
            .bind(&restored)
            .fetch_one(pool)
            .await
            .unwrap(),
        0
    );
    assert_eq!(comfy.submit_calls.load(Ordering::SeqCst), 0);

    // Only the separate START action may issue a first submission. Retire
    // the synthetic source's active work first; it was not changed by restore.
    sqlx::raw_sql(
        "UPDATE tasks SET status='FAILED' WHERE id='tsk_live_before_archive';
         UPDATE production_batch_items SET status='FAILED' WHERE project_id='prj_default' AND status IN ('DISPATCHED','DISPATCHING');
         UPDATE production_batches SET status='COMPLETED' WHERE project_id='prj_default' AND status='RUNNING';
         DELETE FROM production_deferred_starts WHERE project_id='prj_default';"
    ).execute(pool).await.unwrap();
    comfy.set_behavior(ComfyBehavior::Success);
    services
        .queue
        .start_for_test(&restored, &ready.run_ref.id)
        .await
        .unwrap();
    wait_for_batch_status(pool, &ready.run_ref.id, ProductionBatchStatus::Completed).await;
    let finished = facade.get(&restored, ready.run_ref.clone()).await.unwrap();
    assert_eq!(finished.status, "SUCCEEDED");
    assert_eq!(
        (finished.progress.total, finished.progress.succeeded),
        (1, 1)
    );
    assert_eq!(comfy.submit_calls.load(Ordering::SeqCst), 1);
    let task: (String, Option<String>) = sqlx::query_as(
        "SELECT submission_idempotency_key,parent_task_id FROM tasks WHERE project_id=?",
    )
    .bind(&restored)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(
        task,
        (
            format!("production-item:{}", batch.items[1].id.as_str()),
            None
        )
    );
}
