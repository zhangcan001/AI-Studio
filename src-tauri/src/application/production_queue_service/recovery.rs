//! Startup and deferred recovery use the queue service's existing state and lock.
use super::*;

impl ProductionQueueService {
    pub(super) async fn run_deferred_starts(
        self: Arc<Self>,
        admission: Arc<
            crate::application::production_start_admission_service::ProductionStartAdmissionService,
        >,
    ) {
        use crate::application::production_start_admission_service::ProductionStartAdmissionError;
        loop {
            let requests = match self.repository.list_deferred_starts().await {
                Ok(requests) => requests,
                Err(error) => {
                    tracing::error!(%error, "deferred start read failed");
                    sleep(Duration::from_secs(2)).await;
                    continue;
                }
            };
            let Some(next) = requests.first() else {
                self.deferred_start_notify.notified().await;
                continue;
            };
            let batch_id = match ProductionBatchId::parse(next.batch_id.clone()) {
                Ok(id) => id,
                Err(error) => {
                    tracing::error!(%error, batch_id = %next.batch_id, "invalid deferred batch id");
                    sleep(Duration::from_secs(2)).await;
                    continue;
                }
            };
            match admission.start_deferred(next).await {
                Ok(()) => {
                    // Start either committed or the owner's request is no longer runnable.
                }
                Err(ProductionStartAdmissionError::Queue(ProductionQueueError::Busy(_))) => {
                    // Do not spin while another task occupies the queue.
                }
                Err(error) => {
                    // A stale preflight failure must not block a paused or replaced intent.
                    let _admission = self.acquire_runtime_configuration_admission().await;
                    match self.deferred_start_is_next(next).await {
                        Ok(true) => {}
                        Ok(false) => continue,
                        Err(store_error) => {
                            tracing::error!(%store_error, "deferred start could not be rechecked");
                            continue;
                        }
                    }
                    tracing::warn!(%error, batch_id = %next.batch_id, "deferred start blocked by actual admission failure");
                    if let Err(store_error) = self
                        .repository
                        .block_deferred_start(
                            &next.project_id,
                            &batch_id,
                            &error.to_string(),
                            self.clock.now(),
                        )
                        .await
                    {
                        tracing::error!(%store_error, "deferred start failure recording failed");
                    }
                }
            }
            // Poll only while there are outstanding requests. The worker also
            // receives a prompt wakeup on completion of an active runner.
            tokio::select! {
                _ = self.deferred_start_notify.notified() => {},
                _ = sleep(Duration::from_millis(500)) => {},
            }
        }
    }
}

impl ProductionQueueService {
    pub fn startup_task_report(&self) -> StartupTaskRecovery {
        self.startup_task_report
            .lock()
            .expect("startup task report")
            .clone()
    }

    pub async fn ensure_startup_recovery(
        self: &Arc<Self>,
        admission: Arc<
            crate::application::production_start_admission_service::ProductionStartAdmissionService,
        >,
    ) -> Result<RecoveryReport, ProductionQueueError> {
        self.startup_recovery
            .get_or_try_init(|| async {
                let set_report = |report| {
                    *self
                        .startup_task_report
                        .lock()
                        .expect("startup task report") = report;
                };
                set_report(StartupTaskRecovery::Running);
                // Recover Tasks before their queue items so persisted terminal
                // evidence is authoritative. Manual sync joins this same attempt
                // if it arrives before the one-time startup step finishes.
                let report = match self.task_recovery_service.reconcile_active().await {
                    Ok(report) => report,
                    Err(error) => {
                        set_report(StartupTaskRecovery::Failed { report: None });
                        return Err(ProductionQueueError::InvalidState(error.to_string()));
                    }
                };
                match self.recover_startup_queue().await {
                    Ok(true) => {}
                    Ok(false) => {
                        set_report(StartupTaskRecovery::Failed {
                            report: Some(report),
                        });
                        return Err(ProductionQueueError::InvalidState(
                            "startup recovery requires all live queue runners to finish".to_owned(),
                        ));
                    }
                    Err(error) => {
                        set_report(StartupTaskRecovery::Failed {
                            report: Some(report),
                        });
                        return Err(error);
                    }
                }
                tokio::spawn(Arc::clone(self).run_deferred_starts(admission));
                set_report(StartupTaskRecovery::Complete {
                    report: report.clone(),
                });
                Ok(report)
            })
            .await
            .cloned()
    }

    pub fn startup_recovery_complete(&self) -> bool {
        self.startup_recovery.get().is_some()
    }

    pub async fn recover_and_resume(self: &Arc<Self>) -> Result<(), ProductionQueueError> {
        if !self.recover_startup_queue().await? {
            // The live runner owns its queue item; sync the Task and let the
            // runner observe the outcome through its normal polling path.
            self.task_recovery_service
                .reconcile_active()
                .await
                .map_err(|error| ProductionQueueError::InvalidState(error.to_string()))?;
        }
        Ok(())
    }

    /// Returns false if a live runner owns the queue and startup repair is deferred.
    pub(super) async fn recover_startup_queue(
        self: &Arc<Self>,
    ) -> Result<bool, ProductionQueueError> {
        let _admission = Arc::clone(&self.admission_gate).lock_owned().await;
        // A failed startup recovery may be retried after the user has started a
        // queue manually. A live runner can own a dispatch without a Task yet.
        if !self
            .running_batches
            .lock()
            .expect("production queue runner registry mutex poisoned")
            .is_empty()
        {
            return Ok(false);
        }
        let uncertain = self
            .repository
            .recover_uncertain_dispatches(self.clock.now())
            .await?;
        for batch_id in uncertain {
            tracing::warn!(batch_id = %batch_id.as_str(), "production batch paused after uncertain dispatch recovery");
        }
        let mut active = self.repository.list_active_items().await?;
        for record in &active {
            if record.item.status != ProductionBatchItemStatus::Dispatched {
                continue;
            }
            let Some(task_id) = record.item.task_id.as_deref() else {
                continue;
            };
            let task_id = TaskId::parse(task_id.to_owned())
                .map_err(|error| ProductionQueueError::InvalidState(error.to_string()))?;
            let Some(task) = self.task_repository.find_by_id(&task_id).await? else {
                continue;
            };
            let terminal = match task.status {
                TaskStatus::Succeeded => Some((ProductionBatchItemStatus::Succeeded, None, None)),
                TaskStatus::Failed => Some((
                    ProductionBatchItemStatus::Failed,
                    normalize_queue_failure_code(
                        task.error.as_ref().map(|error| error.code.as_str()),
                        task.error.as_ref().map(|error| error.message.as_str()),
                    ),
                    task.error.as_ref().map(|error| error.message.as_str()),
                )),
                TaskStatus::Cancelled => Some((ProductionBatchItemStatus::Cancelled, None, None)),
                _ => None,
            };
            if let Some((status, code, message)) = terminal {
                // A batch that is already paused only drains its in-flight
                // item; the item outcome must not re-pause it, so it can
                // complete once every item is terminal.
                let pause_batch = record.batch.status != ProductionBatchStatus::Paused
                    && should_pause_after_terminal(status, code, record.batch.continue_on_failure);
                self.repository
                    .finish_item_and_settle_batch(
                        &record.batch.project_id,
                        &record.batch.id,
                        TerminalItemTransition {
                            item_id: &record.item.id,
                            status,
                            error_code: code,
                            error_message: message,
                        },
                        pause_batch,
                        self.clock.now(),
                    )
                    .await?;
            }
        }
        active = self.repository.list_active_items().await?;
        {
            let mut recovery_tasks = self
                .recovery_tasks
                .lock()
                .expect("production recovery task registry mutex poisoned");
            for record in &active {
                if let Some(task_id) = &record.item.task_id {
                    recovery_tasks.insert(task_id.clone());
                }
            }
        }
        let running = self.repository.list_running().await?;
        let selection = select_recovery(&running, &active);

        for batch in &running {
            if selection.primary_batch_id.as_deref() != Some(batch.id.as_str()) {
                self.repository
                    .set_batch_status(
                        &batch.project_id,
                        &batch.id,
                        ProductionBatchStatus::Paused,
                        self.clock.now(),
                    )
                    .await?;
            }
        }

        if selection.conflict {
            tracing::warn!(
                code = "PRODUCTION_ADMISSION_RECOVERY_CONFLICT",
                active_items = active.len(),
                "multiple active production tasks found; all queue dispatch is paused"
            );
            let mut observed = HashSet::new();
            for record in active {
                if observed.insert(record.batch.id.as_str().to_owned()) {
                    self.spawn_if_needed(record.batch.project_id, record.batch.id);
                }
            }
        } else if let Some(primary_id) = selection.primary_batch_id {
            let primary = active
                .iter()
                .map(|record| &record.batch)
                .chain(running.iter())
                .find(|batch| batch.id.as_str() == primary_id);
            if let Some(primary) = primary {
                self.spawn_if_needed(primary.project_id.clone(), primary.id.clone());
            }
        }
        Ok(true)
    }
}
