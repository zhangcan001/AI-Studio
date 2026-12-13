//! DEV-052 runtime acceptance tests.
//!
//! These tests intentionally assemble the same application services that the
//! Tauri bootstrap wires together, but replace only ComfyUI with an in-process
//! adapter.  The database, repositories, resolver, readiness service, and
//! preparation admission path are real; no GPU or external ComfyUI process is
//! needed.

#[path = "support/migration_head.rs"]
mod migration_head;
use std::path::Path;

use ai_studio_lib::application::{
    comfy_preflight_service::ComfyPreflightService,
    comfy_service::{ComfyRuntime, ComfyService},
    diagnostics_service::DiagnosticsService,
    generation_input_preparer::GenerationInputValue,
    generation_service::GenerationService,
    ports::{
        AssetRepository, AssetStore, Clock, ComfyAdapter, ComfyAdapterError, ComfyConnectionConfig,
        ComfyEventSubscription, ComfyExecutionEvent, ComfyHealth, ComfyHistory, ComfyOutputData,
        ComfyOutputFile, GenerationDefinitionRepository, GenerationSnapshotRepository,
        NoopTaskUpdateSink, ProductionQueueRepository, ProductionStructureRepository,
        ProjectRepository, PromptSubmission, ShotBatchBinding, ShotBatchRepository,
        ShotBulkRepository, ShotRepository, SystemStats, TaskRepository, WorkflowLibrarySource,
        WorkflowLibrarySourceError, WorkflowPackageFiles, WorkflowPackageLoad,
        WorkflowPackageStore, WorkflowRunRepository, WorkflowRuntimeRepository,
        WorkflowRuntimeStateRepository,
    },
    production_preparation_service::ProductionPreparationService,
    production_queue_service::{
        execution_summary_from_json, CreateDirectGenerationBatchItem,
        CreateDirectGenerationBatchRequest, CreateDirectGenerationRequest,
        CreateProductionBatchItem, CreateProductionBatchRequest, ExecutionType,
        ExecutionValueSource, ProductionQueueError, ProductionQueueService,
    },
    production_start_admission_service::{
        ProductionStartAdmissionError, ProductionStartAdmissionService,
        RUNTIME_ADMISSION_CAPABILITY_INCOMPATIBLE, RUNTIME_ADMISSION_CAPABILITY_REFRESH_FAILED,
        RUNTIME_ADMISSION_COMFY_UNAVAILABLE, RUNTIME_ADMISSION_MISSING_NODES,
        RUNTIME_ADMISSION_READINESS_BLOCKED, RUNTIME_ADMISSION_WORKFLOW_DISABLED,
    },
    shot_batch_service::ShotBatchService,
    shot_context_resolver::ShotContextResolver,
    shot_readiness_service::ShotReadinessService,
    shot_service::{ShotGenerationRequest, ShotService},
    task_cancellation_service::TaskCancellationService,
    task_execution_registry::TaskExecutionRegistry,
    task_query_service::TaskQueryService,
    task_recovery_service::TaskRecoveryService,
    workflow_library_service::WorkflowLibraryService,
    workflow_lifecycle_service::WorkflowLifecycleService,
    workflow_onboarding_service::WorkflowOnboardingService,
};
use ai_studio_lib::domain::{
    AssetId, BindingRole, ComfyCapabilityEvidence, ContextSourceScope, PreparationSnapshotRecord,
    PreparationSnapshotV1, ProductionBatch, ProductionBatchItem, ProductionBatchItemId,
    ProductionBatchItemStatus, ProductionBatchStatus, ResolvedReferenceAsset, ResolvedShotContext,
    ResolvedStageInput, ShotStage, Task, TaskError, TaskId, TaskStatus,
};
use ai_studio_lib::infrastructure::database::repositories::SqliteConsistencyScopeRepository;
use ai_studio_lib::infrastructure::{
    database::{
        initialize, SqliteAssetRepository, SqliteConsistencyProfileRepository,
        SqliteDatabaseHealthProbe, SqliteGenerationDefinitionRepository,
        SqliteGenerationSnapshotRepository, SqliteProductionQueueRepository,
        SqliteProductionStructureRepository, SqliteProjectRepository,
        SqlitePromptLibraryRepository, SqliteReferenceSetRepository,
        SqliteShotConsistencyRepository, SqliteShotRepository, SqliteTaskRepository,
        SqliteWorkflowLibraryRepository, SqliteWorkflowRunRepository,
        SqliteWorkflowRuntimeRepository, SqliteWorkflowRuntimeStateRepository,
    },
    filesystem::{FileSystemAssetStore, FileSystemWorkflowPackageStore},
    logging::LoggingStatus,
    time::SystemClock,
};
use async_trait::async_trait;
use chrono::Utc;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::{
    collections::BTreeMap,
    fs,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
};
use tempfile::{tempdir, TempDir};
use tokio::{
    sync::Notify,
    time::{sleep, Duration},
};

const PROJECT_ID: &str = "prj_default";
const READY_SHOT_ID: &str = "shot_dev052_ready";
const INCOMPLETE_SHOT_ID: &str = "shot_dev052_incomplete";
const I2V_SHOT_ID: &str = "shot_dev052_i2v";
const SELECTED_ASSET_ID: &str = "ast_dev052_selected";
const CREATED_AT: &str = "2026-08-26T00:00:00Z";
const SERIES_ID: &str = "ser_dev052";
const EPISODE_ID: &str = "epi_dev052";
const SCENE_ID: &str = "scn_dev052";

const WORKFLOW_JSON: &str = r#"{
  "3": {
    "inputs": {
      "seed": 1,
      "steps": 20,
      "cfg": 8,
      "sampler_name": "euler",
      "scheduler": "normal",
      "denoise": 1.0,
      "model": ["4", 0],
      "positive": ["6", 0],
      "negative": ["7", 0],
      "latent_image": ["5", 0]
    },
    "class_type": "KSampler"
  },
  "4": {
    "inputs": {"ckpt_name": "model.safetensors"},
    "class_type": "CheckpointLoaderSimple"
  },
  "5": {
    "inputs": {"width": 512, "height": 512, "batch_size": 1},
    "class_type": "EmptyLatentImage"
  },
  "6": {
    "inputs": {"text": "original", "clip": ["4", 1]},
    "class_type": "CLIPTextEncode"
  },
  "7": {
    "inputs": {"text": "", "clip": ["4", 1]},
    "class_type": "CLIPTextEncode"
  },
  "8": {
    "inputs": {"samples": ["3", 0], "vae": ["4", 2]},
    "class_type": "VAEDecode"
  },
  "9": {
    "inputs": {"filename_prefix": "ComfyUI", "images": ["8", 0]},
    "class_type": "SaveImage"
  }
}"#;

const RECIPE_YAML: &str = r#"schema_version: 1
id: rcp_dev052_fixture
name: DEV-052 Fixture Image
workflow:
  file: workflow_api.json
inputs:
  prompt:
    type: textarea
    label: Prompt
    required: true
    default: ""
bindings:
  - source: prompt
    target:
      node: "6"
      input: text
outputs:
  - id: generated_image
    type: image
    node: "9"
    required: true
"#;

const SHARED_WORKFLOW_ID: &str = "wfl_dev078_shared_recipe";
const SHARED_RECIPE_A_VERSION: &str = "1.0.0";
const SHARED_RECIPE_B_VERSION: &str = "2.0.0";
const SHARED_RECIPE_A_YAML: &str = r#"schema_version: 1
id: rcp_dev078_recipe_a
name: DEV-078 Shared Recipe A
workflow:
  file: workflow_api.json
inputs:
  prompt:
    type: textarea
    label: Prompt
    required: true
    default: ""
  sampler:
    type: textarea
    label: Sampler
    required: false
    default: euler
bindings:
  - source: prompt
    target:
      node: "6"
      input: text
  - source: sampler
    target:
      node: "3"
      input: sampler_name
outputs:
  - id: generated_image
    type: image
    node: "9"
    required: true
"#;
const SHARED_RECIPE_B_YAML: &str = r#"schema_version: 1
id: rcp_dev078_recipe_b
name: DEV-078 Shared Recipe B
workflow:
  file: workflow_api.json
inputs:
  prompt:
    type: textarea
    label: Prompt
    required: true
    default: ""
bindings:
  - source: prompt
    target:
      node: "6"
      input: text
outputs:
  - id: generated_image
    type: image
    node: "9"
    required: true
"#;

fn fixture_package() -> WorkflowPackageFiles {
    WorkflowPackageFiles {
        package_name: "dev052_fixture".to_owned(),
        package_source_path: None,
        manifest_yaml: "schema_version: 1\nid: wfl_dev052_fixture\nname: DEV-052 Fixture\nworkflow_version: 1.0.0\nrecipe_version: 1.0.0\ncategory: image\nmode: t2i\n".to_owned(),
        recipe_yaml: RECIPE_YAML.to_owned(),
        workflow_json: WORKFLOW_JSON.to_owned(),
        source_workflow_json: None,
        recognition_metadata_json: None,
    }
}

fn shared_recipe_packages() -> Vec<WorkflowPackageFiles> {
    [
        ("dev078_shared_recipe_a", SHARED_RECIPE_A_VERSION, SHARED_RECIPE_A_YAML),
        ("dev078_shared_recipe_b", SHARED_RECIPE_B_VERSION, SHARED_RECIPE_B_YAML),
    ]
    .into_iter()
    .map(|(package_name, recipe_version, recipe_yaml)| WorkflowPackageFiles {
        package_name: package_name.to_owned(),
        package_source_path: None,
        manifest_yaml: format!(
            "schema_version: 1\nid: {SHARED_WORKFLOW_ID}\nname: DEV-078 Shared Recipe\nworkflow_version: 1.0.0\nrecipe_version: {recipe_version}\ncategory: image\nmode: t2i\n"
        ),
        recipe_yaml: recipe_yaml.to_owned(),
        workflow_json: WORKFLOW_JSON.to_owned(),
        source_workflow_json: None,
        recognition_metadata_json: None,
    })
    .collect()
}

#[derive(Clone)]
// Controlled media capability for queue/SQLite tests. This does not claim to
// decode the synthetic Comfy stream; real media probing has its own regressions.
struct ControlledMediaProbe;
#[async_trait]
impl ai_studio_lib::application::media_probe::MediaProbe for ControlledMediaProbe {
    async fn probe_video(
        &self,
        _: &Path,
    ) -> ai_studio_lib::application::media_probe::VideoMetadata {
        ai_studio_lib::application::media_probe::VideoMetadata {
            width: Some(64),
            height: Some(64),
            duration_ms: Some(3000),
        }
    }
    async fn generate_video_poster(&self, _: &Path) -> Option<Vec<u8>> {
        None
    }
}

struct StaticWorkflowSource {
    packages: Vec<WorkflowPackageFiles>,
    load_calls: Arc<AtomicUsize>,
}

#[async_trait]
impl WorkflowLibrarySource for StaticWorkflowSource {
    async fn load_packages(&self) -> Result<Vec<WorkflowPackageLoad>, WorkflowLibrarySourceError> {
        self.load_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self
            .packages
            .iter()
            .cloned()
            .map(WorkflowPackageLoad::Loaded)
            .collect())
    }
}

struct EmptyComfyEvents;

#[async_trait]
impl ComfyEventSubscription for EmptyComfyEvents {
    async fn next_event(&mut self) -> Result<Option<ComfyExecutionEvent>, ComfyAdapterError> {
        Ok(None)
    }
}

#[derive(Clone)]
struct TransientFailureEvents {
    remaining: Arc<AtomicUsize>,
    prompt: Arc<Mutex<Option<String>>>,
}
#[async_trait]
impl ComfyEventSubscription for TransientFailureEvents {
    async fn next_event(&mut self) -> Result<Option<ComfyExecutionEvent>, ComfyAdapterError> {
        if self
            .remaining
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            return Ok(Some(ComfyExecutionEvent::ExecutionError {
                prompt_id: self.prompt.lock().unwrap().clone().unwrap(),
                node_id: None,
                message: "CUDA out of memory".into(),
                raw: json!({}),
            }));
        }
        Ok(None)
    }
}

struct CountingComfyAdapter {
    health_calls: Arc<AtomicUsize>,
    object_info_calls: Arc<AtomicUsize>,
    submit_calls: Arc<AtomicUsize>,
    offline: Arc<AtomicBool>,
    missing_nodes: Arc<AtomicBool>,
    sampler_option_incompatible: Arc<AtomicBool>,
    capability_refresh_failure: Arc<AtomicBool>,
    hold_health_check: Arc<AtomicBool>,
    health_check_released: Arc<AtomicBool>,
    health_check_started: Arc<AtomicBool>,
    health_check_notify: Arc<Notify>,
    health_check_release: Arc<Notify>,
    hold_object_info_after: Arc<AtomicUsize>,
    object_info_hold_started: Arc<AtomicBool>,
    object_info_hold_released: Arc<AtomicBool>,
    object_info_hold_notify: Arc<Notify>,
    object_info_hold_release: Arc<Notify>,
    hold_submission: Arc<AtomicBool>,
    accept_next_submission: Arc<AtomicBool>,
    accept_all_submissions: Arc<AtomicBool>,
    transient_failures: Arc<AtomicUsize>,
    accepted_prompt_id: Arc<Mutex<Option<String>>>,
    cancelled_prompt_ids: Arc<Mutex<Vec<String>>>,
    reject_submission_as_validation_error: Arc<AtomicBool>,
    lose_submit_response: Arc<AtomicBool>,
    submission_released: Arc<AtomicBool>,
    submission_started: Arc<AtomicBool>,
    submission_notify: Arc<Notify>,
    submission_release: Arc<Notify>,
}

impl CountingComfyAdapter {
    fn new() -> Self {
        Self {
            health_calls: Arc::new(AtomicUsize::new(0)),
            object_info_calls: Arc::new(AtomicUsize::new(0)),
            submit_calls: Arc::new(AtomicUsize::new(0)),
            offline: Arc::new(AtomicBool::new(false)),
            missing_nodes: Arc::new(AtomicBool::new(false)),
            sampler_option_incompatible: Arc::new(AtomicBool::new(false)),
            capability_refresh_failure: Arc::new(AtomicBool::new(false)),
            hold_health_check: Arc::new(AtomicBool::new(false)),
            health_check_released: Arc::new(AtomicBool::new(true)),
            health_check_started: Arc::new(AtomicBool::new(false)),
            health_check_notify: Arc::new(Notify::new()),
            health_check_release: Arc::new(Notify::new()),
            hold_object_info_after: Arc::new(AtomicUsize::new(0)),
            object_info_hold_started: Arc::new(AtomicBool::new(false)),
            object_info_hold_released: Arc::new(AtomicBool::new(true)),
            object_info_hold_notify: Arc::new(Notify::new()),
            object_info_hold_release: Arc::new(Notify::new()),
            hold_submission: Arc::new(AtomicBool::new(false)),
            accept_next_submission: Arc::new(AtomicBool::new(false)),
            accept_all_submissions: Arc::new(AtomicBool::new(false)),
            transient_failures: Arc::new(AtomicUsize::new(0)),
            accepted_prompt_id: Arc::new(Mutex::new(None)),
            cancelled_prompt_ids: Arc::new(Mutex::new(Vec::new())),
            reject_submission_as_validation_error: Arc::new(AtomicBool::new(false)),
            lose_submit_response: Arc::new(AtomicBool::new(false)),
            submission_started: Arc::new(AtomicBool::new(false)),
            submission_notify: Arc::new(Notify::new()),
            submission_release: Arc::new(Notify::new()),
            submission_released: Arc::new(AtomicBool::new(true)),
        }
    }

    fn reset(&self) {
        self.health_calls.store(0, Ordering::SeqCst);
        self.object_info_calls.store(0, Ordering::SeqCst);
        self.submit_calls.store(0, Ordering::SeqCst);
        self.offline.store(false, Ordering::SeqCst);
        self.missing_nodes.store(false, Ordering::SeqCst);
        self.sampler_option_incompatible
            .store(false, Ordering::SeqCst);
        self.capability_refresh_failure
            .store(false, Ordering::SeqCst);
        self.hold_health_check.store(false, Ordering::SeqCst);
        self.health_check_released.store(true, Ordering::SeqCst);
        self.hold_object_info_after.store(0, Ordering::SeqCst);
        self.object_info_hold_started.store(false, Ordering::SeqCst);
        self.object_info_hold_released.store(true, Ordering::SeqCst);
        self.hold_submission.store(false, Ordering::SeqCst);
        self.accept_next_submission.store(false, Ordering::SeqCst);
        *self.accepted_prompt_id.lock().unwrap() = None;
        self.cancelled_prompt_ids.lock().unwrap().clear();
        self.reject_submission_as_validation_error
            .store(false, Ordering::SeqCst);
        self.submission_released.store(true, Ordering::SeqCst);
    }

    fn set_offline(&self, offline: bool) {
        self.offline.store(offline, Ordering::SeqCst);
    }

    fn set_capability_refresh_failure(&self, failed: bool) {
        self.capability_refresh_failure
            .store(failed, Ordering::SeqCst);
    }

    fn set_missing_nodes(&self, missing: bool) {
        self.missing_nodes.store(missing, Ordering::SeqCst);
    }

    fn set_recipe_specific_incompatibility(&self, incompatible: bool) {
        self.sampler_option_incompatible
            .store(incompatible, Ordering::SeqCst);
    }

    fn hold_health_check(&self) {
        self.health_check_started.store(false, Ordering::SeqCst);
        self.health_check_released.store(false, Ordering::SeqCst);
        self.hold_health_check.store(true, Ordering::SeqCst);
    }

    fn release_health_check(&self) {
        self.health_check_released.store(true, Ordering::SeqCst);
        self.hold_health_check.store(false, Ordering::SeqCst);
        self.health_check_release.notify_waiters();
    }

    async fn wait_for_health_check(&self) {
        if !self.health_check_started.load(Ordering::SeqCst) {
            self.health_check_notify.notified().await;
        }
    }

    fn hold_next_admission_preflight_object_info(&self) {
        self.object_info_hold_started.store(false, Ordering::SeqCst);
        self.object_info_hold_released
            .store(false, Ordering::SeqCst);
        self.hold_object_info_after.store(
            self.object_info_calls.load(Ordering::SeqCst) + 3,
            Ordering::SeqCst,
        );
    }

    fn release_object_info(&self) {
        self.object_info_hold_released.store(true, Ordering::SeqCst);
        self.hold_object_info_after.store(0, Ordering::SeqCst);
        self.object_info_hold_release.notify_waiters();
    }

    async fn wait_for_object_info_hold(&self) {
        while !self.object_info_hold_started.load(Ordering::SeqCst) {
            self.object_info_hold_notify.notified().await;
        }
    }

    fn hold_submission(&self) {
        self.submission_started.store(false, Ordering::SeqCst);
        self.submission_released.store(false, Ordering::SeqCst);
        self.hold_submission.store(true, Ordering::SeqCst);
    }

    fn reject_submission_as_validation_error(&self) {
        self.reject_submission_as_validation_error
            .store(true, Ordering::SeqCst);
    }

    fn accept_next_submission(&self) {
        self.accept_next_submission.store(true, Ordering::SeqCst);
    }

    fn release_submission(&self) {
        self.submission_released.store(true, Ordering::SeqCst);
        self.hold_submission.store(false, Ordering::SeqCst);
        self.submission_release.notify_waiters();
    }

    async fn wait_for_submission(&self) {
        if !self.submission_started.load(Ordering::SeqCst) {
            self.submission_notify.notified().await;
        }
    }
}

#[async_trait]
impl ComfyAdapter for CountingComfyAdapter {
    async fn health_check(&self) -> Result<ComfyHealth, ComfyAdapterError> {
        self.health_calls.fetch_add(1, Ordering::SeqCst);
        if self.offline.load(Ordering::SeqCst) {
            return Err(ComfyAdapterError::Offline(
                "DEV-078 test ComfyUI is offline".to_owned(),
            ));
        }
        if self.hold_health_check.load(Ordering::SeqCst) {
            self.health_check_started.store(true, Ordering::SeqCst);
            self.health_check_notify.notify_waiters();
            while self.hold_health_check.load(Ordering::SeqCst)
                && !self.health_check_released.load(Ordering::SeqCst)
            {
                self.health_check_release.notified().await;
            }
        }
        Ok(ComfyHealth {
            system: SystemStats {
                comfyui_version: Some("dev052-test".to_owned()),
                python_version: Some("3.12".to_owned()),
                os: Some("test".to_owned()),
                ram_total: None,
                ram_free: None,
                devices: Vec::new(),
            },
        })
    }

    async fn get_system_stats(&self) -> Result<SystemStats, ComfyAdapterError> {
        Ok(SystemStats {
            comfyui_version: Some("dev052-test".to_owned()),
            python_version: Some("3.12".to_owned()),
            os: Some("test".to_owned()),
            ram_total: None,
            ram_free: None,
            devices: Vec::new(),
        })
    }

    async fn get_object_info(&self) -> Result<Value, ComfyAdapterError> {
        let call_number = self.object_info_calls.fetch_add(1, Ordering::SeqCst) + 1;
        if self.capability_refresh_failure.load(Ordering::SeqCst) {
            return Err(ComfyAdapterError::Protocol(
                "DEV-078 test capability refresh failed".to_owned(),
            ));
        }
        let k_sampler = if self.sampler_option_incompatible.load(Ordering::SeqCst) {
            json!({
                "input": {"required": {
                    "sampler_name": [["ddim"], {}]
                }}
            })
        } else {
            json!({})
        };
        let mut object_info = json!({
            "KSampler": k_sampler,
            "CheckpointLoaderSimple": {},
            "EmptyLatentImage": {},
            "CLIPTextEncode": {},
            "VAEDecode": {},
            "SaveImage": {},
            "LoadImage": {}
        });
        if self.missing_nodes.load(Ordering::SeqCst) {
            object_info
                .as_object_mut()
                .expect("test object_info should be an object")
                .remove("KSampler");
        }
        if call_number == self.hold_object_info_after.load(Ordering::SeqCst) {
            self.object_info_hold_started.store(true, Ordering::SeqCst);
            self.object_info_hold_notify.notify_waiters();
            while !self.object_info_hold_released.load(Ordering::SeqCst)
                && call_number == self.hold_object_info_after.load(Ordering::SeqCst)
            {
                self.object_info_hold_release.notified().await;
            }
        }
        Ok(object_info)
    }

    async fn get_history(&self, prompt_id: &str) -> Result<ComfyHistory, ComfyAdapterError> {
        Err(ComfyAdapterError::HistoryNotFound(prompt_id.to_owned()))
    }

    async fn cancel_prompt(
        &self,
        prompt_id: &str,
    ) -> Result<ai_studio_lib::application::ports::CancelPromptResult, ComfyAdapterError> {
        if self.accepted_prompt_id.lock().unwrap().as_deref() == Some(prompt_id) {
            self.cancelled_prompt_ids
                .lock()
                .unwrap()
                .push(prompt_id.to_owned());
            return Ok(
                ai_studio_lib::application::ports::CancelPromptResult::CancellationRequested,
            );
        }
        Ok(ai_studio_lib::application::ports::CancelPromptResult::NotFoundOrAlreadyFinished)
    }

    async fn get_queue_state(
        &self,
    ) -> Result<ai_studio_lib::application::ports::ComfyQueueState, ComfyAdapterError> {
        let running_prompt_ids = self
            .accepted_prompt_id
            .lock()
            .unwrap()
            .iter()
            .filter(|id| !self.cancelled_prompt_ids.lock().unwrap().contains(id))
            .cloned()
            .collect();
        Ok(ai_studio_lib::application::ports::ComfyQueueState {
            running_prompt_ids,
            pending_prompt_ids: Vec::new(),
        })
    }

    async fn download_output(
        &self,
        file: &ComfyOutputFile,
    ) -> Result<ComfyOutputData, ComfyAdapterError> {
        Err(ComfyAdapterError::OutputDownload(file.filename.clone()))
    }

    async fn submit_workflow(
        &self,
        _client_id: &str,
        prompt_id: &str,
        _workflow: Value,
    ) -> Result<PromptSubmission, ComfyAdapterError> {
        self.submit_calls.fetch_add(1, Ordering::SeqCst);
        if self.lose_submit_response.load(Ordering::SeqCst) {
            *self.accepted_prompt_id.lock().unwrap() = Some(prompt_id.to_owned());
            return Err(ComfyAdapterError::Offline(
                "submit response was lost".to_owned(),
            ));
        }
        if self.hold_submission.load(Ordering::SeqCst) {
            self.submission_started.store(true, Ordering::SeqCst);
            self.submission_notify.notify_waiters();
            while self.hold_submission.load(Ordering::SeqCst)
                && !self.submission_released.load(Ordering::SeqCst)
            {
                self.submission_release.notified().await;
            }
        }
        if self
            .reject_submission_as_validation_error
            .load(Ordering::SeqCst)
        {
            return Err(ComfyAdapterError::WorkflowValidation {
                message: "DEV-052 deterministic validation rejection".to_owned(),
                node_errors: json!({"test": "deterministic rejection"}),
            });
        }
        // Cancellation tests opt into one acknowledged remote submission.
        // Preparation tests retain the default hard rejection of execution.
        if self.accept_all_submissions.load(Ordering::SeqCst)
            || self.accept_next_submission.swap(false, Ordering::SeqCst)
        {
            *self.accepted_prompt_id.lock().unwrap() = Some(prompt_id.to_owned());
            return Ok(PromptSubmission {
                prompt_id: prompt_id.to_owned(),
                number: Some(1),
                node_errors: json!({}),
            });
        }
        Err(ComfyAdapterError::Incompatible(
            "DEV-052 preparation must not submit workflows".to_owned(),
        ))
    }

    async fn subscribe_events(
        &self,
        _client_id: &str,
    ) -> Result<Box<dyn ComfyEventSubscription>, ComfyAdapterError> {
        if self.accept_all_submissions.load(Ordering::SeqCst) {
            return Ok(Box::new(TransientFailureEvents {
                remaining: self.transient_failures.clone(),
                prompt: self.accepted_prompt_id.clone(),
            }));
        }
        Ok(Box::new(EmptyComfyEvents))
    }
}

struct Harness {
    _directory: TempDir,
    pool: SqlitePool,
    preparation: Arc<ProductionPreparationService>,
    queue_repository: Arc<SqliteProductionQueueRepository>,
    resolver: Arc<ShotContextResolver>,
    readiness: Arc<ShotReadinessService>,
    source_calls: Arc<AtomicUsize>,
    comfy: Arc<CountingComfyAdapter>,
    lifecycle: Arc<WorkflowLifecycleService>,
    admission: Arc<ProductionStartAdmissionService>,
    queue: Arc<ProductionQueueService>,
    shot_service: Arc<ShotService>,
    workflow_version_id: String,
    recipe_id: String,
    recipe_ids_by_version: BTreeMap<String, String>,
}

async fn harness() -> Harness {
    harness_with_packages(vec![fixture_package()], false).await
}

async fn shared_recipe_harness() -> Harness {
    harness_with_packages(shared_recipe_packages(), true).await
}

async fn harness_with_packages(
    packages: Vec<WorkflowPackageFiles>,
    recipe_specific_incompatibility: bool,
) -> Harness {
    let directory = tempdir().expect("DEV-052 tempdir should exist");
    let pool = initialize(&directory.path().join("dev052-runtime.db"))
        .await
        .expect("DEV-052 migrations 001-024 should run");
    let workflow_library_root = directory.path().join("workflow-library");
    let workflow_staging_root = directory.path().join("workflow-staging");
    fs::create_dir_all(&workflow_library_root).expect("workflow library root should exist");
    fs::create_dir_all(&workflow_staging_root).expect("workflow staging root should exist");

    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let project_repository: Arc<dyn ProjectRepository> =
        Arc::new(SqliteProjectRepository::new(pool.clone()));
    let project_root = directory.path().join("project");
    project_repository
        .ensure_default_project(PROJECT_ID, "DEV-052 Runtime", &project_root, Utc::now())
        .await
        .expect("project fixture should be created");

    let source_calls = Arc::new(AtomicUsize::new(0));
    let package_count = packages.len();
    let source: Arc<dyn WorkflowLibrarySource> = Arc::new(StaticWorkflowSource {
        packages,
        load_calls: source_calls.clone(),
    });
    let workflow_library_repository = Arc::new(SqliteWorkflowLibraryRepository::new(pool.clone()));
    let workflow_library_service = Arc::new(WorkflowLibraryService::new(
        source.clone(),
        workflow_library_repository,
        clock.clone(),
    ));
    let sync = workflow_library_service
        .sync()
        .await
        .expect("fixture workflow package should sync");
    assert_eq!(
        sync.valid as usize, package_count,
        "fixture packages must pass runtime validation"
    );

    let definition_impl = Arc::new(SqliteGenerationDefinitionRepository::new(pool.clone()));
    let definitions = definition_impl
        .list_available()
        .await
        .expect("fixture generation definition should be available");
    assert_eq!(definitions.len(), package_count);
    let workflow_version_id = definitions[0].workflow_version_id.clone();
    let recipe_id = definitions[0].recipe_id.clone();
    let recipe_ids_by_version = definitions
        .iter()
        .map(|definition| {
            (
                definition.recipe_version.clone(),
                definition.recipe_id.clone(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(recipe_ids_by_version.len(), package_count);
    seed_hierarchy(&pool, &workflow_version_id, &recipe_id).await;

    let asset_repository: Arc<dyn AssetRepository> =
        Arc::new(SqliteAssetRepository::new(pool.clone()));
    let asset_store: Arc<dyn AssetStore> = Arc::new(FileSystemAssetStore::new());
    let task_repository: Arc<dyn TaskRepository> =
        Arc::new(SqliteTaskRepository::new(pool.clone()));
    let snapshot_repository: Arc<dyn GenerationSnapshotRepository> =
        Arc::new(SqliteGenerationSnapshotRepository::new(pool.clone()));
    let definition_repository: Arc<dyn GenerationDefinitionRepository> = definition_impl.clone();
    let shot_repository_impl = Arc::new(SqliteShotRepository::new(pool.clone()));
    let shot_repository: Arc<dyn ShotRepository> = shot_repository_impl.clone();
    let shot_bulk_repository: Arc<dyn ShotBulkRepository> = shot_repository_impl;
    let structure_repository: Arc<dyn ProductionStructureRepository> =
        Arc::new(SqliteProductionStructureRepository::new(pool.clone()));
    let scope_repository: Arc<dyn ai_studio_lib::application::ports::ConsistencyScopeRepository> =
        Arc::new(SqliteConsistencyScopeRepository::new(pool.clone()));
    let profile_repository: Arc<
        dyn ai_studio_lib::application::ports::ConsistencyProfileRepository,
    > = Arc::new(SqliteConsistencyProfileRepository::new(pool.clone()));
    let reference_set_repository: Arc<
        dyn ai_studio_lib::application::ports::ReferenceSetRepository,
    > = Arc::new(SqliteReferenceSetRepository::new(pool.clone()));
    let shot_consistency_repository: Arc<
        dyn ai_studio_lib::application::ports::ShotConsistencyRepository,
    > = Arc::new(SqliteShotConsistencyRepository::new(pool.clone()));
    let resolver = Arc::new(ShotContextResolver::new(
        project_repository.clone(),
        structure_repository.clone(),
        shot_repository.clone(),
        scope_repository,
        profile_repository,
        reference_set_repository,
        shot_consistency_repository,
        asset_repository.clone(),
        clock.clone(),
    ));

    let comfy = Arc::new(CountingComfyAdapter::new());
    let comfy_adapter: Arc<dyn ComfyAdapter> = comfy.clone();
    let comfy_service = Arc::new(ComfyService::from_runtime(Arc::new(ComfyRuntime::new(
        comfy_adapter.clone(),
        ComfyConnectionConfig::default(),
    ))));
    let workflow_run_repository: Arc<dyn WorkflowRunRepository> =
        Arc::new(SqliteWorkflowRunRepository::new(pool.clone()));
    let runtime_repository: Arc<dyn WorkflowRuntimeRepository> =
        Arc::new(SqliteWorkflowRuntimeRepository::new(pool.clone()));
    let runtime_state_repository: Arc<dyn WorkflowRuntimeStateRepository> =
        Arc::new(SqliteWorkflowRuntimeStateRepository::new(pool.clone()));
    let package_store: Arc<dyn WorkflowPackageStore> = Arc::new(
        FileSystemWorkflowPackageStore::new(workflow_library_root, workflow_staging_root),
    );
    let onboarding_service = Arc::new(
        WorkflowOnboardingService::new(
            source.clone(),
            comfy_adapter.clone(),
            workflow_library_service.clone(),
            workflow_run_repository,
            package_store.clone(),
            clock.clone(),
        )
        .with_runtime_state(runtime_repository.clone(), runtime_state_repository.clone()),
    );
    let workflow_lifecycle_service = Arc::new(WorkflowLifecycleService::new(
        source,
        workflow_library_service,
        onboarding_service.clone(),
        runtime_repository,
        runtime_state_repository,
        package_store,
        clock.clone(),
    ));

    let queue_repository = Arc::new(SqliteProductionQueueRepository::new(pool.clone()));
    let production_queue_repository: Arc<dyn ProductionQueueRepository> = queue_repository.clone();
    let shot_batch_repository: Arc<dyn ShotBatchRepository> = queue_repository.clone();
    let task_query_service = Arc::new(TaskQueryService::new(
        task_repository.clone(),
        asset_repository.clone(),
        definition_repository.clone(),
    ));
    let prompt_repository = Arc::new(SqlitePromptLibraryRepository::new(pool.clone()));
    let shot_service = Arc::new(
        ShotService::new(
            shot_repository.clone(),
            task_repository.clone(),
            asset_repository.clone(),
            definition_repository.clone(),
            prompt_repository,
            task_query_service,
            shot_batch_repository.clone(),
            clock.clone(),
        )
        .with_asset_query(Arc::new(
            ai_studio_lib::application::asset_query_service::AssetQueryService::new(
                Arc::new(
                    ai_studio_lib::infrastructure::database::SqliteAssetRepository::new(
                        pool.clone(),
                    ),
                ),
                Arc::new(ai_studio_lib::infrastructure::filesystem::FileSystemAssetStore::new()),
                Arc::new(
                    ai_studio_lib::infrastructure::database::SqliteProjectRepository::new(
                        pool.clone(),
                    ),
                ),
            ),
        ))
        .with_stage_prompt_repository(shot_bulk_repository)
        .with_generation_snapshot_repository(snapshot_repository.clone()),
    );
    let execution_registry = TaskExecutionRegistry::default();
    let generation_service = Arc::new(
        GenerationService::new(
            task_repository.clone(),
            snapshot_repository.clone(),
            definition_repository.clone(),
            comfy_adapter.clone(),
            project_repository.clone(),
            asset_store.clone(),
            asset_repository.clone(),
            clock.clone(),
        )
        .with_media_probe(Arc::new(ControlledMediaProbe))
        .with_workflow_compatibility_service(onboarding_service.clone())
        .with_execution_registry(execution_registry.clone()),
    );
    let recovery_service = Arc::new(
        TaskRecoveryService::new(
            task_repository.clone(),
            snapshot_repository.clone(),
            asset_repository.clone(),
            comfy_adapter.clone(),
            project_repository.clone(),
            asset_store,
            clock.clone(),
            Arc::new(NoopTaskUpdateSink),
        )
        .with_media_probe(Arc::new(ControlledMediaProbe))
        .with_execution_registry(execution_registry.clone()),
    );
    let cancellation_service = Arc::new(TaskCancellationService::new(
        task_repository.clone(),
        execution_registry.clone(),
        clock.clone(),
        Arc::new(NoopTaskUpdateSink),
    ));
    let queue_service = Arc::new(
        ProductionQueueService::new(
            production_queue_repository.clone(),
            task_repository.clone(),
            definition_repository.clone(),
            generation_service,
            shot_batch_repository.clone(),
            recovery_service,
            clock.clone(),
        )
        .with_task_cancellation(cancellation_service),
    );
    let admission = Arc::new(ProductionStartAdmissionService::new(
        queue_service.clone(),
        comfy_service.clone(),
        workflow_lifecycle_service.clone(),
    ));
    let diagnostics_service = Arc::new(DiagnosticsService::new(
        Arc::new(SqliteDatabaseHealthProbe::new(pool.clone())),
        task_repository,
        comfy_service.clone(),
        workflow_lifecycle_service.clone(),
        queue_service.clone(),
        Arc::new(Vec::new),
        LoggingStatus {
            available: false,
            retention_days: 7,
        },
    ));
    let comfy_preflight_service = Arc::new(ComfyPreflightService::new(
        comfy_service.clone(),
        diagnostics_service,
        workflow_lifecycle_service.clone(),
    ));
    let readiness = Arc::new(ShotReadinessService::new(
        resolver.clone(),
        comfy_preflight_service,
        workflow_lifecycle_service.clone(),
        structure_repository,
    ));
    let shot_batch_service = Arc::new(ShotBatchService::new(
        shot_repository.clone(),
        shot_batch_repository.clone(),
        Arc::new(SqliteTaskRepository::new(pool.clone())),
        asset_repository.clone(),
        definition_repository.clone(),
        project_repository.clone(),
        clock.clone(),
    ));
    let preparation = Arc::new(ProductionPreparationService::new(
        shot_batch_service,
        production_queue_repository_as_shot_batch(&queue_repository),
        readiness.clone(),
        definition_repository,
        project_repository,
        clock,
    ));

    source_calls.store(0, Ordering::SeqCst);
    comfy.reset();
    comfy.set_recipe_specific_incompatibility(recipe_specific_incompatibility);
    Harness {
        _directory: directory,
        pool,
        preparation,
        queue_repository,
        resolver,
        readiness,
        source_calls,
        comfy,
        lifecycle: workflow_lifecycle_service,
        admission,
        queue: queue_service,
        shot_service,
        workflow_version_id,
        recipe_id,
        recipe_ids_by_version,
    }
}

fn production_queue_repository_as_shot_batch(
    repository: &Arc<SqliteProductionQueueRepository>,
) -> Arc<dyn ShotBatchRepository> {
    repository.clone()
}

async fn create_runtime_batch(harness: &Harness, item_count: usize) -> String {
    let recipe_id = harness.recipe_id.clone();
    create_runtime_batch_for_recipe(harness, &recipe_id, item_count).await
}

async fn create_runtime_batch_for_recipe(
    harness: &Harness,
    recipe_id: &str,
    item_count: usize,
) -> String {
    let items = (0..item_count)
        .map(|index| CreateProductionBatchItem {
            workflow_version_id: harness.workflow_version_id.clone(),
            recipe_id: recipe_id.to_owned(),
            values: BTreeMap::from([(
                "prompt".to_owned(),
                GenerationInputValue::Text(format!("DEV-078 prompt {index}")),
            )]),
        })
        .collect();
    harness
        .queue
        .create(CreateProductionBatchRequest {
            project_id: PROJECT_ID.to_owned(),
            name: format!("DEV-078 runtime batch {item_count}"),
            continue_on_failure: false,
            items,
        })
        .await
        .expect("DEV-078 runtime batch should be created without starting")
        .batch
        .id
        .as_str()
        .to_owned()
}

async fn create_saved_runtime_batch_for_recipe(harness: &Harness, recipe_id: &str) -> String {
    let mut request = direct_generation_batch_request(harness, 1);
    let item = &mut request.items[0];
    item.item.recipe_id = recipe_id.to_owned();
    item.execution_type = ExecutionType::WorkflowBatch;
    item.submission_idempotency_key = Some("dev078-admission-preflight".to_owned());
    item.execution_input_sources = Some(BTreeMap::from([(
        "prompt".to_owned(),
        ExecutionValueSource::UserInput,
    )]));
    harness
        .queue
        .create_direct_generation_batch(request)
        .await
        .expect("saved runtime batch should be created without starting")
        .batch
        .id
        .as_str()
        .to_owned()
}

fn direct_generation_request(
    harness: &Harness,
    prompt: &str,
    submission_idempotency_key: Option<&str>,
    parent_task_id: Option<&str>,
) -> CreateDirectGenerationRequest {
    CreateDirectGenerationRequest {
        project_id: PROJECT_ID.to_owned(),
        name: "Direct generation submission".to_owned(),
        continue_on_failure: true,
        item: CreateProductionBatchItem {
            workflow_version_id: harness.workflow_version_id.clone(),
            recipe_id: harness.recipe_id.clone(),
            values: BTreeMap::from([(
                "prompt".to_owned(),
                GenerationInputValue::Text(prompt.to_owned()),
            )]),
        },
        shot_id: None,
        stage: None,
        prompt_version_id: None,
        model_version_id: None,
        tool_instance_id: None,
        tool_version_id: None,
        execution_type: ExecutionType::Direct,
        submission_idempotency_key: submission_idempotency_key.map(str::to_owned),
        parent_task_id: parent_task_id.map(str::to_owned),
        execution_input_sources: None,
    }
}

fn direct_generation_batch_request(
    harness: &Harness,
    item_count: usize,
) -> CreateDirectGenerationBatchRequest {
    CreateDirectGenerationBatchRequest {
        project_id: PROJECT_ID.to_owned(),
        name: "Direct generation batch".to_owned(),
        continue_on_failure: true,
        items: (0..item_count)
            .map(|index| CreateDirectGenerationBatchItem {
                item: CreateProductionBatchItem {
                    workflow_version_id: harness.workflow_version_id.clone(),
                    recipe_id: harness.recipe_id.clone(),
                    values: BTreeMap::from([(
                        "prompt".to_owned(),
                        GenerationInputValue::Text(format!("Batch prompt {index}")),
                    )]),
                },
                shot_id: None,
                stage: None,
                prompt_version_id: None,
                model_version_id: None,
                tool_instance_id: None,
                tool_version_id: None,
                execution_type: ExecutionType::Direct,
                submission_idempotency_key: Some(format!("direct-batch-item-{index}")),
                parent_task_id: None,
                execution_input_sources: None,
            })
            .collect(),
    }
}

async fn wait_for_dispatch_counts(
    harness: &Harness,
    expected_task_count: i64,
    expected_comfy_submit_count: usize,
) {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if count(&harness.pool, "tasks").await >= expected_task_count
                && harness.comfy.submit_calls.load(Ordering::SeqCst) >= expected_comfy_submit_count
            {
                break;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("queue worker should create the expected tasks and Comfy submissions");
}

async fn create_failed_parent_task(
    harness: &Harness,
    project_id: &str,
    submission_attempt: u32,
    idempotency_key: &str,
) -> String {
    let task_repository = SqliteTaskRepository::new(harness.pool.clone());
    let mut task = Task::new(
        project_id,
        "wfl_dev052_fixture",
        harness.workflow_version_id.clone(),
        harness.recipe_id.clone(),
        Utc::now(),
    );
    task.submission_attempt = submission_attempt;
    task.submission_idempotency_key = Some(idempotency_key.to_owned());
    task_repository
        .create(&task, &task.created_event())
        .await
        .expect("failed retry parent fixture should be inserted");
    let event = task
        .fail(
            TaskError {
                code: "FIXTURE_FAILED".to_owned(),
                message: "fixture retry parent is failed".to_owned(),
                raw: None,
            },
            Utc::now(),
        )
        .expect("created parent task should transition to failed");
    task_repository
        .persist_transition(&task, &event, TaskStatus::Created)
        .await
        .expect("failed retry parent status should persist");
    task.id.as_str().to_owned()
}

#[tokio::test]
async fn direct_generation_submission_creates_no_task_or_comfy_submit_before_queue_start() {
    let harness = harness().await;
    let mut request = direct_generation_request(
        &harness,
        "Queue-controlled image prompt",
        Some("direct-generation-single"),
        None,
    );
    request.execution_input_sources = Some(BTreeMap::from([(
        "prompt".to_owned(),
        ExecutionValueSource::UserInput,
    )]));

    let first_queue = harness.queue.clone();
    let first_request = request.clone();
    let first_create = async move {
        let _admission = first_queue.acquire_interactive_admission().await?;
        first_queue.create_direct_generation(first_request).await
    };
    let second_queue = harness.queue.clone();
    let second_create = async move {
        let _admission = second_queue.acquire_interactive_admission().await?;
        second_queue.create_direct_generation(request).await
    };
    let (first, duplicate) = tokio::join!(first_create, second_create);
    let first = first.expect("direct generation should create a pending queue item");
    let duplicate =
        duplicate.expect("a concurrent idempotent submission should return its queue item");

    assert_eq!(first.batch.id, duplicate.batch.id);
    assert_eq!(count(&harness.pool, "production_batches").await, 1);
    assert_eq!(count(&harness.pool, "production_batch_items").await, 1);
    assert_eq!(first.items[0].status, ProductionBatchItemStatus::Pending);
    assert!(first.items[0].task_id.is_none());
    assert_eq!(
        first.items[0].values_json["prompt"]["value"],
        "Queue-controlled image prompt"
    );
    assert_eq!(count(&harness.pool, "tasks").await, 0);
    assert_eq!(count(&harness.pool, "generation_snapshots").await, 0);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);

    harness.comfy.hold_submission();
    harness
        .admission
        .start(PROJECT_ID, first.batch.id.as_str())
        .await
        .expect("the formal Queue Start should dispatch the persisted item");
    harness.comfy.wait_for_submission().await;

    let started = harness
        .queue
        .get(PROJECT_ID, first.batch.id.as_str())
        .await
        .expect("started queue should remain readable");
    assert_eq!(
        started.items[0].status,
        ProductionBatchItemStatus::Dispatched
    );
    assert!(started.items[0].task_id.is_some());
    assert_eq!(count(&harness.pool, "tasks").await, 1);
    assert_eq!(count(&harness.pool, "generation_snapshots").await, 1);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 1);
    let task_id = started.items[0].task_id.as_deref().unwrap();
    let summary = harness
        .queue
        .execution_summary_for_task(PROJECT_ID, task_id)
        .await
        .expect("summary lookup is project-scoped")
        .expect("history reload should recover its execution summary");
    assert_eq!(
        summary.inputs[0].value_summary,
        "Queue-controlled image prompt"
    );
    assert_eq!(summary.inputs[0].targets[0].node, "6");
    harness.comfy.release_submission();
}

#[tokio::test]
async fn execution_summary_is_persisted_with_exact_recipe_targets_and_reloaded() {
    let harness = harness().await;
    let mut request = direct_generation_request(&harness, "persisted summary prompt", None, None);
    request.execution_input_sources = Some(BTreeMap::from([(
        "prompt".to_owned(),
        ExecutionValueSource::UserInput,
    )]));
    let created = harness
        .queue
        .create_direct_generation(request)
        .await
        .expect("validated workflow execution should create one pending item");
    let summary = execution_summary_from_json(&created.items[0].values_json)
        .expect("execution summary should be stored alongside existing queue values");

    assert_eq!(summary.workflow_id, "wfl_dev052_fixture");
    assert_eq!(summary.workflow_version_id, harness.workflow_version_id);
    assert_eq!(summary.recipe_id, harness.recipe_id);
    assert_eq!(summary.runtime_schema_source, "LIVE_COMFYUI");
    assert_eq!(summary.preflight_status, "READY");
    let prompt = summary
        .inputs
        .iter()
        .find(|input| input.semantic_field == "prompt")
        .expect("prompt summary should be stored");
    assert_eq!(prompt.targets[0].node, "6");
    assert_eq!(prompt.targets[0].input, "text");
    assert_eq!(prompt.value_summary, "persisted summary prompt");
    assert_eq!(prompt.source, ExecutionValueSource::UserInput);

    let reloaded = harness
        .queue
        .get(PROJECT_ID, created.batch.id.as_str())
        .await
        .expect("queue item should be readable after persistence");
    assert_eq!(
        execution_summary_from_json(&reloaded.items[0].values_json),
        Some(summary)
    );
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn deterministic_submit_validation_failure_persists_failed_task_and_queue_item() {
    let harness = harness().await;
    harness.comfy.reject_submission_as_validation_error();
    let created = harness
        .queue
        .create_direct_generation(direct_generation_request(
            &harness,
            "safe deterministic failure case",
            Some("failure-lifecycle-one-shot"),
            None,
        ))
        .await
        .expect("failure E2E must first create exactly one Production Queue item");
    harness
        .admission
        .start(PROJECT_ID, created.batch.id.as_str())
        .await
        .expect("the queue should submit the configured deterministic failure");
    wait_for_dispatch_counts(&harness, 1, 1).await;

    let failed = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let detail = harness
                .queue
                .get(PROJECT_ID, created.batch.id.as_str())
                .await
                .expect("failed queue history remains readable");
            if detail.items[0].status == ProductionBatchItemStatus::Failed {
                break detail;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("deterministic submit error should become a terminal FAILED item");
    let failed_item = &failed.items[0];
    let task_id = failed_item
        .task_id
        .as_deref()
        .expect("failed item must retain its Task reference");
    assert_eq!(
        failed_item.error_code.as_deref(),
        Some("WORKFLOW_VALIDATION_FAILED")
    );
    assert!(failed_item
        .error_message
        .as_deref()
        .is_some_and(|message| message.contains("DEV-052 deterministic validation rejection")));

    let task_repository = SqliteTaskRepository::new(harness.pool.clone());
    let task = task_repository
        .find_by_id(&TaskId::parse(task_id.to_owned()).unwrap())
        .await
        .expect("failed task should reload from persistence")
        .expect("failed queue item must reference a stored Task");
    assert_eq!(task.status, TaskStatus::Failed);
    assert_eq!(
        task.error.as_ref().map(|error| error.code.as_str()),
        Some("WORKFLOW_VALIDATION_FAILED")
    );

    let persisted_repository = SqliteProductionQueueRepository::new(harness.pool.clone());
    let reopened = persisted_repository
        .find_detail(PROJECT_ID, &created.batch.id)
        .await
        .expect("failed queue item should reload through a fresh repository")
        .expect("failed queue batch should persist");
    assert_eq!(reopened.items[0].status, ProductionBatchItemStatus::Failed);
    assert_eq!(
        reopened.items[0].error_code.as_deref(),
        Some("WORKFLOW_VALIDATION_FAILED")
    );

    harness
        .queue
        .recover_and_resume()
        .await
        .expect("startup recovery should leave terminal failed work untouched");
    let after_recovery = harness
        .queue
        .get(PROJECT_ID, created.batch.id.as_str())
        .await
        .expect("failed execution history should remain readable after recovery");
    assert_eq!(
        after_recovery.items[0].status,
        ProductionBatchItemStatus::Failed
    );
    let task_after_recovery = task_repository
        .find_by_id(&TaskId::parse(task_id.to_owned()).unwrap())
        .await
        .expect("failed task should reload after recovery")
        .expect("recovery must preserve the failed task");
    assert_eq!(task_after_recovery.status, TaskStatus::Failed);

    assert_eq!(count(&harness.pool, "production_batches").await, 1);
    assert_eq!(count(&harness.pool, "production_batch_items").await, 1);
    assert_eq!(count(&harness.pool, "tasks").await, 1);
    let success_assets =
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM assets WHERE source_task_id = ?")
            .bind(task_id)
            .fetch_one(&harness.pool)
            .await
            .expect("failure result asset count should be readable");
    assert_eq!(success_assets, 0);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn direct_generation_batch_creates_n_tasks_and_submissions_only_after_queue_start() {
    let harness = harness().await;
    let batch = harness
        .queue
        .create_direct_generation_batch(direct_generation_batch_request(&harness, 3))
        .await
        .expect("direct batch should persist exactly three pending items");
    assert_eq!(batch.items.len(), 3);
    assert_eq!(count(&harness.pool, "production_batches").await, 1);
    assert_eq!(count(&harness.pool, "production_batch_items").await, 3);
    assert!(batch
        .items
        .iter()
        .all(|item| item.status == ProductionBatchItemStatus::Pending && item.task_id.is_none()));
    assert_eq!(count(&harness.pool, "tasks").await, 0);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);

    harness.comfy.reject_submission_as_validation_error();
    harness.comfy.hold_submission();
    harness
        .admission
        .start(PROJECT_ID, batch.batch.id.as_str())
        .await
        .expect("Queue Start should dispatch the first item");
    harness.comfy.wait_for_submission().await;
    assert_eq!(count(&harness.pool, "tasks").await, 1);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 1);

    harness
        .admission
        .start(PROJECT_ID, batch.batch.id.as_str())
        .await
        .expect("repeated Queue Start must not spawn a second worker");
    assert_eq!(count(&harness.pool, "tasks").await, 1);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 1);
    harness.comfy.release_submission();

    wait_for_dispatch_counts(&harness, 3, 3).await;
    assert_eq!(count(&harness.pool, "tasks").await, 3);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 3);
    let distinct_tasks = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(DISTINCT task_id) FROM production_batch_items WHERE batch_id = ? AND task_id IS NOT NULL",
    )
    .bind(batch.batch.id.as_str())
    .fetch_one(&harness.pool)
    .await
    .expect("unique queue task links should be readable");
    assert_eq!(distinct_tasks, 3);
}

#[tokio::test]
async fn repeated_multi_item_submission_returns_the_same_batch_and_items() {
    let harness = harness().await;
    let request = direct_generation_batch_request(&harness, 3);
    let first = harness
        .queue
        .create_direct_generation_batch(request.clone())
        .await
        .expect("first batch submission should persist");
    let duplicate = harness
        .queue
        .create_direct_generation_batch(request)
        .await
        .expect("repeat should resolve to the existing idempotent batch");

    assert_eq!(first.batch.id, duplicate.batch.id);
    assert_eq!(
        first.items.iter().map(|item| &item.id).collect::<Vec<_>>(),
        duplicate
            .items
            .iter()
            .map(|item| &item.id)
            .collect::<Vec<_>>()
    );
    assert_eq!(count(&harness.pool, "production_batches").await, 1);
    assert_eq!(count(&harness.pool, "production_batch_items").await, 3);
    assert_eq!(count(&harness.pool, "tasks").await, 0);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn synthetic_hundred_item_batch_persists_and_aggregates_without_dispatch() {
    let harness = harness().await;
    let batch = harness
        .queue
        .create_direct_generation_batch(direct_generation_batch_request(&harness, 100))
        .await
        .expect("a bounded 100-item synthetic batch should persist atomically");

    assert_eq!(batch.items.len(), 100);
    assert_eq!(count(&harness.pool, "production_batches").await, 1);
    assert_eq!(count(&harness.pool, "production_batch_items").await, 100);
    assert_eq!(count(&harness.pool, "tasks").await, 0);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);

    let reloaded = harness
        .queue
        .get(PROJECT_ID, batch.batch.id.as_str())
        .await
        .expect("the synthetic batch should reopen from persisted storage");
    assert_eq!(reloaded.items.len(), 100);
    let overview = harness
        .queue
        .overview(PROJECT_ID)
        .await
        .expect("the persisted batch should contribute to queue aggregates");
    assert_eq!(overview.total_queues, 1);
    assert_eq!(overview.total_items, 100);
    assert_eq!(overview.pending_items, 100);
    assert_eq!(overview.active_items, 0);
    assert_eq!(
        overview.succeeded_items
            + overview.failed_items
            + overview.cancelled_items
            + overview.skipped_items,
        0
    );
}

#[tokio::test]
async fn saved_execution_batch_preflight_fetches_one_schema_for_one_exact_identity() {
    let harness = harness().await;
    let mut request = direct_generation_batch_request(&harness, 3);
    for (index, item) in request.items.iter_mut().enumerate() {
        item.execution_type = ExecutionType::WorkflowBatch;
        item.submission_idempotency_key = Some(format!("workflow-execution-batch:test:{index}"));
        item.execution_input_sources = Some(BTreeMap::from([(
            "prompt".to_owned(),
            ExecutionValueSource::UserInput,
        )]));
    }
    let batch = harness
        .queue
        .create_direct_generation_batch(request)
        .await
        .expect("saved execution batch should persist");
    let before = harness.comfy.object_info_calls.load(Ordering::SeqCst);

    let issues = harness
        .queue
        .preflight_saved_execution_batch(PROJECT_ID, &batch)
        .await
        .expect("batch should preflight against current Comfy schema");

    assert!(
        issues.is_empty(),
        "unexpected per-item preflight issues: {issues:?}"
    );
    assert_eq!(
        harness.comfy.object_info_calls.load(Ordering::SeqCst) - before,
        1,
        "one exact workflow-version/recipe pair should share one live schema response"
    );
    assert_eq!(count(&harness.pool, "tasks").await, 0);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn invalid_saved_batch_item_blocks_start_without_partial_dispatch() {
    let harness = harness().await;
    let mut request = direct_generation_batch_request(&harness, 3);
    for (index, item) in request.items.iter_mut().enumerate() {
        item.execution_type = ExecutionType::WorkflowBatch;
        item.submission_idempotency_key = Some(format!("workflow-execution-batch:test:{index}"));
        item.execution_input_sources = Some(BTreeMap::from([(
            "prompt".to_owned(),
            ExecutionValueSource::UserInput,
        )]));
    }
    request.items[1].item.values.clear();
    let batch = harness
        .queue
        .create_direct_generation_batch(request)
        .await
        .expect("invalid frozen values remain inspectable in a prepared batch");

    let error = harness
        .admission
        .start(PROJECT_ID, batch.batch.id.as_str())
        .await
        .expect_err("one invalid input must block the complete batch start");
    assert!(matches!(
        error,
        ProductionStartAdmissionError::Runtime(ref failure)
            if failure.code == RUNTIME_ADMISSION_READINESS_BLOCKED
                && failure.reason.contains("item 2 EXECUTION_INPUT_INVALID")
    ));
    let unchanged = harness
        .queue
        .get(PROJECT_ID, batch.batch.id.as_str())
        .await
        .expect("blocked batch should remain readable");
    assert_eq!(unchanged.batch.status, ProductionBatchStatus::Ready);
    assert!(unchanged
        .items
        .iter()
        .all(|item| item.status == ProductionBatchItemStatus::Pending));
    assert_eq!(count(&harness.pool, "tasks").await, 0);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn ordinary_item_failure_does_not_stop_later_batch_items() {
    let harness = harness().await;
    let mut request = direct_generation_batch_request(&harness, 3);
    request.items[0].item.values.clear();
    harness.comfy.reject_submission_as_validation_error();
    let batch = harness
        .queue
        .create_direct_generation_batch(request)
        .await
        .expect("queue can persist values for start-time validation");
    harness
        .admission
        .start(PROJECT_ID, batch.batch.id.as_str())
        .await
        .expect("ordinary item validation failure should not block initial batch admission");

    let final_detail = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let detail = harness
                .queue
                .get(PROJECT_ID, batch.batch.id.as_str())
                .await
                .expect("batch history remains readable");
            if detail.items.iter().all(|item| item.status.is_terminal()) {
                break detail;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("every remaining item should reach a terminal status");

    assert_eq!(final_detail.items.len(), 3);
    assert_eq!(final_detail.batch.status, ProductionBatchStatus::Completed);
    assert_eq!(
        final_detail.items[0].status,
        ProductionBatchItemStatus::Failed
    );
    assert!(final_detail.items[1..]
        .iter()
        .all(|item| item.status == ProductionBatchItemStatus::Failed));
    assert!(final_detail.items[0].error_code.is_some());
    assert_eq!(count(&harness.pool, "tasks").await, 3);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn cancelling_active_batch_marks_pending_cancelled_and_prevents_later_dispatch() {
    let harness = harness().await;
    let batch = harness
        .queue
        .create_direct_generation_batch(direct_generation_batch_request(&harness, 3))
        .await
        .expect("batch should be persisted before queue start");
    harness.comfy.hold_submission();
    harness
        .admission
        .start(PROJECT_ID, batch.batch.id.as_str())
        .await
        .expect("queue start should dispatch its first item");
    harness.comfy.wait_for_submission().await;
    assert_eq!(count(&harness.pool, "tasks").await, 1);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 1);

    let cancelled = harness
        .queue
        .cancel_pending(PROJECT_ID, batch.batch.id.as_str())
        .await
        .expect("active task may finish while pending work is cancelled");
    assert_eq!(cancelled.batch.status, ProductionBatchStatus::Paused);
    assert_eq!(
        cancelled.items[0].status,
        ProductionBatchItemStatus::Dispatched
    );
    assert!(cancelled.items[1..]
        .iter()
        .all(|item| item.status == ProductionBatchItemStatus::Cancelled));
    harness.comfy.release_submission();

    let completed = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let detail = harness
                .queue
                .get(PROJECT_ID, batch.batch.id.as_str())
                .await
                .expect("cancelled batch remains readable");
            if detail.batch.status == ProductionBatchStatus::Completed {
                break detail;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the active item should reach a terminal state after release");
    assert_eq!(completed.items[0].status, ProductionBatchItemStatus::Failed);
    assert!(completed.items[1..]
        .iter()
        .all(|item| item.status == ProductionBatchItemStatus::Cancelled));
    sleep(Duration::from_millis(100)).await;
    assert_eq!(count(&harness.pool, "tasks").await, 1);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn cancelling_one_running_item_interrupts_it_and_batch_continues() {
    let harness = harness().await;
    let batch = harness
        .queue
        .create_direct_generation_batch(direct_generation_batch_request(&harness, 2))
        .await
        .expect("batch should be persisted before queue start");
    harness.comfy.accept_next_submission();
    harness.comfy.hold_submission();
    harness
        .admission
        .start(PROJECT_ID, batch.batch.id.as_str())
        .await
        .expect("queue start should dispatch its first item");
    harness.comfy.wait_for_submission().await;
    let started = harness
        .queue
        .get(PROJECT_ID, batch.batch.id.as_str())
        .await
        .unwrap();
    let first = started.items[0].id.as_str().to_owned();
    harness
        .queue
        .cancel_item(PROJECT_ID, batch.batch.id.as_str(), &first)
        .await
        .expect("a running item can be cancelled");
    harness.comfy.release_submission();
    let settled = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let detail = harness
                .queue
                .get(PROJECT_ID, batch.batch.id.as_str())
                .await
                .unwrap();
            if detail.items[0].status.is_terminal()
                && detail.items[1].status != ProductionBatchItemStatus::Pending
            {
                break detail;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the cancelled item settles and the next item is dispatched");
    assert_eq!(
        settled.items[0].status,
        ProductionBatchItemStatus::Cancelled
    );
    // The second fake submission can fail and pause the batch after it starts.
    // Test continuation by observing the second actual submission instead of
    // racing that unrelated fake failure when reading the batch status.
    wait_for_dispatch_counts(&harness, 2, 2).await;
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 2);
    let task = SqliteTaskRepository::new(harness.pool.clone())
        .find_by_id(&TaskId::parse(settled.items[0].task_id.clone().unwrap()).unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        *harness.comfy.cancelled_prompt_ids.lock().unwrap(),
        vec![task.prompt_id.unwrap()]
    );
}

#[tokio::test]
async fn cancelling_whole_batch_interrupts_running_item_and_completes() {
    let harness = harness().await;
    let batch = harness
        .queue
        .create_direct_generation_batch(direct_generation_batch_request(&harness, 3))
        .await
        .expect("batch should be persisted before queue start");
    harness.comfy.accept_next_submission();
    harness.comfy.hold_submission();
    harness
        .admission
        .start(PROJECT_ID, batch.batch.id.as_str())
        .await
        .expect("queue start should dispatch its first item");
    harness.comfy.wait_for_submission().await;
    harness
        .queue
        .cancel_batch(PROJECT_ID, batch.batch.id.as_str())
        .await
        .expect("a running batch can be cancelled");
    harness.comfy.release_submission();
    let completed = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let detail = harness
                .queue
                .get(PROJECT_ID, batch.batch.id.as_str())
                .await
                .unwrap();
            if detail.batch.status == ProductionBatchStatus::Completed {
                break detail;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("cancelled batch completes once the running item stops");
    assert!(completed
        .items
        .iter()
        .all(|item| item.status == ProductionBatchItemStatus::Cancelled));
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 1);

    let task = SqliteTaskRepository::new(harness.pool.clone())
        .find_by_id(&TaskId::parse(completed.items[0].task_id.clone().unwrap()).unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        *harness.comfy.cancelled_prompt_ids.lock().unwrap(),
        vec![task.prompt_id.unwrap()]
    );

    let first = completed.items[0].id.as_str().to_owned();
    let after_delete = harness
        .queue
        .delete_item(PROJECT_ID, batch.batch.id.as_str(), &first)
        .await
        .expect("a finished item can be deleted");
    assert_eq!(after_delete.items.len(), 2);
    assert_eq!(
        count(&harness.pool, "tasks").await,
        1,
        "task record is kept"
    );
    harness
        .queue
        .discard(PROJECT_ID, batch.batch.id.as_str())
        .await
        .expect("a finished batch can be deleted");
    assert_eq!(count(&harness.pool, "production_batches").await, 0);
    assert_eq!(
        count(&harness.pool, "tasks").await,
        1,
        "task record is kept"
    );
}

#[tokio::test]
async fn deleting_retry_parent_is_refused_until_retry_is_deleted() {
    let harness = harness().await;
    let batch_id = create_runtime_batch(&harness, 2).await;
    let detail = harness.queue.get(PROJECT_ID, &batch_id).await.unwrap();
    let source = detail.items[0].id.as_str();
    let retry = detail.items[1].id.as_str();
    sqlx::query("UPDATE production_batch_items SET status = 'FAILED' WHERE id = ?")
        .bind(source)
        .execute(&harness.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE production_batch_items SET retry_of_item_id = ? WHERE id = ?")
        .bind(source)
        .bind(retry)
        .execute(&harness.pool)
        .await
        .unwrap();

    let error = harness
        .queue
        .delete_item(PROJECT_ID, &batch_id, source)
        .await
        .unwrap_err();
    assert!(matches!(error, ProductionQueueError::InvalidState(message)
        if message == "该队列项目仍被重试项目引用，请先删除对应的重试项目。"));
    assert_eq!(
        harness
            .queue
            .get(PROJECT_ID, &batch_id)
            .await
            .unwrap()
            .items
            .len(),
        2
    );

    sqlx::query("UPDATE production_batch_items SET status = 'CANCELLED' WHERE id = ?")
        .bind(retry)
        .execute(&harness.pool)
        .await
        .unwrap();
    harness
        .queue
        .delete_item(PROJECT_ID, &batch_id, retry)
        .await
        .unwrap();
    let detail = harness
        .queue
        .delete_item(PROJECT_ID, &batch_id, source)
        .await
        .unwrap();
    assert!(detail.items.is_empty());
}

#[tokio::test]
async fn shot_generation_submission_keeps_linkage_pending_until_queue_start() {
    let harness = harness().await;
    let prepared = harness
        .shot_service
        .prepare_generation_submission(ShotGenerationRequest {
            project_id: PROJECT_ID.to_owned(),
            shot_id: READY_SHOT_ID.to_owned(),
            stage: ShotStage::Image,
            values: BTreeMap::new(),
            retry_task_id: None,
            submission_idempotency_key: Some("shot-image-submission".to_owned()),
        })
        .await
        .expect("Shot service should prepare the configured stage without creating a Task");
    assert_eq!(
        prepared.values.get("prompt"),
        Some(&GenerationInputValue::Text(
            "A stable DEV-052 shot prompt".to_owned()
        ))
    );
    let batch = harness
        .queue
        .create_direct_generation(CreateDirectGenerationRequest {
            project_id: prepared.project_id,
            name: "Shot generation".to_owned(),
            continue_on_failure: true,
            item: CreateProductionBatchItem {
                workflow_version_id: prepared.workflow_version_id,
                recipe_id: prepared.recipe_id,
                values: prepared.values,
            },
            shot_id: Some(prepared.shot_id.clone()),
            stage: Some(prepared.stage.as_str().to_owned()),
            prompt_version_id: None,
            model_version_id: None,
            tool_instance_id: None,
            tool_version_id: None,
            execution_type: ExecutionType::Direct,
            submission_idempotency_key: prepared.submission_idempotency_key,
            parent_task_id: prepared.parent_task_id,
            execution_input_sources: None,
        })
        .await
        .expect("Shot generation should create an existing queue item and binding");

    let (pending_task_id, pending_item_id, pending_stage): (Option<String>, String, String) =
        sqlx::query_as(
            "SELECT task_id, production_batch_item_id, stage FROM shot_generation_links WHERE shot_id = ?",
        )
        .bind(READY_SHOT_ID)
        .fetch_one(&harness.pool)
        .await
        .expect("pending Shot generation link should be persisted");
    assert_eq!(pending_task_id, None);
    assert_eq!(pending_item_id, batch.items[0].id.as_str());
    assert_eq!(pending_stage, "image");
    let error = harness
        .shot_service
        .delete(PROJECT_ID, READY_SHOT_ID)
        .await
        .unwrap_err();
    assert!(
        matches!(error, ai_studio_lib::application::shot_service::ShotServiceError::InvalidInput(message)
        if message == "该镜头已绑定待处理或运行中的生产队列，必须等待队列项进入终态后才能删除")
    );
    assert_eq!(count(&harness.pool, "tasks").await, 0);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);

    harness.comfy.hold_submission();
    harness
        .admission
        .start(PROJECT_ID, batch.batch.id.as_str())
        .await
        .expect("Queue Start should dispatch the Shot-linked item");
    harness.comfy.wait_for_submission().await;
    let started = harness
        .queue
        .get(PROJECT_ID, batch.batch.id.as_str())
        .await
        .expect("Shot queue should remain readable after dispatch");
    let task_id = started.items[0]
        .task_id
        .as_deref()
        .expect("Queue Start should create one Task");
    let (linked_task_id, linked_item_id, linked_stage): (Option<String>, String, String) =
        sqlx::query_as(
            "SELECT task_id, production_batch_item_id, stage FROM shot_generation_links WHERE shot_id = ?",
        )
        .bind(READY_SHOT_ID)
        .fetch_one(&harness.pool)
        .await
        .expect("started Shot generation link should be readable");
    assert_eq!(linked_task_id.as_deref(), Some(task_id));
    assert_eq!(linked_item_id, started.items[0].id.as_str());
    assert_eq!(linked_stage, "image");
    assert_eq!(count(&harness.pool, "tasks").await, 1);
    assert_eq!(count(&harness.pool, "generation_snapshots").await, 1);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 1);
    harness.comfy.release_submission();
}

#[tokio::test]
async fn task_history_retry_stays_queued_and_preserves_parent_attempt_and_project_scope() {
    let harness = harness().await;
    let parent_task_id = create_failed_parent_task(&harness, PROJECT_ID, 3, "original-task").await;
    sqlx::query(
        "INSERT INTO projects (id, name, root_path, created_at, updated_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind("prj_retry_other")
    .bind("Retry isolation fixture")
    .bind(
        harness
            ._directory
            .path()
            .join("other-project")
            .to_string_lossy()
            .as_ref(),
    )
    .bind(Utc::now().to_rfc3339())
    .bind(Utc::now().to_rfc3339())
    .execute(&harness.pool)
    .await
    .expect("second project should exist for isolation coverage");
    let foreign_parent_id =
        create_failed_parent_task(&harness, "prj_retry_other", 2, "foreign-parent").await;

    let before_tasks = count(&harness.pool, "tasks").await;
    let invalid = harness
        .queue
        .create_direct_generation(direct_generation_request(
            &harness,
            "must not cross projects",
            Some("foreign-retry-key"),
            Some(&foreign_parent_id),
        ))
        .await
        .expect_err("retry parent from another project must be rejected");
    assert!(matches!(invalid, ProductionQueueError::InvalidInput(_)));
    assert_eq!(count(&harness.pool, "production_batches").await, 0);
    assert_eq!(count(&harness.pool, "tasks").await, before_tasks);

    let request = direct_generation_request(
        &harness,
        "frozen retry prompt",
        Some("history-retry-submission"),
        Some(&parent_task_id),
    );
    let queued = harness
        .queue
        .create_direct_generation(request.clone())
        .await
        .expect("failed Task retry should create one pending queue item");
    let repeated = harness
        .queue
        .create_direct_generation(request)
        .await
        .expect("repeated retry submission should reuse the pending batch");
    assert_eq!(queued.batch.id, repeated.batch.id);
    assert_eq!(queued.items[0].status, ProductionBatchItemStatus::Pending);
    assert!(queued.items[0].task_id.is_none());
    assert_eq!(count(&harness.pool, "tasks").await, before_tasks);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);

    harness.comfy.hold_submission();
    harness
        .admission
        .start(PROJECT_ID, queued.batch.id.as_str())
        .await
        .expect("formal Queue Start should create the retry Task");
    harness.comfy.wait_for_submission().await;
    let (actual_parent, attempt, submission_key, workflow_version_id, recipe_id): (
        Option<String>,
        i64,
        Option<String>,
        String,
        String,
    ) = sqlx::query_as(
        "SELECT parent_task_id, submission_attempt, submission_idempotency_key, workflow_version_id, recipe_id FROM tasks WHERE parent_task_id = ?",
    )
    .bind(&parent_task_id)
    .fetch_one(&harness.pool)
    .await
    .expect("retried Task lineage should be persisted");
    assert_eq!(actual_parent.as_deref(), Some(parent_task_id.as_str()));
    assert_eq!(attempt, 4);
    assert_eq!(submission_key.as_deref(), Some("history-retry-submission"));
    assert_eq!(workflow_version_id, harness.workflow_version_id);
    assert_eq!(recipe_id, harness.recipe_id);
    assert_eq!(count(&harness.pool, "tasks").await, before_tasks + 1);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 1);
    harness.comfy.release_submission();
}

fn recipe_id_for_version(harness: &Harness, recipe_version: &str) -> String {
    harness
        .recipe_ids_by_version
        .get(recipe_version)
        .cloned()
        .expect("fixture recipe version should be registered")
}

fn runtime_failure_code(error: ProductionStartAdmissionError) -> &'static str {
    match error {
        ProductionStartAdmissionError::Runtime(failure) => failure.code,
        ProductionStartAdmissionError::Queue(error) => {
            panic!("expected runtime admission failure, got queue error: {error}")
        }
    }
}

#[tokio::test]
async fn dev078_b1_valid_runtime_starts_and_enters_existing_dispatch() {
    let harness = harness().await;
    let batch_id = create_runtime_batch(&harness, 1).await;
    harness.comfy.hold_submission();

    harness
        .admission
        .start(PROJECT_ID, &batch_id)
        .await
        .expect("a valid runtime should be admitted");
    harness.comfy.wait_for_submission().await;

    let detail = harness
        .queue
        .get(PROJECT_ID, &batch_id)
        .await
        .expect("started batch should be readable");
    assert_eq!(detail.batch.status, ProductionBatchStatus::Running);
    assert_eq!(
        detail.items[0].status,
        ProductionBatchItemStatus::Dispatched
    );
    assert_eq!(count(&harness.pool, "tasks").await, 1);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 1);

    harness.comfy.release_submission();
}

#[tokio::test]
async fn dev078_b2_runtime_block_keeps_batch_pending_without_side_effects() {
    let harness = harness().await;
    let batch_id = create_runtime_batch(&harness, 1).await;
    harness.comfy.set_missing_nodes(true);

    let error = harness
        .admission
        .start(PROJECT_ID, &batch_id)
        .await
        .expect_err("a missing runtime node must block start");
    assert_eq!(runtime_failure_code(error), RUNTIME_ADMISSION_MISSING_NODES);

    let detail = harness
        .queue
        .get(PROJECT_ID, &batch_id)
        .await
        .expect("blocked batch should remain readable");
    assert_eq!(detail.batch.status, ProductionBatchStatus::Ready);
    assert_eq!(detail.items[0].status, ProductionBatchItemStatus::Pending);
    assert_eq!(count(&harness.pool, "tasks").await, 0);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn dev078_lifecycle_disable_during_preflight_rejects_without_dispatch() {
    let harness = harness().await;
    let batch_id = create_saved_runtime_batch_for_recipe(&harness, &harness.recipe_id).await;
    harness.comfy.hold_next_admission_preflight_object_info();

    let admission = harness.admission.clone();
    let start_batch_id = batch_id.clone();
    let start = tokio::spawn(async move { admission.start(PROJECT_ID, &start_batch_id).await });
    harness.comfy.wait_for_object_info_hold().await;
    harness
        .lifecycle
        .set_enabled(&harness.workflow_version_id, false)
        .await
        .expect("the controlled lifecycle mutation should succeed");
    harness.comfy.release_object_info();

    let error = tokio::time::timeout(Duration::from_secs(5), start)
        .await
        .expect("admission should finish after the controlled preflight")
        .expect("admission task should not panic")
        .expect_err("a workflow disabled during preflight must not start");
    assert_eq!(
        runtime_failure_code(error),
        RUNTIME_ADMISSION_WORKFLOW_DISABLED
    );
    let detail = harness
        .queue
        .get(PROJECT_ID, &batch_id)
        .await
        .expect("blocked batch should remain readable");
    assert_eq!(detail.batch.status, ProductionBatchStatus::Ready);
    assert_eq!(count(&harness.pool, "tasks").await, 0);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn dev078_exact_recipe_readiness_change_during_preflight_rejects_without_dispatch() {
    let harness = shared_recipe_harness().await;
    let recipe_b = recipe_id_for_version(&harness, SHARED_RECIPE_B_VERSION);
    // Recipe B is admitted while the controlled adapter exposes the broad
    // sampler schema, then becomes incompatible while saved-batch preflight
    // is waiting on the same exact runtime boundary.
    harness.comfy.set_recipe_specific_incompatibility(false);
    let batch_id = create_saved_runtime_batch_for_recipe(&harness, &recipe_b).await;
    harness.comfy.hold_next_admission_preflight_object_info();

    let admission = harness.admission.clone();
    let start_batch_id = batch_id.clone();
    let start = tokio::spawn(async move { admission.start(PROJECT_ID, &start_batch_id).await });
    harness.comfy.wait_for_object_info_hold().await;
    harness.comfy.set_recipe_specific_incompatibility(true);
    harness.comfy.release_object_info();

    let error = tokio::time::timeout(Duration::from_secs(5), start)
        .await
        .expect("admission should finish after the controlled preflight")
        .expect("admission task should not panic")
        .expect_err("a changed exact recipe readiness must not start");
    assert_eq!(
        runtime_failure_code(error),
        RUNTIME_ADMISSION_CAPABILITY_INCOMPATIBLE
    );
    let detail = harness
        .queue
        .get(PROJECT_ID, &batch_id)
        .await
        .expect("blocked batch should remain readable");
    assert_eq!(detail.batch.status, ProductionBatchStatus::Ready);
    assert_eq!(count(&harness.pool, "tasks").await, 0);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn dev078_p1_exact_recipe_inspection_is_isolated() {
    let harness = shared_recipe_harness().await;
    let recipe_a = recipe_id_for_version(&harness, SHARED_RECIPE_A_VERSION);
    let recipe_b = recipe_id_for_version(&harness, SHARED_RECIPE_B_VERSION);

    let inspection_a = harness
        .lifecycle
        .inspect_recipe_runtime(&harness.workflow_version_id, &recipe_a)
        .await
        .expect("Recipe A exact inspection should succeed");
    assert_eq!(inspection_a.recipe_id, recipe_a);
    assert_eq!(
        inspection_a.capability, "READY",
        "Recipe A capability issues: {:?}",
        inspection_a.capability_issues
    );

    let inspection_b = harness
        .lifecycle
        .inspect_recipe_runtime(&harness.workflow_version_id, &recipe_b)
        .await
        .expect("Recipe B exact inspection should return its runtime facts");
    assert_eq!(inspection_b.recipe_id, recipe_b);
    assert_eq!(inspection_b.capability, "INCOMPATIBLE_INPUT_VALUES");

    let inspection_a_again = harness
        .lifecycle
        .inspect_recipe_runtime(&harness.workflow_version_id, &recipe_a)
        .await
        .expect("Recipe A exact inspection should remain available");
    assert_eq!(inspection_a_again.recipe_id, recipe_a);
    assert_eq!(inspection_a_again.capability, "READY");

    let workspace = harness
        .lifecycle
        .list_workspace()
        .await
        .expect("fast workspace list should remain readable");
    let version_view = workspace
        .items
        .iter()
        .find(|view| view.workflow_version_id.as_deref() == Some(&harness.workflow_version_id))
        .expect("shared workflow version should remain in the workspace");
    assert_eq!(
        version_view.capability, "NOT_CHECKED",
        "exact inspection must not write version-level capability cache"
    );
}

#[tokio::test]
async fn dev078_p1_shared_workflow_blocks_only_incompatible_recipe() {
    let harness = shared_recipe_harness().await;
    let recipe_b = recipe_id_for_version(&harness, SHARED_RECIPE_B_VERSION);
    let batch_id = create_runtime_batch_for_recipe(&harness, &recipe_b, 1).await;

    let error = harness
        .admission
        .start(PROJECT_ID, &batch_id)
        .await
        .expect_err("Recipe B must be blocked by its own incompatible capability");
    match error {
        ProductionStartAdmissionError::Runtime(failure) => {
            assert_eq!(failure.code, RUNTIME_ADMISSION_CAPABILITY_INCOMPATIBLE);
            assert_eq!(failure.workflow_version_id, harness.workflow_version_id);
            assert_eq!(failure.recipe_id, recipe_b);
        }
        ProductionStartAdmissionError::Queue(error) => {
            panic!("expected Recipe B runtime admission failure, got queue error: {error}");
        }
    }

    let detail = harness
        .queue
        .get(PROJECT_ID, &batch_id)
        .await
        .expect("blocked exact-recipe batch should remain readable");
    assert_eq!(detail.batch.status, ProductionBatchStatus::Ready);
    assert_eq!(detail.items[0].status, ProductionBatchItemStatus::Pending);
    assert_eq!(count(&harness.pool, "tasks").await, 0);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn dev078_p1_shared_workflow_allows_ready_recipe() {
    let harness = shared_recipe_harness().await;
    let recipe_a = recipe_id_for_version(&harness, SHARED_RECIPE_A_VERSION);
    let batch_id = create_runtime_batch_for_recipe(&harness, &recipe_a, 1).await;
    harness.comfy.hold_submission();

    harness
        .admission
        .start(PROJECT_ID, &batch_id)
        .await
        .expect("Recipe A must be admitted when Recipe B is incompatible");
    harness.comfy.wait_for_submission().await;

    let detail = harness
        .queue
        .get(PROJECT_ID, &batch_id)
        .await
        .expect("admitted exact-recipe batch should be readable");
    assert_eq!(detail.batch.status, ProductionBatchStatus::Running);
    assert_eq!(
        detail.items[0].status,
        ProductionBatchItemStatus::Dispatched
    );
    assert_eq!(count(&harness.pool, "tasks").await, 1);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 1);

    harness.comfy.release_submission();
}

#[tokio::test]
async fn dev078_b3_resume_checks_only_the_current_pending_workflow() {
    let harness = harness().await;
    let batch_id = create_runtime_batch(&harness, 2).await;
    let workflow_id =
        sqlx::query_scalar::<_, String>("SELECT workflow_id FROM workflow_versions WHERE id = ?")
            .bind(&harness.workflow_version_id)
            .fetch_one(&harness.pool)
            .await
            .expect("fixture workflow should be readable");
    sqlx::query(
        "INSERT INTO workflow_versions
         (id, workflow_id, version, api_workflow_json, workflow_sha256, created_at)
         VALUES (?, ?, '0.9.0', ?, 'dev078-old-workflow-sha', ?)",
    )
    .bind("missing-old-workflow")
    .bind(workflow_id)
    .bind(WORKFLOW_JSON)
    .bind(CREATED_AT)
    .execute(&harness.pool)
    .await
    .expect("old workflow version should be a valid terminal fixture");
    // A real historical pair can be unavailable without being inconsistent.
    sqlx::query("INSERT INTO recipes (id,workflow_version_id,version,schema_version,recipe_yaml,recipe_sha256,created_at)
                SELECT 'old-unavailable-recipe','missing-old-workflow',version,schema_version,recipe_yaml,recipe_sha256,created_at FROM recipes WHERE id=?")
        .bind(&harness.recipe_id).execute(&harness.pool).await.unwrap();

    sqlx::query(
        "UPDATE production_batch_items
         SET status = 'SUCCEEDED', workflow_version_id = 'missing-old-workflow', recipe_id = 'old-unavailable-recipe'
         WHERE batch_id = ? AND ordinal = 0",
    )
    .bind(&batch_id)
    .execute(&harness.pool)
    .await
    .expect("old terminal item should be editable for the fixture");
    harness.comfy.hold_submission();

    harness
        .admission
        .start(PROJECT_ID, &batch_id)
        .await
        .expect("a valid pending workflow should resume despite an old unavailable item");
    harness.comfy.wait_for_submission().await;

    let detail = harness
        .queue
        .get(PROJECT_ID, &batch_id)
        .await
        .expect("resumed batch should be readable");
    assert_eq!(detail.batch.status, ProductionBatchStatus::Running);
    assert_eq!(detail.items[0].status, ProductionBatchItemStatus::Succeeded);
    assert_eq!(
        detail.items[1].status,
        ProductionBatchItemStatus::Dispatched
    );
    assert_eq!(count(&harness.pool, "tasks").await, 1);

    harness.comfy.release_submission();
}

#[tokio::test]
async fn dev078_b4_existing_busy_admission_wins_before_runtime_checks() {
    let harness = harness().await;
    let running_batch_id = create_runtime_batch(&harness, 1).await;
    let blocked_batch_id = create_runtime_batch(&harness, 1).await;
    harness.comfy.hold_submission();

    harness
        .admission
        .start(PROJECT_ID, &running_batch_id)
        .await
        .expect("the first batch should start");
    harness.comfy.wait_for_submission().await;
    let health_calls_before = harness.comfy.health_calls.load(Ordering::SeqCst);

    let error = harness
        .admission
        .start(PROJECT_ID, &blocked_batch_id)
        .await
        .expect_err("a second active batch must be rejected as busy");
    assert!(matches!(
        error,
        ProductionStartAdmissionError::Queue(ProductionQueueError::Busy(_))
    ));
    assert_eq!(
        harness.comfy.health_calls.load(Ordering::SeqCst),
        health_calls_before,
        "busy admission should short-circuit before the runtime health check"
    );

    harness.comfy.release_submission();
}

#[tokio::test]
async fn prepared_batches_can_queue_and_dispatch_after_the_current_batch() {
    use ai_studio_lib::application::production_start_admission_service::ProductionStartDisposition;

    let harness = harness().await;
    harness
        .queue
        .ensure_startup_recovery(harness.admission.clone())
        .await
        .unwrap();
    let first = create_runtime_batch(&harness, 1).await;
    harness.comfy.hold_submission();
    assert_eq!(
        harness
            .admission
            .request_start(PROJECT_ID, &first)
            .await
            .unwrap(),
        ProductionStartDisposition::Started
    );
    tokio::time::timeout(Duration::from_secs(10), harness.comfy.wait_for_submission())
        .await
        .unwrap();

    // Preparing and starting more batches must not dispatch another Task while busy.
    let second = create_runtime_batch(&harness, 1).await;
    let third = create_runtime_batch(&harness, 1).await;
    for batch in [&second, &third, &second] {
        assert_eq!(
            harness
                .admission
                .request_start(PROJECT_ID, batch)
                .await
                .unwrap(),
            ProductionStartDisposition::Queued
        );
    }
    let pending = harness
        .queue_repository
        .list_deferred_starts()
        .await
        .unwrap();
    assert_eq!(
        pending
            .iter()
            .map(|request| request.batch_id.as_str())
            .collect::<Vec<_>>(),
        vec![second.as_str(), third.as_str()]
    );
    assert_eq!(count(&harness.pool, "tasks").await, 1);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 1);

    harness.comfy.release_submission();
    wait_for_dispatch_counts(&harness, 3, 3).await;
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn pausing_during_deferred_preflight_revokes_the_start_and_allows_the_next_batch() {
    let h = harness().await;
    let paused_id = create_runtime_batch(&h, 1).await;
    let next_id = create_runtime_batch(&h, 1).await;
    h.queue.defer_start(PROJECT_ID, &paused_id).await.unwrap();
    h.comfy.reject_submission_as_validation_error();
    h.comfy.hold_health_check();
    h.queue
        .ensure_startup_recovery(h.admission.clone())
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), h.comfy.wait_for_health_check())
        .await
        .expect("deferred preflight should reach ComfyUI before Pause");
    h.admission
        .request_start(PROJECT_ID, &next_id)
        .await
        .unwrap();
    h.queue.pause(PROJECT_ID, &paused_id).await.unwrap();
    assert_eq!(
        h.queue
            .get(PROJECT_ID, &paused_id)
            .await
            .unwrap()
            .batch
            .status,
        ProductionBatchStatus::Paused
    );
    assert_eq!(h.comfy.submit_calls.load(Ordering::SeqCst), 0);
    h.comfy.release_health_check();

    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let next = h.queue.get(PROJECT_ID, &next_id).await.unwrap();
            if next.items[0].status.is_terminal()
                && matches!(
                    next.batch.status,
                    ProductionBatchStatus::Completed | ProductionBatchStatus::Paused
                )
            {
                break;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the next FIFO batch should run and settle after the simulated rejection");
    let paused = h.queue.get(PROJECT_ID, &paused_id).await.unwrap();
    assert_eq!(paused.batch.status, ProductionBatchStatus::Paused);
    assert_eq!(paused.items[0].status, ProductionBatchItemStatus::Pending);
    assert!(paused.items[0].task_id.is_none());
    assert!(h
        .queue
        .deferred_start_state(PROJECT_ID, &paused_id)
        .await
        .unwrap()
        .is_none());
    assert_eq!(h.comfy.submit_calls.load(Ordering::SeqCst), 1);

    // An explicit Continue still uses the normal start checks and submits once.
    h.admission
        .request_start(PROJECT_ID, &paused_id)
        .await
        .unwrap();
    wait_for_dispatch_counts(&h, 2, 2).await;
    assert_eq!(h.comfy.submit_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn dev078_b5_offline_runtime_keeps_batch_unchanged() {
    let harness = harness().await;
    let batch_id = create_runtime_batch(&harness, 1).await;
    harness.comfy.set_offline(true);

    let error = harness
        .admission
        .start(PROJECT_ID, &batch_id)
        .await
        .expect_err("an offline ComfyUI must block start");
    assert_eq!(
        runtime_failure_code(error),
        RUNTIME_ADMISSION_COMFY_UNAVAILABLE
    );

    let detail = harness
        .queue
        .get(PROJECT_ID, &batch_id)
        .await
        .expect("offline batch should remain readable");
    assert_eq!(detail.batch.status, ProductionBatchStatus::Ready);
    assert_eq!(detail.items[0].status, ProductionBatchItemStatus::Pending);
    assert_eq!(count(&harness.pool, "tasks").await, 0);
}

#[tokio::test]
async fn dev078_b6_capability_refresh_failure_fails_closed() {
    let harness = harness().await;
    let batch_id = create_runtime_batch(&harness, 1).await;
    harness.comfy.set_capability_refresh_failure(true);

    let error = harness
        .admission
        .start(PROJECT_ID, &batch_id)
        .await
        .expect_err("capability refresh failure must block start");
    assert_eq!(
        runtime_failure_code(error),
        RUNTIME_ADMISSION_CAPABILITY_REFRESH_FAILED
    );

    let detail = harness
        .queue
        .get(PROJECT_ID, &batch_id)
        .await
        .expect("refresh-failed batch should remain readable");
    assert_eq!(detail.batch.status, ProductionBatchStatus::Ready);
    assert_eq!(detail.items[0].status, ProductionBatchItemStatus::Pending);
    assert_eq!(count(&harness.pool, "tasks").await, 0);
}

#[tokio::test]
async fn dev078_runtime_admission_does_not_hold_configuration_gate_during_preflight() {
    let harness = harness().await;
    let batch_id = create_runtime_batch(&harness, 1).await;
    harness.comfy.hold_health_check();

    let admission = harness.admission.clone();
    let start_task = tokio::spawn(async move { admission.start(PROJECT_ID, &batch_id).await });
    harness.comfy.wait_for_health_check().await;

    let (acquired_tx, mut acquired_rx) = tokio::sync::oneshot::channel();
    let queue = harness.queue.clone();
    let configuration_task = tokio::spawn(async move {
        let guard = queue.acquire_runtime_configuration_admission().await;
        acquired_tx
            .send(())
            .expect("configuration waiter should be observed");
        drop(guard);
    });
    tokio::time::timeout(Duration::from_secs(1), &mut acquired_rx)
        .await
        .expect("configuration changes should not wait for runtime preflight")
        .expect("configuration waiter should receive the admission signal");

    harness.comfy.release_health_check();
    start_task
        .await
        .expect("start task should join")
        .expect("valid runtime should eventually commit");
    configuration_task
        .await
        .expect("configuration waiter should join");
}

async fn seed_hierarchy(pool: &SqlitePool, workflow_version_id: &str, recipe_id: &str) {
    sqlx::query(
        "INSERT INTO assets
         (id, project_id, type, category, name, original_name, storage_path, sha256,
          mime_type, width, height, file_size, metadata_json, created_at, updated_at)
         VALUES (?, ?, 'image', 'source_image', 'Selected frame', 'selected.png',
                 'selected.png', 'sha-selected-v1', 'image/png', 512, 512, 1, '{}', ?, ?)",
    )
    .bind(SELECTED_ASSET_ID)
    .bind(PROJECT_ID)
    .bind(CREATED_AT)
    .bind(CREATED_AT)
    .execute(pool)
    .await
    .expect("selected image fixture should insert");

    sqlx::query(
        "INSERT INTO production_series
         (id, project_id, ordinal, name, description, created_at, updated_at)
         VALUES (?, ?, 0, 'DEV-052 Series', 'Series description', ?, ?)",
    )
    .bind(SERIES_ID)
    .bind(PROJECT_ID)
    .bind(CREATED_AT)
    .bind(CREATED_AT)
    .execute(pool)
    .await
    .expect("series fixture should insert");
    sqlx::query(
        "INSERT INTO production_episodes
         (id, series_id, ordinal, name, description, created_at, updated_at)
         VALUES (?, ?, 0, 'DEV-052 Episode', 'Episode description', ?, ?)",
    )
    .bind(EPISODE_ID)
    .bind(SERIES_ID)
    .bind(CREATED_AT)
    .bind(CREATED_AT)
    .execute(pool)
    .await
    .expect("episode fixture should insert");
    sqlx::query(
        "INSERT INTO production_scenes
         (id, episode_id, ordinal, name, description, created_at, updated_at)
         VALUES (?, ?, 0, 'DEV-052 Scene', 'A prepared scene', ?, ?)",
    )
    .bind(SCENE_ID)
    .bind(EPISODE_ID)
    .bind(CREATED_AT)
    .bind(CREATED_AT)
    .execute(pool)
    .await
    .expect("scene fixture should insert");

    insert_shot(
        pool,
        READY_SHOT_ID,
        1,
        None,
        true,
        workflow_version_id,
        recipe_id,
    )
    .await;
    insert_shot(
        pool,
        INCOMPLETE_SHOT_ID,
        2,
        None,
        false,
        workflow_version_id,
        recipe_id,
    )
    .await;
    insert_shot(
        pool,
        I2V_SHOT_ID,
        3,
        Some(SELECTED_ASSET_ID),
        true,
        workflow_version_id,
        recipe_id,
    )
    .await;
    sqlx::query(
        "INSERT INTO shot_stage_configs
         (shot_id, stage, workflow_version_id, recipe_id, scalar_values_json, updated_at)
         VALUES (?, 'video', ?, ?, '{}', ?)",
    )
    .bind(I2V_SHOT_ID)
    .bind(workflow_version_id)
    .bind(recipe_id)
    .bind(CREATED_AT)
    .execute(pool)
    .await
    .expect("I2V stage config should insert");
}

async fn insert_shot(
    pool: &SqlitePool,
    shot_id: &str,
    ordinal: i64,
    selected_image_asset_id: Option<&str>,
    configured: bool,
    workflow_version_id: &str,
    recipe_id: &str,
) {
    sqlx::query(
        "INSERT INTO shots
         (id, project_id, ordinal, name, prompt_text, selected_image_asset_id, created_at, updated_at)
         VALUES (?, ?, ?, ?, 'A stable DEV-052 shot prompt', ?, ?, ?)",
    )
    .bind(shot_id)
    .bind(PROJECT_ID)
    .bind(ordinal)
    .bind(shot_id)
    .bind(selected_image_asset_id)
    .bind(CREATED_AT)
    .bind(CREATED_AT)
    .execute(pool)
    .await
    .expect("shot fixture should insert");
    sqlx::query(
        "INSERT INTO shot_scene_assignments
         (shot_id, scene_id, ordinal, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(shot_id)
    .bind(SCENE_ID)
    .bind(ordinal)
    .bind(CREATED_AT)
    .bind(CREATED_AT)
    .execute(pool)
    .await
    .expect("shot scene assignment should insert");
    if configured {
        sqlx::query(
            "INSERT INTO shot_stage_configs
             (shot_id, stage, workflow_version_id, recipe_id, scalar_values_json, updated_at)
             VALUES (?, 'image', ?, ?, '{}', ?)",
        )
        .bind(shot_id)
        .bind(workflow_version_id)
        .bind(recipe_id)
        .bind(CREATED_AT)
        .execute(pool)
        .await
        .expect("shot stage config should insert");
    }
}

async fn seed_bulk_shots(
    pool: &SqlitePool,
    workflow_version_id: &str,
    recipe_id: &str,
) -> Vec<String> {
    let mut transaction = pool
        .begin()
        .await
        .expect("bulk fixture transaction should begin");
    let mut ids = Vec::with_capacity(500);
    for index in 0..500 {
        let shot_id = format!("shot_dev052_bulk_{index:03}");
        ids.push(shot_id.clone());
        sqlx::query(
            "INSERT INTO shots
             (id, project_id, ordinal, name, prompt_text, created_at, updated_at)
             VALUES (?, ?, ?, ?, 'bulk planning prompt', ?, ?)",
        )
        .bind(&shot_id)
        .bind(PROJECT_ID)
        .bind(1000_i64 + i64::from(index))
        .bind(&shot_id)
        .bind(CREATED_AT)
        .bind(CREATED_AT)
        .execute(&mut *transaction)
        .await
        .expect("bulk shot should insert");
        sqlx::query(
            "INSERT INTO shot_stage_configs
             (shot_id, stage, workflow_version_id, recipe_id, scalar_values_json, updated_at)
             VALUES (?, 'image', ?, ?, '{}', ?)",
        )
        .bind(&shot_id)
        .bind(workflow_version_id)
        .bind(recipe_id)
        .bind(CREATED_AT)
        .execute(&mut *transaction)
        .await
        .expect("bulk stage config should insert");
    }
    transaction
        .commit()
        .await
        .expect("bulk fixture transaction should commit");
    ids
}

async fn count(pool: &SqlitePool, table: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(&format!("SELECT COUNT(*) FROM {table}"))
        .fetch_one(pool)
        .await
        .expect("table count should succeed")
}

fn i2v_recipe() -> ai_studio_lib::domain::Recipe {
    ai_studio_lib::compiler::RecipeParser::parse(
        r#"schema_version: 1
id: rcp_i2v_runtime
name: Runtime I2V
workflow:
  file: workflow_api.json
inputs:
  prompt:
    type: textarea
    label: Prompt
    required: true
  image:
    type: image
    label: Keyframe
    required: true
bindings:
  - source: prompt
    target:
      node: "6"
      input: text
  - source: image
    target:
      node: "10"
      input: image
outputs:
  - id: generated_video
    type: video
    node: "9"
    required: true
"#,
    )
    .expect("I2V fixture recipe should parse")
}

fn ref2va_recipe() -> ai_studio_lib::domain::Recipe {
    ai_studio_lib::compiler::RecipeParser::parse(
        r#"schema_version: 1
id: rcp_ref2va_runtime
name: Runtime REF2VA
workflow:
  file: workflow_api.json
inputs:
  prompt:
    type: textarea
    label: Prompt
    required: true
  references:
    type: images
    label: References
    required: true
    min_items: 2
    max_items: 3
bindings: []
outputs:
  - id: generated_video
    type: video
    node: "9"
    required: true
"#,
    )
    .expect("REF2VA fixture recipe should parse")
}

fn context_with_ordered_refs(mut context: ResolvedShotContext) -> ResolvedShotContext {
    context.reference_assets = vec![
        ResolvedReferenceAsset {
            asset_id: "ast_ref_b".to_owned(),
            sha256: "sha-b".to_owned(),
            role: BindingRole::ShotReference,
            ordinal: 0,
            source_reference_set_id: "legacy:shot".to_owned(),
            source_profile_id: None,
            source_scope: ContextSourceScope::Legacy,
        },
        ResolvedReferenceAsset {
            asset_id: "ast_ref_a".to_owned(),
            sha256: "sha-a".to_owned(),
            role: BindingRole::ShotReference,
            ordinal: 1,
            source_reference_set_id: "legacy:shot".to_owned(),
            source_profile_id: None,
            source_scope: ContextSourceScope::Legacy,
        },
    ];
    context
}

#[tokio::test]
async fn runtime_preflight_admission_is_generation_free_and_idempotent() {
    let harness = harness().await;
    let shot_ids = vec![READY_SHOT_ID.to_owned()];
    let before = (
        count(&harness.pool, "production_batches").await,
        count(&harness.pool, "production_batch_items").await,
        count(&harness.pool, "shot_generation_links").await,
        count(&harness.pool, "production_preparation_snapshots").await,
        count(&harness.pool, "tasks").await,
    );

    let plans = harness
        .preparation
        .plan_many(PROJECT_ID, &shot_ids, ShotStage::Image)
        .await
        .expect("preflight plan should use real resolver and SQLite");
    assert_eq!(plans.len(), 1);
    assert_eq!(
        plans[0].readiness.status,
        ai_studio_lib::domain::ShotReadinessStatus::Ready
    );
    assert_eq!(
        (
            count(&harness.pool, "production_batches").await,
            count(&harness.pool, "production_batch_items").await,
            count(&harness.pool, "shot_generation_links").await,
            count(&harness.pool, "production_preparation_snapshots").await,
            count(&harness.pool, "tasks").await,
        ),
        before,
        "preflight must be read-only"
    );

    let admitted = harness
        .preparation
        .admit(PROJECT_ID, &shot_ids, ShotStage::Image, false)
        .await
        .expect("ready shot should be admitted");
    assert_eq!(admitted.created_count, 1);
    assert_eq!(admitted.already_prepared_count, 0);
    assert_eq!(count(&harness.pool, "production_batches").await, 1);
    assert_eq!(count(&harness.pool, "production_batch_items").await, 1);
    assert_eq!(count(&harness.pool, "shot_generation_links").await, 1);
    assert_eq!(
        count(&harness.pool, "production_preparation_snapshots").await,
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT status FROM production_batches LIMIT 1")
            .fetch_one(&harness.pool)
            .await
            .expect("prepared batch status should be readable"),
        "READY"
    );
    assert_eq!(count(&harness.pool, "tasks").await, 0);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);

    let item_id = sqlx::query_scalar::<_, String>(
        "SELECT id FROM production_batch_items ORDER BY created_at ASC, id ASC LIMIT 1",
    )
    .fetch_one(&harness.pool)
    .await
    .expect("prepared item should exist");
    let snapshot_before = harness
        .preparation
        .preparation_snapshot(PROJECT_ID, &item_id)
        .await
        .expect("snapshot read should succeed")
        .expect("prepared snapshot should exist");
    let snapshot_json_before = serde_json::to_value(&snapshot_before.snapshot).unwrap();
    let batch_values_json = sqlx::query_scalar::<_, String>(
        "SELECT values_json FROM production_batch_items WHERE id = ?",
    )
    .bind(&item_id)
    .fetch_one(&harness.pool)
    .await
    .expect("prepared batch values should be readable");
    let batch_values: Value = serde_json::from_str(&batch_values_json)
        .expect("prepared batch values should be valid JSON");
    assert_eq!(
        batch_values, snapshot_before.snapshot.frozen_generation_values,
        "BatchItem values_json must equal frozen snapshot values"
    );

    let repeated = harness
        .preparation
        .admit(PROJECT_ID, &shot_ids, ShotStage::Image, false)
        .await
        .expect("matching admission should be idempotent");
    assert_eq!(repeated.created_count, 0);
    assert_eq!(repeated.already_prepared_count, 1);
    assert_eq!(count(&harness.pool, "production_batches").await, 1);
    assert_eq!(
        count(&harness.pool, "production_preparation_snapshots").await,
        1
    );
    assert_eq!(count(&harness.pool, "tasks").await, 0);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);
    let snapshot_after = harness
        .preparation
        .preparation_snapshot(PROJECT_ID, &item_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::to_value(snapshot_after.snapshot).unwrap(),
        snapshot_json_before
    );
}

#[tokio::test]
async fn runtime_changed_context_creates_new_snapshot_and_rollback_is_atomic() {
    let harness = harness().await;
    let shot_ids = vec![READY_SHOT_ID.to_owned()];
    harness
        .preparation
        .admit(PROJECT_ID, &shot_ids, ShotStage::Image, false)
        .await
        .expect("initial admission should succeed");
    let old_item_id = sqlx::query_scalar::<_, String>(
        "SELECT id FROM production_batch_items ORDER BY created_at ASC, id ASC LIMIT 1",
    )
    .fetch_one(&harness.pool)
    .await
    .unwrap();
    let old_snapshot = harness
        .preparation
        .preparation_snapshot(PROJECT_ID, &old_item_id)
        .await
        .unwrap()
        .unwrap();
    let old_snapshot_json = serde_json::to_value(&old_snapshot.snapshot).unwrap();

    sqlx::query("UPDATE shots SET prompt_text = 'changed DEV-052 context' WHERE id = ?")
        .bind(READY_SHOT_ID)
        .execute(&harness.pool)
        .await
        .expect("context update should succeed");
    let changed = harness
        .preparation
        .admit(PROJECT_ID, &shot_ids, ShotStage::Image, false)
        .await
        .expect("changed context should create a new preparation");
    assert_eq!(changed.created_count, 1);
    assert_eq!(count(&harness.pool, "production_batches").await, 2);
    assert_eq!(
        count(&harness.pool, "production_preparation_snapshots").await,
        2
    );
    assert_eq!(
        count_distinct(
            &harness.pool,
            "context_hash",
            "production_preparation_snapshots"
        )
        .await,
        2
    );
    let old_snapshot_after = harness
        .preparation
        .preparation_snapshot(PROJECT_ID, &old_item_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::to_value(old_snapshot_after.snapshot).unwrap(),
        old_snapshot_json
    );

    let now = Utc::now();
    let batch = ProductionBatch {
        id: ai_studio_lib::domain::ProductionBatchId::new(),
        project_id: PROJECT_ID.to_owned(),
        name: "DEV-052 rollback fixture".to_owned(),
        status: ProductionBatchStatus::Ready,
        continue_on_failure: false,
        archived_at: None,
        created_at: now,
        updated_at: now,
    };
    let item = ProductionBatchItem {
        id: ProductionBatchItemId::new(),
        batch_id: batch.id.clone(),
        ordinal: 0,
        workflow_version_id: harness.workflow_version_id.clone(),
        recipe_id: harness.recipe_id.clone(),
        values_json: json!({"prompt": "rollback"}),
        status: ProductionBatchItemStatus::Pending,
        task_id: None,
        retry_of_item_id: None,
        error_code: None,
        error_message: None,
        created_at: now,
        updated_at: now,
    };
    let binding = ShotBatchBinding {
        shot_id: READY_SHOT_ID.to_owned(),
        stage: ShotStage::Image,
        production_batch_item_id: item.id.as_str().to_owned(),
    };
    let duplicate_snapshot = PreparationSnapshotRecord {
        id: old_snapshot.id,
        project_id: PROJECT_ID.to_owned(),
        shot_id: READY_SHOT_ID.to_owned(),
        stage: ShotStage::Image,
        context_hash: old_snapshot.context_hash,
        production_batch_id: batch.id.as_str().to_owned(),
        production_batch_item_id: item.id.as_str().to_owned(),
        snapshot: old_snapshot.snapshot,
        created_at: now,
    };
    let rollback_result = harness
        .queue_repository
        .insert_prepared_batch_with_bindings(
            &batch,
            std::slice::from_ref(&item),
            std::slice::from_ref(&binding),
            std::slice::from_ref(&duplicate_snapshot),
        )
        .await;
    assert!(
        rollback_result.is_err(),
        "duplicate snapshot id must fail late"
    );
    assert_eq!(count(&harness.pool, "production_batches").await, 2);
    assert_eq!(count(&harness.pool, "production_batch_items").await, 2);
    assert_eq!(count(&harness.pool, "shot_generation_links").await, 2);
    assert_eq!(
        count(&harness.pool, "production_preparation_snapshots").await,
        2
    );
}

#[tokio::test]
async fn runtime_i2v_selected_identity_and_ref2va_order_are_frozen() {
    let harness = harness().await;
    let context = harness
        .resolver
        .resolve_draft(PROJECT_ID, I2V_SHOT_ID, ShotStage::Video)
        .await
        .expect("real resolver should load selected I2V asset");
    assert_eq!(
        context.stage_input,
        ResolvedStageInput {
            selected_image_asset_id: Some(SELECTED_ASSET_ID.to_owned()),
            selected_image_sha256: Some("sha-selected-v1".to_owned()),
            video_inputs: None,
        }
    );
    let readiness = harness
        .readiness
        .preflight(PROJECT_ID, I2V_SHOT_ID, ShotStage::Video)
        .await
        .expect("I2V readiness should be evaluable without GPU execution");
    let frozen = PreparationSnapshotV1::from_context(
        &context,
        &readiness,
        json!({"image": SELECTED_ASSET_ID, "prompt": "motion"}),
        ComfyCapabilityEvidence::default(),
        Utc::now(),
    );
    assert_eq!(
        frozen.stage_input.selected_image_asset_id.as_deref(),
        Some(SELECTED_ASSET_ID)
    );
    assert_eq!(
        frozen.stage_input.selected_image_sha256.as_deref(),
        Some("sha-selected-v1")
    );

    let i2v_values =
        ShotBatchService::prepare_values_from_context(ShotStage::Video, &context, &i2v_recipe())
            .expect("I2V values should use the selected image from resolved context");
    assert_eq!(
        i2v_values.get("image"),
        Some(&GenerationInputValue::ImageAsset(
            AssetId::parse(SELECTED_ASSET_ID.to_owned()).unwrap()
        ))
    );

    let ref_context = context_with_ordered_refs(context);
    let ref_values = ShotBatchService::prepare_values_from_context(
        ShotStage::Video,
        &ref_context,
        &ref2va_recipe(),
    )
    .expect("REF2VA values should preserve resolved reference order");
    assert_eq!(
        ref_values.get("references"),
        Some(&GenerationInputValue::ImageAssets(vec![
            AssetId::parse("ast_ref_b".to_owned()).unwrap(),
            AssetId::parse("ast_ref_a".to_owned()).unwrap(),
        ]))
    );
}

#[tokio::test]
async fn runtime_non_ready_partial_and_101_limit_never_write_before_validation() {
    let harness = harness().await;
    let mixed = vec![READY_SHOT_ID.to_owned(), INCOMPLETE_SHOT_ID.to_owned()];
    let rejected = harness
        .preparation
        .admit(PROJECT_ID, &mixed, ShotStage::Image, false)
        .await
        .expect_err("non-partial admission must reject incomplete shots");
    assert!(rejected.to_string().contains("PREPARATION_NOT_READY"));
    assert_eq!(count(&harness.pool, "production_batches").await, 0);
    assert_eq!(count(&harness.pool, "production_batch_items").await, 0);
    assert_eq!(count(&harness.pool, "shot_generation_links").await, 0);
    assert_eq!(
        count(&harness.pool, "production_preparation_snapshots").await,
        0
    );

    let partial = harness
        .preparation
        .admit(PROJECT_ID, &mixed, ShotStage::Image, true)
        .await
        .expect("allow_partial should keep the ready subset");
    assert_eq!(partial.created_count, 1);
    assert_eq!(partial.skipped_incomplete, 1);
    assert_eq!(count(&harness.pool, "production_batches").await, 1);

    let too_many = (0..101)
        .map(|index| format!("shot_dev052_limit_{index:03}"))
        .collect::<Vec<_>>();
    let limit_error = harness
        .preparation
        .admit(PROJECT_ID, &too_many, ShotStage::Image, true)
        .await
        .expect_err("101-shot admission must fail before any write");
    assert!(limit_error.to_string().contains("100"));
    assert_eq!(count(&harness.pool, "production_batches").await, 1);
    assert_eq!(
        count(&harness.pool, "production_preparation_snapshots").await,
        1
    );
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn runtime_500_shot_plan_uses_one_bounded_preflight_path() {
    let harness = harness().await;
    let shot_ids = seed_bulk_shots(
        &harness.pool,
        &harness.workflow_version_id,
        &harness.recipe_id,
    )
    .await;
    harness.source_calls.store(0, Ordering::SeqCst);
    harness.comfy.reset();

    let plans = harness
        .preparation
        .plan_many(PROJECT_ID, &shot_ids, ShotStage::Image)
        .await
        .expect("500-shot planning should complete through batch resolver");
    assert_eq!(plans.len(), 500);
    assert_eq!(harness.source_calls.load(Ordering::SeqCst), 1);
    assert_eq!(harness.comfy.health_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        harness.comfy.object_info_calls.load(Ordering::SeqCst),
        2,
        "one Comfy preflight refresh plus one workspace capability check"
    );
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);
    assert_eq!(count(&harness.pool, "production_batches").await, 0);
    assert_eq!(
        count(&harness.pool, "production_preparation_snapshots").await,
        0
    );
}

#[tokio::test]
async fn runtime_500_shot_project_admits_exactly_100_ready_without_starting() {
    let harness = harness().await;
    let shot_ids = seed_bulk_shots(
        &harness.pool,
        &harness.workflow_version_id,
        &harness.recipe_id,
    )
    .await;
    let too_many = harness
        .preparation
        .admit(PROJECT_ID, &shot_ids[..101], ShotStage::Image, false)
        .await
        .expect_err("101 selected Shots must fail without chunking");
    assert!(too_many.to_string().contains("100"));
    assert_eq!(count(&harness.pool, "production_batches").await, 0);

    let admitted = harness
        .preparation
        .admit(PROJECT_ID, &shot_ids[..100], ShotStage::Image, false)
        .await
        .expect("100 ready Shots should prepare one batch");
    assert_eq!(admitted.created_count, 100);
    assert_eq!(count(&harness.pool, "production_batches").await, 1);
    assert_eq!(count(&harness.pool, "production_batch_items").await, 100);
    assert_eq!(count(&harness.pool, "tasks").await, 0);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn runtime_database_is_fresh_migrated_through_044() {
    let harness = harness().await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT MAX(version) FROM _sqlx_migrations")
            .fetch_one(&harness.pool)
            .await
            .unwrap(),
        migration_head::latest_migration_version()
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("PRAGMA foreign_keys")
            .fetch_one(&harness.pool)
            .await
            .unwrap(),
        1
    );
}

async fn count_distinct(pool: &SqlitePool, column: &str, table: &str) -> i64 {
    sqlx::query_scalar::<_, i64>(&format!("SELECT COUNT(DISTINCT {column}) FROM {table}"))
        .fetch_one(pool)
        .await
        .expect("distinct count should succeed")
}

#[tokio::test]
async fn transient_queue_failure_retries_through_existing_admission_and_stops_at_limit() {
    let harness = harness().await;
    harness
        .comfy
        .accept_all_submissions
        .store(true, Ordering::SeqCst);
    harness.comfy.transient_failures.store(2, Ordering::SeqCst);
    harness.queue.set_desktop_preferences_hook(
        Arc::new(
            ai_studio_lib::application::comfy_memory_service::ComfyMemoryService::new(
                harness.comfy.clone(),
                Arc::new(SqliteTaskRepository::new(harness.pool.clone())),
                harness.queue_repository.clone(),
            ),
        ),
        Arc::new(|| ai_studio_lib::application::ports::DesktopPreferences {
            transient_retry_limit: 1,
            ..Default::default()
        }),
    );
    let admission: Arc<
        dyn ai_studio_lib::application::production_queue_service::ProductionRetryAdmission,
    > = harness.admission.clone();
    harness
        .queue
        .set_retry_admission(Arc::downgrade(&admission));
    let mut request = direct_generation_batch_request(&harness, 1);
    request.continue_on_failure = false;
    let batch = harness
        .queue
        .create_direct_generation_batch(request)
        .await
        .unwrap();
    harness
        .admission
        .start(PROJECT_ID, batch.batch.id.as_str())
        .await
        .unwrap();
    let detail = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let detail = harness
                .queue
                .get(PROJECT_ID, batch.batch.id.as_str())
                .await
                .unwrap();
            if detail.items.len() == 2 && detail.items.iter().all(|i| i.status.is_terminal()) {
                break detail;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("one admitted retry must execute and settle without a manual resume");
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 2);
    assert_eq!(detail.batch.status, ProductionBatchStatus::Paused);
    assert_eq!(
        detail.items[1].retry_of_item_id.as_deref(),
        Some(detail.items[0].id.as_str())
    );
}

#[tokio::test]
async fn disabling_auto_retry_during_backoff_prevents_a_new_submission() {
    let harness = harness().await;
    harness
        .comfy
        .accept_all_submissions
        .store(true, Ordering::SeqCst);
    harness.comfy.transient_failures.store(2, Ordering::SeqCst);
    let limit = Arc::new(AtomicUsize::new(1));
    let configured = limit.clone();
    harness.queue.set_desktop_preferences_hook(
        Arc::new(
            ai_studio_lib::application::comfy_memory_service::ComfyMemoryService::new(
                harness.comfy.clone(),
                Arc::new(SqliteTaskRepository::new(harness.pool.clone())),
                harness.queue_repository.clone(),
            ),
        ),
        Arc::new(
            move || ai_studio_lib::application::ports::DesktopPreferences {
                transient_retry_limit: configured.load(Ordering::SeqCst) as u8,
                ..Default::default()
            },
        ),
    );
    let admission: Arc<
        dyn ai_studio_lib::application::production_queue_service::ProductionRetryAdmission,
    > = harness.admission.clone();
    harness
        .queue
        .set_retry_admission(Arc::downgrade(&admission));
    let mut request = direct_generation_batch_request(&harness, 1);
    request.continue_on_failure = false;
    let batch = harness
        .queue
        .create_direct_generation_batch(request)
        .await
        .unwrap();
    harness
        .admission
        .start(PROJECT_ID, batch.batch.id.as_str())
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let detail = harness
                .queue
                .get(PROJECT_ID, batch.batch.id.as_str())
                .await
                .unwrap();
            if detail.batch.status == ProductionBatchStatus::Paused
                && detail.items[0].status.is_terminal()
            {
                break;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    limit.store(0, Ordering::SeqCst);
    sleep(Duration::from_millis(3300)).await;
    let detail = harness
        .queue
        .get(PROJECT_ID, batch.batch.id.as_str())
        .await
        .unwrap();
    assert_eq!(detail.items.len(), 1);
    assert_eq!(harness.comfy.submit_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn cancelling_the_last_ready_item_completes_and_revokes_deferred_start() {
    let h = harness().await;
    let b = create_runtime_batch(&h, 1).await;
    h.queue.defer_start(PROJECT_ID, &b).await.unwrap();
    let d = h.queue.get(PROJECT_ID, &b).await.unwrap();
    let d = h
        .queue
        .cancel_item(PROJECT_ID, &b, d.items[0].id.as_str())
        .await
        .unwrap();
    assert_eq!(d.items[0].status, ProductionBatchItemStatus::Cancelled);
    assert!(h
        .queue
        .deferred_start_state(PROJECT_ID, &b)
        .await
        .unwrap()
        .is_none());
    assert_eq!(d.batch.status, ProductionBatchStatus::Completed);
}
#[tokio::test]
async fn restoring_a_batch_never_revives_the_old_waiting_intent() {
    let h = harness().await;
    let b = create_runtime_batch(&h, 1).await;
    h.queue.defer_start(PROJECT_ID, &b).await.unwrap();
    h.queue.archive(PROJECT_ID, &b).await.unwrap();
    assert!(!h.queue.has_deferred_starts().await.unwrap());
    h.queue.restore(PROJECT_ID, &b).await.unwrap();
    assert!(h
        .queue
        .deferred_start_state(PROJECT_ID, &b)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        h.queue.get(PROJECT_ID, &b).await.unwrap().batch.status,
        ProductionBatchStatus::Ready
    );
}

#[tokio::test]
async fn lost_submit_response_cannot_be_retried_when_remote_may_have_accepted() {
    let h = harness().await;
    h.comfy.lose_submit_response.store(true, Ordering::SeqCst);
    let d = h
        .queue
        .create_direct_generation(direct_generation_request(
            &h,
            "audit",
            Some("audit:submission"),
            None,
        ))
        .await
        .unwrap();
    let b = d.batch.id.as_str();
    h.admission.start(PROJECT_ID, b).await.unwrap();
    wait_for_dispatch_counts(&h, 1, 1).await;
    let failed = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let d = h.queue.get(PROJECT_ID, b).await.unwrap();
            if d.items[0].status == ProductionBatchItemStatus::Failed {
                break d;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let item = &failed.items[0];
    let task = SqliteTaskRepository::new(h.pool.clone())
        .find_by_id(&TaskId::parse(item.task_id.clone().unwrap()).unwrap())
        .await
        .unwrap()
        .unwrap();
    let plan = h.queue.partial_resume_plan(PROJECT_ID, b).await.unwrap();
    let result = h
        .queue
        .partial_resume(PROJECT_ID, b, &[item.id.as_str().to_owned()])
        .await;
    assert_eq!(task.error.unwrap().code, "SUBMISSION_STATE_UNCERTAIN");
    assert_eq!(
        item.error_code.as_deref(),
        Some("SUBMISSION_STATE_UNCERTAIN")
    );
    assert_eq!(plan.entries[0].eligibility, "REVIEW_REQUIRED");
    assert!(result.is_err());
    assert!(h
        .queue
        .retry_item(PROJECT_ID, b, item.id.as_str())
        .await
        .is_err());
    let history_retry = h
        .queue
        .create_direct_generation(direct_generation_request(
            &h,
            "retry from task history",
            Some("audit:history-retry"),
            Some(task.id.as_str()),
        ))
        .await;
    assert!(
        history_retry.is_err(),
        "direct history retry must also check the original task"
    );
    assert_eq!(count(&h.pool, "production_batches").await, 1);
    assert!(h.comfy.accepted_prompt_id.lock().unwrap().is_some());
    assert_eq!(h.comfy.submit_calls.load(Ordering::SeqCst), 1);

    // Previous releases stored the same failure as COMFY_OFFLINE.
    sqlx::query("UPDATE production_batch_items SET error_code = 'COMFY_OFFLINE' WHERE id = ?")
        .bind(item.id.as_str())
        .execute(&h.pool)
        .await
        .unwrap();
    let legacy = h.queue.partial_resume_plan(PROJECT_ID, b).await.unwrap();
    assert_eq!(legacy.entries[0].eligibility, "REVIEW_REQUIRED");
}

#[tokio::test]
async fn retrying_a_workflow_batch_item_preserves_frozen_execution_context() {
    let harness = harness().await;
    let mut request = direct_generation_batch_request(&harness, 1);
    for item in request.items.iter_mut() {
        item.execution_type = ExecutionType::WorkflowBatch;
        item.submission_idempotency_key = Some("workflow-execution-batch:test:0".into());
        item.execution_input_sources = Some(BTreeMap::from([(
            "prompt".to_owned(),
            ExecutionValueSource::UserInput,
        )]));
    }
    let d = harness
        .queue
        .create_direct_generation_batch(request)
        .await
        .unwrap();
    let b = d.batch.id.as_str();
    harness.queue.cancel_batch(PROJECT_ID, b).await.unwrap();
    let retry = harness
        .queue
        .requeue_item(PROJECT_ID, b, d.items[0].id.as_str())
        .await
        .unwrap();
    let key = "__ai_studio_direct_generation_context";
    let original = &retry.items[0].values_json[key];
    let mut copied = retry.items[1].values_json[key].clone();
    let child_key = format!("production-item:{}", retry.items[1].id.as_str());
    assert_eq!(copied["submissionIdempotencyKey"], child_key);
    copied["submissionIdempotencyKey"] = original["submissionIdempotencyKey"].clone();
    assert_eq!(&copied, original);
    let persisted: (String, String) = sqlx::query_as("SELECT submission_idempotency_key, execution_type FROM production_batch_items WHERE id = ?")
        .bind(retry.items[1].id.as_str()).fetch_one(&harness.pool).await.unwrap();
    assert_eq!(persisted, (child_key, "WORKFLOW_BATCH".to_owned()));
}
