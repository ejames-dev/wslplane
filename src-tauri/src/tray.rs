use crate::commands;
use crate::models::{HostMetrics, ProviderErrorPayload, EVENT_PROVIDER_ERROR};
use crate::state::SharedState;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewWindowBuilder};

pub const TRAY_ID: &str = "wslplane-tray";
const MENU_OPEN: &str = "open";
const MENU_DROP_1: &str = "drop_cache_1";
const MENU_DROP_3: &str = "drop_cache_3";
const MENU_QUIT: &str = "quit";

pub fn format_kb_gb(kb: u64) -> String {
    let gb = kb as f64 / (1024.0 * 1024.0);
    format!("{gb:.2} GB")
}

pub fn format_tray_tooltip(metrics: &HostMetrics) -> String {
    if !metrics.wsl_running {
        return format!(
            "WSLPlane — WSL idle (0.00 GB) | Host Free: {}",
            format_kb_gb(metrics.host_available_kb)
        );
    }

    let vm_label = metrics.vmmem_name.as_deref().unwrap_or("vmmemWSL");
    if metrics.unreturned_balloon_kb > 0 {
        format!(
            "WSLPlane — {}: {} | Balloon: {} | Host Free: {}",
            vm_label,
            format_kb_gb(metrics.vmmem_working_set_kb),
            format_kb_gb(metrics.unreturned_balloon_kb),
            format_kb_gb(metrics.host_available_kb),
        )
    } else {
        format!(
            "WSLPlane — {}: {} | Host Free: {}",
            vm_label,
            format_kb_gb(metrics.vmmem_working_set_kb),
            format_kb_gb(metrics.host_available_kb),
        )
    }
}

pub fn show_or_recreate_main_window(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }

    if let Some(window_cfg) = app.config().app.windows.first() {
        let window = WebviewWindowBuilder::from_config(app, window_cfg)?.build()?;
        let _ = window.show();
        let _ = window.set_focus();
    }
    Ok(())
}

pub fn update_tray_status(app: &AppHandle, metrics: &HostMetrics) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(format_tray_tooltip(metrics)));
    }
}

pub fn init_tray(app: &AppHandle) -> tauri::Result<()> {
    let open_item = MenuItem::with_id(app, MENU_OPEN, "Open WSLPlane", true, None::<&str>)?;
    let drop_1_item =
        MenuItem::with_id(app, MENU_DROP_1, "Drop Page Cache (1)", true, None::<&str>)?;
    let drop_3_item =
        MenuItem::with_id(app, MENU_DROP_3, "Drop All Caches (3)", true, None::<&str>)?;
    let sep_1 = PredefinedMenuItem::separator(app)?;
    let sep_2 = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, MENU_QUIT, "Quit WSLPlane", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &open_item,
            &sep_1,
            &drop_1_item,
            &drop_3_item,
            &sep_2,
            &quit_item,
        ],
    )?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip("WSLPlane — WSL idle (0.00 GB)")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_OPEN => {
                let _ = show_or_recreate_main_window(app);
            }
            MENU_DROP_1 => trigger_tray_drop_cache(app.clone(), 1),
            MENU_DROP_3 => trigger_tray_drop_cache(app.clone(), 3),
            MENU_QUIT => {
                let app_handle = app.clone();
                let state = app.state::<SharedState>().inner().clone();
                state.allow_exit();
                tauri::async_runtime::spawn(async move {
                    state.stop_all_collectors().await;
                    app_handle.exit(0);
                });
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = show_or_recreate_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app)?;
    Ok(())
}

fn trigger_tray_drop_cache(app: AppHandle, level: u8) {
    let state = app.state::<SharedState>().inner().clone();
    tauri::async_runtime::spawn(async move {
        let target_distro = {
            let guard = state.inner.read().await;
            if !guard.host.wsl_running {
                None
            } else {
                guard.host.running_distros.first().cloned()
            }
        };

        if let Some(distro) = target_distro {
            if let Err(err) = commands::execute_drop_caches(&distro, level).await {
                let _ = app.emit(
                    EVENT_PROVIDER_ERROR,
                    ProviderErrorPayload {
                        source: "tray".into(),
                        message: err.to_string(),
                    },
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_idle_and_active_tray_tooltips() {
        let idle = HostMetrics {
            wsl_running: false,
            host_available_kb: 16 * 1024 * 1024,
            ..Default::default()
        };
        assert_eq!(
            format_tray_tooltip(&idle),
            "WSLPlane — WSL idle (0.00 GB) | Host Free: 16.00 GB"
        );

        let active = HostMetrics {
            wsl_running: true,
            vmmem_name: Some("vmmemWSL".into()),
            vmmem_working_set_kb: 4 * 1024 * 1024,
            unreturned_balloon_kb: 1024 * 1024,
            host_available_kb: 12 * 1024 * 1024,
            ..Default::default()
        };
        assert_eq!(
            format_tray_tooltip(&active),
            "WSLPlane — vmmemWSL: 4.00 GB | Balloon: 1.00 GB | Host Free: 12.00 GB"
        );
    }
}
