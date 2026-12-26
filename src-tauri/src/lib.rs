pub mod commands;
mod config;
#[cfg(windows)]
mod disks;
pub mod models;
pub mod providers;
pub mod state;
pub mod tray;
pub mod watcher;

pub mod governor;

use state::SharedState;
use tauri::{Manager, RunEvent};

/// Built and verified on Linux by agents/linux-agent/verify.py before the host build.
const COLLECTOR_BINARY: &[u8] = include_bytes!("../../agents/linux-agent/bin/wslplane-collector");
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let shared_state = SharedState::new();

    let app = tauri::Builder::default()
        .manage(shared_state.clone())
        .setup(move |app| {
            tray::init_tray(app.handle())?;
            watcher::spawn_watcher(app.handle().clone(), shared_state.clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            config::read_config,
            config::save_config,
            commands::get_telemetry_state,
            #[cfg(windows)]
            disks::inspect_vhdx,
            commands::kill_process,
            commands::renice_process,
            governor::get_governor,
            governor::set_governor,
            commands::drop_caches,
            providers::wslc::list_container_sessions,
            providers::wslc::get_container_snapshot,
            providers::wslc::container_action,
        ])
        .build(tauri::generate_context!())
        .expect("error while building WSLPlane application");

    app.run(|app_handle, event| match event {
        // Destroy-window-on-close: when the main WebviewWindow closes, allow it
        // to be destroyed to free WebView2 RAM, while keeping the tray daemon alive.
        RunEvent::ExitRequested { api, .. } => {
            let state = app_handle.state::<SharedState>();
            if !state.is_exit_allowed() {
                api.prevent_exit();
            }
        }
        RunEvent::Exit => {
            let state = app_handle.state::<SharedState>().inner().clone();
            tauri::async_runtime::block_on(async move {
                state.stop_all_collectors().await;
            });
        }
        _ => {}
    });
}
