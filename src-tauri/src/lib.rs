#[cfg(all(feature = "native-acceptance-delay", not(debug_assertions)))]
compile_error!("native acceptance latency is forbidden in release builds");
#[cfg(any(test, feature = "native-acceptance-delay"))]
#[cfg_attr(not(feature = "native-acceptance-delay"), allow(dead_code))]
mod native_acceptance {
    //! Read-only, bounded actual IPC response delay for owned debug Native acceptance.
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};
    static SEQUENCE: AtomicU64 = AtomicU64::new(1);

    fn allowed(command: &str, milliseconds: u64) -> bool {
        matches!(
            command,
            "product_creation_get"
                | "product_creation_workbench_get"
                | "product_creation_inputs_get"
                | "product_run_get"
                | "product_run_results_get"
        ) && (1..=12000).contains(&milliseconds)
    }
    pub(crate) struct Probe {
        command: &'static str,
        context: String,
        sequence: u64,
        start: Instant,
        delay: u64,
    }
    impl Probe {
        pub(crate) fn begin(command: &'static str, project: &str, context: &str) -> Option<Self> {
            let delay = std::env::var("AI_STUDIO_NATIVE_ACCEPTANCE_DELAY_MS")
                .ok()?
                .parse()
                .ok()?;
            // Opt-in is scoped to one exact project/context and an explicitly owned root.
            let root = std::env::var("AI_STUDIO_DATA_ROOT").ok()?;
            if !allowed(command, delay)
                || std::env::var("AI_STUDIO_NATIVE_ACCEPTANCE_OWNED_ROOT")
                    .ok()?
                    .as_str()
                    != root
                || std::env::var("AI_STUDIO_NATIVE_ACCEPTANCE_PROJECT")
                    .ok()?
                    .as_str()
                    != project
                || std::env::var("AI_STUDIO_NATIVE_ACCEPTANCE_CONTEXT")
                    .ok()?
                    .as_str()
                    != context
            {
                return None;
            }
            let probe = Self {
                command,
                context: context.to_owned(),
                sequence: SEQUENCE.fetch_add(1, Ordering::Relaxed),
                start: Instant::now(),
                delay,
            };
            probe.log("request_start");
            Some(probe)
        }
        fn log(&self, event: &str) {
            eprintln!(
                "native acceptance: {}",
                serde_json::json!({
                    "event": event, "command": self.command, "contextId": self.context,
                    "requestId": self.sequence, "elapsedMs": self.start.elapsed().as_millis(),
                    "utc": chrono::Utc::now().to_rfc3339(), "delayMs": self.delay
                })
            );
        }
        pub(crate) async fn finish(self) {
            self.log("real_read_complete");
            tokio::time::sleep(Duration::from_millis(self.delay)).await;
            self.log("response_release");
        }
    }
    #[cfg(test)]
    mod tests {
        #[test]
        fn only_read_only_getters_and_bounded_delay_are_accepted() {
            for name in [
                "product_creation_get",
                "product_creation_workbench_get",
                "product_creation_inputs_get",
                "product_run_get",
                "product_run_results_get",
            ] {
                assert!(super::allowed(name, 8000));
                assert!(!super::allowed(name, 0));
                assert!(!super::allowed(name, 12001));
            }
            for name in [
                "product_creation_generate",
                "product_run_start",
                "product_run_retry",
                "product_creation_inputs_save",
            ] {
                assert!(!super::allowed(name, 8000));
            }
        }
    }
}

mod app_state;
pub mod application;
mod commands;
pub mod compiler;
mod composition;
mod desktop_shell;
pub mod domain;
mod error;
pub mod infrastructure;
mod media_protocol_handler;

pub use application::ports::{
    AssetDeletionRepository, AssetRepository, AssetStore, AssetUsageRepository,
    AssetVideoPromptRepository, Clock, GenerationDefinitionRepository,
    GenerationSnapshotRepository, ModelRepository, ProductionQueueRepository,
    ProjectBackupRepository, ProjectRecord, ProjectRepository, ProjectWorkflowBindingRecord,
    ProjectWorkflowBindingRepository, ProvenanceLineageRepository, RecipeHistoryQueryRepository,
    RepositoryError, TaskOutputAssetMapping, TaskRepository, ToolRepository,
    WorkflowLibraryRepository, WorkflowRecipeRuntimeStateRepository, WorkflowRunRepository,
    WorkflowRuntimeRepository, WorkflowRuntimeStateRepository,
};
pub use error::{AppError, AppErrorCode};
pub use infrastructure::database::{
    initialize, SqliteArtifactRepository, SqliteAssetDeletionRepository, SqliteAssetRepository,
    SqliteAssetVideoPromptRepository, SqliteExternalProductionHandoffRepository,
    SqliteGenerationDefinitionRepository, SqliteGenerationSnapshotRepository,
    SqliteModelRepository, SqliteOrganizationRepository, SqlitePresetRepository,
    SqliteProductionQueueRepository, SqliteProjectBackupRepository, SqliteProjectRepository,
    SqliteProjectWorkflowBindingRepository, SqlitePromptLibraryRepository,
    SqliteProvenanceLineageRepository, SqliteTaskRepository, SqliteToolRepository,
    SqliteWorkflowLibraryRepository, SqliteWorkflowRunRepository,
};

use application::media_protocol::MediaProtocolService;
use infrastructure::database;
use infrastructure::filesystem::{resolve_data_root, AppDataDirs};
use std::sync::{Arc, Mutex};
use tauri::{Manager, WindowEvent};
use tauri_plugin_dialog::DialogExt;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if let Err(error) = run_application() {
        tracing::error!(code = error.code(), "application failed to start");
        eprintln!("AI Studio failed to start ({})", error.code());
        std::process::exit(1);
    }
}

fn show_startup_migration_recovery(
    app: &tauri::AppHandle,
    source: std::path::PathBuf,
    error: AppError,
) {
    use tauri_plugin_dialog::{MessageDialogButtons, MessageDialogKind, MessageDialogResult};

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    tracing::error!(
        error_code = error.code(),
        "AI Studio storage migration paused at startup"
    );
    let can_cancel = tauri::async_runtime::block_on(
        infrastructure::filesystem::can_cancel_pending_data_root_migration(&source),
    );
    let retry = "重新启动并重试";
    let cancel = "取消迁移并重启";
    let close = "退出";
    let advice = if can_cancel {
        "请修复目标磁盘后重试；也可取消，继续使用已核实的原库。"
    } else {
        "请重新连接目标磁盘或修复配置后重试。无法确认迁移未发布时，不会切回原库。"
    };
    let app_handle = app.clone();
    app.dialog()
        .message(format!("{}\n\n{advice}", error.message))
        .title("AI Studio 数据迁移恢复")
        .kind(MessageDialogKind::Warning)
        .buttons(if can_cancel {
            MessageDialogButtons::YesNoCancelCustom(retry.into(), cancel.into(), close.into())
        } else {
            MessageDialogButtons::OkCancelCustom(retry.into(), close.into())
        })
        .show_with_result(move |result| match result {
            MessageDialogResult::Custom(label) if label == retry => app_handle.request_restart(),
            MessageDialogResult::Custom(label) if can_cancel && label == cancel => {
                tauri::async_runtime::spawn(async move {
                    match infrastructure::filesystem::cancel_pending_data_root_migration(&source)
                        .await
                    {
                        Ok(()) => app_handle.request_restart(),
                        Err(error) => app_handle
                            .dialog()
                            .message(error.message)
                            .title("AI Studio 无法取消迁移")
                            .kind(MessageDialogKind::Error)
                            .show(move |_| app_handle.exit(1)),
                    }
                });
            }
            _ => app_handle.exit(1),
        });
}

fn run_application() -> Result<(), AppError> {
    let media_protocol_slot: Arc<Mutex<Option<Arc<MediaProtocolService>>>> =
        Arc::new(Mutex::new(None));
    let setup_media_protocol_slot = Arc::clone(&media_protocol_slot);
    let close_prompt_active = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let builder = tauri::Builder::default();
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        if app.try_state::<crate::app_state::AppState>().is_none() {
            return;
        }
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.show();
            let _ = window.unminimize();
            let _ = window.set_focus();
        }
    }));
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .register_asynchronous_uri_scheme_protocol(
            "aistudio-media",
            move |_context, request, responder| {
                media_protocol_handler::handle_media_protocol_request(
                    Arc::clone(&media_protocol_slot),
                    request,
                    responder,
                );
            },
        )
        .setup(move |app| {
            let result = (|| -> Result<(), AppError> {
                let default_data_root = app
                    .path()
                    .local_data_dir()
                    .map_err(|_| {
                        AppError::initialization("failed to resolve local data directory")
                    })?
                    .join("AIStudio")
                    .join("AIStudioData");
                let startup_root = resolve_data_root(default_data_root.clone())?;
                // An interrupted publication must be resolved before either database can be written.
                let data_root = match tauri::async_runtime::block_on(
                    infrastructure::filesystem::complete_pending_data_root_migration(
                        &startup_root.path,
                    ),
                ) {
                    Ok(path) => path,
                    Err(error) => {
                        show_startup_migration_recovery(app.handle(), startup_root.path, error);
                        return Ok(());
                    }
                };
                let allow_creation =
                    startup_root.allow_database_creation && data_root == startup_root.path;
                let logs_dir = data_root.join("logs");
                let logging_status = infrastructure::logging::initialize(Some(&logs_dir));
                desktop_shell::install_panic_hook(Some(logs_dir));
                tracing::info!("application starting");
                let data_dirs = AppDataDirs::initialize(data_root)?;
                tracing::info!("application data directory initialized");

                let database_pool = tauri::async_runtime::block_on(
                    database::pool::initialize_with_creation_policy(
                        &data_dirs.database,
                        allow_creation,
                    ),
                )?;
                app.manage(database_pool.clone());

                let runtime = composition::wiring::build_runtime(
                    app.handle().clone(),
                    database_pool,
                    data_dirs,
                    default_data_root,
                    logging_status,
                )?;
                if let Ok(mut slot) = setup_media_protocol_slot.lock() {
                    *slot = Some(runtime.media_protocol);
                }
                let settings_service = runtime.settings;
                let startup_repair_jobs = runtime.repair_jobs;
                let startup_production_queue = runtime.production_queue;
                let startup_start_admission = runtime.start_admission;
                app.manage(runtime.state);

                if let (Some(main_window), Some(saved_geometry)) = (
                    app.get_webview_window("main"),
                    settings_service.window_state(),
                ) {
                    desktop_shell::restore_window_geometry(&main_window, &saved_geometry);
                }

                tauri::async_runtime::spawn(async move {
                    // Recipe repairs publish new immutable recipe versions; they run
                    // in the background and never block application startup.
                    let outcomes = startup_repair_jobs.run_pending().await;
                    if !outcomes.is_empty() {
                        tracing::info!(jobs = outcomes.len(), "startup repair jobs finished");
                    }
                });

                tauri::async_runtime::spawn(async move {
                    match startup_production_queue
                        .ensure_startup_recovery(startup_start_admission)
                        .await
                    {
                        Ok(report) => tracing::info!(
                            examined = report.examined,
                            succeeded = report.succeeded,
                            failed = report.failed,
                            deferred = report.deferred,
                            unresolved = report.unresolved,
                            "startup task and queue recovery completed"
                        ),
                        Err(error) => tracing::warn!(
                            error_type = std::any::type_name_of_val(&error),
                            "startup recovery failed; deferred starts not resumed"
                        ),
                    }
                });

                Ok(())
            })();
            if let Err(error) = result {
                tracing::error!(error_code = error.code(), "AI Studio startup blocked");
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
                let app_handle = app.handle().clone();
                // Let the event loop pump the dialog; blocking here can hang setup.
                app.dialog()
                    .message(format!(
                        "AI Studio 启动失败\n\n{}\n\n错误代码：{}",
                        error.message,
                        error.code()
                    ))
                    .title("AI Studio")
                    .kind(tauri_plugin_dialog::MessageDialogKind::Error)
                    .show(move |_| app_handle.exit(1));
            }
            Ok(())
        })
        .on_window_event(move |window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                desktop_shell::handle_window_close_requested(
                    window.clone(),
                    Arc::clone(&close_prompt_active),
                );
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::product::product_project_overview,
            commands::product::product_project_integrity_page,
            commands::product::product_creation_get,
            commands::product::product_creation_workbench_get,
            commands::product::product_selected_videos_export,
            commands::product::product_asset_reveal,
            commands::product::product_run_result_review_reset,
            commands::product::product_creation_inputs_get,
            commands::product::product_creation_inputs_save,
            commands::product::product_creation_assets_import,
            commands::product::product_story_entity_images_import,
            commands::product::product_creation_readiness_get,
            commands::product::product_creation_generate,
            commands::product::product_creation_shot_create,
            commands::product::product_creation_board_commit,
            commands::product::product_creation_board_receipt,
            commands::product::product_creation_board_close_uncommitted,
            commands::product::product_creation_board_receipts,
            commands::product::product_creation_shot_update,
            commands::product::product_creation_shot_row_save,
            commands::product::product_creation_shot_delete,
            commands::product::product_creation_references_set,
            commands::product::product_creation_result_select,
            commands::product::product_creation_shots_configure,
            commands::product::product_generators_list,
            commands::product::product_generator_binding_set,
            commands::product::product_run_page,
            commands::product::product_run_activity_summary,
            commands::product::product_run_shot_states,
            commands::product::product_library_tags_list,
            commands::product::product_library_list,
            commands::product::product_library_get,
            commands::product::product_library_image_get,
            commands::product::product_library_thumbnail_get,
            commands::product::product_library_media_verify,
            commands::product::product_library_relations_get,
            commands::product::product_library_versions_get,
            commands::product::product_library_use_in_creation,
            commands::product::product_library_deletion_inspect,
            commands::product::product_library_delete,
            commands::product::product_library_resource_edit,
            commands::product::product_run_start,
            commands::product::product_run_pause,
            commands::product::product_run_cancel,
            commands::product::product_run_delete,
            commands::product::product_run_get,
            commands::product::product_run_results_get,
            commands::product::product_run_result_review,
            commands::product::product_run_retry,
            commands::ping,
            commands::get_app_status,
            commands::diagnostics::runtime_activity_status,
            commands::diagnostics::diagnostics_summary,
            commands::diagnostics::diagnostics_execution_health,
            commands::diagnostics::diagnostics_recent_failures,
            commands::diagnostics::diagnostics_task_timeline,
            commands::diagnostics::diagnostics_export,
            commands::repair_jobs::repair_jobs_status,
            commands::comfy::comfy_get_status,
            commands::comfy::comfy_refresh_capabilities,
            commands::comfy::comfy_get_settings,
            commands::comfy::comfy_test_connection,
            commands::comfy::comfy_save_endpoint,
            commands::comfy::comfy_free_memory,
            commands::preflight::comfy_preflight_current,
            commands::shot_readiness::shot_readiness_cached,
            commands::shot_readiness::shot_preflight,
            commands::shot_readiness::scene_readiness_cached,
            commands::shot_readiness::scene_preflight,
            commands::settings::comfy_environment_profiles_list,
            commands::settings::comfy_environment_profile_save,
            commands::settings::comfy_environment_profile_test,
            commands::settings::comfy_environment_profile_delete,
            commands::settings::comfy_environment_profile_apply,
            commands::settings::runtime_profiles_list,
            commands::settings::runtime_profiles_save,
            commands::settings::runtime_profiles_delete,
            commands::settings::production_queue_name_presets_list,
            commands::settings::production_queue_name_preset_save,
            commands::settings::production_queue_name_preset_delete,
            commands::settings::workspace_resume_get,
            commands::settings::workspace_resume_save,
            commands::settings::desktop_preferences_get,
            commands::settings::desktop_preferences_save,
            commands::settings::app_set_unsaved_draft,
            commands::settings::storage_summary_get,
            commands::settings::storage_data_root_pick_and_set,
            commands::settings::storage_data_root_cancel_migration,
            commands::settings::storage_data_root_reset,
            commands::settings::storage_open_directory,
            commands::settings::storage_wal_checkpoint,
            commands::settings::storage_cleanup_rejected_videos,
            commands::workflow_onboarding::workflow_onboarding_pick_api_workflow,
            commands::workflow_onboarding::workflow_onboarding_import_path,
            commands::workflow_onboarding::workflow_reuse_import,
            commands::workflow_onboarding::workflow_onboarding_auto_import_api_workflow,
            commands::workflow_onboarding::workflow_onboarding_auto_confirm,
            commands::workflow_onboarding::workflow_onboarding_regenerate_recipe,
            commands::workflow_onboarding::workflow_onboarding_get,
            commands::workflow_onboarding::workflow_onboarding_check_capability,
            commands::workflow_onboarding::workflow_onboarding_set_metadata,
            commands::workflow_onboarding::workflow_onboarding_set_input_mapping,
            commands::workflow_onboarding::workflow_onboarding_remove_input_mapping,
            commands::workflow_onboarding::workflow_onboarding_set_output_mapping,
            commands::workflow_onboarding::workflow_onboarding_validate,
            commands::workflow_onboarding::workflow_onboarding_publish,
            commands::workflow_onboarding::workflow_onboarding_discard,
            commands::workflow_onboarding::workflow_workspace_list,
            commands::workflow_registry::workflow_analyze_import,
            commands::workflow_registry::workflow_reanalyze_import,
            commands::workflow_registry::workflow_commit_import,
            commands::workflow_registry::workflow_list_registry,
            commands::workflow_registry::workflow_get_registry,
            commands::workflow_registry::workflow_get_saved_version_details,
            commands::workflow_registry::workflow_rename,
            commands::workflow_registry::workflow_set_current_version,
            commands::workflow_registry::workflow_promote_recipe,
            commands::workflow_registry::workflow_clear_recipe_promotion,
            commands::workflow_registry::workflow_archive_recipe,
            commands::workflow_registry::workflow_restore_recipe,
            commands::workflow_registry::workflow_remove,
            commands::workflow_registry::workflow_restore,
            commands::workflow_registry::workflow_inspect_purge,
            commands::workflow_registry::workflow_purge,
            commands::workflow_registry::workflow_rerecognize,
            commands::workflow_workspace::workflow_workspace_query,
            commands::recipe_history::workflow_recipe_history_get,
            commands::workflow_lifecycle::workflow_runtime_workspace_list,
            commands::workflow_lifecycle::workflow_runtime_workspace_refresh,
            commands::workflow_lifecycle::workflow_runtime_diagnostics,
            commands::workflow_lifecycle::workflow_repair_builtin_package,
            commands::workflow_lifecycle::workflow_set_enabled,
            commands::workflow_lifecycle::workflow_recheck_capability,
            commands::workflow_lifecycle::workflow_recheck_all_capabilities,
            commands::workflow_lifecycle::workflow_duplicate_recipe,
            commands::workflow_lifecycle::workflow_compare_versions,
            commands::workflow_lifecycle::workflow_export_package,
            commands::workflow_lifecycle::workflow_export_recipe_package,
            commands::workflow_lifecycle::workflow_install_package,
            commands::workflow_lifecycle::workflow_recheck_installed_package,
            commands::workflow_lifecycle::workflow_import_package_backup,
            commands::workflow_lifecycle::workflow_clean_staging,
            commands::workflow_lifecycle::workflow_inspect_deletion,
            commands::workflow_lifecycle::workflow_delete_version,
            commands::workflow_lifecycle::workflow_version_delete,
            commands::workflow_lifecycle::workflow_delete_workflow,
            commands::workflow_lifecycle::workflow_restore_version,
            commands::catalog::generation_catalog_list,
            commands::generation::generation_create,
            commands::generation::workflow_execution_preflight,
            commands::generation::workflow_execution_create,
            commands::generation::workflow_execution_create_batch,
            commands::generation::generation_create_batch,
            commands::folder_batch_import::folder_batch_import_pick,
            commands::folder_batch_import::folder_batch_import_pick_path,
            commands::folder_batch_import::folder_batch_import_rescan,
            commands::folder_batch_import::folder_batch_import_discard,
            commands::folder_batch_import::folder_batch_import_commit,
            commands::folder_batch_import::folder_batch_import_acknowledge,
            commands::folder_batch_import::folder_batch_import_unfinished,
            commands::production_queue::production_queue_create,
            commands::production_queue::production_queue_list,
            commands::production_queue::production_queue_overview,
            commands::production_queue::production_queue_admission_status,
            commands::production_queue::production_queue_get,
            commands::production_queue::production_queue_execution_summary_for_task,
            commands::production_queue::production_queue_start,
            commands::production_queue::production_queue_pause,
            commands::production_queue::production_queue_cancel_pending,
            commands::production_queue::production_queue_archive,
            commands::production_queue::production_queue_restore,
            commands::production_queue::production_queue_delete,
            commands::production_queue::production_queue_cancel_item,
            commands::production_queue::production_queue_cancel_batch,
            commands::production_queue::production_queue_delete_item,
            commands::production_queue::production_queue_discard,
            commands::production_queue::production_queue_skip_item,
            commands::production_queue::production_queue_requeue_item,
            commands::production_queue::production_queue_requeue_item_by_item,
            commands::production_queue::production_queue_partial_resume_plan,
            commands::production_queue::production_queue_partial_resume,
            commands::artifact::production_batch_artifacts_get,
            commands::artifact::artifact_review_queue_get,
            commands::artifact::artifact_open,
            commands::artifact::artifact_reveal,
            commands::artifact::artifact_review_submit,
            commands::artifact::artifact_review_reset,
            commands::production_audit::production_audit_summary,
            commands::production_audit::production_audit_recent_activity,
            commands::production_audit::production_audit_lineage,
            commands::production_audit::production_audit_integrity,
            commands::production_audit::production_audit_snapshot_detail,
            commands::production_batch_runbook::production_batch_runbook,
            commands::project::project_list,
            commands::project::project_create,
            commands::project::project_update,
            commands::project::project_workflow_config_get,
            commands::project::project_workflow_binding_upsert,
            commands::project::project_workflow_binding_remove,
            commands::project::project_backup_export,
            commands::project::project_backup_inspect,
            commands::project::project_backup_restore,
            commands::project::project_manifest_export,
            commands::provenance_lineage::generation_tool_usage_create,
            commands::provenance_lineage::generation_tool_usage_list,
            commands::provenance_lineage::generation_asset_version_link_create,
            commands::provenance_lineage::generation_asset_version_link_list,
            commands::product::product_story_entity_list,
            commands::product::product_story_entity_get,
            commands::product::product_story_entity_create,
            commands::product::product_story_entity_update,
            commands::product::product_story_entity_delete,
            commands::product::product_story_entity_list_for_shot,
            commands::product::product_story_entity_bind_shot,
            commands::product::product_story_entity_composition_usage_get,
            commands::product::product_story_entity_composition_usage_set,
            commands::product::product_shot_prompt_sections_get,
            commands::product::product_shot_prompt_sections_set,
            commands::consistency_assets::asset_usage_get,
            commands::external_production_handoff::external_production_handoff_preview,
            commands::external_production_handoff::external_production_handoff_confirm,
            commands::external_production_handoff::external_production_handoff_list,
            commands::external_production_handoff::external_production_handoff_mappings,
            commands::shot::shot_list,
            commands::shot::shot_get,
            commands::shot::shot_create,
            commands::shot::shot_update,
            commands::shot::shot_delete,
            commands::shot::shot_reorder,
            commands::product::bulk_assign_shot_prompt,
            commands::shot::shot_stage_config_set,
            commands::shot::shot_references_replace,
            commands::shot::shot_video_inputs_get,
            commands::shot::shot_video_inputs_save,
            commands::shot::shot_video_inputs_assets,
            commands::shot::shot_result_select,
            commands::shot::shot_generate,
            commands::scene_production::scene_production_plan,
            commands::scene_production::scene_production_prepare,
            commands::scene_production::scene_production_readiness_summary,
            commands::episode_production::episode_production_plan,
            commands::episode_production::episode_production_prepare,
            commands::episode_production::episode_production_readiness_summary,
            commands::series_production::series_production_plan,
            commands::series_production::series_production_prepare,
            commands::series_production::series_production_readiness_summary,
            commands::production_preparation::scene_production_preflight,
            commands::production_preparation::scene_production_admit,
            commands::production_preparation::shot_production_plan_detail,
            commands::production_preparation::project_production_preflight,
            commands::production_preparation::project_production_admit,
            commands::organization::project_template_list,
            commands::organization::project_template_create,
            commands::organization::project_template_update,
            commands::organization::project_template_delete,
            commands::organization::project_template_create_project,
            commands::task::task_get,
            commands::task::task_list_recent,
            commands::task::task_cancel,
            commands::task::task_delete_record,
            commands::task::task_reconcile_active,
            commands::task::task_startup_recovery_status,
            commands::task::task_history_page,
            commands::task::task_get_detail,
            commands::task::task_get_reusable_draft,
            commands::asset::asset_list_by_task,
            commands::asset::asset_list_recent,
            commands::asset::asset_pick_and_import_image,
            commands::asset::asset_pick_and_import_source_assets,
            commands::asset::asset_pick_and_import_source_folder,
            commands::asset::asset_pick_and_import_video,
            commands::asset::asset_pick_and_import_audio,
            commands::asset::asset_read_image,
            commands::asset::asset_read_thumbnail,
            commands::asset::asset_library_page,
            commands::asset::asset_get,
            commands::asset::asset_versions_list,
            commands::asset::asset_relations_list,
            commands::asset::inspect_asset_deletion,
            commands::asset::delete_assets,
            commands::asset::asset_video_prompt_get,
            commands::asset::asset_video_prompt_list,
            commands::asset::asset_video_prompt_set,
            commands::organization::asset_tag_list,
            commands::organization::asset_tag_create,
            commands::organization::asset_tag_rename,
            commands::organization::asset_tag_delete,
            commands::organization::asset_tag_assign,
            commands::organization::asset_tag_remove,
            commands::organization::asset_set_favorite,
            commands::organization::asset_bulk_set_favorite,
            commands::organization::asset_bulk_add_tag,
            commands::organization::asset_bulk_remove_tag,
        ])
        .run(tauri::generate_context!())
        .map_err(|_| AppError::initialization("Tauri runtime failed"))
}
