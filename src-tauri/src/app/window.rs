use crate::renderer::{RendererManager, RendererManagerHandle};
use tauri::{LogicalSize, Manager, WebviewWindow, WindowEvent, Wry};
use tauri_plugin_window_state::AppHandleExt;
use tokio::sync::watch;

const FIRST_LAUNCH_MONITOR_SCALE: f64 = 0.88;

/// AppKit needs the resize callback to return before it can lay out the web view.
/// Keep only the latest physical size while an earlier GPU frame is finishing.
pub(crate) fn follow_window_size(window: &WebviewWindow<Wry>, renderer: RendererManagerHandle) {
    let (sender, mut sizes) = watch::channel(tauri::PhysicalSize::new(0, 0));
    window.on_window_event(move |event| {
        if let WindowEvent::Resized(size) = event {
            sender.send_replace(*size);
        }
    });

    tauri::async_runtime::spawn(async move {
        while sizes.changed().await.is_ok() {
            let renderer = renderer.clone();
            let latest = sizes.clone();
            let resize = tauri::async_runtime::spawn_blocking(move || {
                // Read after acquiring the renderer, since a photo load may hold it.
                match RendererManager::lock(&renderer) {
                    Ok(mut manager) => {
                        let size = *latest.borrow();
                        manager.resize_surface(size.width, size.height);
                    }
                    Err(error) => log::warn!("{error}"),
                }
            });
            if let Err(error) = resize.await {
                log::warn!("Window resize worker stopped: {error}");
                return;
            }
        }
    });
}

/// Applies first-launch geometry when no persisted state exists, then shows the window.
pub(crate) fn show_main_window(window: &WebviewWindow<Wry>) -> tauri::Result<()> {
    match has_saved_window_state(window) {
        Ok(false) => match apply_first_launch_geometry(window) {
            Ok(()) => {}
            Err(error) => log::warn!("Failed to apply first-launch window geometry: {error}"),
        },
        Ok(true) => {}
        Err(error) => log::warn!("Failed to inspect persisted window state: {error}"),
    }

    #[cfg(target_os = "macos")]
    if let Err(error) = super::material::install(window) {
        log::warn!("Unable to apply the window material: {error}");
    }
    window.show()
}

fn has_saved_window_state(window: &WebviewWindow<Wry>) -> tauri::Result<bool> {
    let app = window.app_handle();

    let app_config_dir = match app.path().app_config_dir() {
        Ok(app_config_dir) => app_config_dir,
        Err(error) => return Err(error),
    };

    let state_path = app_config_dir.join(app.filename());

    Ok(state_path.is_file())
}

fn apply_first_launch_geometry(window: &WebviewWindow<Wry>) -> tauri::Result<()> {
    let current_monitor = match window.current_monitor() {
        Ok(current_monitor) => current_monitor,
        Err(error) => return Err(error),
    };

    let monitor = match current_monitor {
        Some(monitor) => Some(monitor),
        None => match window.primary_monitor() {
            Ok(primary_monitor) => primary_monitor,
            Err(error) => return Err(error),
        },
    };

    if let Some(monitor) = monitor {
        let monitor_size = monitor.size().to_logical::<f64>(monitor.scale_factor());
        let width = (monitor_size.width * FIRST_LAUNCH_MONITOR_SCALE).round();
        let height = (monitor_size.height * FIRST_LAUNCH_MONITOR_SCALE).round();

        match window.set_size(LogicalSize::new(width, height)) {
            Ok(()) => {}
            Err(error) => return Err(error),
        }
    }

    window.center()
}
