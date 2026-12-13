//! Single production queue executor and item terminalization. Receives the owner's existing state.
use super::*;

impl ProductionQueueService {
    pub(super) fn spawn_if_needed(
        self: &Arc<Self>,
        project_id: String,
        batch_id: ProductionBatchId,
    ) {
        let key = batch_id.as_str().to_owned();
        {
            let mut running = self
                .running_batches
                .lock()
                .expect("production queue runner registry mutex poisoned");
            if !running.insert(key.clone()) {
                return;
            }
        }
        let service = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                let outcome = service.run_loop(&project_id, &batch_id).await;
                // Start/resume commits and worker retirement share this short
                // gate. Either the current worker observes a committed resume,
                // or it unregisters before Start can decide to spawn a successor.
                let _admission = Arc::clone(&service.admission_gate).lock_owned().await;
                let retirement_error = match outcome {
                    Err(error) => Some(error),
                    Ok(()) => match service.repository.find_detail(&project_id, &batch_id).await {
                        Ok(Some(latest))
                            if latest.batch.status == ProductionBatchStatus::Running
                                && latest.items.iter().any(|item| !item.status.is_terminal()) =>
                        {
                            continue;
                        }
                        Ok(_) => None,
                        Err(error) => Some(ProductionQueueError::Repository(error)),
                    },
                };
                if let Some(error) = retirement_error {
                    tracing::error!(batch_id = %batch_id.as_str(), error_type = std::any::type_name_of_val(&error), "production queue runner failed");
                    let _ = service
                        .repository
                        .set_batch_status(
                            &project_id,
                            &batch_id,
                            ProductionBatchStatus::Paused,
                            service.clock.now(),
                        )
                        .await;
                }
                service
                    .running_batches
                    .lock()
                    .expect("production queue runner registry mutex poisoned")
                    .remove(&key);
                service.deferred_start_notify.notify_one();
                return;
            }
        });
    }

    pub(super) async fn run_loop(
        &self,
        project_id: &str,
        batch_id: &ProductionBatchId,
    ) -> Result<(), ProductionQueueError> {
        loop {
            let detail = self
                .repository
                .find_detail(project_id, batch_id)
                .await?
                .ok_or_else(|| ProductionQueueError::NotFound(batch_id.as_str().to_owned()))?;
            if !matches!(
                detail.batch.status,
                ProductionBatchStatus::Running | ProductionBatchStatus::Paused
            ) {
                return Ok(());
            }

            if let Some(active) = detail
                .items
                .iter()
                .find(|item| item.status == ProductionBatchItemStatus::Dispatched)
            {
                let Some(task_id) = active.task_id.as_deref() else {
                    self.repository
                        .set_batch_status(
                            project_id,
                            batch_id,
                            ProductionBatchStatus::Paused,
                            self.clock.now(),
                        )
                        .await?;
                    return Err(ProductionQueueError::InvalidState(
                        "dispatched production item has no task id".to_owned(),
                    ));
                };
                let task_id = TaskId::parse(task_id.to_owned())
                    .map_err(|error| ProductionQueueError::InvalidState(error.to_string()))?;
                let task = self.task_repository.find_by_id(&task_id).await?;
                let Some(task) = task else {
                    self.repository
                        .set_batch_status(
                            project_id,
                            batch_id,
                            ProductionBatchStatus::Paused,
                            self.clock.now(),
                        )
                        .await?;
                    return Err(ProductionQueueError::InvalidState(
                        "production item references a missing task".to_owned(),
                    ));
                };
                let terminal = match task.status {
                    TaskStatus::Succeeded => {
                        Some((ProductionBatchItemStatus::Succeeded, None, None))
                    }
                    TaskStatus::Failed => Some((
                        ProductionBatchItemStatus::Failed,
                        normalize_queue_failure_code(
                            task.error.as_ref().map(|error| error.code.as_str()),
                            task.error.as_ref().map(|error| error.message.as_str()),
                        ),
                        task.error.as_ref().map(|error| error.message.as_str()),
                    )),
                    TaskStatus::Cancelled => {
                        Some((ProductionBatchItemStatus::Cancelled, None, None))
                    }
                    _ => None,
                };
                if let Some((status, code, message)) = terminal {
                    let already_paused = detail.batch.status == ProductionBatchStatus::Paused;
                    let prefs = self
                        .auto_free_vram
                        .get()
                        .map(|(_, get)| get())
                        .unwrap_or_default();
                    let retry_depth = retry_chain_depth(&detail.items, active.id.as_str());
                    let retry_candidate = status == ProductionBatchItemStatus::Failed
                        && !already_paused
                        && retry_depth < usize::from(prefs.transient_retry_limit)
                        && is_transient_queue_failure(
                            task.error.as_ref().map(|e| e.code.as_str()),
                            message,
                        )
                        && self
                            .retry_admission
                            .get()
                            .and_then(|a| a.upgrade())
                            .is_some();
                    let pause_batch = !already_paused
                        && (retry_candidate
                            || should_pause_after_terminal(
                                status,
                                code,
                                detail.batch.continue_on_failure,
                            ));
                    self.finish_item_and_settle_batch(
                        &detail,
                        TerminalItemTransition {
                            item_id: &active.id,
                            status,
                            error_code: code,
                            error_message: message,
                        },
                        pause_batch,
                    )
                    .await?;
                    self.recovery_tasks
                        .lock()
                        .expect("production recovery task registry mutex poisoned")
                        .remove(task_id.as_str());
                    let has_pending_sibling = detail
                        .items
                        .iter()
                        .any(|item| item.status == ProductionBatchItemStatus::Pending);
                    if prefs.auto_free_vram_between_items
                        && (retry_candidate
                            || (!already_paused && !pause_batch && has_pending_sibling))
                    {
                        if let Some((memory, _)) = self.auto_free_vram.get() {
                            let phase = if retry_candidate {
                                ProductionBatchStatus::Paused
                            } else {
                                ProductionBatchStatus::Running
                            };
                            if let Err(reason) = self
                                .release_comfy_memory_checked(
                                    memory,
                                    Some((project_id, batch_id, &active.id, phase)),
                                )
                                .await
                            {
                                tracing::debug!(batch_id = %batch_id.as_str(), item_id = %active.id.as_str(), %reason, "automatic memory release skipped");
                            }
                        }
                    }
                    let mut auto_retried = false;
                    if retry_candidate {
                        let expected = self.get(project_id, batch_id.as_str()).await?;
                        if expected.batch.status == ProductionBatchStatus::Paused
                            && expected.batch.archived_at.is_none()
                        {
                            sleep(Duration::from_secs(3)).await;
                            let prepared = {
                                let _admission =
                                    Arc::clone(&self.admission_gate).lock_owned().await;
                                let current = self.get(project_id, batch_id.as_str()).await?;
                                if current != expected
                                    || retry_depth
                                        >= usize::from(
                                            self.auto_free_vram
                                                .get()
                                                .map(|(_, get)| get().transient_retry_limit)
                                                .unwrap_or(0),
                                        )
                                {
                                    false
                                } else {
                                    self.requeue_item_admitted(
                                        project_id,
                                        batch_id.as_str(),
                                        active.id.as_str(),
                                        false,
                                    )
                                    .await
                                    .is_ok()
                                }
                            };
                            if prepared {
                                if let Some(admission) =
                                    self.retry_admission.get().and_then(|a| a.upgrade())
                                {
                                    match admission.start_retry(project_id, batch_id.as_str()).await
                                    {
                                        Ok(()) => auto_retried = true,
                                        Err(reason) => {
                                            tracing::warn!(%reason, "automatic retry blocked by runtime admission")
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if already_paused || (pause_batch && !auto_retried) {
                        return Ok(());
                    }
                    continue;
                }
                let needs_recovery_observation = self
                    .recovery_tasks
                    .lock()
                    .expect("production recovery task registry mutex poisoned")
                    .contains(task_id.as_str());
                // A same-process stream failure drops the generation guard.
                // Observe its existing prompt just like a restarted execution;
                // never dispatch another item until this one is terminal.
                if needs_recovery_observation
                    || !self.generation_service.has_live_execution(&task_id)
                {
                    sleep(Duration::from_secs(2)).await;
                    if let Err(error) = self
                        .task_recovery_service
                        .reconcile_task(&task_id, false)
                        .await
                    {
                        tracing::warn!(
                            task_id = %task_id.as_str(),
                            error_type = std::any::type_name_of_val(&error),
                            "production restart task observation was deferred"
                        );
                    }
                    continue;
                }
                sleep(Duration::from_millis(750)).await;
                continue;
            }

            if detail.batch.status == ProductionBatchStatus::Paused {
                return Ok(());
            }

            if detail
                .items
                .iter()
                .any(|item| item.status == ProductionBatchItemStatus::Dispatching)
            {
                self.repository
                    .set_batch_status(
                        project_id,
                        batch_id,
                        ProductionBatchStatus::Paused,
                        self.clock.now(),
                    )
                    .await?;
                return Err(ProductionQueueError::InvalidState(
                    "production batch contains an unresolved dispatching item".to_owned(),
                ));
            }

            if let Some(next) = detail
                .items
                .iter()
                .find(|item| item.status == ProductionBatchItemStatus::Pending)
            {
                // Do not rewrite the historical pending item or create a Task.
                // Existing runner retirement pauses the batch on a denial; any
                // already-dispatched task was drained above without cancellation.
                self.ensure_new_generation_allowed(&next.workflow_version_id, &next.recipe_id)
                    .await?;
                let acquired = {
                    // The same marker excludes release, but never hold the
                    // pause/cancel admission mutex during a repository write.
                    // SQLite checks the batch is still RUNNING in this write.
                    let _release_interlock = self.memory_release.lock().await;
                    self.repository
                        .set_item_dispatching(&next.id, self.clock.now())
                        .await?
                };
                if !acquired {
                    continue;
                }
                let prepared = match direct_generation_context_from_json(&next.values_json) {
                    Ok(direct_context) => match self
                        .prepare_queue_values(
                            &detail.batch.project_id,
                            &next.workflow_version_id,
                            &next.recipe_id,
                            &next.values_json,
                        )
                        .await
                    {
                        Ok(values) => Ok((direct_context, values)),
                        Err(error) => Err(error),
                    },
                    Err(error) => Err(ProductionQueueError::InvalidInput(error)),
                };
                let (direct_context, values) = match prepared {
                    Ok(prepared) => prepared,
                    Err(error) => {
                        let message = error.to_string();
                        let pause_batch = should_pause_after_terminal(
                            ProductionBatchItemStatus::Failed,
                            Some("QUEUE_VALUES_INVALID"),
                            detail.batch.continue_on_failure,
                        );
                        self.finish_item_and_settle_batch(
                            &detail,
                            TerminalItemTransition {
                                item_id: &next.id,
                                status: ProductionBatchItemStatus::Failed,
                                error_code: Some("QUEUE_VALUES_INVALID"),
                                error_message: Some(&message),
                            },
                            pause_batch,
                        )
                        .await?;
                        if pause_batch {
                            return Ok(());
                        }
                        continue;
                    }
                };
                let reference_manifest = match self
                    .prepare_reference_manifest(&next.workflow_version_id, &next.recipe_id, &values)
                    .await
                {
                    Ok(manifest) => manifest,
                    Err(error) => {
                        let message = error.to_string();
                        let pause_batch = should_pause_after_terminal(
                            ProductionBatchItemStatus::Failed,
                            Some("QUEUE_VALUES_INVALID"),
                            detail.batch.continue_on_failure,
                        );
                        self.finish_item_and_settle_batch(
                            &detail,
                            TerminalItemTransition {
                                item_id: &next.id,
                                status: ProductionBatchItemStatus::Failed,
                                error_code: Some("QUEUE_VALUES_INVALID"),
                                error_message: Some(&message),
                            },
                            pause_batch,
                        )
                        .await?;
                        if pause_batch {
                            return Ok(());
                        }
                        continue;
                    }
                };
                // Identity resolution is still pre-submit work. A bad lineage
                // must settle the claimed item, never strand DISPATCHING and
                // retain global admission after the worker exits.
                let identities = async {
                    let queue = self.retry_identity(&detail, next).await?;
                    let direct = self
                        .direct_retry_identity(project_id, direct_context.as_ref())
                        .await?;
                    Ok::<_, ProductionQueueError>((queue, direct))
                }
                .await;
                let (
                    (queue_attempt, queue_parent_task_id),
                    (direct_attempt, direct_parent_task_id),
                ) = match identities {
                    Ok(identities) => identities,
                    Err(error) => {
                        self.finish_item_and_settle_batch(
                            &detail,
                            TerminalItemTransition {
                                item_id: &next.id,
                                status: ProductionBatchItemStatus::Failed,
                                error_code: Some("QUEUE_RETRY_IDENTITY_INVALID"),
                                error_message: Some(&error.to_string()),
                            },
                            true,
                        )
                        .await?;
                        return Ok(());
                    }
                };
                let (submission_attempt, parent_task_id) = if queue_parent_task_id.is_some() {
                    (queue_attempt, queue_parent_task_id)
                } else {
                    (direct_attempt, direct_parent_task_id)
                };
                let submission_idempotency_key = if next.retry_of_item_id.is_none() {
                    direct_context
                        .as_ref()
                        .and_then(|context| context.submission_idempotency_key.clone())
                        .unwrap_or_else(|| format!("production-item:{}", next.id.as_str()))
                } else {
                    format!("production-item:{}", next.id.as_str())
                };
                let item_id = next.id.as_str().to_owned();
                let shot_batch_repository = Arc::clone(&self.shot_batch_repository);
                let queue_repository = Arc::clone(&self.repository);
                let clock = Arc::clone(&self.clock);
                let task = match self
                    .generation_service
                    .start_generation_with_task_hook(
                        CreateGenerationRequest {
                            project_id: project_id.to_owned(),
                            workflow_version_id: next.workflow_version_id.clone(),
                            recipe_id: next.recipe_id.clone(),
                            model_version_id: direct_context
                                .as_ref()
                                .and_then(|context| context.model_version_id.clone()),
                            prompt_version_id: direct_context
                                .as_ref()
                                .and_then(|context| context.prompt_version_id.clone()),
                            tool_instance_id: direct_context
                                .as_ref()
                                .and_then(|context| context.tool_instance_id.clone()),
                            tool_version_id: direct_context
                                .as_ref()
                                .and_then(|context| context.tool_version_id.clone()),
                            values,
                            reference_manifest,
                            submission_idempotency_key: Some(submission_idempotency_key),
                            submission_attempt,
                            parent_task_id,
                        },
                        move |task| {
                            let item_id = item_id.clone();
                            let shot_batch_repository = Arc::clone(&shot_batch_repository);
                            let queue_repository = Arc::clone(&queue_repository);
                            let clock = Arc::clone(&clock);
                            let task_id = task.id.as_str().to_owned();
                            async move {
                                if shot_batch_repository
                                    .bind_shot_item_task(&item_id, &task_id, clock.now())
                                    .await?
                                {
                                    return Ok(());
                                }
                                if queue_repository
                                    .link_item_task(
                                        &ProductionBatchItemId::parse(item_id.clone()).map_err(
                                            |error| RepositoryError::integrity(error.to_string()),
                                        )?,
                                        &task_id,
                                        clock.now(),
                                    )
                                    .await?
                                {
                                    Ok(())
                                } else {
                                    Err(RepositoryError::integrity(
                                        "production item task linkage was not persisted",
                                    ))
                                }
                            }
                        },
                    )
                    .await
                {
                    Ok(task) => task,
                    Err(error) => {
                        let code = generation_start_error_code(&error);
                        let message = error.to_string();
                        let pause_batch = should_pause_after_terminal(
                            ProductionBatchItemStatus::Failed,
                            Some(code),
                            detail.batch.continue_on_failure,
                        );
                        self.finish_item_and_settle_batch(
                            &detail,
                            TerminalItemTransition {
                                item_id: &next.id,
                                status: ProductionBatchItemStatus::Failed,
                                error_code: Some(code),
                                error_message: Some(&message),
                            },
                            pause_batch,
                        )
                        .await?;
                        if pause_batch {
                            return Ok(());
                        }
                        continue;
                    }
                };
                debug_assert!(!task.id.as_str().is_empty());
                continue;
            }

            if detail.items.iter().all(|item| item.status.is_terminal()) {
                self.repository
                    .set_batch_status(
                        project_id,
                        batch_id,
                        ProductionBatchStatus::Completed,
                        self.clock.now(),
                    )
                    .await?;
                return Ok(());
            }

            sleep(Duration::from_millis(750)).await;
        }
    }

    /// Single write path for terminal item transitions driven by the queue
    /// worker. The repository settles the parent batch (PAUSED on a pausing
    /// failure, otherwise COMPLETED once every item is terminal) in the same
    /// transaction as the item update.
    pub(super) async fn finish_item_and_settle_batch(
        &self,
        detail: &ProductionBatchDetail,
        transition: TerminalItemTransition<'_>,
        pause_batch: bool,
    ) -> Result<bool, ProductionQueueError> {
        Ok(self
            .repository
            .finish_item_and_settle_batch(
                &detail.batch.project_id,
                &detail.batch.id,
                transition,
                pause_batch,
                self.clock.now(),
            )
            .await?)
    }
}
