use crate::models::{
    DistroStoppedPayload, HostMetrics, ProviderErrorPayload, EVENT_DISTRO_SNAPSHOT,
    EVENT_DISTRO_STOPPED, EVENT_HOST_METRICS, EVENT_PROVIDER_ERROR,
};
use crate::providers::wsl_distro::WslDistroProvider;
use crate::providers::{decode_wsl_list_output, wsl_command, ProviderEvent, WorkloadProvider};
use crate::state::SharedState;
use crate::tray;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
use tauri::{AppHandle, Emitter};
use tokio::sync::mpsc;

const WATCHER_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Returns true for Windows WSL2 virtual machine host process names.
pub fn is_vmmem_process(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "vmmemwsl" | "vmmemwsl.exe" | "vmmem" | "vmmem.exe"
    )
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

struct VmmemSample {
    pid: u32,
    name: String,
    working_set_kb: u64,
}

fn sample_windows_host(sys: &mut System) -> (u64, u64, Option<VmmemSample>) {
    sys.refresh_memory();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );

    let total_kb = sys.total_memory() / 1024;
    let available_kb = sys.available_memory() / 1024;

    let mut vmmem: Option<VmmemSample> = None;
    for (pid, process) in sys.processes() {
        let name = process.name().to_string_lossy();
        if is_vmmem_process(&name) {
            let mem_kb = process.memory() / 1024;
            match &mut vmmem {
                Some(existing) => {
                    existing.working_set_kb = existing.working_set_kb.saturating_add(mem_kb);
                }
                None => {
                    vmmem = Some(VmmemSample {
                        pid: pid.as_u32(),
                        name: name.into_owned(),
                        working_set_kb: mem_kb,
                    });
                }
            }
        }
    }

    (total_kb, available_kb, vmmem)
}

/// Lists running WSL2 distros. MUST ONLY be called when `vmmemWSL` is already
/// confirmed running so a stopped VM is never awakened.
async fn list_running_distros() -> Result<Vec<String>, String> {
    let output = wsl_command()
        .args(["--list", "--running", "--quiet"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| format!("Failed to query running WSL distros: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("wsl.exe --list --running exited with {}", output.status)
        } else {
            stderr
        });
    }

    Ok(decode_wsl_list_output(&output.stdout))
}

pub fn spawn_watcher(app: AppHandle, state: SharedState) {
    let provider: Arc<dyn WorkloadProvider> = Arc::new(WslDistroProvider::new(state.clone()));
    let (tx, rx) = mpsc::unbounded_channel::<ProviderEvent>();

    // Consumer task: merges provider events into AppState and emits Tauri events.
    let consumer_app = app.clone();
    let consumer_state = state.clone();
    tauri::async_runtime::spawn(async move {
        consume_provider_events(consumer_app, consumer_state, rx).await;
    });

    // Passive host poll loop.
    tauri::async_runtime::spawn(async move {
        let mut sys = System::new();
        let mut ticker = tokio::time::interval(WATCHER_POLL_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            ticker.tick().await;

            let (host_total_kb, host_available_kb, vmmem) = sample_windows_host(&mut sys);
            let sampled_at = now_ms();
            let host_used_kb = host_total_kb.saturating_sub(host_available_kb);

            let (wsl_running, vmmem_pid, vmmem_name, vmmem_working_set_kb, running_distros) =
                match vmmem {
                    Some(sample) => {
                        let distros = match list_running_distros().await {
                            Ok(list) => list,
                            Err(message) => {
                                let _ = tx.send(ProviderEvent::Error {
                                    source: "watcher".into(),
                                    message,
                                });
                                Vec::new()
                            }
                        };
                        provider.sync_targets(&distros, tx.clone()).await;
                        (
                            true,
                            Some(sample.pid),
                            Some(sample.name),
                            sample.working_set_kb,
                            distros,
                        )
                    }
                    None => {
                        // Passive guarantee: never invoke wsl.exe when vmmemWSL is absent.
                        provider.stop_all().await;
                        (false, None, None, 0, Vec::new())
                    }
                };

            let updated_host = {
                let mut guard = state.inner.write().await;
                if !wsl_running {
                    guard.distros.clear();
                    guard.vm = None;
                }
                let linux_held_kb = if wsl_running {
                    guard.vm.as_ref().map(|vm| vm.linux_held_kb())
                } else {
                    None
                };

                let mut metrics = HostMetrics {
                    ts_ms: sampled_at,
                    host_total_kb,
                    host_available_kb,
                    host_used_kb,
                    wsl_running,
                    vmmem_pid,
                    vmmem_name,
                    vmmem_working_set_kb,
                    linux_held_kb,
                    unreturned_balloon_kb: 0,
                    running_distros,
                };
                metrics.recompute_balloon(linux_held_kb);
                guard
                    .governor
                    .observe_host(&metrics, std::time::Instant::now(), now_ms());
                guard.host = metrics.clone();
                metrics
            };

            let _ = app.emit(EVENT_HOST_METRICS, &updated_host);
            tray::update_tray_status(&app, &updated_host);
        }
    });
}

async fn consume_provider_events(
    app: AppHandle,
    state: SharedState,
    mut rx: mpsc::UnboundedReceiver<ProviderEvent>,
) {
    while let Some(event) = rx.recv().await {
        match event {
            ProviderEvent::DistroSnapshot(snapshot) => {
                let snapshot = *snapshot;
                let updated_host = {
                    let mut guard = state.inner.write().await;
                    if let Some(ref vm) = snapshot.vm {
                        guard.vm = Some(vm.clone());
                        let held = vm.linux_held_kb();
                        guard.host.recompute_balloon(Some(held));
                    }
                    guard
                        .distros
                        .insert(snapshot.distro.clone(), snapshot.clone());
                    guard.last_error = None;
                    guard.host.clone()
                };

                let _ = app.emit(EVENT_DISTRO_SNAPSHOT, &snapshot);
                let _ = app.emit(EVENT_HOST_METRICS, &updated_host);
                tray::update_tray_status(&app, &updated_host);
            }
            ProviderEvent::DistroStopped { distro } => {
                {
                    let mut guard = state.inner.write().await;
                    guard.distros.remove(&distro);
                    if guard.distros.is_empty() {
                        guard.vm = None;
                        guard.host.recompute_balloon(None);
                    }
                }
                let _ = app.emit(EVENT_DISTRO_STOPPED, DistroStoppedPayload { distro });
            }
            ProviderEvent::Error { source, message } => {
                {
                    let mut guard = state.inner.write().await;
                    guard.last_error = Some(format!("{source}: {message}"));
                }
                let _ = app.emit(
                    EVENT_PROVIDER_ERROR,
                    ProviderErrorPayload { source, message },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_vmmem_process_variants_only() {
        assert!(is_vmmem_process("vmmemWSL"));
        assert!(is_vmmem_process("vmmemWSL.exe"));
        assert!(is_vmmem_process("Vmmem"));
        assert!(is_vmmem_process("vmmem.exe"));
        assert!(!is_vmmem_process("wsl.exe"));
        assert!(!is_vmmem_process("vmmem_helper.exe"));
    }
}
