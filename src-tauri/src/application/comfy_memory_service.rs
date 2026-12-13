use crate::application::ports::{
    ComfyAdapter, ComfyAdapterError, ProductionQueueRepository, RepositoryError, TaskRepository,
};
use serde::Serialize;
use std::sync::Arc;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComfyMemoryReleaseResult {
    pub unload_models: bool,
    pub free_memory: bool,
}

#[derive(Debug)]
pub enum ComfyMemoryReleaseError {
    Busy {
        active_tasks: usize,
        active_production_items: usize,
        comfy_running: usize,
        comfy_pending: usize,
    },
    TaskRepository(RepositoryError),
    ProductionRepository(RepositoryError),
    Comfy(ComfyAdapterError),
    Unconfirmed(&'static str),
}

impl std::fmt::Display for ComfyMemoryReleaseError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy { .. } => formatter.write_str("ComfyUI or AI Studio still has active work"),
            Self::TaskRepository(error) => write!(formatter, "task activity check failed: {error}"),
            Self::ProductionRepository(error) => {
                write!(formatter, "production activity check failed: {error}")
            }
            Self::Unconfirmed(reason) => {
                write!(formatter, "memory release was not confirmed: {reason}")
            }
            Self::Comfy(error) => write!(formatter, "ComfyUI memory release failed: {error}"),
        }
    }
}

impl std::error::Error for ComfyMemoryReleaseError {}

pub struct ComfyMemoryService {
    adapter: Arc<dyn ComfyAdapter>,
    runtime: Option<Arc<crate::application::comfy_service::ComfyRuntime>>,
    task_repository: Arc<dyn TaskRepository>,
    production_queue_repository: Arc<dyn ProductionQueueRepository>,
}

impl ComfyMemoryService {
    pub fn new(
        adapter: Arc<dyn ComfyAdapter>,
        task_repository: Arc<dyn TaskRepository>,
        production_queue_repository: Arc<dyn ProductionQueueRepository>,
    ) -> Self {
        Self {
            adapter,
            runtime: None,
            task_repository,
            production_queue_repository,
        }
    }

    pub fn with_runtime(
        mut self,
        runtime: Arc<crate::application::comfy_service::ComfyRuntime>,
    ) -> Self {
        self.runtime = Some(runtime);
        self
    }

    async fn local_activity(
        &self,
        ignore_pending_batch: Option<&str>,
    ) -> Result<(usize, usize), ComfyMemoryReleaseError> {
        let active_tasks = self
            .task_repository
            .active_count_for_memory_release()
            .await
            .map_err(ComfyMemoryReleaseError::TaskRepository)?;
        let active_production_items = self
            .production_queue_repository
            .active_count_for_memory_release(ignore_pending_batch)
            .await
            .map_err(ComfyMemoryReleaseError::ProductionRepository)?;
        Ok((active_tasks, active_production_items))
    }

    #[cfg(test)]
    pub async fn release(&self) -> Result<ComfyMemoryReleaseResult, ComfyMemoryReleaseError> {
        self.release_checked(None, || async { Ok(()) }).await
    }

    /// The queue owns the reservation. The closure revalidates the operation
    /// and returns its admission guard, kept alive until the bounded release ends.
    pub(crate) async fn release_checked<G, F>(
        &self,
        ignore_pending_batch: Option<&str>,
        confirm: impl FnOnce() -> F,
    ) -> Result<ComfyMemoryReleaseResult, ComfyMemoryReleaseError>
    where
        F: std::future::Future<Output = Result<G, ComfyMemoryReleaseError>>,
    {
        use tokio::time::{timeout, Duration};
        const BOUND: Duration = Duration::from_secs(3);
        let (adapter, stamp) = self.runtime.as_ref().map_or_else(
            || (Arc::clone(&self.adapter), 0),
            |runtime| runtime.memory_adapter_snapshot(),
        );
        let (active_tasks, active_production_items) =
            timeout(BOUND, self.local_activity(ignore_pending_batch))
                .await
                .map_err(|_| ComfyMemoryReleaseError::Unconfirmed("local activity timed out"))??;
        // A known local blocker avoids a remote call. Unknown/failed probes never free memory.
        if active_tasks > 0 || active_production_items > 0 {
            return Err(ComfyMemoryReleaseError::Busy {
                active_tasks,
                active_production_items,
                comfy_running: 0,
                comfy_pending: 0,
            });
        }
        let queue = timeout(BOUND, adapter.get_queue_state())
            .await
            .map_err(|_| ComfyMemoryReleaseError::Unconfirmed("remote queue did not respond"))?
            .map_err(ComfyMemoryReleaseError::Comfy)?;
        let comfy_running = queue.running_prompt_ids.len();
        let comfy_pending = queue.pending_prompt_ids.len();
        if comfy_running > 0 || comfy_pending > 0 {
            return Err(ComfyMemoryReleaseError::Busy {
                active_tasks,
                active_production_items,
                comfy_running,
                comfy_pending,
            });
        }
        let _admission = timeout(BOUND, confirm())
            .await
            .map_err(|_| ComfyMemoryReleaseError::Unconfirmed("admission recheck timed out"))??;
        if let Some(runtime) = &self.runtime {
            let (current, version) = runtime.memory_adapter_snapshot();
            if version != stamp || !Arc::ptr_eq(&current, &adapter) {
                return Err(ComfyMemoryReleaseError::Unconfirmed("runtime changed"));
            }
        }
        let (active_tasks, active_production_items) =
            timeout(BOUND, self.local_activity(ignore_pending_batch))
                .await
                .map_err(|_| {
                    ComfyMemoryReleaseError::Unconfirmed("local activity recheck timed out")
                })??;
        if active_tasks > 0 || active_production_items > 0 {
            return Err(ComfyMemoryReleaseError::Busy {
                active_tasks,
                active_production_items,
                comfy_running,
                comfy_pending,
            });
        }
        timeout(BOUND, adapter.free_memory(true, true))
            .await
            .map_err(|_| ComfyMemoryReleaseError::Unconfirmed("memory release timed out"))?
            .map_err(ComfyMemoryReleaseError::Comfy)?;
        Ok(ComfyMemoryReleaseResult {
            unload_models: true,
            free_memory: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{ComfyMemoryReleaseError, ComfyMemoryService};
    use crate::application::ports::{
        ComfyAdapter, ComfyAdapterError, ComfyEventSubscription, ComfyHealth, ComfyHistory,
        ComfyOutputData, ComfyOutputFile, ComfyQueueState, ProductionQueueRepository,
        PromptSubmission, SystemStats, TaskRepository,
    };
    use crate::domain::Task;
    use crate::infrastructure::database::{
        initialize, repositories::test_support, SqliteProductionQueueRepository,
        SqliteTaskRepository,
    };
    use async_trait::async_trait;
    use chrono::Utc;
    use serde_json::Value;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use tempfile::tempdir;

    struct FakeAdapter {
        releases: Arc<AtomicUsize>,
        queue: ComfyQueueState,
        offline: bool,
    }

    #[async_trait]
    impl ComfyAdapter for FakeAdapter {
        async fn health_check(&self) -> Result<ComfyHealth, ComfyAdapterError> {
            Err(ComfyAdapterError::Incompatible("not used".to_owned()))
        }

        async fn get_system_stats(&self) -> Result<SystemStats, ComfyAdapterError> {
            Err(ComfyAdapterError::Incompatible("not used".to_owned()))
        }

        async fn get_object_info(&self) -> Result<Value, ComfyAdapterError> {
            Err(ComfyAdapterError::Incompatible("not used".to_owned()))
        }

        async fn get_queue_state(&self) -> Result<ComfyQueueState, ComfyAdapterError> {
            if self.offline {
                return Err(ComfyAdapterError::Offline("fixture offline".to_owned()));
            }
            Ok(self.queue.clone())
        }

        async fn free_memory(
            &self,
            unload_models: bool,
            free_memory: bool,
        ) -> Result<(), ComfyAdapterError> {
            assert!(unload_models && free_memory);
            self.releases.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        async fn get_history(&self, _prompt_id: &str) -> Result<ComfyHistory, ComfyAdapterError> {
            Err(ComfyAdapterError::Incompatible("not used".to_owned()))
        }

        async fn download_output(
            &self,
            _file: &ComfyOutputFile,
        ) -> Result<ComfyOutputData, ComfyAdapterError> {
            Err(ComfyAdapterError::Incompatible("not used".to_owned()))
        }

        async fn submit_workflow(
            &self,
            _client_id: &str,
            _prompt_id: &str,
            _workflow: Value,
        ) -> Result<PromptSubmission, ComfyAdapterError> {
            Err(ComfyAdapterError::Incompatible("not used".to_owned()))
        }

        async fn subscribe_events(
            &self,
            _client_id: &str,
        ) -> Result<Box<dyn ComfyEventSubscription>, ComfyAdapterError> {
            Err(ComfyAdapterError::Incompatible("not used".to_owned()))
        }
    }

    async fn service_with_queue(
        status_task: bool,
        queue: ComfyQueueState,
    ) -> (ComfyMemoryService, Arc<AtomicUsize>, tempfile::TempDir) {
        let directory = tempdir().expect("temporary directory");
        let pool = initialize(&directory.path().join("app.db"))
            .await
            .expect("database should initialize");
        test_support::seed_task_dependencies(&pool).await;
        if status_task {
            let task = Task::new(
                "project-1",
                "workflow-1",
                "workflow-version-1",
                "recipe-1",
                Utc::now(),
            );
            SqliteTaskRepository::new(pool.clone())
                .create(&task, &task.created_event())
                .await
                .expect("task fixture");
        }
        let releases = Arc::new(AtomicUsize::new(0));
        let adapter = Arc::new(FakeAdapter {
            releases: releases.clone(),
            queue,
            offline: false,
        });
        let task_repository: Arc<dyn TaskRepository> =
            Arc::new(SqliteTaskRepository::new(pool.clone()));
        let production_repository: Arc<dyn ProductionQueueRepository> =
            Arc::new(SqliteProductionQueueRepository::new(pool));
        let service = ComfyMemoryService::new(adapter, task_repository, production_repository);
        (service, releases, directory)
    }

    async fn service_with_task(
        status_task: bool,
    ) -> (ComfyMemoryService, Arc<AtomicUsize>, tempfile::TempDir) {
        service_with_queue(
            status_task,
            ComfyQueueState {
                running_prompt_ids: Vec::new(),
                pending_prompt_ids: Vec::new(),
            },
        )
        .await
    }

    #[tokio::test]
    async fn active_task_blocks_release_without_calling_free() {
        let (service, releases, _directory) = service_with_task(true).await;
        let error = service
            .release()
            .await
            .expect_err("active task should block release");
        assert!(matches!(
            error,
            ComfyMemoryReleaseError::Busy {
                active_tasks: 1,
                ..
            }
        ));
        assert_eq!(releases.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn idle_queue_allows_release() {
        let (service, releases, _directory) = service_with_task(false).await;
        service
            .release()
            .await
            .expect("idle queue should release memory");
        assert_eq!(releases.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn running_comfy_queue_blocks_release_without_calling_free() {
        let (service, releases, _directory) = service_with_queue(
            false,
            ComfyQueueState {
                running_prompt_ids: vec!["prompt-running".to_owned()],
                pending_prompt_ids: Vec::new(),
            },
        )
        .await;
        let error = service
            .release()
            .await
            .expect_err("running queue should block release");
        assert!(matches!(
            error,
            ComfyMemoryReleaseError::Busy {
                comfy_running: 1,
                ..
            }
        ));
        assert_eq!(releases.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn pending_comfy_queue_blocks_release_without_calling_free() {
        let (service, releases, _directory) = service_with_queue(
            false,
            ComfyQueueState {
                running_prompt_ids: Vec::new(),
                pending_prompt_ids: vec!["prompt-pending".to_owned()],
            },
        )
        .await;
        let error = service
            .release()
            .await
            .expect_err("pending queue should block release");
        assert!(matches!(
            error,
            ComfyMemoryReleaseError::Busy {
                comfy_pending: 1,
                ..
            }
        ));
        assert_eq!(releases.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn uncertain_remote_state_and_user_change_do_not_release() {
        let (mut service, released, _dir) = service_with_task(false).await;
        let queue = ComfyQueueState {
            running_prompt_ids: vec![],
            pending_prompt_ids: vec![],
        };
        service.adapter = Arc::new(FakeAdapter {
            releases: released.clone(),
            queue,
            offline: true,
        });
        let outcome = service
            .release_checked(Some("settled-batch"), || async { Ok(()) })
            .await;
        assert!(matches!(
            outcome,
            Err(ComfyMemoryReleaseError::Comfy(ComfyAdapterError::Offline(
                _
            )))
        ));
        assert_eq!(released.load(Ordering::SeqCst), 0);

        let (service, released, _dir) = service_with_task(false).await;
        let skipped = service
            .release_checked(Some("settled-batch"), || async {
                Err::<(), _>(ComfyMemoryReleaseError::Unconfirmed("user cancelled"))
            })
            .await;
        assert!(matches!(
            skipped,
            Err(ComfyMemoryReleaseError::Unconfirmed("user cancelled"))
        ));
        assert_eq!(released.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn production_memory_path_refuses_externally_pending_prompt() {
        let (service, releases, _dir) = service_with_queue(
            false,
            ComfyQueueState {
                running_prompt_ids: vec![],
                pending_prompt_ids: vec!["other-process".to_owned()],
            },
        )
        .await;
        let result = service
            .release_checked(Some("settled-batch"), || async { Ok(()) })
            .await;
        assert!(matches!(
            result,
            Err(ComfyMemoryReleaseError::Busy {
                comfy_pending: 1,
                ..
            })
        ));
        assert_eq!(releases.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn runtime_change_between_queue_read_and_release_is_fail_closed() {
        use crate::application::comfy_service::ComfyRuntime;
        use crate::application::ports::ComfyConnectionConfig;
        let (service, released, _dir) = service_with_task(false).await;
        let adapter = service.adapter.clone();
        let runtime = Arc::new(ComfyRuntime::new(
            adapter.clone(),
            ComfyConnectionConfig::default(),
        ));
        let service = service.with_runtime(runtime.clone());
        let outcome = service
            .release_checked(Some("settled-batch"), || async {
                runtime.replace(ComfyConnectionConfig::default(), adapter);
                Ok(())
            })
            .await;
        assert!(matches!(
            outcome,
            Err(ComfyMemoryReleaseError::Unconfirmed("runtime changed"))
        ));
        assert_eq!(released.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn failed_but_unconfirmed_submission_is_not_idle() {
        let (service, releases, dir) = service_with_task(true).await;
        let pool = initialize(&dir.path().join("app.db")).await.unwrap();
        sqlx::query(
            "UPDATE tasks SET status='FAILED', error_code='SUBMISSION_STATE_UNCERTAIN',
                     error_message='unconfirmed fixture', finished_at='2026-12-13T02:00:00Z'",
        )
        .execute(&pool)
        .await
        .unwrap();
        let response = service.release().await;
        assert!(matches!(
            response,
            Err(ComfyMemoryReleaseError::Busy {
                active_tasks: 1,
                ..
            })
        ));
        assert_eq!(releases.load(Ordering::SeqCst), 0);
        sqlx::query(
            "UPDATE tasks SET error_code='EXECUTION_ERROR', error_message='confirmed failure'",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert!(service.release().await.is_ok());
        assert_eq!(releases.load(Ordering::SeqCst), 1);
    }
}
