use crate::{
    app_state::AppState,
    application::{ports::WindowGeometry, settings_service::SettingsService},
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tauri::Manager;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

pub(crate) fn install_panic_hook(logs_dir: Option<PathBuf>) {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_owned()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "unexpected internal panic".to_owned()
        };
        let location = info
            .location()
            .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()))
            .unwrap_or_else(|| "unknown".to_owned());
        tracing::error!(location = %location, panic_message = %message, "unhandled panic");
        if let Some(dir) = logs_dir.as_deref() {
            let _ = std::fs::create_dir_all(dir);
            let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ");
            let crash_file = dir.join(format!("crash-{stamp}.log"));
            let report = format!(
                "AI Studio Crash Report\nUTC: {}\nLocation: {location}\nMessage: {message}\n",
                chrono::Utc::now().to_rfc3339()
            );
            let _ = std::fs::write(&crash_file, report);
        }
        default_hook(info);
    }));
}

pub(crate) fn capture_window_geometry(
    window: &tauri::Window,
    previous: Option<&WindowGeometry>,
) -> Option<WindowGeometry> {
    if window.is_minimized().unwrap_or(false) {
        return None;
    }
    let maximized = window.is_maximized().unwrap_or(false);
    if maximized {
        return Some(WindowGeometry {
            x: previous.map(|g| g.x).unwrap_or(100),
            y: previous.map(|g| g.y).unwrap_or(80),
            width: previous.map(|g| g.width).unwrap_or(1280),
            height: previous.map(|g| g.height).unwrap_or(800),
            maximized: true,
        });
    }
    let size = window.inner_size().ok()?;
    let position = window.outer_position().ok()?;
    if size.width < 800 || size.height < 500 {
        return None;
    }
    Some(WindowGeometry {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
        maximized: false,
    })
}

pub(crate) fn restore_window_geometry(window: &tauri::WebviewWindow, saved: &WindowGeometry) {
    let width = saved.width.clamp(1000, 7680);
    let height = saved.height.clamp(700, 4320);
    let _ = window.set_size(tauri::PhysicalSize::new(width, height));
    let visible_on_monitor = window
        .available_monitors()
        .ok()
        .map(|monitors| {
            monitors.iter().any(|monitor| {
                let pos = monitor.position();
                let sz = monitor.size();
                let right = pos.x.saturating_add(sz.width as i32);
                let bottom = pos.y.saturating_add(sz.height as i32);
                saved.x >= pos.x.saturating_sub(80)
                    && saved.x < right.saturating_sub(120)
                    && saved.y >= pos.y.saturating_sub(40)
                    && saved.y < bottom.saturating_sub(120)
            })
        })
        .unwrap_or(false);
    if visible_on_monitor {
        let _ = window.set_position(tauri::PhysicalPosition::new(saved.x, saved.y));
    }
    if saved.maximized {
        let _ = window.maximize();
    }
}

pub(crate) fn handle_window_close_requested(
    window: tauri::Window,
    close_prompt_active: Arc<AtomicBool>,
) {
    if close_prompt_active
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let close_prompt_guard = Arc::clone(&close_prompt_active);
    let app_handle = window.app_handle().clone();
    let state_handles = app_handle.try_state::<AppState>().map(|state| {
        (
            Arc::clone(&state.system.diagnostics),
            Arc::clone(&state.system.settings),
            state.system.unsaved_draft.load(Ordering::SeqCst),
        )
    });
    let previous_geometry = state_handles
        .as_ref()
        .and_then(|(_, settings, _)| settings.window_state());
    let snapshot_geometry = capture_window_geometry(&window, previous_geometry.as_ref());

    tauri::async_runtime::spawn(async move {
        let (diagnostics_service, settings_service, has_unsaved_draft) = match state_handles {
            Some((diag, settings, dirty)) => (Some(diag), Some(settings), dirty),
            None => (None, None, false),
        };
        let persist_and_close =
            move |win: tauri::Window,
                  settings: Option<Arc<SettingsService>>,
                  geom: Option<WindowGeometry>| {
                tauri::async_runtime::spawn(async move {
                    if let (Some(settings), Some(geom)) = (settings, geom) {
                        let _ = settings.save_window_state(geom).await;
                    }
                    let _ = win.destroy();
                });
            };

        let activity = match diagnostics_service {
            Some(service) => tokio::time::timeout(
                std::time::Duration::from_secs(2),
                service.runtime_activity_status(),
            )
            .await
            .ok()
            .and_then(Result::ok),
            None => None,
        };

        let Some(activity) = activity else {
            let settings_clone = settings_service.clone();
            let geom_clone = snapshot_geometry.clone();
            let guard_clone = Arc::clone(&close_prompt_guard);
            app_handle
                .dialog()
                .message("暂时无法确认任务状态。为保护正在运行的任务，是否仍要退出？")
                .title("安全退出")
                .buttons(MessageDialogButtons::OkCancelCustom(
                    "退出应用".to_owned(),
                    "继续运行".to_owned(),
                ))
                .parent(&window)
                .show(move |confirmed| {
                    if confirmed {
                        tracing::info!("safe exit confirmed");
                        persist_and_close(window, settings_clone, geom_clone);
                    } else {
                        guard_clone.store(false, Ordering::SeqCst);
                        tracing::info!("safe exit cancelled");
                    }
                });
            return;
        };

        if activity.active_task_count == 0 && !activity.production_busy {
            if !has_unsaved_draft {
                persist_and_close(window, settings_service, snapshot_geometry);
                return;
            }
            let settings_clone = settings_service.clone();
            let geom_clone = snapshot_geometry.clone();
            let guard_clone = Arc::clone(&close_prompt_guard);
            app_handle
                .dialog()
                .message("当前有尚未保存的编辑内容。退出会丢弃这些修改，是否仍要退出？")
                .title("确认退出")
                .buttons(MessageDialogButtons::OkCancelCustom(
                    "放弃并退出".to_owned(),
                    "返回保存".to_owned(),
                ))
                .parent(&window)
                .show(move |confirmed| {
                    if confirmed {
                        persist_and_close(window, settings_clone, geom_clone);
                    } else {
                        guard_clone.store(false, Ordering::SeqCst);
                    }
                });
            return;
        }

        let settings_clone = settings_service.clone();
        let geom_clone = snapshot_geometry.clone();
        let guard_clone = Arc::clone(&close_prompt_guard);
        app_handle
            .dialog()
            .message(
                "当前仍有生成任务或生产队列正在运行。\n\n退出不会取消任务，但关闭期间将无法显示实时进度；尚未保存的输入将被丢弃。",
            )
            .title("安全退出")
            .buttons(MessageDialogButtons::OkCancelCustom(
                "退出应用".to_owned(),
                "继续运行".to_owned(),
            ))
            .parent(&window)
            .show(move |confirmed| {
                if confirmed {
                    tracing::info!("safe exit confirmed");
                    persist_and_close(window, settings_clone, geom_clone);
                } else {
                    guard_clone.store(false, Ordering::SeqCst);
                    tracing::info!("safe exit cancelled");
                }
            });
    });
}
