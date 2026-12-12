use crate::application::comfy_execution_failure::{execution_error_code, NODE_INCOMPATIBLE};
use crate::application::generation_input_preparer::{
    GenerationInputPreparer, GenerationInputValue,
};
use crate::application::generation_service::{
    CreateGenerationRequest, GenerationService, GenerationServiceError, NewGenerationAdmission,
    ReferenceManifest,
};
use crate::application::ordered_reference_binding::{
    ref2va_image_bounds, reference_manifest, validate_ordered_reference_ids,
};
use crate::application::ports::{
    ActiveProductionItem, Clock, DeferredProductionStart, GenerationDefinition,
    GenerationDefinitionRepository, ProductionQueueRepository, RepositoryError, ShotBatchBinding,
    ShotBatchRepository, TaskRepository, TerminalItemTransition,
};
use crate::application::task_cancellation_service::{
    TaskCancellationError, TaskCancellationService,
};
use crate::application::task_recovery_service::TaskRecoveryService;
use crate::compiler::{RecipeParser, RecipeValidator, SeedResolver};
use crate::domain::{
    AssetId, CompileRequest, InputDefinition, OutputType, ProductionBatch, ProductionBatchDetail,
    ProductionBatchId, ProductionBatchItem, ProductionBatchItemId, ProductionBatchItemStatus,
    ProductionBatchStatus, ProductionPackageBatchBinding, ProductionPackageProvenance, Recipe,
    SeedValue, ShotStage, TaskId, TaskStatus,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    error::Error,
    fmt,
    sync::{Arc, Mutex},
};
use tokio::sync::{Mutex as AsyncMutex, Notify, OnceCell, OwnedMutexGuard};
use tokio::time::{sleep, Duration};

const MAX_PRODUCTION_BATCH_ITEMS: usize = 100;

#[derive(Clone, Debug, PartialEq)]
pub struct CreateProductionBatchItem {
    pub workflow_version_id: String,
    pub recipe_id: String,
    pub values: BTreeMap<String, GenerationInputValue>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CreateProductionBatchRequest {
    pub project_id: String,
    pub name: String,
    pub continue_on_failure: bool,
    pub items: Vec<CreateProductionBatchItem>,
}

/// The direct-entry adapter creates exactly one item in the existing
/// production queue. The canonical Task/Generation is still created only
/// when the queue is started.
#[derive(Clone, Debug, PartialEq)]
pub struct CreateDirectGenerationRequest {
    pub project_id: String,
    pub name: String,
    pub continue_on_failure: bool,
    pub item: CreateProductionBatchItem,
    pub shot_id: Option<String>,
    pub stage: Option<String>,
    pub prompt_version_id: Option<String>,
    pub model_version_id: Option<String>,
    pub tool_instance_id: Option<String>,
    pub tool_version_id: Option<String>,
    pub execution_type: ExecutionType,
    pub submission_idempotency_key: Option<String>,
    pub parent_task_id: Option<String>,
    pub execution_input_sources: Option<BTreeMap<String, ExecutionValueSource>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CreateDirectGenerationBatchItem {
    pub item: CreateProductionBatchItem,
    pub shot_id: Option<String>,
    pub stage: Option<String>,
    pub prompt_version_id: Option<String>,
    pub model_version_id: Option<String>,
    pub tool_instance_id: Option<String>,
    pub tool_version_id: Option<String>,
    pub execution_type: ExecutionType,
    pub submission_idempotency_key: Option<String>,
    pub parent_task_id: Option<String>,
    pub execution_input_sources: Option<BTreeMap<String, ExecutionValueSource>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CreateDirectGenerationBatchRequest {
    pub project_id: String,
    pub name: String,
    pub continue_on_failure: bool,
    pub items: Vec<CreateDirectGenerationBatchItem>,
}

pub(crate) const DIRECT_GENERATION_CONTEXT_KEY: &str = "__ai_studio_direct_generation_context";
pub(crate) const RESTORED_EXECUTION_UNKNOWN: &str = "restoredExecutionUnknown";

/// Identifies the producer of a persisted queue item.  New rows carry this
/// explicitly; legacy rows without the field are interpreted from their old
/// idempotency-key prefix only at read time.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExecutionType {
    Direct,
    WorkflowBatch,
}

impl ExecutionType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "DIRECT",
            Self::WorkflowBatch => "WORKFLOW_BATCH",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExecutionValueSource {
    WorkflowDefault,
    UserInput,
    RuntimeResolved,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionInputTarget {
    pub node: String,
    pub input: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionInputSummary {
    pub semantic_field: String,
    pub targets: Vec<ExecutionInputTarget>,
    pub value_type: String,
    pub value_summary: String,
    pub source: ExecutionValueSource,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionSummary {
    pub workflow_id: String,
    pub workflow_version_id: String,
    pub workflow_version: String,
    pub recipe_id: String,
    pub recipe_version: String,
    pub created_at: String,
    pub runtime_schema_source: String,
    pub preflight_status: String,
    pub inputs: Vec<ExecutionInputSummary>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
#[serde(rename_all = "camelCase")]
struct DirectGenerationContext {
    shot_id: Option<String>,
    stage: Option<String>,
    prompt_version_id: Option<String>,
    model_version_id: Option<String>,
    tool_instance_id: Option<String>,
    tool_version_id: Option<String>,
    #[serde(default)]
    execution_type: Option<ExecutionType>,
    submission_idempotency_key: Option<String>,
    parent_task_id: Option<String>,
    execution_input_sources: Option<BTreeMap<String, ExecutionValueSource>>,
    execution_summary: Option<ExecutionSummary>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProductionQueueOverview {
    pub total_queues: usize,
    pub running_queues: usize,
    pub paused_queues: usize,
    pub completed_queues: usize,
    pub archived_queues: usize,
    pub total_items: usize,
    pub pending_items: usize,
    pub active_items: usize,
    pub succeeded_items: usize,
    pub failed_items: usize,
    pub cancelled_items: usize,
    pub skipped_items: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductionBatchPreflightIssue {
    pub item_number: usize,
    pub code: String,
    pub target: Option<String>,
    pub semantic_field: Option<String>,
    pub node_id: Option<String>,
    pub input_name: Option<String>,
    pub message_args: Option<Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProductionAdmissionView {
    pub busy: bool,
    pub batch_id: Option<String>,
    pub project_id: Option<String>,
    pub batch_name: Option<String>,
    pub active_task_id: Option<String>,
}

pub const PRODUCTION_RETRY_LINEAGE_INVALID: &str = "PRODUCTION_RETRY_LINEAGE_INVALID";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetryLineage {
    pub root_item_id: String,
    pub leaf_item_id: String,
    pub attempt_count: usize,
}

/// The audit service uses the same retry-lineage rules as partial resume, but
/// reads rows directly in one set-based query. Keeping the graph validation in
/// this module prevents the two production views from drifting apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RetryLineageEdge {
    pub item_id: String,
    pub parent_item_id: Option<String>,
    pub ordinal: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductionPartialResumeEntry {
    pub root_item_id: String,
    pub leaf_item_id: String,
    pub ordinal: u32,
    pub attempt_count: usize,
    pub status: String,
    pub task_id: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub eligibility: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductionPartialResumePlan {
    pub batch_id: String,
    pub logical_total: usize,
    pub attempt_total: usize,
    pub resolved: usize,
    pub auto_resumable: usize,
    pub review_required: usize,
    pub pending: usize,
    pub active: usize,
    pub can_resume: bool,
    pub entries: Vec<ProductionPartialResumeEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProductionPartialResumeResult {
    pub detail: ProductionBatchDetail,
    pub requested_count: usize,
    pub created_count: usize,
    pub already_prepared_count: usize,
    pub created_item_ids: Vec<String>,
    pub existing_retry_item_ids: Vec<String>,
}

#[async_trait::async_trait]
pub trait ProductionRetryAdmission: Send + Sync {
    async fn start_retry(&self, project_id: &str, batch_id: &str) -> Result<(), String>;
}

pub struct ProductionQueueService {
    repository: Arc<dyn ProductionQueueRepository>,
    task_repository: Arc<dyn TaskRepository>,
    definition_repository: Arc<dyn GenerationDefinitionRepository>,
    generation_service: Arc<GenerationService>,
    shot_batch_repository: Arc<dyn ShotBatchRepository>,
    task_recovery_service: Arc<TaskRecoveryService>,
    clock: Arc<dyn Clock>,
    running_batches: Arc<Mutex<HashSet<String>>>,
    admission_gate: Arc<AsyncMutex<()>>,
    idempotency_gate: Arc<AsyncMutex<()>>,
    recovery_tasks: Arc<Mutex<HashSet<String>>>,
    startup_recovery: Arc<OnceCell<()>>,
    deferred_start_notify: Arc<Notify>,
    new_generation_admission: Option<Arc<dyn NewGenerationAdmission>>,
    task_cancellation: Option<Arc<TaskCancellationService>>,
    retry_admission: Arc<std::sync::OnceLock<std::sync::Weak<dyn ProductionRetryAdmission>>>,
    auto_free_vram: Arc<
        std::sync::OnceLock<(
            Arc<dyn crate::application::ports::ComfyAdapter>,
            Arc<dyn Fn() -> crate::application::ports::DesktopPreferences + Send + Sync>,
        )>,
    >,
}

fn is_transient_queue_failure(code: Option<&str>, message: Option<&str>) -> bool {
    if matches!(
        code,
        Some(
            "SUBMISSION_STATE_UNCERTAIN" | "QUEUE_DISPATCH_UNCERTAIN" | "COMFY_STREAM_DISCONNECTED"
        )
    ) {
        return false;
    }
    if let Some(code) = code {
        if matches!(
            code,
            "COMFY_OFFLINE" | "COMFY_TIMEOUT" | "COMFY_EXECUTION_TIMEOUT" | "COMFY_OOM"
        ) {
            return true;
        }
    }
    if code.is_some_and(|code| code != "EXECUTION_ERROR") {
        return false;
    }
    if let Some(message) = message {
        let lower = message.to_ascii_lowercase();
        if lower.contains("out of memory")
            || lower.contains("cuda error")
            || lower
                .split(|c: char| !c.is_alphanumeric())
                .any(|word| word == "oom")
            || lower.contains("timed out")
            || lower.contains("timeout")
            || lower.contains("connection reset")
            || lower.contains("broken pipe")
        {
            return true;
        }
    }
    false
}

fn retry_chain_depth(items: &[ProductionBatchItem], item_id: &str) -> usize {
    let mut depth = 0usize;
    let mut current = item_id;
    let mut visited = HashSet::new();
    while visited.insert(current) {
        let Some(item) = items
            .iter()
            .find(|candidate| candidate.id.as_str() == current)
        else {
            break;
        };
        let Some(parent) = item.retry_of_item_id.as_deref() else {
            break;
        };
        depth += 1;
        current = parent;
    }
    depth
}

impl ProductionQueueService {
    pub fn new(
        repository: Arc<dyn ProductionQueueRepository>,
        task_repository: Arc<dyn TaskRepository>,
        definition_repository: Arc<dyn GenerationDefinitionRepository>,
        generation_service: Arc<GenerationService>,
        shot_batch_repository: Arc<dyn ShotBatchRepository>,
        task_recovery_service: Arc<TaskRecoveryService>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            repository,
            task_repository,
            definition_repository,
            generation_service,
            shot_batch_repository,
            task_recovery_service,
            clock,
            running_batches: Arc::new(Mutex::new(HashSet::new())),
            admission_gate: Arc::new(AsyncMutex::new(())),
            idempotency_gate: Arc::new(AsyncMutex::new(())),
            recovery_tasks: Arc::new(Mutex::new(HashSet::new())),
            startup_recovery: Arc::new(OnceCell::new()),
            deferred_start_notify: Arc::new(Notify::new()),
            new_generation_admission: None,
            task_cancellation: None,
            retry_admission: Arc::new(std::sync::OnceLock::new()),
            auto_free_vram: Arc::new(std::sync::OnceLock::new()),
        }
    }

    pub fn set_retry_admission(&self, admission: std::sync::Weak<dyn ProductionRetryAdmission>) {
        let _ = self.retry_admission.set(admission);
    }

    pub fn set_desktop_preferences_hook(
        &self,
        adapter: Arc<dyn crate::application::ports::ComfyAdapter>,
        prefs: Arc<dyn Fn() -> crate::application::ports::DesktopPreferences + Send + Sync>,
    ) {
        let _ = self.auto_free_vram.set((adapter, prefs));
    }

    pub fn with_task_cancellation(mut self, cancellation: Arc<TaskCancellationService>) -> Self {
        self.task_cancellation = Some(cancellation);
        self
    }

    pub fn with_new_generation_admission(
        mut self,
        admission: Arc<dyn NewGenerationAdmission>,
    ) -> Self {
        self.new_generation_admission = Some(admission);
        self
    }

    /// Enqueue a *start request*, not a Task: the same queue and runtime
    /// admission service will still perform every safety check before dispatch.
    pub async fn defer_start(
        &self,
        project_id: &str,
        batch_id: &str,
    ) -> Result<(), ProductionQueueError> {
        let id = parse_batch_id(batch_id)?;
        let _admission = self.acquire_runtime_configuration_admission().await;
        let persisted = self
            .repository
            .enqueue_deferred_start(project_id, &id, self.clock.now())
            .await?;
        if !persisted {
            return Err(ProductionQueueError::InvalidState(
                "batch is not an owned READY auto-start candidate".to_owned(),
            ));
        }
        self.deferred_start_notify.notify_one();
        Ok(())
    }

    /// Persist an immediate Start rejection as a BLOCKED start request so the
    /// saved READY batch is projected with its reason instead of as queued.
    /// BLOCKED requests are never retried automatically; a manual Start
    /// re-runs full admission and clears the marker on success.
    pub async fn record_blocked_start(
        &self,
        project_id: &str,
        batch_id: &str,
        reason: &str,
    ) -> Result<(), ProductionQueueError> {
        let id = parse_batch_id(batch_id)?;
        let _admission = self.acquire_runtime_configuration_admission().await;
        let now = self.clock.now();
        // One atomic write as BLOCKED — never insert WAITING then UPDATE.
        self.repository
            .enqueue_blocked_deferred_start(project_id, &id, reason, now)
            .await?;
        Ok(())
    }

    pub async fn has_deferred_starts(&self) -> Result<bool, ProductionQueueError> {
        Ok(!self.repository.list_deferred_starts().await?.is_empty())
    }

    pub async fn deferred_start_state(
        &self,
        project_id: &str,
        batch_id: &str,
    ) -> Result<Option<(String, Option<String>)>, ProductionQueueError> {
        let id = parse_batch_id(batch_id)?;
        Ok(self
            .repository
            .deferred_start_state(project_id, &id)
            .await?)
    }

    /// Check the exact runnable FIFO intent while the caller holds the admission gate.
    pub(crate) async fn deferred_start_is_next(
        &self,
        expected: &DeferredProductionStart,
    ) -> Result<bool, ProductionQueueError> {
        Ok(self.repository.list_deferred_starts().await?.first() == Some(expected))
    }

    /// Remove stale waiting/blocked intent after formal Start commits.
    pub async fn clear_deferred_start(
        &self,
        project_id: &str,
        batch_id: &str,
    ) -> Result<(), ProductionQueueError> {
        let id = parse_batch_id(batch_id)?;
        self.repository
            .finish_deferred_start(project_id, &id)
            .await?;
        Ok(())
    }

    /// The only background component here asks the existing start admission to
    /// start an already-persisted batch; it never creates Tasks or executes a
    /// workflow. The DB request survives process restart, and unexpected
    /// runtime errors block that request rather than bypassing preflight.
    async fn run_deferred_starts(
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

    pub async fn create(
        &self,
        request: CreateProductionBatchRequest,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        self.create_with_provenance(request, None).await
    }

    /// Shared Registry-backed product check for adapters and every write/dispatch.
    /// Isolated fixtures may omit the existing admission seam; production cannot.
    pub async fn ensure_new_generation_allowed(
        &self,
        workflow_version_id: &str,
        recipe_id: &str,
    ) -> Result<(), ProductionQueueError> {
        if let Some(admission) = &self.new_generation_admission {
            if !admission
                .is_available_for_new_generation(workflow_version_id, recipe_id)
                .await?
            {
                return Err(ProductionQueueError::InvalidInput(format!(
                    "WORKFLOW_RECIPE_ARCHIVED: {}: only active verified MiniMax H3 Base 2.2.0 video packages may generate ({workflow_version_id}, {recipe_id})",
                    crate::application::minimax_video_product_policy::REQUIRED,
                )));
            }
        }
        Ok(())
    }

    /// Legacy image-first orchestration is readable, never a new product run.
    pub(crate) fn ensure_image_stage_generation_allowed(&self) -> Result<(), ProductionQueueError> {
        if self.new_generation_admission.is_some() {
            return Err(ProductionQueueError::InvalidInput(format!(
                "{}: image generation and new image-first Production Runs are retired",
                crate::application::minimax_video_product_policy::REQUIRED,
            )));
        }
        Ok(())
    }

    pub async fn create_with_provenance(
        &self,
        request: CreateProductionBatchRequest,
        provenance: Option<ProductionPackageProvenance>,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        self.create_internal(request, provenance, None, true).await
    }

    pub async fn create_direct_generation(
        &self,
        request: CreateDirectGenerationRequest,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        let CreateDirectGenerationRequest {
            project_id,
            name,
            continue_on_failure,
            item,
            shot_id,
            stage,
            prompt_version_id,
            model_version_id,
            tool_instance_id,
            tool_version_id,
            execution_type,
            submission_idempotency_key,
            parent_task_id,
            execution_input_sources,
        } = request;
        self.create_direct_generation_batch(CreateDirectGenerationBatchRequest {
            project_id,
            name,
            continue_on_failure,
            items: vec![CreateDirectGenerationBatchItem {
                item,
                shot_id,
                stage,
                prompt_version_id,
                model_version_id,
                tool_instance_id,
                tool_version_id,
                execution_type,
                submission_idempotency_key,
                parent_task_id,
                execution_input_sources,
            }],
        })
        .await
    }

    pub async fn preflight_direct_generation(
        &self,
        project_id: &str,
        item: &CreateProductionBatchItem,
    ) -> Result<(), crate::application::generation_service::GenerationServiceError> {
        self.generation_service
            .preflight_saved_version(
                project_id,
                &item.workflow_version_id,
                &item.recipe_id,
                &item.values,
            )
            .await
    }

    /// Validate persisted saved-version batch items immediately before queue
    /// start. Items share the current schema lookup by exact WorkflowVersion /
    /// Recipe identity; values and media references are still checked per item.
    pub async fn preflight_saved_execution_batch(
        &self,
        project_id: &str,
        detail: &ProductionBatchDetail,
    ) -> Result<Vec<ProductionBatchPreflightIssue>, ProductionQueueError> {
        let mut groups = BTreeMap::<
            (String, String),
            Vec<(usize, BTreeMap<String, GenerationInputValue>)>,
        >::new();
        for (index, item) in detail.items.iter().enumerate() {
            if item.status != ProductionBatchItemStatus::Pending {
                continue;
            }
            let context = direct_generation_context_from_json(&item.values_json)
                .map_err(ProductionQueueError::InvalidInput)?;
            let Some(context) = context else {
                continue;
            };
            // Phase 2A single-item execution is already preflighted before its
            // queue item is created. Restrict this additional admission pass to
            // the explicit saved-execution batch request contract.
            if context.execution_summary.is_none() || !is_workflow_execution_batch(&context) {
                continue;
            }
            let values = generation_values_from_json(&item.values_json)
                .map_err(ProductionQueueError::InvalidInput)?;
            groups
                .entry((item.workflow_version_id.clone(), item.recipe_id.clone()))
                .or_default()
                .push((index + 1, values));
        }

        let mut issues = Vec::new();
        for ((workflow_version_id, recipe_id), items) in groups {
            let values = items
                .iter()
                .map(|(_, values)| values.clone())
                .collect::<Vec<_>>();
            match self
                .generation_service
                .preflight_saved_version_batch(
                    project_id,
                    &workflow_version_id,
                    &recipe_id,
                    &values,
                )
                .await
            {
                Ok(results) => {
                    for ((item_number, _), result) in items.into_iter().zip(results) {
                        if let Err(error) = result {
                            let (code, target, details) = execution_preflight_issue(&error);
                            issues.push(ProductionBatchPreflightIssue {
                                item_number,
                                code,
                                target,
                                semantic_field: details
                                    .as_ref()
                                    .and_then(|details| details.semantic_field.clone()),
                                node_id: details
                                    .as_ref()
                                    .and_then(|details| details.node_id.clone()),
                                input_name: details
                                    .as_ref()
                                    .and_then(|details| details.input_name.clone()),
                                message_args: details
                                    .as_ref()
                                    .and_then(|details| details.message_args.clone()),
                            });
                        }
                    }
                }
                Err(error) => {
                    let (code, target, details) = execution_preflight_issue(&error);
                    issues.extend(items.into_iter().map(|(item_number, _)| {
                        ProductionBatchPreflightIssue {
                            item_number,
                            code: code.clone(),
                            target: target.clone(),
                            semantic_field: details
                                .as_ref()
                                .and_then(|details| details.semantic_field.clone()),
                            node_id: details.as_ref().and_then(|details| details.node_id.clone()),
                            input_name: details
                                .as_ref()
                                .and_then(|details| details.input_name.clone()),
                            message_args: details
                                .as_ref()
                                .and_then(|details| details.message_args.clone()),
                        }
                    }));
                }
            }
        }
        Ok(issues)
    }

    pub async fn create_direct_generation_batch(
        &self,
        request: CreateDirectGenerationBatchRequest,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        crate::domain::validate_project_id(&request.project_id)
            .map_err(|error| ProductionQueueError::InvalidInput(error.to_string()))?;
        if request.items.is_empty() || request.items.len() > MAX_PRODUCTION_BATCH_ITEMS {
            return Err(ProductionQueueError::InvalidInput(format!(
                "production batch must contain 1..{MAX_PRODUCTION_BATCH_ITEMS} items"
            )));
        }
        let mut queue_items = Vec::with_capacity(request.items.len());
        let mut contexts = Vec::with_capacity(request.items.len());
        for direct_item in request.items {
            let context = DirectGenerationContext {
                shot_id: normalize_direct_context_id(direct_item.shot_id, "shot id")?,
                stage: normalize_direct_context_stage(direct_item.stage)?,
                prompt_version_id: normalize_direct_context_id(
                    direct_item.prompt_version_id,
                    "prompt version id",
                )?,
                model_version_id: normalize_direct_context_id(
                    direct_item.model_version_id,
                    "model version id",
                )?,
                tool_instance_id: normalize_direct_context_id(
                    direct_item.tool_instance_id,
                    "tool instance id",
                )?,
                tool_version_id: normalize_direct_context_id(
                    direct_item.tool_version_id,
                    "tool version id",
                )?,
                execution_type: Some(direct_item.execution_type),
                submission_idempotency_key: normalize_direct_context_id(
                    direct_item.submission_idempotency_key,
                    "submission idempotency key",
                )?,
                parent_task_id: normalize_direct_context_id(
                    direct_item.parent_task_id,
                    "parent task id",
                )?,
                execution_input_sources: direct_item.execution_input_sources,
                execution_summary: None,
            };
            if context.shot_id.is_some() != context.stage.is_some() {
                return Err(ProductionQueueError::InvalidInput(
                    "direct generation Shot targets require an explicit image or video stage"
                        .to_owned(),
                ));
            }
            if context.tool_version_id.is_some() && context.tool_instance_id.is_none() {
                return Err(ProductionQueueError::InvalidInput(
                    "tool version id requires an explicit tool instance id".to_owned(),
                ));
            }
            if let Some(parent_task_id) = context.parent_task_id.as_deref() {
                let parent_id = TaskId::parse(parent_task_id.to_owned())
                    .map_err(|error| ProductionQueueError::InvalidInput(error.to_string()))?;
                let parent = self
                    .task_repository
                    .find_by_id(&parent_id)
                    .await?
                    .ok_or_else(|| {
                        ProductionQueueError::InvalidInput(format!(
                            "retry parent task {parent_task_id} was not found"
                        ))
                    })?;
                if parent.project_id != request.project_id || parent.status != TaskStatus::Failed {
                    return Err(ProductionQueueError::InvalidInput(
                        "retry parent task must be a failed Task in the same project".to_owned(),
                    ));
                }
                if parent.error.as_ref().is_some_and(|error| {
                    submission_failure_is_uncertain(Some(&error.code), Some(&error.message))
                }) {
                    return Err(ProductionQueueError::InvalidInput(
                        UNCERTAIN_RETRY_MESSAGE.to_owned(),
                    ));
                }
            }
            queue_items.push(direct_item.item);
            contexts.push(context);
        }
        let mut idempotency_keys = HashSet::new();
        if contexts
            .iter()
            .filter_map(|context| context.submission_idempotency_key.as_deref())
            .any(|key| !idempotency_keys.insert(key))
        {
            return Err(ProductionQueueError::InvalidInput(
                "direct generation batch contains duplicate submission idempotency keys".to_owned(),
            ));
        }
        let requested_keys = contexts
            .iter()
            .filter_map(|context| context.submission_idempotency_key.as_deref())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if contexts.len() > 1
            && !requested_keys.is_empty()
            && requested_keys.len() != contexts.len()
        {
            return Err(ProductionQueueError::InvalidInput(
                "direct generation batch idempotency keys must cover every item".to_owned(),
            ));
        }
        let _idempotency_guard = if requested_keys.is_empty() {
            None
        } else {
            Some(self.idempotency_gate.lock().await)
        };
        if !requested_keys.is_empty() {
            for batch in self.repository.list(&request.project_id).await? {
                let Some(detail) = self
                    .repository
                    .find_detail(&request.project_id, &batch.id)
                    .await?
                else {
                    continue;
                };
                let existing_keys = detail
                    .items
                    .iter()
                    .filter(|item| item.retry_of_item_id.is_none())
                    .filter_map(|item| {
                        direct_generation_context_from_json(&item.values_json)
                            .ok()
                            .flatten()
                            .and_then(|context| context.submission_idempotency_key)
                    })
                    .collect::<Vec<_>>();
                let existing_logical_item_count = detail
                    .items
                    .iter()
                    .filter(|item| item.retry_of_item_id.is_none())
                    .count();
                match classify_submission_idempotency(
                    &existing_keys,
                    existing_logical_item_count,
                    &requested_keys,
                ) {
                    SubmissionIdempotencyMatch::NoOverlap => continue,
                    SubmissionIdempotencyMatch::Exact => return Ok(detail),
                    SubmissionIdempotencyMatch::Conflict => {}
                }
                return Err(ProductionQueueError::InvalidInput(
                    "direct generation batch idempotency key conflicts with an existing batch"
                        .to_owned(),
                ));
            }
        }
        let project_id = request.project_id.clone();
        let result = self
            .create_internal(
                CreateProductionBatchRequest {
                    project_id: request.project_id,
                    name: request.name,
                    continue_on_failure: request.continue_on_failure,
                    items: queue_items,
                },
                None,
                Some(contexts),
                true,
            )
            .await;
        match result {
            Err(ProductionQueueError::Repository(error))
                if is_submission_idempotency_conflict(&error) && !requested_keys.is_empty() =>
            {
                self.resolve_submission_idempotency_conflict(&project_id, &requested_keys)
                    .await
            }
            other => other,
        }
    }

    async fn resolve_submission_idempotency_conflict(
        &self,
        project_id: &str,
        requested_keys: &[String],
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        for batch in self.repository.list(project_id).await? {
            let Some(detail) = self.repository.find_detail(project_id, &batch.id).await? else {
                continue;
            };
            let existing_keys = detail
                .items
                .iter()
                .filter(|item| item.retry_of_item_id.is_none())
                .filter_map(|item| {
                    direct_generation_context_from_json(&item.values_json)
                        .ok()
                        .flatten()
                        .and_then(|context| context.submission_idempotency_key)
                })
                .collect::<Vec<_>>();
            let existing_logical_item_count = detail
                .items
                .iter()
                .filter(|item| item.retry_of_item_id.is_none())
                .count();
            match classify_submission_idempotency(
                &existing_keys,
                existing_logical_item_count,
                requested_keys,
            ) {
                SubmissionIdempotencyMatch::NoOverlap => continue,
                SubmissionIdempotencyMatch::Exact => return Ok(detail),
                SubmissionIdempotencyMatch::Conflict => {}
            }
            return Err(ProductionQueueError::InvalidInput(
                "direct generation batch idempotency key conflicts with an existing batch"
                    .to_owned(),
            ));
        }
        Err(ProductionQueueError::InvalidInput(
            "direct generation batch idempotency conflict could not be resolved".to_owned(),
        ))
    }

    pub(crate) async fn draft_unpersisted_batch(
        &self,
        request: CreateProductionBatchRequest,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        self.create_internal(request, None, None, false).await
    }

    async fn create_internal(
        &self,
        request: CreateProductionBatchRequest,
        provenance: Option<ProductionPackageProvenance>,
        direct_contexts: Option<Vec<DirectGenerationContext>>,
        persist: bool,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        if provenance.is_some() && direct_contexts.is_some() {
            return Err(ProductionQueueError::InvalidInput(
                "production package provenance cannot be combined with direct generation context"
                    .to_owned(),
            ));
        }
        crate::domain::validate_project_id(&request.project_id)
            .map_err(|error| ProductionQueueError::InvalidInput(error.to_string()))?;
        let name = request.name.trim();
        if name.is_empty() || name.chars().count() > 120 {
            return Err(ProductionQueueError::InvalidInput(
                "production batch name must contain 1..120 characters".to_owned(),
            ));
        }
        if request.items.is_empty() || request.items.len() > MAX_PRODUCTION_BATCH_ITEMS {
            return Err(ProductionQueueError::InvalidInput(format!(
                "production batch must contain 1..{MAX_PRODUCTION_BATCH_ITEMS} items"
            )));
        }
        if direct_contexts
            .as_ref()
            .is_some_and(|contexts| contexts.len() != request.items.len())
        {
            return Err(ProductionQueueError::InvalidInput(
                "direct generation context count must match queue item count".to_owned(),
            ));
        }

        let now = self.clock.now();
        let batch_id = ProductionBatchId::new();
        let batch = ProductionBatch {
            id: batch_id.clone(),
            project_id: request.project_id,
            name: name.to_owned(),
            status: ProductionBatchStatus::Ready,
            continue_on_failure: request.continue_on_failure,
            archived_at: None,
            created_at: now,
            updated_at: now,
        };
        let mut recipes = HashMap::<(String, String), Recipe>::new();
        let mut items = Vec::with_capacity(request.items.len());
        for (index, item) in request.items.into_iter().enumerate() {
            self.ensure_new_generation_allowed(&item.workflow_version_id, &item.recipe_id)
                .await?;
            let definition_key = (item.workflow_version_id.clone(), item.recipe_id.clone());
            let recipe = if let Some(recipe) = recipes.get(&definition_key) {
                recipe.clone()
            } else {
                let recipe = self
                    .load_recipe(&item.workflow_version_id, &item.recipe_id)
                    .await?;
                recipes.insert(definition_key, recipe.clone());
                recipe
            };
            crate::application::product::h3_resolution::validate_product_request(
                &recipe,
                &CompileRequest::new(GenerationInputPreparer::preflight_values(&item.values)),
            )
            .map_err(|error| ProductionQueueError::InvalidInput(error.to_string()))?;
            if self.new_generation_admission.is_some() {
                self.generation_service
                    .validate_new_product_inputs(
                        &batch.project_id,
                        &item.workflow_version_id,
                        &item.recipe_id,
                        &item.values,
                    )
                    .await
                    .map_err(|e| ProductionQueueError::InvalidInput(e.to_string()))?;
            }
            let values = freeze_random_seed_values(item.values, &recipe)
                .map_err(ProductionQueueError::InvalidInput)?;
            let values_json = if let Some(context) = direct_contexts
                .as_ref()
                .and_then(|contexts| contexts.get(index))
            {
                let mut context = context.clone();
                if let Some(input_sources) = context.execution_input_sources.take() {
                    let definition = self
                        .definition_repository
                        .find(&item.workflow_version_id, &item.recipe_id)
                        .await?
                        .ok_or_else(|| {
                            ProductionQueueError::InvalidInput(
                                "generation Recipe is unavailable for execution summary".to_owned(),
                            )
                        })?;
                    context.execution_summary = Some(build_execution_summary(
                        &definition,
                        &recipe,
                        &values,
                        &input_sources,
                        now,
                    ));
                }
                direct_context_values_json(&values, &context)
            } else {
                generation_values_to_json(&values)
            };
            items.push(ProductionBatchItem {
                id: ProductionBatchItemId::new(),
                batch_id: batch_id.clone(),
                ordinal: u32::try_from(index).expect("production batch item index must fit u32"),
                workflow_version_id: item.workflow_version_id,
                recipe_id: item.recipe_id,
                values_json,
                status: ProductionBatchItemStatus::Pending,
                task_id: None,
                retry_of_item_id: None,
                error_code: None,
                error_message: None,
                created_at: now,
                updated_at: now,
            });
        }
        if !persist {
            return Ok(ProductionBatchDetail { batch, items });
        }
        if let Some(provenance) = provenance.as_ref() {
            let expected_package_key = crate::domain::production_package_source_key(
                &provenance.source_package_root,
                &provenance.source_package_manifest_sha256,
            );
            if provenance.source_package_key != expected_package_key {
                return Err(ProductionQueueError::InvalidInput(
                    "production package provenance key does not match root and manifest".to_owned(),
                ));
            }
            if provenance.package_item_ids.len() != items.len() {
                return Err(ProductionQueueError::InvalidInput(
                    "production package provenance must cover every batch item".to_owned(),
                ));
            }
            if provenance.source_package_chunk_count == 0
                || provenance.source_package_chunk_index >= provenance.source_package_chunk_count
            {
                return Err(ProductionQueueError::InvalidInput(
                    "production package chunk index/count is invalid".to_owned(),
                ));
            }
            self.repository
                .insert_with_provenance(&batch, &items, provenance)
                .await?;
        } else if let Some(contexts) = direct_contexts.as_ref() {
            let mut bindings = Vec::new();
            for (context, item) in contexts.iter().zip(&items) {
                if let (Some(shot_id), Some(stage)) =
                    (context.shot_id.as_ref(), context.stage.as_deref())
                {
                    bindings.push(ShotBatchBinding {
                        shot_id: shot_id.clone(),
                        stage: ShotStage::try_from_str(stage).map_err(|error| {
                            ProductionQueueError::InvalidInput(error.to_string())
                        })?,
                        production_batch_item_id: item.id.as_str().to_owned(),
                    });
                }
            }
            if bindings.is_empty() {
                self.repository.insert(&batch, &items).await?;
            } else {
                self.shot_batch_repository
                    .insert_batch_with_bindings(&batch, &items, &bindings)
                    .await?;
            }
        } else {
            self.repository.insert(&batch, &items).await?;
        }
        Ok(ProductionBatchDetail { batch, items })
    }

    pub async fn list_package_bindings(
        &self,
        project_id: &str,
    ) -> Result<Vec<ProductionPackageBatchBinding>, ProductionQueueError> {
        crate::domain::validate_project_id(project_id)
            .map_err(|error| ProductionQueueError::InvalidInput(error.to_string()))?;
        Ok(self.repository.list_package_bindings(project_id).await?)
    }

    /// Validate a project-selected package recipe before the H3 importer stages
    /// any media. Runtime availability is checked by the project binding
    /// service; this reuses the queue's authoritative definition parser and
    /// validator for the recipe and its canonical package-mode inputs.
    pub async fn validate_recipe_for_mode(
        &self,
        workflow_version_id: &str,
        recipe_id: &str,
        mode: &str,
    ) -> Result<(), ProductionQueueError> {
        let recipe = self.load_recipe(workflow_version_id, recipe_id).await?;
        validate_package_recipe_for_mode(mode, &recipe).map_err(ProductionQueueError::InvalidInput)
    }

    async fn load_recipe(
        &self,
        workflow_version_id: &str,
        recipe_id: &str,
    ) -> Result<Recipe, ProductionQueueError> {
        let definition = self
            .definition_repository
            .find(workflow_version_id, recipe_id)
            .await?
            .ok_or_else(|| {
                ProductionQueueError::InvalidInput(format!(
                    "generation Recipe is unavailable for workflow version {workflow_version_id} and Recipe {recipe_id}"
                ))
            })?;
        let recipe = RecipeParser::parse(&definition.recipe_yaml).map_err(|error| {
            ProductionQueueError::InvalidInput(format!("generation Recipe is invalid: {error}"))
        })?;
        RecipeValidator::validate(&recipe).map_err(|error| {
            ProductionQueueError::InvalidInput(format!("generation Recipe is invalid: {error}"))
        })?;
        Ok(recipe)
    }

    async fn prepare_queue_values(
        &self,
        project_id: &str,
        workflow_version_id: &str,
        recipe_id: &str,
        values_json: &Value,
    ) -> Result<BTreeMap<String, GenerationInputValue>, ProductionQueueError> {
        ensure_restored_execution_known(values_json)?;
        self.ensure_new_generation_allowed(workflow_version_id, recipe_id)
            .await?;
        let values =
            generation_values_from_json(values_json).map_err(ProductionQueueError::InvalidInput)?;
        let recipe = self.load_recipe(workflow_version_id, recipe_id).await?;
        crate::application::product::h3_resolution::validate_product_request(
            &recipe,
            &CompileRequest::new(GenerationInputPreparer::preflight_values(&values)),
        )
        .map_err(|error| ProductionQueueError::InvalidInput(error.to_string()))?;
        if self.new_generation_admission.is_some() {
            self.generation_service
                .validate_new_product_inputs(project_id, workflow_version_id, recipe_id, &values)
                .await
                .map_err(|e| ProductionQueueError::InvalidInput(e.to_string()))?;
        }
        freeze_random_seed_values(values, &recipe).map_err(ProductionQueueError::InvalidInput)
    }

    async fn prepare_reference_manifest(
        &self,
        workflow_version_id: &str,
        recipe_id: &str,
        values: &BTreeMap<String, GenerationInputValue>,
    ) -> Result<Option<ReferenceManifest>, ProductionQueueError> {
        let recipe = self.load_recipe(workflow_version_id, recipe_id).await?;
        // Package bounds are keyed by workflow id (`wfl_*`), not the version id.
        let workflow_id = self
            .definition_repository
            .find(workflow_version_id, recipe_id)
            .await?
            .ok_or_else(|| {
                ProductionQueueError::InvalidInput(format!(
                    "generation Recipe is unavailable for workflow version {workflow_version_id} and Recipe {recipe_id}"
                ))
            })?
            .workflow_id;
        reference_manifest_for_values(&workflow_id, &recipe, values)
    }

    pub async fn list(
        &self,
        project_id: &str,
    ) -> Result<Vec<ProductionBatch>, ProductionQueueError> {
        crate::domain::validate_project_id(project_id)
            .map_err(|error| ProductionQueueError::InvalidInput(error.to_string()))?;
        Ok(self.repository.list(project_id).await?)
    }

    pub async fn execution_summary_for_task(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Option<ExecutionSummary>, ProductionQueueError> {
        crate::domain::validate_project_id(project_id)
            .map_err(|error| ProductionQueueError::InvalidInput(error.to_string()))?;
        let task_id = TaskId::parse(task_id.to_owned())
            .map_err(|error| ProductionQueueError::InvalidInput(error.to_string()))?;
        for batch in self.repository.list(project_id).await? {
            let Some(detail) = self.repository.find_detail(project_id, &batch.id).await? else {
                continue;
            };
            if let Some(item) = detail
                .items
                .iter()
                .find(|item| item.task_id.as_deref() == Some(task_id.as_str()))
            {
                return Ok(execution_summary_from_json(&item.values_json));
            }
        }
        Ok(None)
    }

    pub async fn overview(
        &self,
        project_id: &str,
    ) -> Result<ProductionQueueOverview, ProductionQueueError> {
        crate::domain::validate_project_id(project_id)
            .map_err(|error| ProductionQueueError::InvalidInput(error.to_string()))?;
        let batches = self.repository.list(project_id).await?;
        let mut overview = ProductionQueueOverview::default();
        for batch in batches {
            if batch.archived_at.is_some() {
                overview.archived_queues += 1;
                continue;
            }
            overview.total_queues += 1;
            match batch.status {
                ProductionBatchStatus::Running => overview.running_queues += 1,
                ProductionBatchStatus::Paused => overview.paused_queues += 1,
                ProductionBatchStatus::Completed => overview.completed_queues += 1,
                ProductionBatchStatus::Ready => {}
            }
            let Some(detail) = self.repository.find_detail(project_id, &batch.id).await? else {
                continue;
            };
            overview.total_items += detail.items.len();
            for item in detail.items {
                match item.status {
                    ProductionBatchItemStatus::Pending => overview.pending_items += 1,
                    ProductionBatchItemStatus::Dispatching
                    | ProductionBatchItemStatus::Dispatched => overview.active_items += 1,
                    ProductionBatchItemStatus::Succeeded => overview.succeeded_items += 1,
                    ProductionBatchItemStatus::Failed => overview.failed_items += 1,
                    ProductionBatchItemStatus::Cancelled => overview.cancelled_items += 1,
                    ProductionBatchItemStatus::Skipped => overview.skipped_items += 1,
                }
            }
        }
        Ok(overview)
    }

    pub async fn get(
        &self,
        project_id: &str,
        batch_id: &str,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        let batch_id = parse_batch_id(batch_id)?;
        self.repository
            .find_detail(project_id, &batch_id)
            .await?
            .ok_or_else(|| ProductionQueueError::NotFound(batch_id.as_str().to_owned()))
    }

    pub async fn admission_status(&self) -> Result<ProductionAdmissionView, ProductionQueueError> {
        self.admission_status_excluding(None).await
    }

    pub async fn acquire_interactive_admission(
        &self,
    ) -> Result<OwnedMutexGuard<()>, ProductionQueueError> {
        let guard = self.acquire_runtime_configuration_admission().await;
        let status = self.admission_status_excluding(None).await?;
        if status.busy {
            return Err(ProductionQueueError::Busy(status));
        }
        Ok(guard)
    }

    /// Serializes endpoint/configuration changes with interactive generation
    /// and production dispatch. Callers must perform their final activity
    /// check while holding the returned guard.
    pub async fn acquire_runtime_configuration_admission(&self) -> OwnedMutexGuard<()> {
        Arc::clone(&self.admission_gate).lock_owned().await
    }

    async fn admission_status_excluding(
        &self,
        excluded_batch_id: Option<&ProductionBatchId>,
    ) -> Result<ProductionAdmissionView, ProductionQueueError> {
        let active = self.repository.list_active_items().await?;
        let running = self.repository.list_running().await?;
        Ok(find_admission_blocker(
            &running,
            &active,
            excluded_batch_id.map(ProductionBatchId::as_str),
        )
        .unwrap_or_default())
    }

    /// Inspect a start request while the caller holds `admission_gate`.
    ///
    /// This method deliberately does not acquire the gate. The runtime
    /// admission service keeps the same gate across this inspection, its
    /// runtime checks, and `commit_start_admitted`.
    pub async fn inspect_start_admitted(
        &self,
        project_id: &str,
        batch_id: &str,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        let batch_id = parse_batch_id(batch_id)?;
        let detail = self
            .repository
            .find_detail(project_id, &batch_id)
            .await?
            .ok_or_else(|| ProductionQueueError::NotFound(batch_id.as_str().to_owned()))?;
        if detail.batch.archived_at.is_some() {
            return Err(ProductionQueueError::InvalidState(
                "archived production batches must be restored before starting".to_owned(),
            ));
        }
        if detail.batch.status == ProductionBatchStatus::Completed {
            return Err(ProductionQueueError::InvalidState(
                "completed production batches cannot be restarted".to_owned(),
            ));
        }
        // Keep retirement enforcement at the admission boundary. Validate each
        // exact pair once; only the slow per-item compile and media checks run
        // outside this gate.
        let mut checked = std::collections::HashSet::new();
        for item in detail
            .items
            .iter()
            .filter(|item| item.status == ProductionBatchItemStatus::Pending)
        {
            if checked.insert((&item.workflow_version_id, &item.recipe_id)) {
                self.ensure_new_generation_allowed(&item.workflow_version_id, &item.recipe_id)
                    .await?;
            }
        }
        let blocker = self.admission_status_excluding(Some(&batch_id)).await?;
        if blocker.busy {
            return Err(ProductionQueueError::Busy(blocker));
        }
        Ok(detail)
    }

    pub(crate) async fn validate_start_inputs(
        &self,
        detail: &ProductionBatchDetail,
    ) -> Result<(), ProductionQueueError> {
        for item in detail
            .items
            .iter()
            .filter(|item| item.status == ProductionBatchItemStatus::Pending)
        {
            self.prepare_queue_values(
                &detail.batch.project_id,
                &item.workflow_version_id,
                &item.recipe_id,
                &item.values_json,
            )
            .await?;
        }
        Ok(())
    }

    /// Commit a previously admitted start while the caller holds
    /// `admission_gate`. This is intentionally lock-free: acquiring the gate
    /// here would deadlock the runtime admission service.
    pub async fn commit_start_admitted(
        self: &Arc<Self>,
        detail: &ProductionBatchDetail,
        admission: &OwnedMutexGuard<()>,
    ) -> Result<(), ProductionQueueError> {
        if !Arc::ptr_eq(OwnedMutexGuard::mutex(admission), &self.admission_gate) {
            return Err(ProductionQueueError::InvalidState(
                "admission guard belongs to another queue".into(),
            ));
        }
        // Re-read only queue state while holding the lock. The worker checks
        // execution availability and media again before submitting.
        let current = self
            .inspect_start_admitted(&detail.batch.project_id, detail.batch.id.as_str())
            .await
            .map_err(|error| match error {
                ProductionQueueError::NotFound(_) => ProductionQueueError::InvalidState(
                    "production batch start commit did not update a batch".to_owned(),
                ),
                other => other,
            })?;
        if &current != detail {
            return Err(ProductionQueueError::InvalidState(
                "queue changed during start".to_owned(),
            ));
        }
        let updated = self
            .repository
            .set_batch_status(
                &current.batch.project_id,
                &current.batch.id,
                ProductionBatchStatus::Running,
                self.clock.now(),
            )
            .await?;
        if !updated {
            return Err(ProductionQueueError::InvalidState(
                "production batch start commit did not update a batch".to_owned(),
            ));
        }
        self.spawn_if_needed(current.batch.project_id.clone(), current.batch.id.clone());
        Ok(())
    }

    /// Legacy unchecked start kept for old harnesses while the formal command
    /// migrates to `ProductionStartAdmissionService`. It must not be used as
    /// the production start entry point because it performs no runtime guard.
    #[doc(hidden)]
    pub async fn start_for_test(
        self: &Arc<Self>,
        project_id: &str,
        batch_id: &str,
    ) -> Result<(), ProductionQueueError> {
        let detail = self.inspect_start_admitted(project_id, batch_id).await?;
        self.validate_start_inputs(&detail).await?;
        let _admission = self.acquire_runtime_configuration_admission().await;
        self.commit_start_admitted(&detail, &_admission).await
    }

    pub async fn pause(
        &self,
        project_id: &str,
        batch_id: &str,
    ) -> Result<(), ProductionQueueError> {
        let batch_id = parse_batch_id(batch_id)?;
        let _admission = Arc::clone(&self.admission_gate).lock_owned().await;
        let detail = self
            .repository
            .find_detail(project_id, &batch_id)
            .await?
            .ok_or_else(|| ProductionQueueError::NotFound(batch_id.as_str().to_owned()))?;
        if detail.batch.archived_at.is_some() {
            return Err(ProductionQueueError::InvalidState(
                "archived production batches cannot be paused".to_owned(),
            ));
        }
        if detail.batch.status == ProductionBatchStatus::Completed {
            return Err(ProductionQueueError::InvalidState(
                "completed production batches cannot be paused".to_owned(),
            ));
        }
        if !self
            .repository
            .pause_batch_and_clear_deferred_start(project_id, &batch_id, self.clock.now())
            .await?
        {
            return Err(ProductionQueueError::InvalidState(
                "batch changed before it could be paused".to_owned(),
            ));
        }
        self.deferred_start_notify.notify_one();
        Ok(())
    }

    pub async fn cancel_pending(
        &self,
        project_id: &str,
        batch_id: &str,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        let batch_id = parse_batch_id(batch_id)?;
        let _admission = Arc::clone(&self.admission_gate).lock_owned().await;
        let detail = self
            .repository
            .find_detail(project_id, &batch_id)
            .await?
            .ok_or_else(|| ProductionQueueError::NotFound(batch_id.as_str().to_owned()))?;
        if detail.batch.archived_at.is_some() {
            return Err(ProductionQueueError::InvalidState(
                "archived production batches must be restored before cancellation".to_owned(),
            ));
        }
        if detail.batch.status == ProductionBatchStatus::Completed {
            return Err(ProductionQueueError::InvalidState(
                "completed production batches cannot be cancelled".to_owned(),
            ));
        }
        let cancelled = self
            .repository
            .cancel_pending_items_and_complete(project_id, &batch_id, self.clock.now())
            .await?;
        if cancelled == 0 {
            return Err(ProductionQueueError::InvalidState(
                "当前没有可取消的待开始队列项目。".to_owned(),
            ));
        }
        self.get(project_id, batch_id.as_str()).await
    }

    /// Cancels one unfinished item. Pending items become `CANCELLED` at once.
    /// Dispatched items request cancellation of their task, which interrupts
    /// the ComfyUI prompt (or removes it from the ComfyUI queue); items whose
    /// worker is gone (for example after a ComfyUI crash) are reconciled
    /// immediately so stale `DISPATCHED` rows never stay stuck. A cancelled
    /// item does not pause a running batch: the next item continues.
    pub async fn cancel_item(
        &self,
        project_id: &str,
        batch_id: &str,
        item_id: &str,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        let batch_id = parse_batch_id(batch_id)?;
        let detail = self.require_detail(project_id, &batch_id).await?;
        let item = detail
            .items
            .iter()
            .find(|item| item.id.as_str() == item_id)
            .cloned()
            .ok_or_else(|| ProductionQueueError::NotFound("找不到这个队列项目。".to_owned()))?;
        if item.status.is_terminal() {
            return Err(ProductionQueueError::InvalidState(
                "这个任务已经结束，无需取消。".to_owned(),
            ));
        }
        self.cancel_unfinished_item(&detail, &item).await?;
        self.settle_if_all_terminal(project_id, &batch_id).await?;
        self.get(project_id, batch_id.as_str()).await
    }

    /// Cancels every unfinished item of a batch and stops the batch.
    pub async fn cancel_batch(
        &self,
        project_id: &str,
        batch_id: &str,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        let batch_id = parse_batch_id(batch_id)?;
        let detail = self.require_detail(project_id, &batch_id).await?;
        if detail.batch.archived_at.is_some() {
            return Err(ProductionQueueError::InvalidState(
                "已归档的队列请先恢复再取消。".to_owned(),
            ));
        }
        if detail.items.iter().all(|item| item.status.is_terminal()) {
            return Err(ProductionQueueError::InvalidState(
                "这个队列没有未完成的任务可以取消。".to_owned(),
            ));
        }
        {
            let _admission = Arc::clone(&self.admission_gate).lock_owned().await;
            // Stop further dispatch first, then cancel everything not started.
            if detail.batch.status != ProductionBatchStatus::Completed {
                self.repository
                    .set_batch_status(
                        project_id,
                        &batch_id,
                        ProductionBatchStatus::Paused,
                        self.clock.now(),
                    )
                    .await?;
            }
            self.repository
                .cancel_pending_items(project_id, &batch_id, self.clock.now())
                .await?;
        }
        let detail = self.require_detail(project_id, &batch_id).await?;
        for item in detail
            .items
            .iter()
            .filter(|item| !item.status.is_terminal())
        {
            self.cancel_unfinished_item(&detail, item).await?;
        }
        self.settle_if_all_terminal(project_id, &batch_id).await?;
        self.get(project_id, batch_id.as_str()).await
    }

    /// Removes one finished item from a batch. Generated videos, library
    /// assets and the task history are kept.
    pub async fn delete_item(
        &self,
        project_id: &str,
        batch_id: &str,
        item_id: &str,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        let batch_id = parse_batch_id(batch_id)?;
        let detail = self.require_detail(project_id, &batch_id).await?;
        let item = detail
            .items
            .iter()
            .find(|item| item.id.as_str() == item_id)
            .ok_or_else(|| ProductionQueueError::NotFound("找不到这个队列项目。".to_owned()))?;
        if !item.status.is_terminal() {
            return Err(ProductionQueueError::InvalidState(
                "任务还没结束，请先取消再删除。".to_owned(),
            ));
        }
        if detail
            .items
            .iter()
            .any(|candidate| candidate.retry_of_item_id.as_deref() == Some(item.id.as_str()))
        {
            return Err(ProductionQueueError::InvalidState(
                "该队列项目仍被重试项目引用，请先删除对应的重试项目。".to_owned(),
            ));
        }
        if !self
            .repository
            .delete_terminal_item(project_id, &batch_id, &item.id)
            .await?
        {
            return Err(ProductionQueueError::InvalidState(
                "删除失败：这个任务的状态刚刚发生了变化，请刷新后重试。".to_owned(),
            ));
        }
        self.settle_if_all_terminal(project_id, &batch_id).await?;
        self.get(project_id, batch_id.as_str()).await
    }

    /// Deletes a whole batch whose items are all finished, archiving it first
    /// when needed. Linked tasks, generated videos and library assets are kept.
    pub async fn discard(
        &self,
        project_id: &str,
        batch_id: &str,
    ) -> Result<(), ProductionQueueError> {
        let parsed = parse_batch_id(batch_id)?;
        let detail = self.require_detail(project_id, &parsed).await?;
        if detail.batch.status == ProductionBatchStatus::Running
            || detail.items.iter().any(|item| !item.status.is_terminal())
        {
            return Err(ProductionQueueError::InvalidState(
                "队列里还有未结束的任务，请先取消整个队列再删除。".to_owned(),
            ));
        }
        if detail.batch.archived_at.is_none() {
            self.archive(project_id, batch_id).await?;
        }
        self.delete(project_id, batch_id).await
    }

    async fn require_detail(
        &self,
        project_id: &str,
        batch_id: &ProductionBatchId,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        self.repository
            .find_detail(project_id, batch_id)
            .await?
            .ok_or_else(|| ProductionQueueError::NotFound("找不到这个生产队列。".to_owned()))
    }

    async fn cancel_unfinished_item(
        &self,
        detail: &ProductionBatchDetail,
        item: &ProductionBatchItem,
    ) -> Result<(), ProductionQueueError> {
        let project_id = detail.batch.project_id.as_str();
        let mut item = item.clone();
        while item.status == ProductionBatchItemStatus::Dispatching && item.task_id.is_none() {
            let live = self
                .running_batches
                .lock()
                .expect("production running batch registry mutex poisoned")
                .contains(detail.batch.id.as_str());
            if live {
                sleep(Duration::from_millis(200)).await;
            } else if self
                .repository
                .finish_item(
                    &item.id,
                    ProductionBatchItemStatus::Cancelled,
                    None,
                    None,
                    self.clock.now(),
                )
                .await?
            {
                return Ok(());
            }
            item = self
                .require_detail(project_id, &detail.batch.id)
                .await?
                .items
                .into_iter()
                .find(|latest| latest.id == item.id)
                .ok_or_else(|| ProductionQueueError::NotFound("找不到这个队列项目。".to_owned()))?;
        }
        match (item.status, item.task_id.as_deref()) {
            (ProductionBatchItemStatus::Pending, _) => {
                let _admission = Arc::clone(&self.admission_gate).lock_owned().await;
                if !self
                    .repository
                    .cancel_pending_item(project_id, &detail.batch.id, &item.id, self.clock.now())
                    .await?
                {
                    return Err(ProductionQueueError::InvalidState(
                        "这个任务刚刚开始提交，请稍后再取消。".to_owned(),
                    ));
                }
                Ok(())
            }
            (_, Some(task_id)) => {
                let task_id = TaskId::parse(task_id.to_owned())
                    .map_err(|error| ProductionQueueError::InvalidState(error.to_string()))?;
                let Some(cancellation) = self.task_cancellation.as_ref() else {
                    return Err(ProductionQueueError::InvalidState(
                        "暂时无法取消正在运行的任务，请稍后重试。".to_owned(),
                    ));
                };
                match cancellation
                    .request_cancel(project_id, task_id.as_str())
                    .await
                {
                    Ok(_) | Err(TaskCancellationError::NotCancellable { .. }) => {}
                    Err(TaskCancellationError::NotFound(_)) => {
                        return self.finish_cancelled_item(detail, &item).await;
                    }
                    Err(error) => {
                        tracing::warn!(%error, "production item cancellation failed");
                        return Err(ProductionQueueError::InvalidState(
                            "取消失败，请稍后重试。".to_owned(),
                        ));
                    }
                }
                if self.generation_service.has_live_execution(&task_id) {
                    // The worker interrupts ComfyUI itself. Watch it in the
                    // background so the item is settled even if the worker
                    // exits without finishing the cancellation.
                    let service = self.clone_for_watch();
                    let detail = detail.clone();
                    let item = item.clone();
                    tokio::spawn(async move {
                        for _ in 0..3000 {
                            if !service.generation_service.has_live_execution(&task_id) {
                                break;
                            }
                            sleep(Duration::from_millis(200)).await;
                        }
                        if let Err(error) =
                            service.finish_stale_cancel(&detail, &item, &task_id).await
                        {
                            tracing::warn!(%error, "settling cancelled production item failed");
                        }
                    });
                    return Ok(());
                }
                self.finish_stale_cancel(detail, &item, &task_id).await
            }
            _ => Ok(()),
        }
    }

    /// Completes a cancellation that no live worker owns any more (app
    /// restart, ComfyUI crash, or a worker that exited early), then mirrors
    /// the task outcome onto the item and releases the project video slot.
    async fn finish_stale_cancel(
        &self,
        detail: &ProductionBatchDetail,
        item: &ProductionBatchItem,
        task_id: &TaskId,
    ) -> Result<(), ProductionQueueError> {
        if let Err(error) = self.task_recovery_service.reconcile_active().await {
            tracing::warn!(%error, "reconcile after production cancel failed");
        }
        if let Err(error) = self
            .task_recovery_service
            .finalize_cancel_when_comfy_offline(task_id)
            .await
        {
            tracing::warn!(%error, "offline cancel finalization failed");
        }
        self.settle_item_from_task(detail, item, task_id).await?;
        self.settle_if_all_terminal(&detail.batch.project_id, &detail.batch.id)
            .await
    }

    fn clone_for_watch(&self) -> Self {
        Self {
            repository: Arc::clone(&self.repository),
            task_repository: Arc::clone(&self.task_repository),
            definition_repository: Arc::clone(&self.definition_repository),
            generation_service: Arc::clone(&self.generation_service),
            shot_batch_repository: Arc::clone(&self.shot_batch_repository),
            task_recovery_service: Arc::clone(&self.task_recovery_service),
            clock: Arc::clone(&self.clock),
            running_batches: Arc::clone(&self.running_batches),
            admission_gate: Arc::clone(&self.admission_gate),
            idempotency_gate: Arc::clone(&self.idempotency_gate),
            recovery_tasks: Arc::clone(&self.recovery_tasks),
            startup_recovery: Arc::clone(&self.startup_recovery),
            deferred_start_notify: Arc::clone(&self.deferred_start_notify),
            new_generation_admission: self.new_generation_admission.clone(),
            task_cancellation: self.task_cancellation.clone(),
            retry_admission: Arc::clone(&self.retry_admission),
            auto_free_vram: Arc::clone(&self.auto_free_vram),
        }
    }

    async fn finish_cancelled_item(
        &self,
        detail: &ProductionBatchDetail,
        item: &ProductionBatchItem,
    ) -> Result<(), ProductionQueueError> {
        self.repository
            .finish_item_and_settle_batch(
                &detail.batch.project_id,
                &detail.batch.id,
                TerminalItemTransition {
                    item_id: &item.id,
                    status: ProductionBatchItemStatus::Cancelled,
                    error_code: None,
                    error_message: None,
                },
                false,
                self.clock.now(),
            )
            .await?;
        Ok(())
    }

    /// Mirrors a finished task onto its dispatched item when no live queue
    /// worker will do it. A live worker settles the item itself.
    async fn settle_item_from_task(
        &self,
        detail: &ProductionBatchDetail,
        item: &ProductionBatchItem,
        task_id: &TaskId,
    ) -> Result<(), ProductionQueueError> {
        let live_batch = self
            .running_batches
            .lock()
            .expect("production running batch registry mutex poisoned")
            .contains(detail.batch.id.as_str());
        if live_batch && self.generation_service.has_live_execution(task_id) {
            return Ok(());
        }
        let Some(task) = self.task_repository.find_by_id(task_id).await? else {
            return self.finish_cancelled_item(detail, item).await;
        };
        let (status, code, message) = match task.status {
            TaskStatus::Succeeded => (ProductionBatchItemStatus::Succeeded, None, None),
            TaskStatus::Failed => (
                ProductionBatchItemStatus::Failed,
                normalize_queue_failure_code(
                    task.error.as_ref().map(|error| error.code.as_str()),
                    task.error.as_ref().map(|error| error.message.as_str()),
                ),
                task.error.as_ref().map(|error| error.message.as_str()),
            ),
            TaskStatus::Cancelled => (ProductionBatchItemStatus::Cancelled, None, None),
            _ => return Ok(()),
        };
        self.repository
            .finish_item_and_settle_batch(
                &detail.batch.project_id,
                &detail.batch.id,
                TerminalItemTransition {
                    item_id: &item.id,
                    status,
                    error_code: code,
                    error_message: message,
                },
                false,
                self.clock.now(),
            )
            .await?;
        self.recovery_tasks
            .lock()
            .expect("production recovery task registry mutex poisoned")
            .remove(task_id.as_str());
        Ok(())
    }

    async fn settle_if_all_terminal(
        &self,
        project_id: &str,
        batch_id: &ProductionBatchId,
    ) -> Result<(), ProductionQueueError> {
        let detail = self.require_detail(project_id, batch_id).await?;
        if matches!(
            detail.batch.status,
            ProductionBatchStatus::Running | ProductionBatchStatus::Paused
        ) && !detail.items.is_empty()
            && detail.items.iter().all(|item| item.status.is_terminal())
        {
            self.repository
                .set_batch_status(
                    project_id,
                    batch_id,
                    ProductionBatchStatus::Completed,
                    self.clock.now(),
                )
                .await?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) async fn prepare_queue_values_for_test(
        &self,
        workflow_version_id: &str,
        recipe_id: &str,
        values_json: &Value,
    ) -> Result<BTreeMap<String, GenerationInputValue>, ProductionQueueError> {
        self.prepare_queue_values("prj_seed_test", workflow_version_id, recipe_id, values_json)
            .await
    }

    pub async fn archive(
        &self,
        project_id: &str,
        batch_id: &str,
    ) -> Result<(), ProductionQueueError> {
        let batch_id = parse_batch_id(batch_id)?;
        let _admission = self.acquire_runtime_configuration_admission().await;
        let detail = self.require_detail(project_id, &batch_id).await?;
        ensure_batch_not_active(&detail, "archive")?;
        if detail.batch.archived_at.is_none() {
            self.repository
                .set_archived_at(
                    project_id,
                    &batch_id,
                    Some(self.clock.now()),
                    self.clock.now(),
                )
                .await?;
            self.deferred_start_notify.notify_one();
        }
        Ok(())
    }

    pub async fn restore(
        &self,
        project_id: &str,
        batch_id: &str,
    ) -> Result<(), ProductionQueueError> {
        let batch_id = parse_batch_id(batch_id)?;
        let _admission = self.acquire_runtime_configuration_admission().await;
        let detail = self
            .repository
            .find_detail(project_id, &batch_id)
            .await?
            .ok_or_else(|| ProductionQueueError::NotFound(batch_id.as_str().to_owned()))?;
        if detail.batch.archived_at.is_some() {
            self.repository
                .set_archived_at(project_id, &batch_id, None, self.clock.now())
                .await?;
            self.deferred_start_notify.notify_one();
        }
        Ok(())
    }

    pub async fn delete(
        &self,
        project_id: &str,
        batch_id: &str,
    ) -> Result<(), ProductionQueueError> {
        let batch_id = parse_batch_id(batch_id)?;
        let detail = self
            .repository
            .find_detail(project_id, &batch_id)
            .await?
            .ok_or_else(|| ProductionQueueError::NotFound(batch_id.as_str().to_owned()))?;
        ensure_batch_not_active(&detail, "delete")?;
        if detail.batch.archived_at.is_none() {
            return Err(ProductionQueueError::InvalidState(
                "production batch must be archived before deletion".to_owned(),
            ));
        }
        if !self.repository.delete_batch(project_id, &batch_id).await? {
            return Err(ProductionQueueError::NotFound(batch_id.as_str().to_owned()));
        }
        Ok(())
    }

    pub async fn skip_item(
        &self,
        project_id: &str,
        batch_id: &str,
        item_id: &str,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        let batch_id = parse_batch_id(batch_id)?;
        let detail = self
            .repository
            .find_detail(project_id, &batch_id)
            .await?
            .ok_or_else(|| ProductionQueueError::NotFound(batch_id.as_str().to_owned()))?;
        if detail.batch.archived_at.is_some() {
            return Err(ProductionQueueError::InvalidState(
                "restore the archived production batch before skipping an item".to_owned(),
            ));
        }
        ensure_batch_not_active(&detail, "skip an item in")?;
        let item = detail
            .items
            .iter()
            .find(|item| item.id.as_str() == item_id)
            .ok_or_else(|| ProductionQueueError::NotFound(item_id.to_owned()))?;
        if !matches!(
            item.status,
            ProductionBatchItemStatus::Failed | ProductionBatchItemStatus::Cancelled
        ) {
            return Err(ProductionQueueError::InvalidState(
                "only failed or cancelled production items can be skipped".to_owned(),
            ));
        }
        if !self
            .repository
            .set_item_skipped(&item.id, self.clock.now())
            .await?
        {
            return Err(ProductionQueueError::InvalidState(
                "production item was not in a skippable state".to_owned(),
            ));
        }
        self.get(project_id, batch_id.as_str()).await
    }

    pub async fn requeue_item(
        &self,
        project_id: &str,
        batch_id: &str,
        item_id: &str,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        self.requeue_item_internal(project_id, batch_id, item_id, true)
            .await
    }

    pub async fn retry_item(
        &self,
        project_id: &str,
        batch_id: &str,
        item_id: &str,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        self.requeue_item_internal(project_id, batch_id, item_id, false)
            .await
    }

    pub async fn partial_resume_plan(
        &self,
        project_id: &str,
        batch_id: &str,
    ) -> Result<ProductionPartialResumePlan, ProductionQueueError> {
        let batch_id = parse_batch_id(batch_id)?;
        let detail = self
            .repository
            .find_detail(project_id, &batch_id)
            .await?
            .ok_or_else(|| ProductionQueueError::NotFound(batch_id.as_str().to_owned()))?;
        build_partial_resume_plan(&detail).map_err(ProductionQueueError::InvalidState)
    }

    pub async fn partial_resume(
        &self,
        project_id: &str,
        batch_id: &str,
        selected_leaf_item_ids: &[String],
    ) -> Result<ProductionPartialResumeResult, ProductionQueueError> {
        let batch_id = parse_batch_id(batch_id)?;
        let _admission = Arc::clone(&self.admission_gate).lock_owned().await;
        let detail = self
            .repository
            .find_detail(project_id, &batch_id)
            .await?
            .ok_or_else(|| ProductionQueueError::NotFound(batch_id.as_str().to_owned()))?;
        if detail.batch.archived_at.is_some() {
            return Err(ProductionQueueError::InvalidState(
                "restore the archived production batch before partial resume".to_owned(),
            ));
        }
        if selected_leaf_item_ids.is_empty() {
            return Err(ProductionQueueError::InvalidInput(
                "partial resume requires at least one selected leaf item".to_owned(),
            ));
        }
        let plan =
            build_partial_resume_plan(&detail).map_err(ProductionQueueError::InvalidState)?;
        if plan.logical_total > MAX_PRODUCTION_BATCH_ITEMS {
            return Err(ProductionQueueError::InvalidState(format!(
                "production batch contains more than the maximum {MAX_PRODUCTION_BATCH_ITEMS} logical items"
            )));
        }

        let items_by_id = detail
            .items
            .iter()
            .map(|item| (item.id.as_str(), item))
            .collect::<HashMap<_, _>>();
        let mut selected = HashSet::new();
        let mut sources = Vec::with_capacity(selected_leaf_item_ids.len());
        let mut existing_retry_item_ids = Vec::new();
        for selected_id in selected_leaf_item_ids {
            if !selected.insert(selected_id.as_str()) {
                return Err(ProductionQueueError::InvalidInput(format!(
                    "partial resume selection contains duplicate item {selected_id}"
                )));
            }
            let source = items_by_id
                .get(selected_id.as_str())
                .copied()
                .ok_or_else(|| ProductionQueueError::NotFound(selected_id.clone()))?;
            self.prepare_queue_values(
                &detail.batch.project_id,
                &source.workflow_version_id,
                &source.recipe_id,
                &source.values_json,
            )
            .await?;
            if let Some(existing) = find_retry_item(&detail.items, source.id.as_str()) {
                existing_retry_item_ids.push(existing.id.as_str().to_owned());
                continue;
            }
            let entry = plan
                .entries
                .iter()
                .find(|entry| entry.leaf_item_id == selected_id.as_str())
                .ok_or_else(|| {
                    ProductionQueueError::InvalidState(format!(
                        "selected item {selected_id} is not a current retry leaf"
                    ))
                })?;
            if entry.eligibility != PARTIAL_ELIGIBILITY_AUTO_RESUMABLE {
                return Err(ProductionQueueError::InvalidState(format!(
                    "selected item {selected_id} is review-required and cannot be auto-resumed"
                )));
            }
            sources.push(source);
        }

        // A paused batch may retain untouched pending siblings after a
        // disconnect. Preparing retries must preserve those siblings and the
        // explicit-start boundary; active/running batches remain forbidden.
        if (plan.pending > 0 && detail.batch.status != ProductionBatchStatus::Paused)
            || plan.active > 0
            || detail.batch.status == ProductionBatchStatus::Running
        {
            if sources.is_empty() {
                return Ok(ProductionPartialResumeResult {
                    detail,
                    requested_count: selected_leaf_item_ids.len(),
                    created_count: 0,
                    already_prepared_count: existing_retry_item_ids.len(),
                    created_item_ids: Vec::new(),
                    existing_retry_item_ids,
                });
            }
            return Err(ProductionQueueError::InvalidState(
                "partial resume is blocked while a retry leaf is pending or active".to_owned(),
            ));
        }

        let next_ordinal = detail
            .items
            .iter()
            .map(|item| item.ordinal)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or_else(|| {
                ProductionQueueError::InvalidState("production queue ordinal overflow".to_owned())
            })?;
        let now = self.clock.now();
        let mut retry_items = Vec::with_capacity(sources.len());
        for (offset, source) in sources.iter().enumerate() {
            let ordinal = next_ordinal
                .checked_add(u32::try_from(offset).map_err(|_| {
                    ProductionQueueError::InvalidState(
                        "production queue ordinal overflow".to_owned(),
                    )
                })?)
                .ok_or_else(|| {
                    ProductionQueueError::InvalidState(
                        "production queue ordinal overflow".to_owned(),
                    )
                })?;
            retry_items.push(build_retry_item(source, &batch_id, ordinal, now));
        }

        let (created_item_ids, mut repository_existing_retry_item_ids) = self
            .shot_batch_repository
            .append_requeue_items_with_bindings(&retry_items, now)
            .await?;
        existing_retry_item_ids.append(&mut repository_existing_retry_item_ids);
        let detail = self.get(project_id, batch_id.as_str()).await?;
        Ok(ProductionPartialResumeResult {
            detail,
            requested_count: selected_leaf_item_ids.len(),
            created_count: created_item_ids.len(),
            already_prepared_count: existing_retry_item_ids.len(),
            created_item_ids,
            existing_retry_item_ids,
        })
    }

    async fn requeue_item_internal(
        &self,
        project_id: &str,
        batch_id: &str,
        item_id: &str,
        require_safe_source: bool,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        let _admission = Arc::clone(&self.admission_gate).lock_owned().await;
        self.requeue_item_admitted(project_id, batch_id, item_id, require_safe_source)
            .await
    }

    async fn requeue_item_admitted(
        &self,
        project_id: &str,
        batch_id: &str,
        item_id: &str,
        require_safe_source: bool,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        let batch_id = parse_batch_id(batch_id)?;
        let detail = self
            .repository
            .find_detail(project_id, &batch_id)
            .await?
            .ok_or_else(|| ProductionQueueError::NotFound(batch_id.as_str().to_owned()))?;
        if detail.batch.archived_at.is_some() {
            return Err(ProductionQueueError::InvalidState(
                "restore the archived production batch before requeueing an item".to_owned(),
            ));
        }
        ensure_batch_not_active(&detail, "requeue an item in")?;
        let logical_total = build_retry_lineages(&detail.items)
            .map_err(ProductionQueueError::InvalidState)?
            .len();
        if logical_total > MAX_PRODUCTION_BATCH_ITEMS {
            return Err(ProductionQueueError::InvalidState(format!(
                "production batch contains more than the maximum {MAX_PRODUCTION_BATCH_ITEMS} logical items"
            )));
        }
        let source = detail
            .items
            .iter()
            .find(|item| item.id.as_str() == item_id)
            .ok_or_else(|| ProductionQueueError::NotFound(item_id.to_owned()))?;
        self.ensure_new_generation_allowed(&source.workflow_version_id, &source.recipe_id)
            .await?;
        if find_retry_item(&detail.items, source.id.as_str()).is_some() {
            return Ok(detail);
        }
        if submission_is_uncertain(source)
            || (require_safe_source && !is_safe_requeue_source(source))
        {
            return Err(ProductionQueueError::InvalidState(
                "this production item is not safe to requeue automatically; review the failure and inputs instead"
                    .to_owned(),
            ));
        }
        let ordinal = detail
            .items
            .iter()
            .map(|item| item.ordinal)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or_else(|| {
                ProductionQueueError::InvalidState("production queue ordinal overflow".to_owned())
            })?;
        let now = self.clock.now();
        let source_values = self
            .prepare_queue_values(
                &detail.batch.project_id,
                &source.workflow_version_id,
                &source.recipe_id,
                &source.values_json,
            )
            .await?;
        let mut retry = build_retry_item(source, &batch_id, ordinal, now);
        retry
            .values_json
            .as_object_mut()
            .expect("validated queue inputs are an object")
            .extend(
                generation_values_to_json(&source_values)
                    .as_object()
                    .expect("serialized queue inputs are an object")
                    .clone(),
            );
        if !self
            .shot_batch_repository
            .append_requeue_item_with_binding(&retry, source.id.as_str(), now)
            .await?
        {
            self.repository.append_requeue_item(&retry, now).await?;
        }
        self.get(project_id, batch_id.as_str()).await
    }

    pub async fn requeue_item_by_item(
        &self,
        project_id: &str,
        item_id: &str,
    ) -> Result<ProductionBatchDetail, ProductionQueueError> {
        let batches = self.list(project_id).await?;
        for batch in batches {
            let Some(detail) = self.repository.find_detail(project_id, &batch.id).await? else {
                continue;
            };
            if detail.items.iter().any(|item| item.id.as_str() == item_id) {
                return self
                    .requeue_item(project_id, batch.id.as_str(), item_id)
                    .await;
            }
        }
        Err(ProductionQueueError::NotFound(item_id.to_owned()))
    }

    pub async fn ensure_startup_recovery(
        self: &Arc<Self>,
        admission: Arc<
            crate::application::production_start_admission_service::ProductionStartAdmissionService,
        >,
    ) -> Result<(), ProductionQueueError> {
        self.startup_recovery
            .get_or_try_init(|| async {
                if !self.recover_startup_queue().await? {
                    return Err(ProductionQueueError::InvalidState(
                        "startup recovery requires all live queue runners to finish".to_owned(),
                    ));
                }
                tokio::spawn(Arc::clone(self).run_deferred_starts(admission));
                Ok(())
            })
            .await
            .copied()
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
    async fn recover_startup_queue(self: &Arc<Self>) -> Result<bool, ProductionQueueError> {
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

    fn spawn_if_needed(self: &Arc<Self>, project_id: String, batch_id: ProductionBatchId) {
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

    async fn run_loop(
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
                    let mut auto_retried = false;
                    if retry_candidate {
                        let expected = self.get(project_id, batch_id.as_str()).await?;
                        if expected.batch.status == ProductionBatchStatus::Paused
                            && expected.batch.archived_at.is_none()
                        {
                            if let Some((adapter, _)) = self.auto_free_vram.get() {
                                let _ = adapter.free_memory(true, true).await;
                            }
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
                    let has_more = auto_retried
                        || detail
                            .items
                            .iter()
                            .any(|i| i.status == ProductionBatchItemStatus::Pending);
                    if has_more && prefs.auto_free_vram_between_items {
                        if let Some((adapter, _)) = self.auto_free_vram.get() {
                            let _ = adapter.free_memory(true, true).await;
                        }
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
                    if let Err(error) = self.task_recovery_service.reconcile_active().await {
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
                if !self
                    .repository
                    .set_item_dispatching(&next.id, self.clock.now())
                    .await?
                {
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
    async fn finish_item_and_settle_batch(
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

    async fn retry_identity(
        &self,
        detail: &ProductionBatchDetail,
        item: &ProductionBatchItem,
    ) -> Result<(Option<u32>, Option<String>), ProductionQueueError> {
        let Some(source_item_id) = item.retry_of_item_id.as_deref() else {
            return Ok((None, None));
        };
        let source_item = detail
            .items
            .iter()
            .find(|candidate| candidate.id.as_str() == source_item_id)
            .ok_or_else(|| {
                ProductionQueueError::InvalidState(format!(
                    "retry source production item {source_item_id} is missing"
                ))
            })?;
        if submission_is_uncertain(source_item) {
            return Err(ProductionQueueError::InvalidState(
                UNCERTAIN_RETRY_MESSAGE.to_owned(),
            ));
        }
        // Cancelling a pending item creates no Task. Its explicit retry is
        // the first submission, not a retry of a nonexistent Task. Keep the
        // queue lineage and the child's own idempotency key nonetheless.
        if source_item.status == ProductionBatchItemStatus::Cancelled
            && source_item.task_id.is_none()
        {
            return Ok((None, None));
        }
        let parent_task_id = source_item.task_id.as_deref().ok_or_else(|| {
            ProductionQueueError::InvalidState(format!(
                "retry source production item {source_item_id} has no parent task"
            ))
        })?;
        let parent_task_id_parsed = TaskId::parse(parent_task_id.to_owned())
            .map_err(|error| ProductionQueueError::InvalidState(error.to_string()))?;
        let parent_task = self
            .task_repository
            .find_by_id(&parent_task_id_parsed)
            .await?
            .ok_or_else(|| {
                ProductionQueueError::InvalidState(format!(
                    "retry parent task {parent_task_id} is missing"
                ))
            })?;
        if parent_task.error.as_ref().is_some_and(|error| {
            submission_failure_is_uncertain(Some(&error.code), Some(&error.message))
        }) {
            return Err(ProductionQueueError::InvalidState(
                UNCERTAIN_RETRY_MESSAGE.to_owned(),
            ));
        }
        let attempt = parent_task
            .submission_attempt
            .checked_add(1)
            .ok_or_else(|| {
                ProductionQueueError::InvalidState("submission attempt overflow".to_owned())
            })?;
        Ok((Some(attempt), Some(parent_task_id.to_owned())))
    }

    async fn direct_retry_identity(
        &self,
        project_id: &str,
        context: Option<&DirectGenerationContext>,
    ) -> Result<(Option<u32>, Option<String>), ProductionQueueError> {
        let Some(parent_task_id) = context.and_then(|context| context.parent_task_id.as_deref())
        else {
            return Ok((None, None));
        };
        let task_id = TaskId::parse(parent_task_id.to_owned())
            .map_err(|error| ProductionQueueError::InvalidState(error.to_string()))?;
        let task = self
            .task_repository
            .find_by_id(&task_id)
            .await?
            .ok_or_else(|| {
                ProductionQueueError::InvalidState(format!(
                    "retry parent task {parent_task_id} is missing"
                ))
            })?;
        if task.project_id != project_id || task.status != TaskStatus::Failed {
            return Err(ProductionQueueError::InvalidState(
                "retry parent task must remain a failed Task in the same project".to_owned(),
            ));
        }
        if task.error.as_ref().is_some_and(|error| {
            submission_failure_is_uncertain(Some(&error.code), Some(&error.message))
        }) {
            return Err(ProductionQueueError::InvalidState(
                UNCERTAIN_RETRY_MESSAGE.to_owned(),
            ));
        }
        let attempt = task.submission_attempt.checked_add(1).ok_or_else(|| {
            ProductionQueueError::InvalidState("submission attempt overflow".to_owned())
        })?;
        Ok((Some(attempt), Some(parent_task_id.to_owned())))
    }
}

fn find_admission_blocker(
    running: &[ProductionBatch],
    active: &[ActiveProductionItem],
    excluded_batch_id: Option<&str>,
) -> Option<ProductionAdmissionView> {
    if let Some(record) = active
        .iter()
        .find(|record| Some(record.batch.id.as_str()) != excluded_batch_id)
    {
        return Some(ProductionAdmissionView {
            busy: true,
            batch_id: Some(record.batch.id.as_str().to_owned()),
            project_id: Some(record.batch.project_id.clone()),
            batch_name: Some(record.batch.name.clone()),
            active_task_id: record.item.task_id.clone(),
        });
    }
    running
        .iter()
        .find(|batch| Some(batch.id.as_str()) != excluded_batch_id)
        .map(|batch| ProductionAdmissionView {
            busy: true,
            batch_id: Some(batch.id.as_str().to_owned()),
            project_id: Some(batch.project_id.clone()),
            batch_name: Some(batch.name.clone()),
            active_task_id: None,
        })
}

#[derive(Debug, Default, PartialEq, Eq)]
struct RecoverySelection {
    primary_batch_id: Option<String>,
    conflict: bool,
}

fn select_recovery(
    running: &[ProductionBatch],
    active: &[ActiveProductionItem],
) -> RecoverySelection {
    if active.len() > 1 {
        return RecoverySelection {
            primary_batch_id: None,
            conflict: true,
        };
    }
    if let Some(record) = active.first() {
        return RecoverySelection {
            primary_batch_id: Some(record.batch.id.as_str().to_owned()),
            conflict: false,
        };
    }
    RecoverySelection {
        primary_batch_id: running.first().map(|batch| batch.id.as_str().to_owned()),
        conflict: false,
    }
}

fn ensure_batch_not_active(
    detail: &ProductionBatchDetail,
    action: &str,
) -> Result<(), ProductionQueueError> {
    let has_active_item = detail.items.iter().any(|item| {
        matches!(
            item.status,
            ProductionBatchItemStatus::Dispatching | ProductionBatchItemStatus::Dispatched
        )
    });
    if detail.batch.status == ProductionBatchStatus::Running || has_active_item {
        return Err(ProductionQueueError::InvalidState(format!(
            "pause the production batch and wait for the active task to finish before attempting to {action} it"
        )));
    }
    Ok(())
}

const UNCERTAIN_RETRY_MESSAGE: &str = "上一次提交结果未确认，请先核对 ComfyUI 中的原任务。";

pub(crate) fn submission_failure_is_uncertain(code: Option<&str>, message: Option<&str>) -> bool {
    matches!(
        code,
        Some("SUBMISSION_STATE_UNCERTAIN" | "QUEUE_DISPATCH_UNCERTAIN")
    ) || (code == Some("COMFY_OFFLINE")
        && message.is_some_and(|message| {
            message.starts_with("POST /prompt submission outcome is unknown for execution ")
        }))
}

pub(crate) fn submission_is_uncertain(item: &ProductionBatchItem) -> bool {
    submission_failure_is_uncertain(item.error_code.as_deref(), item.error_message.as_deref())
}

fn is_safe_requeue_source(item: &ProductionBatchItem) -> bool {
    if submission_is_uncertain(item) || ensure_restored_execution_known(&item.values_json).is_err()
    {
        return false;
    }
    match item.status {
        ProductionBatchItemStatus::Cancelled => true,
        ProductionBatchItemStatus::Failed | ProductionBatchItemStatus::Skipped => item
            .error_code
            .as_deref()
            .map(is_transient_requeue_error)
            .unwrap_or(false),
        _ => false,
    }
}

fn find_retry_item<'a>(
    items: &'a [ProductionBatchItem],
    source_item_id: &str,
) -> Option<&'a ProductionBatchItem> {
    items
        .iter()
        .find(|item| item.retry_of_item_id.as_deref() == Some(source_item_id))
}

const PARTIAL_STATUS_RESOLVED: &str = "RESOLVED";
const PARTIAL_STATUS_AUTO_RESUMABLE: &str = "AUTO_RESUMABLE";
const PARTIAL_STATUS_REVIEW_REQUIRED: &str = "REVIEW_REQUIRED";
const PARTIAL_STATUS_PENDING: &str = "PENDING";
const PARTIAL_STATUS_ACTIVE: &str = "ACTIVE";
const PARTIAL_ELIGIBILITY_NONE: &str = "NONE";
const PARTIAL_ELIGIBILITY_AUTO_RESUMABLE: &str = "AUTO_RESUMABLE";
const PARTIAL_ELIGIBILITY_REVIEW_REQUIRED: &str = "REVIEW_REQUIRED";
const PARTIAL_ELIGIBILITY_BLOCKED: &str = "BLOCKED";

pub(crate) fn build_retry_lineages(
    items: &[ProductionBatchItem],
) -> Result<Vec<RetryLineage>, String> {
    let edges = items
        .iter()
        .map(|item| RetryLineageEdge {
            item_id: item.id.as_str().to_owned(),
            parent_item_id: item.retry_of_item_id.clone(),
            ordinal: i64::from(item.ordinal),
        })
        .collect::<Vec<_>>();
    build_retry_lineages_from_edges(&edges)
}

pub(crate) fn build_retry_lineages_from_edges(
    items: &[RetryLineageEdge],
) -> Result<Vec<RetryLineage>, String> {
    let mut items_by_id = HashMap::with_capacity(items.len());
    for item in items {
        if items_by_id.insert(item.item_id.as_str(), item).is_some() {
            return Err(retry_lineage_error("duplicate item id"));
        }
    }

    let mut children = HashMap::with_capacity(items.len());
    for item in items {
        let Some(parent_id) = item.parent_item_id.as_deref() else {
            continue;
        };
        if !items_by_id.contains_key(parent_id) {
            return Err(retry_lineage_error(format!(
                "missing parent {parent_id} for {}",
                item.item_id
            )));
        }
        if children.insert(parent_id, item.item_id.as_str()).is_some() {
            return Err(retry_lineage_error(format!(
                "multiple children for parent {parent_id}"
            )));
        }
    }

    let mut roots = items
        .iter()
        .filter(|item| item.parent_item_id.is_none())
        .map(|item| item.item_id.as_str())
        .collect::<Vec<_>>();
    roots.sort_by_key(|id| items_by_id.get(id).map(|item| item.ordinal));
    if !items.is_empty() && roots.is_empty() {
        return Err(retry_lineage_error("no root item"));
    }

    let mut visited = HashSet::with_capacity(items.len());
    let mut lineages = Vec::with_capacity(roots.len());
    for root_id in roots {
        let mut current_id = root_id;
        let mut attempt_count = 0;
        loop {
            if !visited.insert(current_id) {
                return Err(retry_lineage_error(format!(
                    "cycle detected at {current_id}"
                )));
            }
            attempt_count += 1;
            let Some(child_id) = children.get(current_id).copied() else {
                break;
            };
            current_id = child_id;
        }
        lineages.push(RetryLineage {
            root_item_id: root_id.to_owned(),
            leaf_item_id: current_id.to_owned(),
            attempt_count,
        });
    }
    if visited.len() != items.len() {
        return Err(retry_lineage_error("unreachable item or cycle detected"));
    }
    Ok(lineages)
}

pub(crate) fn build_partial_resume_plan(
    detail: &ProductionBatchDetail,
) -> Result<ProductionPartialResumePlan, String> {
    let lineages = build_retry_lineages(&detail.items)?;
    let items_by_id = detail
        .items
        .iter()
        .map(|item| (item.id.as_str(), item))
        .collect::<HashMap<_, _>>();
    let mut resolved = 0;
    let mut auto_resumable = 0;
    let mut review_required = 0;
    let mut pending = 0;
    let mut active = 0;
    let mut entries = Vec::with_capacity(lineages.len());

    for lineage in lineages {
        let root = items_by_id
            .get(lineage.root_item_id.as_str())
            .ok_or_else(|| retry_lineage_error("root item disappeared while building plan"))?;
        let leaf = items_by_id
            .get(lineage.leaf_item_id.as_str())
            .ok_or_else(|| retry_lineage_error("leaf item disappeared while building plan"))?;
        let (status, eligibility) = partial_resume_state(leaf);
        match status {
            PARTIAL_STATUS_RESOLVED => resolved += 1,
            PARTIAL_STATUS_AUTO_RESUMABLE => auto_resumable += 1,
            PARTIAL_STATUS_REVIEW_REQUIRED => review_required += 1,
            PARTIAL_STATUS_PENDING => pending += 1,
            PARTIAL_STATUS_ACTIVE => active += 1,
            _ => unreachable!("partial resume state is closed over"),
        }
        entries.push(ProductionPartialResumeEntry {
            root_item_id: lineage.root_item_id,
            leaf_item_id: lineage.leaf_item_id,
            ordinal: root.ordinal,
            attempt_count: lineage.attempt_count,
            status: status.to_owned(),
            task_id: leaf.task_id.clone(),
            error_code: leaf.error_code.clone(),
            error_message: leaf.error_message.clone(),
            eligibility: eligibility.to_owned(),
        });
    }

    Ok(ProductionPartialResumePlan {
        batch_id: detail.batch.id.as_str().to_owned(),
        logical_total: entries.len(),
        attempt_total: detail.items.len(),
        resolved,
        auto_resumable,
        review_required,
        pending,
        active,
        can_resume: detail.batch.archived_at.is_none()
            && detail.batch.status != ProductionBatchStatus::Running
            && pending == 0
            && active == 0
            && auto_resumable > 0,
        entries,
    })
}

fn partial_resume_state(item: &ProductionBatchItem) -> (&'static str, &'static str) {
    match item.status {
        ProductionBatchItemStatus::Succeeded => (PARTIAL_STATUS_RESOLVED, PARTIAL_ELIGIBILITY_NONE),
        ProductionBatchItemStatus::Pending => (PARTIAL_STATUS_PENDING, PARTIAL_ELIGIBILITY_BLOCKED),
        ProductionBatchItemStatus::Dispatching | ProductionBatchItemStatus::Dispatched => {
            (PARTIAL_STATUS_ACTIVE, PARTIAL_ELIGIBILITY_BLOCKED)
        }
        ProductionBatchItemStatus::Failed
        | ProductionBatchItemStatus::Cancelled
        | ProductionBatchItemStatus::Skipped
            if is_safe_requeue_source(item) =>
        {
            (
                PARTIAL_STATUS_AUTO_RESUMABLE,
                PARTIAL_ELIGIBILITY_AUTO_RESUMABLE,
            )
        }
        ProductionBatchItemStatus::Failed
        | ProductionBatchItemStatus::Cancelled
        | ProductionBatchItemStatus::Skipped => (
            PARTIAL_STATUS_REVIEW_REQUIRED,
            PARTIAL_ELIGIBILITY_REVIEW_REQUIRED,
        ),
    }
}

fn build_retry_item(
    source: &ProductionBatchItem,
    batch_id: &ProductionBatchId,
    ordinal: u32,
    now: chrono::DateTime<chrono::Utc>,
) -> ProductionBatchItem {
    let id = ProductionBatchItemId::new();
    let mut values_json = source.values_json.clone();
    let workflow_batch = direct_generation_context_from_json(&source.values_json)
        .ok()
        .flatten()
        .is_some_and(|context| is_workflow_execution_batch(&context));
    if let Some(context) = values_json
        .get_mut(DIRECT_GENERATION_CONTEXT_KEY)
        .and_then(Value::as_object_mut)
    {
        if workflow_batch {
            context.insert(
                "executionType".to_owned(),
                json!(ExecutionType::WorkflowBatch),
            );
        }
        context.insert(
            "submissionIdempotencyKey".to_owned(),
            json!(format!("production-item:{}", id.as_str())),
        );
    }
    ProductionBatchItem {
        id,
        batch_id: batch_id.clone(),
        ordinal,
        workflow_version_id: source.workflow_version_id.clone(),
        recipe_id: source.recipe_id.clone(),
        values_json,
        status: ProductionBatchItemStatus::Pending,
        task_id: None,
        retry_of_item_id: Some(source.id.as_str().to_owned()),
        error_code: None,
        error_message: None,
        created_at: now,
        updated_at: now,
    }
}

fn retry_lineage_error(reason: impl AsRef<str>) -> String {
    format!("{PRODUCTION_RETRY_LINEAGE_INVALID}: {}", reason.as_ref())
}

fn is_transient_requeue_error(code: &str) -> bool {
    matches!(
        code,
        "COMFY_OFFLINE"
            | "COMFY_TIMEOUT"
            | "COMFY_STREAM_DISCONNECTED"
            | "COMFY_IMAGE_UPLOAD_FAILED"
            | "COMFY_INPUT_UPLOAD_FAILED"
            | "EXECUTION_INTERRUPTED"
    )
}

fn reference_manifest_for_values(
    workflow_id: &str,
    recipe: &Recipe,
    values: &BTreeMap<String, GenerationInputValue>,
) -> Result<Option<ReferenceManifest>, ProductionQueueError> {
    let Some((key, input)) = recipe
        .inputs
        .iter()
        .find(|(_, input)| matches!(input, InputDefinition::Images { .. }))
    else {
        return Ok(None);
    };
    let InputDefinition::Images {
        min_items,
        max_items,
        ..
    } = input
    else {
        return Err(ProductionQueueError::InvalidInput(format!(
            "Recipe input {key} must be plural images"
        )));
    };
    let Some(value) = values.get(key) else {
        return Ok(None);
    };
    let GenerationInputValue::ImageAssets(asset_ids) = value else {
        return Err(ProductionQueueError::InvalidInput(format!(
            "Recipe input {key} must be an ordered image asset array"
        )));
    };
    let bounds = ref2va_image_bounds(workflow_id, recipe)
        .map_err(ProductionQueueError::InvalidInput)?
        .unwrap_or((*min_items, *max_items));
    validate_ordered_reference_ids(asset_ids, Some(bounds))
        .map_err(ProductionQueueError::InvalidInput)?;
    Ok(Some(reference_manifest(key, asset_ids)))
}

fn should_pause_after_terminal(
    status: ProductionBatchItemStatus,
    error_code: Option<&str>,
    continue_on_failure: bool,
) -> bool {
    // A user cancellation is not a failure: the batch moves on to the next
    // item instead of pausing.
    !matches!(
        status,
        ProductionBatchItemStatus::Succeeded | ProductionBatchItemStatus::Cancelled
    ) && (!continue_on_failure || is_safety_blocking_failure(error_code))
}

fn is_safety_blocking_failure(error_code: Option<&str>) -> bool {
    matches!(
        error_code,
        Some(
            "COMFY_OFFLINE"
                | NODE_INCOMPATIBLE
                | "COMFY_STREAM_DISCONNECTED"
                | "SUBMISSION_STATE_UNCERTAIN"
                | "QUEUE_DISPATCH_UNCERTAIN"
                | "EXECUTION_ADMISSION_UNAVAILABLE"
        )
    )
}

fn normalize_queue_failure_code<'a>(
    code: Option<&'a str>,
    message: Option<&str>,
) -> Option<&'a str> {
    if code == Some("EXECUTION_ERROR")
        && message.is_some_and(|message| execution_error_code(message) == NODE_INCOMPATIBLE)
    {
        Some(NODE_INCOMPATIBLE)
    } else {
        code
    }
}

fn generation_start_error_code(error: &GenerationServiceError) -> &'static str {
    match error {
        GenerationServiceError::DefinitionNotFound { .. } => "GENERATION_DEFINITION_NOT_FOUND",
        GenerationServiceError::Repository(_) => "QUEUE_REPOSITORY_ERROR",
        GenerationServiceError::Compile(_) => "QUEUE_COMPILE_ERROR",
        GenerationServiceError::InputPrepare(error) => error.code(),
        GenerationServiceError::Snapshot(_) => "SNAPSHOT_ERROR",
        GenerationServiceError::InvalidModelVersionId(_) => "MODEL_VERSION_ID_INVALID",
        GenerationServiceError::ModelVersionNotFound(_) => "MODEL_VERSION_NOT_FOUND",
        GenerationServiceError::InvalidProvenanceContext(_) => "PROVENANCE_CONTEXT_INVALID",
        GenerationServiceError::ProvenanceCapture(_) => "PROVENANCE_CAPTURE_ERROR",
        GenerationServiceError::Domain(_) => "TASK_DOMAIN_ERROR",
        GenerationServiceError::Comfy(error) => match error.kind() {
            "OFFLINE" => "COMFY_OFFLINE",
            "TIMEOUT" => "COMFY_TIMEOUT",
            "INCOMPATIBLE" => "COMFY_INCOMPATIBLE",
            "PROTOCOL_ERROR" => "COMFY_PROTOCOL_ERROR",
            "WORKFLOW_VALIDATION" => "WORKFLOW_VALIDATION_FAILED",
            "STREAM_DISCONNECTED" => "COMFY_STREAM_DISCONNECTED",
            "HISTORY_NOT_FOUND" => "HISTORY_NOT_FOUND",
            "OUTPUT_DOWNLOAD_FAILED" => "OUTPUT_DOWNLOAD_FAILED",
            "OUTPUT_TOO_LARGE" => "OUTPUT_TOO_LARGE",
            "IMAGE_UPLOAD_FAILED" => "COMFY_IMAGE_UPLOAD_FAILED",
            "INPUT_UPLOAD_FAILED" => "COMFY_INPUT_UPLOAD_FAILED",
            "INPUT_UPLOAD_TOO_LARGE" => "COMFY_INPUT_UPLOAD_TOO_LARGE",
            _ => "COMFY_ERROR",
        },
        GenerationServiceError::StreamDisconnected(_) => "COMFY_STREAM_DISCONNECTED",
        GenerationServiceError::OutputCollection(_) => "OUTPUT_COLLECTION_ERROR",
        GenerationServiceError::AssetImport(_) => "ASSET_IMPORT_ERROR",
        GenerationServiceError::TaskCreatedHook { .. } => "TASK_HOOK_ERROR",
        GenerationServiceError::ExecutionFailed { code, .. } if code == NODE_INCOMPATIBLE => {
            NODE_INCOMPATIBLE
        }
        GenerationServiceError::ExecutionFailed { .. } => "EXECUTION_ERROR",
    }
}

fn execution_preflight_issue(
    error: &GenerationServiceError,
) -> (
    String,
    Option<String>,
    Option<crate::application::generation_service::ExecutionFailureDetails>,
) {
    match error {
        GenerationServiceError::ExecutionFailed {
            code,
            message: _,
            details,
        } => (
            code.clone(),
            details.as_ref().and_then(execution_failure_target),
            details.clone(),
        ),
        GenerationServiceError::Compile(_) => ("EXECUTION_INPUT_INVALID".to_owned(), None, None),
        GenerationServiceError::InputPrepare(_) => {
            ("EXECUTION_ASSET_UNAVAILABLE".to_owned(), None, None)
        }
        GenerationServiceError::DefinitionNotFound { .. } => {
            ("WORKFLOW_RECIPE_NOT_FOUND".to_owned(), None, None)
        }
        _ => ("EXECUTION_PREFLIGHT_FAILED".to_owned(), None, None),
    }
}

fn execution_failure_target(
    details: &crate::application::generation_service::ExecutionFailureDetails,
) -> Option<String> {
    match (details.node_id.as_deref(), details.input_name.as_deref()) {
        (Some(node_id), Some(input_name)) => Some(format!("node={node_id} input={input_name}")),
        (Some(node_id), None) => Some(format!("node={node_id}")),
        (None, Some(input_name)) => Some(format!("input={input_name}")),
        (None, None) => None,
    }
}

fn is_submission_idempotency_conflict(error: &RepositoryError) -> bool {
    matches!(error, RepositoryError::Integrity { message } if message
        .contains("submission_idempotency_key"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SubmissionIdempotencyMatch {
    NoOverlap,
    Exact,
    Conflict,
}

fn classify_submission_idempotency(
    existing_keys: &[String],
    existing_logical_item_count: usize,
    requested_keys: &[String],
) -> SubmissionIdempotencyMatch {
    if !existing_keys
        .iter()
        .any(|existing| requested_keys.contains(existing))
    {
        return SubmissionIdempotencyMatch::NoOverlap;
    }

    let mut sorted_existing_keys = existing_keys.to_vec();
    let mut sorted_requested_keys = requested_keys.to_vec();
    sorted_existing_keys.sort_unstable();
    sorted_requested_keys.sort_unstable();
    if existing_logical_item_count == requested_keys.len()
        && existing_keys.len() == requested_keys.len()
        && sorted_existing_keys == sorted_requested_keys
    {
        SubmissionIdempotencyMatch::Exact
    } else {
        SubmissionIdempotencyMatch::Conflict
    }
}

pub(crate) fn generation_values_to_json(values: &BTreeMap<String, GenerationInputValue>) -> Value {
    let mut object = Map::new();
    for (key, value) in values {
        let value = match value {
            GenerationInputValue::Text(value) => json!({"type": "string", "value": value}),
            GenerationInputValue::Integer(value) => json!({"type": "integer", "value": value}),
            GenerationInputValue::Number(value) => json!({"type": "number", "value": value}),
            GenerationInputValue::Seed(SeedValue::Random) => json!({"type": "seed_random"}),
            GenerationInputValue::Seed(SeedValue::Fixed(value)) => {
                json!({"type": "seed_fixed", "value": value.to_string()})
            }
            GenerationInputValue::ImageAsset(asset_id) => {
                json!({"type": "image_asset", "assetId": asset_id.as_str()})
            }
            GenerationInputValue::ImageAssets(asset_ids) => json!({
                "type": "image_assets",
                "assetIds": asset_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>()
            }),
            GenerationInputValue::VideoAsset(asset_id) => {
                json!({"type": "video_asset", "assetId": asset_id.as_str()})
            }
            GenerationInputValue::AudioAsset(asset_id) => {
                json!({"type": "audio_asset", "assetId": asset_id.as_str()})
            }
            GenerationInputValue::VideoAssets(asset_ids) => json!({
                "type": "video_assets",
                "assetIds": asset_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>()
            }),
            GenerationInputValue::AudioAssets(asset_ids) => json!({
                "type": "audio_assets",
                "assetIds": asset_ids.iter().map(|id| id.as_str()).collect::<Vec<_>>()
            }),
        };
        object.insert(key.clone(), value);
    }
    Value::Object(object)
}

fn normalize_direct_context_id(
    value: Option<String>,
    field: &str,
) -> Result<Option<String>, ProductionQueueError> {
    let normalized = value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    if value.is_some() && normalized.is_none() {
        return Err(ProductionQueueError::InvalidInput(format!(
            "direct generation {field} must not be blank"
        )));
    }
    Ok(normalized)
}

fn normalize_direct_context_stage(
    value: Option<String>,
) -> Result<Option<String>, ProductionQueueError> {
    normalize_direct_context_id(value, "stage")?
        .map(|stage| {
            ShotStage::try_from_str(&stage)
                .map(|stage| stage.as_str().to_owned())
                .map_err(|error| ProductionQueueError::InvalidInput(error.to_string()))
        })
        .transpose()
}

fn direct_context_values_json(
    values: &BTreeMap<String, GenerationInputValue>,
    context: &DirectGenerationContext,
) -> Value {
    let mut object = match generation_values_to_json(values) {
        Value::Object(object) => object,
        Value::Array(_) | Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
            unreachable!("generation values must serialize as a JSON object")
        }
    };
    object.insert(DIRECT_GENERATION_CONTEXT_KEY.to_owned(), json!(context));
    Value::Object(object)
}

fn direct_generation_context_from_json(
    value: &Value,
) -> Result<Option<DirectGenerationContext>, String> {
    let Some(context) = value
        .as_object()
        .and_then(|object| object.get(DIRECT_GENERATION_CONTEXT_KEY))
    else {
        return Ok(None);
    };
    serde_json::from_value(context.clone())
        .map(Some)
        .map_err(|error| format!("direct generation context is invalid: {error}"))
}

fn is_workflow_execution_batch(context: &DirectGenerationContext) -> bool {
    match context.execution_type {
        Some(ExecutionType::WorkflowBatch) => true,
        Some(ExecutionType::Direct) => false,
        None => context
            .submission_idempotency_key
            .as_deref()
            .is_some_and(|key| key.starts_with("workflow-execution-batch:")),
    }
}

pub fn execution_summary_from_json(values_json: &Value) -> Option<ExecutionSummary> {
    direct_generation_context_from_json(values_json)
        .ok()
        .flatten()?
        .execution_summary
}

fn build_execution_summary(
    definition: &GenerationDefinition,
    recipe: &Recipe,
    values: &BTreeMap<String, GenerationInputValue>,
    sources: &BTreeMap<String, ExecutionValueSource>,
    created_at: chrono::DateTime<chrono::Utc>,
) -> ExecutionSummary {
    let inputs = values
        .iter()
        .map(|(semantic_field, value)| {
            let (value_type, value_summary) = execution_value_summary(value);
            let targets = recipe
                .bindings
                .iter()
                .filter(|binding| binding.source == *semantic_field)
                .map(|binding| ExecutionInputTarget {
                    node: binding.target.node.clone(),
                    input: binding.target.input.clone(),
                })
                .collect();
            ExecutionInputSummary {
                semantic_field: semantic_field.clone(),
                targets,
                value_type: value_type.to_owned(),
                value_summary,
                source: sources
                    .get(semantic_field)
                    .copied()
                    .unwrap_or(ExecutionValueSource::WorkflowDefault),
            }
        })
        .collect();

    ExecutionSummary {
        workflow_id: definition.workflow_id.clone(),
        workflow_version_id: definition.workflow_version_id.clone(),
        workflow_version: definition.workflow_version.clone(),
        recipe_id: definition.recipe_id.clone(),
        recipe_version: definition.recipe_version.clone(),
        created_at: created_at.to_rfc3339(),
        runtime_schema_source: "LIVE_COMFYUI".to_owned(),
        preflight_status: "READY".to_owned(),
        inputs,
    }
}

fn execution_value_summary(value: &GenerationInputValue) -> (&'static str, String) {
    match value {
        GenerationInputValue::Text(value) => ("string", value.clone()),
        GenerationInputValue::Integer(value) => ("integer", value.to_string()),
        GenerationInputValue::Number(value) => ("number", value.to_string()),
        GenerationInputValue::Seed(SeedValue::Random) => ("seed", "Random".to_owned()),
        GenerationInputValue::Seed(SeedValue::Fixed(value)) => ("seed", value.to_string()),
        GenerationInputValue::ImageAsset(id) => ("image_asset", format!("Asset {}", id.as_str())),
        GenerationInputValue::ImageAssets(ids) => (
            "image_assets",
            ids.iter()
                .map(|id| format!("Asset {}", id.as_str()))
                .collect::<Vec<_>>()
                .join(", "),
        ),
        GenerationInputValue::VideoAsset(id) => ("video_asset", format!("Asset {}", id.as_str())),
        GenerationInputValue::AudioAsset(id) => ("audio_asset", format!("Asset {}", id.as_str())),
        GenerationInputValue::VideoAssets(ids) => (
            "video_assets",
            ids.iter()
                .map(|id| format!("Asset {}", id.as_str()))
                .collect::<Vec<_>>()
                .join(", "),
        ),
        GenerationInputValue::AudioAssets(ids) => (
            "audio_assets",
            ids.iter()
                .map(|id| format!("Asset {}", id.as_str()))
                .collect::<Vec<_>>()
                .join(", "),
        ),
    }
}

pub(crate) fn freeze_random_seed_values(
    values: BTreeMap<String, GenerationInputValue>,
    recipe: &Recipe,
) -> Result<BTreeMap<String, GenerationInputValue>, String> {
    let mut resolver = SeedResolver::default();
    values
        .into_iter()
        .map(|(key, value)| {
            let value = match value {
                GenerationInputValue::Seed(seed @ SeedValue::Random) => {
                    let Some(InputDefinition::Seed { min, max, .. }) = recipe.inputs.get(&key)
                    else {
                        return Err(format!(
                            "seed input \"{key}\" is not declared as a Recipe seed input"
                        ));
                    };
                    let resolved = resolver.resolve(&key, &seed, *min, *max);
                    GenerationInputValue::Seed(SeedValue::Fixed(resolved))
                }
                GenerationInputValue::Seed(seed @ SeedValue::Fixed(value)) => {
                    let Some(InputDefinition::Seed { min, max, .. }) = recipe.inputs.get(&key)
                    else {
                        return Err(format!(
                            "seed input \"{key}\" is not declared as a Recipe seed input"
                        ));
                    };
                    if min.is_some_and(|min| value < min) || max.is_some_and(|max| value > max) {
                        return Err(format!(
                            "seed input \"{key}\" value {value} is outside the Recipe range"
                        ));
                    }
                    GenerationInputValue::Seed(seed)
                }
                other => other,
            };
            Ok((key, value))
        })
        .collect()
}

pub(crate) fn ensure_restored_execution_known(value: &Value) -> Result<(), ProductionQueueError> {
    if value
        .get(DIRECT_GENERATION_CONTEXT_KEY)
        .and_then(|context| context.get(RESTORED_EXECUTION_UNKNOWN))
        .and_then(Value::as_bool)
        == Some(true)
    {
        return Err(ProductionQueueError::InvalidState(
            "restored item has unknown execution metadata; prepare a new batch explicitly instead of retrying historical input".to_owned(),
        ));
    }
    Ok(())
}

pub(crate) fn generation_values_from_json(
    value: &Value,
) -> Result<BTreeMap<String, GenerationInputValue>, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "production queue values must be a JSON object".to_owned())?;
    object
        .iter()
        .filter(|(key, _)| key.as_str() != DIRECT_GENERATION_CONTEXT_KEY)
        .map(|(key, value)| Ok((key.clone(), generation_value_from_json(key, value)?)))
        .collect()
}

fn generation_value_from_json(key: &str, value: &Value) -> Result<GenerationInputValue, String> {
    let object = value
        .as_object()
        .ok_or_else(|| format!("production queue value for {key} must be an object"))?;
    let kind = object
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("production queue value for {key} requires type"))?;
    match kind {
        "string" => Ok(GenerationInputValue::Text(required_string(
            object, "value", key,
        )?)),
        "integer" => Ok(GenerationInputValue::Integer(
            object
                .get("value")
                .and_then(Value::as_i64)
                .ok_or_else(|| format!("production queue integer for {key} is invalid"))?,
        )),
        "number" => {
            let value = object
                .get("value")
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("production queue number for {key} is invalid"))?;
            if !value.is_finite() {
                return Err(format!("production queue number for {key} is invalid"));
            }
            Ok(GenerationInputValue::Number(value))
        }
        "seed_random" => Ok(GenerationInputValue::Seed(SeedValue::Random)),
        "seed_fixed" => Ok(GenerationInputValue::Seed(SeedValue::Fixed(
            required_string(object, "value", key)?
                .parse::<u64>()
                .map_err(|_| format!("production queue seed for {key} is invalid"))?,
        ))),
        "image_asset" => Ok(GenerationInputValue::ImageAsset(parse_asset(
            object, "assetId", key,
        )?)),
        "video_asset" => Ok(GenerationInputValue::VideoAsset(parse_asset(
            object, "assetId", key,
        )?)),
        "audio_asset" => Ok(GenerationInputValue::AudioAsset(parse_asset(
            object, "assetId", key,
        )?)),
        "image_assets" => Ok(GenerationInputValue::ImageAssets(parse_assets(
            object, key,
        )?)),
        "video_assets" => Ok(GenerationInputValue::VideoAssets(parse_assets(
            object, key,
        )?)),
        "audio_assets" => Ok(GenerationInputValue::AudioAssets(parse_assets(
            object, key,
        )?)),
        other => Err(format!(
            "unsupported production queue value type {other} for {key}"
        )),
    }
}

fn required_string(object: &Map<String, Value>, field: &str, key: &str) -> Result<String, String> {
    object
        .get(field)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("production queue value for {key} requires {field}"))
}

fn parse_asset(object: &Map<String, Value>, field: &str, key: &str) -> Result<AssetId, String> {
    AssetId::parse(required_string(object, field, key)?)
        .map_err(|error| format!("production queue asset for {key} is invalid: {error}"))
}

fn parse_assets(object: &Map<String, Value>, key: &str) -> Result<Vec<AssetId>, String> {
    let values = object
        .get("assetIds")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("production queue asset list for {key} is invalid"))?;
    values
        .iter()
        .map(|value| {
            let value = value.as_str().ok_or_else(|| {
                format!("production queue asset list for {key} contains a non-string id")
            })?;
            AssetId::parse(value.to_owned())
                .map_err(|error| format!("production queue asset for {key} is invalid: {error}"))
        })
        .collect()
}

fn parse_batch_id(value: &str) -> Result<ProductionBatchId, ProductionQueueError> {
    ProductionBatchId::parse(value.to_owned())
        .map_err(|error| ProductionQueueError::InvalidInput(error.to_string()))
}

fn validate_package_recipe_for_mode(mode: &str, recipe: &Recipe) -> Result<(), String> {
    if !recipe
        .outputs
        .iter()
        .any(|output| output.output_type == OutputType::Video)
    {
        return Err("selected Recipe must produce a video".to_owned());
    }

    let mut expected = vec![
        ("prompt", "textarea"),
        ("duration_seconds", "integer"),
        ("width", "integer"),
        ("height", "integer"),
        ("seed", "seed"),
    ];
    match mode {
        "FL2VA_TEXT_TO_VIDEO" => {}
        "FL2VA_IMAGE_TO_VIDEO" => expected.push(("first_frame", "image")),
        "FL2VA_FIRST_LAST" => {
            expected.push(("first_frame", "image"));
            expected.push(("last_frame", "image"));
        }
        "REF2VA_IMAGE" => expected.push(("reference_images", "images")),
        "REF2VA_AUDIO" => expected.push(("reference_audios", "audios")),
        "REF2VA_IMAGE_AUDIO" => {
            expected.push(("reference_images", "images"));
            expected.push(("reference_audios", "audios"));
        }
        "REF2VA_VIDEO_IMAGE" => {
            expected.push(("reference_images", "images"));
            expected.push(("reference_videos", "videos"));
        }
        _ => return Err(format!("unsupported package production mode: {mode}")),
    }

    for (key, expected_kind) in &expected {
        let input = recipe
            .inputs
            .get(*key)
            .ok_or_else(|| format!("Recipe is missing required package input {key}"))?;
        if input.kind() != *expected_kind {
            return Err(format!(
                "Recipe input {key} has kind {}, expected {expected_kind}",
                input.kind()
            ));
        }
    }

    let expected_keys = expected.iter().map(|(key, _)| *key).collect::<HashSet<_>>();
    for (key, input) in &recipe.inputs {
        if input_is_required(input) && !expected_keys.contains(key.as_str()) {
            return Err(format!(
                "Recipe requires unsupported package input {key} ({})",
                input.kind()
            ));
        }
    }
    Ok(())
}

fn input_is_required(input: &InputDefinition) -> bool {
    match input {
        InputDefinition::TextArea { required, .. }
        | InputDefinition::Integer { required, .. }
        | InputDefinition::Number { required, .. }
        | InputDefinition::Image { required, .. }
        | InputDefinition::Images { required, .. }
        | InputDefinition::Video { required, .. }
        | InputDefinition::Audio { required, .. }
        | InputDefinition::Videos { required, .. }
        | InputDefinition::Audios { required, .. } => *required,
        InputDefinition::Seed { .. } => true,
    }
}

#[derive(Debug)]
pub enum ProductionQueueError {
    InvalidInput(String),
    InvalidState(String),
    Busy(ProductionAdmissionView),
    NotFound(String),
    Repository(RepositoryError),
}

impl fmt::Display for ProductionQueueError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(message) => write!(formatter, "INVALID_INPUT: {message}"),
            Self::InvalidState(message) => {
                write!(formatter, "PRODUCTION_QUEUE_INVALID_STATE: {message}")
            }
            Self::Busy(_) => write!(
                formatter,
                "PRODUCTION_QUEUE_BUSY: A production queue is already running. Pause or finish it before starting another queue."
            ),
            Self::NotFound(id) => write!(formatter, "PRODUCTION_BATCH_NOT_FOUND: {id}"),
            Self::Repository(error) => write!(formatter, "{error}"),
        }
    }
}

impl Error for ProductionQueueError {}

impl From<RepositoryError> for ProductionQueueError {
    fn from(error: RepositoryError) -> Self {
        Self::Repository(error)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        build_partial_resume_plan, build_retry_item, build_retry_lineages,
        classify_submission_idempotency, direct_context_values_json,
        direct_generation_context_from_json, find_admission_blocker, find_retry_item,
        freeze_random_seed_values, generation_start_error_code, generation_values_from_json,
        generation_values_to_json, is_transient_requeue_error, reference_manifest_for_values,
        select_recovery, should_pause_after_terminal, validate_package_recipe_for_mode,
        SubmissionIdempotencyMatch,
    };
    use crate::application::generation_input_preparer::GenerationInputValue;
    use crate::application::generation_service::GenerationServiceError;
    use crate::application::ports::{ActiveProductionItem, ComfyAdapterError};
    use crate::domain::{
        AssetId, InputDefinition, OutputDefinition, OutputType, ProductionBatch,
        ProductionBatchDetail, ProductionBatchId, ProductionBatchItem, ProductionBatchItemId,
        ProductionBatchItemStatus, ProductionBatchStatus, Recipe, SeedDefault, SeedValue,
        WorkflowRef,
    };
    use chrono::Utc;
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn restored_unknown_execution_cannot_enter_queue_preparation() {
        let historical = json!({ "__ai_studio_direct_generation_context": {
            "executionType": "DIRECT", "restoredExecutionUnknown": true
        }});
        assert!(super::ensure_restored_execution_known(&historical).is_err());
        assert!(super::ensure_restored_execution_known(&json!({})).is_ok());
        assert!(super::ensure_restored_execution_known(&json!({
            "__ai_studio_direct_generation_context": { "executionType": "DIRECT" }
        }))
        .is_ok());
    }

    fn package_recipe(include_reference_audios: bool) -> Recipe {
        let mut inputs = BTreeMap::new();
        inputs.insert(
            "prompt".to_owned(),
            InputDefinition::TextArea {
                label: "Prompt".to_owned(),
                required: true,
                default: None,
            },
        );
        for key in ["duration_seconds", "width", "height"] {
            inputs.insert(
                key.to_owned(),
                InputDefinition::Integer {
                    label: key.to_owned(),
                    required: true,
                    default: None,
                    min: None,
                    max: None,
                    step: None,
                },
            );
        }
        inputs.insert(
            "seed".to_owned(),
            InputDefinition::Seed {
                label: "Seed".to_owned(),
                default: SeedDefault::Random,
                min: None,
                max: None,
            },
        );
        if include_reference_audios {
            inputs.insert(
                "reference_audios".to_owned(),
                InputDefinition::Audios {
                    label: "Reference audio".to_owned(),
                    required: true,
                    min_items: 1,
                    max_items: 3,
                },
            );
        }
        Recipe {
            schema_version: 1,
            id: "package-recipe".to_owned(),
            name: "Package recipe".to_owned(),
            workflow: WorkflowRef {
                file: "workflow.json".to_owned(),
            },
            inputs,
            bindings: Vec::new(),
            outputs: vec![OutputDefinition {
                id: "video".to_owned(),
                output_type: OutputType::Video,
                node: "video".to_owned(),
                required: true,
            }],
        }
    }

    #[test]
    fn package_mode_recipe_validation_checks_mode_specific_input_capability() {
        assert!(validate_package_recipe_for_mode("REF2VA_AUDIO", &package_recipe(true)).is_ok());
        let error = validate_package_recipe_for_mode("REF2VA_AUDIO", &package_recipe(false))
            .expect_err("audio mode must require the canonical audio input");
        assert!(error.contains("reference_audios"));
    }

    #[test]
    fn queue_values_round_trip_without_losing_seed_or_asset_identity() {
        let mut values = BTreeMap::new();
        values.insert(
            "prompt".to_owned(),
            GenerationInputValue::Text("hello".to_owned()),
        );
        values.insert(
            "seed".to_owned(),
            GenerationInputValue::Seed(SeedValue::Fixed(42)),
        );
        values.insert("strength".to_owned(), GenerationInputValue::Number(0.3));
        values.insert(
            "image".to_owned(),
            GenerationInputValue::ImageAsset(AssetId::parse("ast_test".to_owned()).unwrap()),
        );
        let json = generation_values_to_json(&values);
        assert_eq!(generation_values_from_json(&json).unwrap(), values);
    }

    #[test]
    fn direct_context_round_trip_keeps_recipe_values_and_explicit_ids_separate() {
        let values = [(
            "prompt".to_owned(),
            GenerationInputValue::Text("hello".to_owned()),
        )]
        .into_iter()
        .collect();
        let context = super::DirectGenerationContext {
            shot_id: Some("shot-1".to_owned()),
            stage: Some("video".to_owned()),
            prompt_version_id: Some("prompt-version-1".to_owned()),
            model_version_id: Some("model-version-1".to_owned()),
            tool_instance_id: Some("tool-instance-1".to_owned()),
            tool_version_id: Some("tool-version-1".to_owned()),
            execution_type: Some(super::ExecutionType::Direct),
            submission_idempotency_key: Some("submission-1".to_owned()),
            parent_task_id: Some("task-parent".to_owned()),
            execution_input_sources: None,
            execution_summary: None,
        };
        let encoded = direct_context_values_json(&values, &context);

        assert_eq!(generation_values_from_json(&encoded).unwrap(), values);
        assert_eq!(
            direct_generation_context_from_json(&encoded).unwrap(),
            Some(context)
        );
    }

    #[test]
    fn batch_idempotency_requires_the_complete_logical_item_set() {
        let existing = vec![
            "submission:item-a".to_owned(),
            "submission:item-b".to_owned(),
        ];
        let exact = vec![
            "submission:item-b".to_owned(),
            "submission:item-a".to_owned(),
        ];
        let partial = vec![
            "submission:item-a".to_owned(),
            "submission:item-c".to_owned(),
        ];
        let unrelated = vec![
            "submission:item-c".to_owned(),
            "submission:item-d".to_owned(),
        ];

        assert_eq!(
            classify_submission_idempotency(&existing, 2, &exact),
            SubmissionIdempotencyMatch::Exact
        );
        assert_eq!(
            classify_submission_idempotency(&existing, 2, &partial),
            SubmissionIdempotencyMatch::Conflict
        );
        assert_eq!(
            classify_submission_idempotency(&existing, 2, &unrelated),
            SubmissionIdempotencyMatch::NoOverlap
        );
        assert_eq!(
            classify_submission_idempotency(&existing, 3, &exact),
            SubmissionIdempotencyMatch::Conflict
        );
        let mut legacy = super::DirectGenerationContext::default();
        legacy.submission_idempotency_key = Some("workflow-execution-batch:legacy:0".to_owned());
        assert!(super::is_workflow_execution_batch(&legacy));

        legacy.execution_type = Some(super::ExecutionType::Direct);
        assert!(!super::is_workflow_execution_batch(&legacy));

        legacy.execution_type = Some(super::ExecutionType::WorkflowBatch);
        legacy.submission_idempotency_key = Some("direct-key".to_owned());
        assert!(super::is_workflow_execution_batch(&legacy));
    }

    #[test]
    fn malformed_direct_context_fails_closed() {
        let encoded = json!({
            "prompt": {"type": "string", "value": "hello"},
            "__ai_studio_direct_generation_context": {"modelVersionId": 42}
        });

        let error = direct_generation_context_from_json(&encoded)
            .expect_err("malformed direct context must be rejected");
        assert!(error.contains("direct generation context is invalid"));
    }

    #[test]
    fn queue_keeps_structured_comfy_preflight_error_codes() {
        let error = GenerationServiceError::Comfy(ComfyAdapterError::WorkflowValidation {
            message: "required node is missing".to_owned(),
            node_errors: json!({"missing": ["NBH3HyperStepSimple"]}),
        });
        assert_eq!(
            generation_start_error_code(&error),
            "WORKFLOW_VALIDATION_FAILED"
        );
        assert_eq!(
            generation_start_error_code(&GenerationServiceError::Comfy(
                ComfyAdapterError::Incompatible("required model is missing".to_owned())
            )),
            "COMFY_INCOMPATIBLE"
        );
    }

    #[test]
    fn reference_manifest_preserves_ordered_image_array_and_uses_recipe_key() {
        let recipe = Recipe {
            schema_version: 1,
            id: "ref2va_recipe".to_owned(),
            name: "REF2VA".to_owned(),
            workflow: WorkflowRef {
                file: "workflow_api.json".to_owned(),
            },
            inputs: [(
                "images".to_owned(),
                InputDefinition::Images {
                    label: "References".to_owned(),
                    required: false,
                    min_items: 1,
                    max_items: 9,
                },
            )]
            .into_iter()
            .collect(),
            bindings: Vec::new(),
            outputs: Vec::new(),
        };
        let values = [(
            "images".to_owned(),
            GenerationInputValue::ImageAssets(vec![
                AssetId::parse("ast_second".to_owned()).unwrap(),
                AssetId::parse("ast_first".to_owned()).unwrap(),
            ]),
        )]
        .into_iter()
        .collect();

        let manifest = reference_manifest_for_values("wfl_other", &recipe, &values)
            .expect("manifest should be valid")
            .expect("image array should produce a manifest");
        assert_eq!(manifest.input_key, "images");
        assert_eq!(
            manifest
                .asset_ids
                .iter()
                .map(|asset_id| asset_id.as_str())
                .collect::<Vec<_>>(),
            vec!["ast_second", "ast_first"]
        );
    }

    #[test]
    fn h3_reference_manifest_allows_zero_or_one_image() {
        let recipe = Recipe {
            schema_version: 1,
            id: "rcp_minimax_h3_reference".to_owned(),
            name: "REF2VA".to_owned(),
            workflow: WorkflowRef {
                file: "workflow_api.json".to_owned(),
            },
            inputs: [(
                "reference_images".to_owned(),
                InputDefinition::Images {
                    label: "References".to_owned(),
                    required: false,
                    min_items: 0,
                    max_items: 9,
                },
            )]
            .into_iter()
            .collect(),
            bindings: Vec::new(),
            outputs: Vec::new(),
        };
        for count in [0, 1] {
            let values = [(
                "reference_images".to_owned(),
                GenerationInputValue::ImageAssets(
                    (0..count)
                        .map(|index| AssetId::parse(format!("ast_ref{index}")).unwrap())
                        .collect(),
                ),
            )]
            .into_iter()
            .collect();
            let manifest = reference_manifest_for_values(
                "wfl_minimax_h3_reference_video_quality",
                &recipe,
                &values,
            )
            .expect("0 or 1 reference image must not be QUEUE_VALUES_INVALID")
            .expect("image array should produce a manifest");
            assert_eq!(manifest.asset_ids.len(), count);
        }
    }

    #[test]
    fn production_queue_freezes_random_seed_before_persistence() {
        let mut values = BTreeMap::new();
        values.insert(
            "seed_random".to_owned(),
            GenerationInputValue::Seed(SeedValue::Random),
        );
        values.insert(
            "seed_fixed".to_owned(),
            GenerationInputValue::Seed(SeedValue::Fixed(42)),
        );

        let recipe = Recipe {
            schema_version: 1,
            id: "test_recipe".to_owned(),
            name: "Test Recipe".to_owned(),
            workflow: WorkflowRef {
                file: "workflow_api.json".to_owned(),
            },
            inputs: [
                (
                    "seed_random".to_owned(),
                    InputDefinition::Seed {
                        label: "Random Seed".to_owned(),
                        default: SeedDefault::Random,
                        min: Some(10),
                        max: Some(20),
                    },
                ),
                (
                    "seed_fixed".to_owned(),
                    InputDefinition::Seed {
                        label: "Fixed Seed".to_owned(),
                        default: SeedDefault::Fixed(42),
                        min: Some(0),
                        max: Some(100),
                    },
                ),
            ]
            .into_iter()
            .collect(),
            bindings: Vec::new(),
            outputs: Vec::new(),
        };

        let frozen = freeze_random_seed_values(values, &recipe).unwrap();
        let random_seed = match frozen.get("seed_random") {
            Some(GenerationInputValue::Seed(SeedValue::Fixed(seed))) => *seed,
            other => panic!("expected a bounded fixed seed, got {other:?}"),
        };
        assert!((10..=20).contains(&random_seed));
        assert!(matches!(
            frozen.get("seed_random"),
            Some(GenerationInputValue::Seed(SeedValue::Fixed(_)))
        ));
        assert_eq!(
            frozen.get("seed_fixed"),
            Some(&GenerationInputValue::Seed(SeedValue::Fixed(42)))
        );
    }

    #[test]
    fn production_queue_rejects_fixed_seed_outside_recipe_range() {
        let recipe = Recipe {
            schema_version: 1,
            id: "test_recipe".to_owned(),
            name: "Test Recipe".to_owned(),
            workflow: WorkflowRef {
                file: "workflow_api.json".to_owned(),
            },
            inputs: [(
                "seed".to_owned(),
                InputDefinition::Seed {
                    label: "Seed".to_owned(),
                    default: SeedDefault::Random,
                    min: Some(0),
                    max: Some(100),
                },
            )]
            .into_iter()
            .collect(),
            bindings: Vec::new(),
            outputs: Vec::new(),
        };
        let values = [(
            "seed".to_owned(),
            GenerationInputValue::Seed(SeedValue::Fixed(101)),
        )]
        .into_iter()
        .collect();

        let error = freeze_random_seed_values(values, &recipe).unwrap_err();
        assert!(error.contains("outside the Recipe range"));
    }

    #[test]
    fn known_node_incompatibility_pauses_even_when_ordinary_failures_continue() {
        assert!(should_pause_after_terminal(
            ProductionBatchItemStatus::Failed,
            Some("COMFY_NODE_INCOMPATIBLE"),
            true,
        ));
        assert!(!should_pause_after_terminal(
            ProductionBatchItemStatus::Failed,
            Some("EXECUTION_ERROR"),
            true,
        ));
    }

    #[test]
    fn ordinary_failures_continue_but_uncertain_execution_states_pause() {
        assert!(!should_pause_after_terminal(
            ProductionBatchItemStatus::Succeeded,
            None,
            false,
        ));
        assert!(!should_pause_after_terminal(
            ProductionBatchItemStatus::Failed,
            Some("COMFY_TIMEOUT"),
            true,
        ));
        assert!(!should_pause_after_terminal(
            ProductionBatchItemStatus::Failed,
            Some("EXECUTION_ERROR"),
            true,
        ));
        assert!(should_pause_after_terminal(
            ProductionBatchItemStatus::Failed,
            Some("EXECUTION_ERROR"),
            false,
        ));
        assert!(should_pause_after_terminal(
            ProductionBatchItemStatus::Failed,
            Some("COMFY_OFFLINE"),
            true,
        ));
        assert!(should_pause_after_terminal(
            ProductionBatchItemStatus::Failed,
            Some("COMFY_STREAM_DISCONNECTED"),
            true,
        ));
        assert!(should_pause_after_terminal(
            ProductionBatchItemStatus::Failed,
            Some("SUBMISSION_STATE_UNCERTAIN"),
            true,
        ));
        assert!(should_pause_after_terminal(
            ProductionBatchItemStatus::Failed,
            Some("QUEUE_DISPATCH_UNCERTAIN"),
            true,
        ));
        assert!(should_pause_after_terminal(
            ProductionBatchItemStatus::Failed,
            Some("EXECUTION_ADMISSION_UNAVAILABLE"),
            true,
        ));
        // A user cancellation is not a failure: the batch moves on.
        assert!(!should_pause_after_terminal(
            ProductionBatchItemStatus::Cancelled,
            None,
            false,
        ));
    }

    #[test]
    fn requeue_policy_allows_transient_failures_but_blocks_execution_and_uncertain_dispatch() {
        assert!(is_transient_requeue_error("COMFY_TIMEOUT"));
        assert!(is_transient_requeue_error("COMFY_STREAM_DISCONNECTED"));
        assert!(!is_transient_requeue_error("EXECUTION_ERROR"));
        assert!(!is_transient_requeue_error("QUEUE_DISPATCH_UNCERTAIN"));
    }

    #[test]
    fn repeated_retry_finds_the_existing_child_instead_of_appending_another() {
        let batch_id = ProductionBatchId::new();
        let source_id = ProductionBatchItemId::new();
        let retry_id = ProductionBatchItemId::new();
        let now = Utc::now();
        let items = vec![
            ProductionBatchItem {
                id: source_id.clone(),
                batch_id: batch_id.clone(),
                ordinal: 0,
                workflow_version_id: "workflow-version-1".to_owned(),
                recipe_id: "recipe-1".to_owned(),
                values_json: json!({}),
                status: ProductionBatchItemStatus::Failed,
                task_id: None,
                retry_of_item_id: None,
                error_code: Some("COMFY_TIMEOUT".to_owned()),
                error_message: None,
                created_at: now,
                updated_at: now,
            },
            ProductionBatchItem {
                id: retry_id.clone(),
                batch_id,
                ordinal: 1,
                workflow_version_id: "workflow-version-1".to_owned(),
                recipe_id: "recipe-1".to_owned(),
                values_json: json!({}),
                status: ProductionBatchItemStatus::Pending,
                task_id: None,
                retry_of_item_id: Some(source_id.as_str().to_owned()),
                error_code: None,
                error_message: None,
                created_at: now,
                updated_at: now,
            },
        ];

        assert_eq!(
            find_retry_item(&items, source_id.as_str()).map(|item| item.id.as_str()),
            Some(retry_id.as_str())
        );
    }

    #[test]
    fn retry_lineage_reduces_each_root_to_its_current_leaf() {
        let batch_id = ProductionBatchId::new();
        let first = test_item(&batch_id, 0, ProductionBatchItemStatus::Failed, None);
        let second = test_item(
            &batch_id,
            1,
            ProductionBatchItemStatus::Failed,
            Some(first.id.as_str()),
        );
        let third = test_item(
            &batch_id,
            2,
            ProductionBatchItemStatus::Pending,
            Some(second.id.as_str()),
        );

        let lineages = build_retry_lineages(&[first.clone(), second, third.clone()]).unwrap();

        assert_eq!(lineages.len(), 1);
        assert_eq!(lineages[0].root_item_id, first.id.as_str());
        assert_eq!(lineages[0].leaf_item_id, third.id.as_str());
        assert_eq!(lineages[0].attempt_count, 3);
    }

    #[test]
    fn corrupt_retry_lineage_fails_closed_with_one_error_code() {
        let batch_id = ProductionBatchId::new();
        let missing_parent = test_item(
            &batch_id,
            0,
            ProductionBatchItemStatus::Failed,
            Some("pbi_missing"),
        );
        let missing_error = build_retry_lineages(&[missing_parent]).unwrap_err();
        assert!(missing_error.starts_with("PRODUCTION_RETRY_LINEAGE_INVALID"));

        let second_id = ProductionBatchItemId::new();
        let cycle_first = test_item(
            &batch_id,
            0,
            ProductionBatchItemStatus::Failed,
            Some(second_id.as_str()),
        );
        let first_id = cycle_first.id.clone();
        let cycle_second = ProductionBatchItem {
            id: second_id,
            batch_id: batch_id.clone(),
            ordinal: 1,
            workflow_version_id: "workflow-version-1".to_owned(),
            recipe_id: "recipe-1".to_owned(),
            values_json: json!({}),
            status: ProductionBatchItemStatus::Failed,
            task_id: None,
            retry_of_item_id: Some(first_id.as_str().to_owned()),
            error_code: Some("COMFY_TIMEOUT".to_owned()),
            error_message: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        let cycle_error = build_retry_lineages(&[cycle_first, cycle_second]).unwrap_err();
        assert!(cycle_error.starts_with("PRODUCTION_RETRY_LINEAGE_INVALID"));

        let parent = test_item(&batch_id, 0, ProductionBatchItemStatus::Failed, None);
        let child_a = test_item(
            &batch_id,
            1,
            ProductionBatchItemStatus::Failed,
            Some(parent.id.as_str()),
        );
        let child_b = test_item(
            &batch_id,
            2,
            ProductionBatchItemStatus::Failed,
            Some(parent.id.as_str()),
        );
        let duplicate_error = build_retry_lineages(&[parent, child_a, child_b]).unwrap_err();
        assert!(duplicate_error.starts_with("PRODUCTION_RETRY_LINEAGE_INVALID"));
    }

    #[test]
    fn partial_resume_plan_counts_safe_unsafe_pending_and_active_leaves() {
        let batch_id = ProductionBatchId::new();
        let items = vec![
            test_item(&batch_id, 0, ProductionBatchItemStatus::Succeeded, None),
            test_item_with_error(
                &batch_id,
                1,
                ProductionBatchItemStatus::Failed,
                None,
                "COMFY_TIMEOUT",
            ),
            test_item_with_error(
                &batch_id,
                2,
                ProductionBatchItemStatus::Failed,
                None,
                "EXECUTION_ERROR",
            ),
            test_item(&batch_id, 3, ProductionBatchItemStatus::Pending, None),
            test_item(&batch_id, 4, ProductionBatchItemStatus::Dispatched, None),
        ];
        let detail = ProductionBatchDetail {
            batch: batch("project-a", "Partial resume", ProductionBatchStatus::Paused),
            items,
        };

        let plan = build_partial_resume_plan(&detail).unwrap();

        assert_eq!(plan.logical_total, 5);
        assert_eq!(plan.attempt_total, 5);
        assert_eq!(plan.resolved, 1);
        assert_eq!(plan.auto_resumable, 1);
        assert_eq!(plan.review_required, 1);
        assert_eq!(plan.pending, 1);
        assert_eq!(plan.active, 1);
        assert!(!plan.can_resume);
    }

    #[test]
    fn partial_resume_retry_item_clones_frozen_values_from_the_selected_leaf() {
        let batch_id = ProductionBatchId::new();
        let source = test_item_with_error(
            &batch_id,
            7,
            ProductionBatchItemStatus::Failed,
            None,
            "COMFY_TIMEOUT",
        );
        let now = Utc::now();

        let retry = build_retry_item(&source, &batch_id, 8, now);

        assert_eq!(retry.workflow_version_id, source.workflow_version_id);
        assert_eq!(retry.recipe_id, source.recipe_id);
        assert_eq!(retry.values_json, source.values_json);
        assert_eq!(retry.retry_of_item_id.as_deref(), Some(source.id.as_str()));
        assert_eq!(retry.status, ProductionBatchItemStatus::Pending);
        assert_eq!(retry.ordinal, 8);
    }

    fn test_item(
        batch_id: &ProductionBatchId,
        ordinal: u32,
        status: ProductionBatchItemStatus,
        retry_of_item_id: Option<&str>,
    ) -> ProductionBatchItem {
        ProductionBatchItem {
            id: ProductionBatchItemId::new(),
            batch_id: batch_id.clone(),
            ordinal,
            workflow_version_id: "workflow-version-1".to_owned(),
            recipe_id: "recipe-1".to_owned(),
            values_json: json!({
                "prompt": {"type": "string", "value": "frozen"},
                "seed": {"type": "seed_fixed", "value": "42"}
            }),
            status,
            task_id: None,
            retry_of_item_id: retry_of_item_id.map(ToOwned::to_owned),
            error_code: None,
            error_message: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    fn test_item_with_error(
        batch_id: &ProductionBatchId,
        ordinal: u32,
        status: ProductionBatchItemStatus,
        retry_of_item_id: Option<&str>,
        error_code: &str,
    ) -> ProductionBatchItem {
        let mut item = test_item(batch_id, ordinal, status, retry_of_item_id);
        item.error_code = Some(error_code.to_owned());
        item
    }

    #[test]
    fn global_admission_blocks_other_projects_and_allows_the_same_batch() {
        let running = batch("project-a", "Running A", ProductionBatchStatus::Running);
        let paused_active = batch("project-b", "Paused B", ProductionBatchStatus::Paused);
        let active = active_item(paused_active.clone(), Some("tsk_active"));

        let blocker = find_admission_blocker(&[running], &[active.clone()], None).unwrap();
        assert_eq!(blocker.project_id.as_deref(), Some("project-b"));
        assert_eq!(blocker.active_task_id.as_deref(), Some("tsk_active"));

        assert!(find_admission_blocker(&[], &[active], Some(paused_active.id.as_str())).is_none());
    }

    #[test]
    fn terminal_item_release_leaves_admission_available() {
        assert!(find_admission_blocker(&[], &[], None).is_none());
    }

    #[test]
    fn recovery_selects_one_deterministic_running_batch() {
        let first = batch("project-a", "First", ProductionBatchStatus::Running);
        let second = batch("project-b", "Second", ProductionBatchStatus::Running);
        let selection = select_recovery(&[first.clone(), second], &[]);
        assert_eq!(
            selection.primary_batch_id.as_deref(),
            Some(first.id.as_str())
        );
        assert!(!selection.conflict);
    }

    #[test]
    fn recovery_prioritizes_the_batch_with_an_active_task() {
        let first = batch("project-a", "First", ProductionBatchStatus::Running);
        let second = batch("project-b", "Second", ProductionBatchStatus::Running);
        let selection = select_recovery(
            &[first, second.clone()],
            &[active_item(second.clone(), Some("tsk_active"))],
        );
        assert_eq!(
            selection.primary_batch_id.as_deref(),
            Some(second.id.as_str())
        );
        assert!(!selection.conflict);
    }

    #[test]
    fn recovery_conflict_never_selects_a_dispatching_primary() {
        let first = batch("project-a", "First", ProductionBatchStatus::Running);
        let second = batch("project-b", "Second", ProductionBatchStatus::Running);
        let selection = select_recovery(
            &[first.clone(), second.clone()],
            &[
                active_item(first, Some("tsk_first")),
                active_item(second, Some("tsk_second")),
            ],
        );
        assert_eq!(selection.primary_batch_id, None);
        assert!(selection.conflict);
    }

    fn batch(project_id: &str, name: &str, status: ProductionBatchStatus) -> ProductionBatch {
        let now = Utc::now();
        ProductionBatch {
            id: ProductionBatchId::new(),
            project_id: project_id.to_owned(),
            name: name.to_owned(),
            status,
            continue_on_failure: false,
            archived_at: None,
            created_at: now,
            updated_at: now,
        }
    }

    fn active_item(batch: ProductionBatch, task_id: Option<&str>) -> ActiveProductionItem {
        let now = Utc::now();
        ActiveProductionItem {
            item: ProductionBatchItem {
                id: ProductionBatchItemId::new(),
                batch_id: batch.id.clone(),
                ordinal: 0,
                workflow_version_id: "wfv_test".to_owned(),
                recipe_id: "rcp_test".to_owned(),
                values_json: json!({}),
                status: ProductionBatchItemStatus::Dispatched,
                task_id: task_id.map(ToOwned::to_owned),
                retry_of_item_id: None,
                error_code: None,
                error_message: None,
                created_at: now,
                updated_at: now,
            },
            batch,
        }
    }
    #[test]
    fn automatic_retry_never_replays_an_uncertain_submission() {
        assert!(!super::is_transient_queue_failure(
            Some("NODE_INCOMPATIBLE"),
            Some("CUDA out of memory")
        ));
        assert!(!super::is_transient_queue_failure(
            Some("EXECUTION_ERROR"),
            Some("bloom input is invalid")
        ));
        assert!(!super::is_transient_queue_failure(
            Some("SUBMISSION_STATE_UNCERTAIN"),
            Some("timeout while submitting")
        ));
        assert!(!super::is_transient_queue_failure(
            Some("QUEUE_DISPATCH_UNCERTAIN"),
            Some("connection reset")
        ));
        assert!(super::is_transient_queue_failure(
            Some("COMFY_OOM"),
            Some("CUDA out of memory")
        ));
    }
}
