use crate::domain::{
    ProductionBatch, ProductionBatchDetail, ProductionBatchId, ProductionBatchItem,
    ProductionBatchItemId, ProductionBatchItemStatus, ProductionBatchStatus,
    ProductionPackageBatchBinding, ProductionPackageProvenance,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};

use super::RepositoryError;

#[derive(Clone, Debug, PartialEq)]
pub struct ActiveProductionItem {
    pub batch: ProductionBatch,
    pub item: ProductionBatchItem,
}

/// Persisted direct-generation start request awaiting the existing runtime
/// admission and production-queue runner. Not a separate Task or executor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeferredProductionStart {
    pub batch_id: String,
    pub project_id: String,
    pub requested_at: DateTime<Utc>,
}

/// Identity and edit revisions for one settled item, without its generation payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryReleaseCheckpoint {
    pub batch_status: String,
    pub batch_revision: String,
    pub item_revision: String,
}

/// One terminal production item outcome recorded by the queue worker.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerminalItemTransition<'a> {
    pub item_id: &'a ProductionBatchItemId,
    pub status: ProductionBatchItemStatus,
    pub error_code: Option<&'a str>,
    pub error_message: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchDeletePolicy {
    Archived,
    TerminalHistory,
    HideTerminalHistory,
    UnstartedImport,
}

#[derive(Clone, Debug)]
pub struct ProjectTaskParent {
    pub task_id: String,
    pub batch_id: String,
    pub item_id: String,
    pub history_hidden: bool,
}

#[async_trait]
pub trait ProductionQueueRepository: Send + Sync {
    /// Persist a user-submitted start request only for its own READY batch.
    /// SQLite implements this atomically with the batch owner/status check.
    async fn enqueue_deferred_start(
        &self,
        _project_id: &str,
        _batch_id: &ProductionBatchId,
        _at: DateTime<Utc>,
    ) -> Result<bool, RepositoryError> {
        Err(RepositoryError::integrity(
            "deferred admission not implemented",
        ))
    }

    /// Only WAITING requests are runnable. BLOCKED requests remain auditable.
    async fn list_deferred_starts(&self) -> Result<Vec<DeferredProductionStart>, RepositoryError> {
        Err(RepositoryError::integrity(
            "deferred admission not implemented",
        ))
    }

    /// Returns (WAITING|BLOCKED, failure detail). Queries are owner-scoped.
    async fn deferred_start_state(
        &self,
        _project_id: &str,
        _batch_id: &ProductionBatchId,
    ) -> Result<Option<(String, Option<String>)>, RepositoryError> {
        Err(RepositoryError::integrity(
            "deferred admission not implemented",
        ))
    }

    async fn finish_deferred_start(
        &self,
        _project_id: &str,
        _batch_id: &ProductionBatchId,
    ) -> Result<(), RepositoryError> {
        Err(RepositoryError::integrity(
            "deferred admission not implemented",
        ))
    }

    async fn block_deferred_start(
        &self,
        _project_id: &str,
        _batch_id: &ProductionBatchId,
        _reason: &str,
        _at: DateTime<Utc>,
    ) -> Result<(), RepositoryError> {
        Err(RepositoryError::integrity(
            "deferred admission not implemented",
        ))
    }

    /// Persist a rejected Start as BLOCKED in one write. Never leaves a WAITING
    /// row that cold-start drainers would auto-retry.
    async fn enqueue_blocked_deferred_start(
        &self,
        _project_id: &str,
        _batch_id: &ProductionBatchId,
        _reason: &str,
        _at: DateTime<Utc>,
    ) -> Result<(), RepositoryError> {
        Err(RepositoryError::integrity(
            "deferred admission not implemented",
        ))
    }

    async fn insert(
        &self,
        batch: &ProductionBatch,
        items: &[ProductionBatchItem],
    ) -> Result<(), RepositoryError>;

    /// Inserts a package-backed batch and its durable source binding as one
    /// unit. Lightweight repositories can retain the legacy insert behavior;
    /// SQLite overrides this with a real transaction.
    async fn insert_with_provenance(
        &self,
        batch: &ProductionBatch,
        items: &[ProductionBatchItem],
        provenance: &ProductionPackageProvenance,
    ) -> Result<(), RepositoryError> {
        let _ = provenance;
        self.insert(batch, items).await
    }

    /// Lists package bindings belonging to one project. Implementations must
    /// keep the project predicate in the repository query.
    async fn list_package_bindings(
        &self,
        _project_id: &str,
    ) -> Result<Vec<ProductionPackageBatchBinding>, RepositoryError> {
        Ok(Vec::new())
    }

    async fn list(&self, project_id: &str) -> Result<Vec<ProductionBatch>, RepositoryError>;

    async fn list_run_details(
        &self,
        project_id: &str,
    ) -> Result<Vec<ProductionBatchDetail>, RepositoryError> {
        let mut details = Vec::new();
        for batch in self.list(project_id).await? {
            if batch.archived_at.is_none() {
                if let Some(detail) = self.find_detail(project_id, &batch.id).await? {
                    details.push(detail);
                }
            }
        }
        Ok(details)
    }

    async fn run_deferred_states(
        &self,
        project_id: &str,
        batches: &[ProductionBatchDetail],
    ) -> Result<Vec<(String, String, Option<String>)>, RepositoryError> {
        let mut states = Vec::new();
        for detail in batches {
            if let Some((state, error)) = self
                .deferred_start_state(project_id, &detail.batch.id)
                .await?
            {
                states.push((detail.batch.id.as_str().to_owned(), state, error));
            }
        }
        Ok(states)
    }

    /// Returns (task, batch, item) in the same batch/ordinal order as the detail lookup.
    async fn run_task_parents(
        &self,
        project_id: &str,
        task_ids: &[String],
    ) -> Result<Vec<ProjectTaskParent>, RepositoryError> {
        let mut parents = Vec::new();
        for batch in self.list(project_id).await? {
            if let Some(detail) = self.find_detail(project_id, &batch.id).await? {
                parents.extend(detail.items.into_iter().filter_map(|item| {
                    let task = item.task_id.filter(|id| task_ids.contains(id))?;
                    Some(ProjectTaskParent {
                        task_id: task,
                        batch_id: batch.id.as_str().to_owned(),
                        item_id: item.id.as_str().to_owned(),
                        history_hidden: false,
                    })
                }));
            }
        }
        Ok(parents)
    }

    async fn list_running(&self) -> Result<Vec<ProductionBatch>, RepositoryError>;

    async fn list_active_items(&self) -> Result<Vec<ActiveProductionItem>, RepositoryError>;

    async fn list_non_terminal_items(&self) -> Result<Vec<ActiveProductionItem>, RepositoryError> {
        self.list_active_items().await
    }

    async fn active_count_for_memory_release(
        &self,
        ignore_pending_batch: Option<&str>,
    ) -> Result<usize, RepositoryError> {
        Ok(self
            .list_non_terminal_items()
            .await?
            .into_iter()
            .filter(|entry| {
                !entry.item.status.is_terminal()
                    && !(ignore_pending_batch == Some(entry.batch.id.as_str())
                        && entry.item.status == ProductionBatchItemStatus::Pending
                        && entry.item.task_id.is_none())
            })
            .count())
    }

    async fn memory_release_checkpoint(
        &self,
        project_id: &str,
        batch_id: &ProductionBatchId,
        item_id: &ProductionBatchItemId,
    ) -> Result<Option<MemoryReleaseCheckpoint>, RepositoryError> {
        let Some(detail) = self.find_detail(project_id, batch_id).await? else {
            return Ok(None);
        };
        if detail.batch.archived_at.is_some() {
            return Ok(None);
        }
        Ok(detail
            .items
            .iter()
            .find(|item| &item.id == item_id && item.status.is_terminal())
            .map(|item| MemoryReleaseCheckpoint {
                batch_status: detail.batch.status.as_str().to_owned(),
                batch_revision: detail.batch.updated_at.to_rfc3339(),
                item_revision: item.updated_at.to_rfc3339(),
            }))
    }

    async fn find_detail(
        &self,
        project_id: &str,
        batch_id: &ProductionBatchId,
    ) -> Result<Option<ProductionBatchDetail>, RepositoryError>;

    async fn set_batch_status(
        &self,
        project_id: &str,
        batch_id: &ProductionBatchId,
        status: ProductionBatchStatus,
        updated_at: DateTime<Utc>,
    ) -> Result<bool, RepositoryError>;

    /// Set PAUSED and revoke any deferred start as one owner-scoped write.
    async fn pause_batch_and_clear_deferred_start(
        &self,
        project_id: &str,
        batch_id: &ProductionBatchId,
        updated_at: DateTime<Utc>,
    ) -> Result<bool, RepositoryError>;

    async fn set_item_dispatching(
        &self,
        item_id: &ProductionBatchItemId,
        updated_at: DateTime<Utc>,
    ) -> Result<bool, RepositoryError>;

    async fn cancel_pending_items(
        &self,
        project_id: &str,
        batch_id: &ProductionBatchId,
        updated_at: DateTime<Utc>,
    ) -> Result<u64, RepositoryError>;

    /// Cancels pending items and completes their batch in one repository transaction when
    /// supported by the concrete repository. The default keeps lightweight test repositories
    /// source-compatible; SQLite overrides it with a real transaction.
    async fn cancel_pending_items_and_complete(
        &self,
        project_id: &str,
        batch_id: &ProductionBatchId,
        updated_at: DateTime<Utc>,
    ) -> Result<u64, RepositoryError> {
        let cancelled = self
            .cancel_pending_items(project_id, batch_id, updated_at)
            .await?;
        if cancelled > 0 {
            self.set_batch_status(
                project_id,
                batch_id,
                ProductionBatchStatus::Completed,
                updated_at,
            )
            .await?;
        }
        Ok(cancelled)
    }

    async fn link_item_task(
        &self,
        item_id: &ProductionBatchItemId,
        task_id: &str,
        updated_at: DateTime<Utc>,
    ) -> Result<bool, RepositoryError>;

    async fn finish_item(
        &self,
        item_id: &ProductionBatchItemId,
        status: ProductionBatchItemStatus,
        error_code: Option<&str>,
        error_message: Option<&str>,
        updated_at: DateTime<Utc>,
    ) -> Result<bool, RepositoryError>;

    /// Records one terminal item transition and settles its parent batch in the
    /// same repository transaction when supported by the concrete repository.
    ///
    /// Batch settlement rules:
    /// - `pause_batch == true` moves the batch to `PAUSED` (stop-on-failure or
    ///   safety-blocking failures), matching the previous follow-up write.
    /// - otherwise, when every item of the batch is terminal and the batch is
    ///   still `RUNNING` or `PAUSED`, the batch becomes `COMPLETED` (even when
    ///   every item failed). Batches with remaining work keep their status.
    ///
    /// The default keeps lightweight test repositories source-compatible; SQLite
    /// overrides it with a real transaction so readers never observe all items
    /// terminal while the batch is still `RUNNING`.
    async fn finish_item_and_settle_batch(
        &self,
        project_id: &str,
        batch_id: &ProductionBatchId,
        transition: TerminalItemTransition<'_>,
        pause_batch: bool,
        updated_at: DateTime<Utc>,
    ) -> Result<bool, RepositoryError> {
        let finished = self
            .finish_item(
                transition.item_id,
                transition.status,
                transition.error_code,
                transition.error_message,
                updated_at,
            )
            .await?;
        if pause_batch {
            self.set_batch_status(
                project_id,
                batch_id,
                ProductionBatchStatus::Paused,
                updated_at,
            )
            .await?;
        } else if let Some(detail) = self.find_detail(project_id, batch_id).await? {
            if matches!(
                detail.batch.status,
                ProductionBatchStatus::Running | ProductionBatchStatus::Paused
            ) && detail.items.iter().all(|item| item.status.is_terminal())
            {
                self.set_batch_status(
                    project_id,
                    batch_id,
                    ProductionBatchStatus::Completed,
                    updated_at,
                )
                .await?;
            }
        }
        Ok(finished)
    }

    /// Cancels one item that has not been dispatched yet. Returns false when
    /// the item was no longer pending.
    async fn cancel_pending_item(
        &self,
        project_id: &str,
        batch_id: &ProductionBatchId,
        item_id: &ProductionBatchItemId,
        updated_at: DateTime<Utc>,
    ) -> Result<bool, RepositoryError> {
        let _ = (project_id, batch_id, item_id, updated_at);
        Ok(false)
    }

    /// Removes one finished item row from its batch. Linked tasks, generated
    /// files and library assets are never touched. Only terminal items
    /// (succeeded, failed, cancelled, skipped) can be removed.
    async fn delete_terminal_item(
        &self,
        project_id: &str,
        batch_id: &ProductionBatchId,
        item_id: &ProductionBatchItemId,
    ) -> Result<bool, RepositoryError> {
        let _ = (project_id, batch_id, item_id);
        Ok(false)
    }

    async fn set_item_skipped(
        &self,
        item_id: &ProductionBatchItemId,
        updated_at: DateTime<Utc>,
    ) -> Result<bool, RepositoryError>;

    async fn append_requeue_item(
        &self,
        item: &ProductionBatchItem,
        updated_at: DateTime<Utc>,
    ) -> Result<(), RepositoryError>;

    async fn set_archived_at(
        &self,
        project_id: &str,
        batch_id: &ProductionBatchId,
        archived_at: Option<DateTime<Utc>>,
        updated_at: DateTime<Utc>,
    ) -> Result<bool, RepositoryError>;

    async fn delete_batch(
        &self,
        expected: &ProductionBatchDetail,
        policy: BatchDeletePolicy,
    ) -> Result<bool, RepositoryError>;

    async fn recover_uncertain_dispatches(
        &self,
        updated_at: DateTime<Utc>,
    ) -> Result<Vec<ProductionBatchId>, RepositoryError>;
}
