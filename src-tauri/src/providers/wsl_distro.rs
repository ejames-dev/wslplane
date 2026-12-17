use crate::models::DistroSnapshot;
use crate::providers::{wsl_command, ProviderEvent, WorkloadProvider};
use crate::state::{ActiveCollector, SharedState};
use crate::COLLECTOR_SCRIPT;
use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

pub const STAGED_COLLECTOR_PATH: &str = "/tmp/wslplane-collector-v1.py";
const DEFAULT_INTERVAL_SECS: &str = "1.5";
const STAGE_SHELL_CMD: &str = "umask 077 && rm -f /tmp/wslplane-collector-v1.py.tmp && cat > /tmp/wslplane-collector-v1.py.tmp && chmod 700 /tmp/wslplane-collector-v1.py.tmp && mv -f /tmp/wslplane-collector-v1.py.tmp /tmp/wslplane-collector-v1.py";

pub struct WslDistroProvider {
    state: SharedState,
}

impl WslDistroProvider {
    pub fn new(state: SharedState) -> Self {
        Self { state }
    }

    async fn spawn_distro_collector(
        &self,
        distro: String,
        collect_vm: bool,
        tx: mpsc::UnboundedSender<ProviderEvent>,
    ) -> ActiveCollector {
        let (stop_tx, stop_rx) = oneshot::channel::<()>();
        let state = self.state.clone();
        let distro_name = distro.clone();

        let task = tokio::spawn(async move {
            run_distro_loop(distro_name, collect_vm, state, tx, stop_rx).await;
        });

        ActiveCollector::new(collect_vm, stop_tx, task)
    }
}

impl WorkloadProvider for WslDistroProvider {
    fn id(&self) -> &'static str {
        "wsl_distro"
    }

    fn sync_targets<'a>(
        &'a self,
        running_distros: &'a [String],
        tx: mpsc::UnboundedSender<ProviderEvent>,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            let desired: HashSet<String> = running_distros.iter().cloned().collect();

            // Stop collectors for distros that are no longer running and prune finished tasks.
            let stopped_distros = {
                let mut guard = self.state.inner.write().await;
                let existing_keys: Vec<String> = guard.active_collectors.keys().cloned().collect();
                let mut removed = Vec::new();
                for distro in existing_keys {
                    let is_gone = !desired.contains(&distro);
                    let is_finished = guard
                        .active_collectors
                        .get(&distro)
                        .map(ActiveCollector::is_finished)
                        .unwrap_or(true);
                    if is_gone || is_finished {
                        if let Some(handle) = guard.active_collectors.remove(&distro) {
                            handle.stop();
                        }
                        if is_gone {
                            removed.push(distro);
                        }
                    }
                }
                removed
            };

            for distro in stopped_distros {
                let _ = tx.send(ProviderEvent::DistroStopped { distro });
            }

            // Ensure exactly one running collector collects VM-wide /proc/meminfo & PSI metrics.
            let mut has_vm_collector = {
                let guard = self.state.inner.read().await;
                guard.active_collectors.values().any(|c| c.collect_vm)
            };

            // If all existing collectors were secondary (--no-vm) because the primary distro
            // stopped, recycle the first remaining distro so VM telemetry resumes seamlessly.
            if !has_vm_collector && !running_distros.is_empty() {
                let mut guard = self.state.inner.write().await;
                if let Some(first) = running_distros.first() {
                    if let Some(old) = guard.active_collectors.remove(first) {
                        old.stop();
                    }
                }
            }

            // Spawn collectors for newly discovered running distros.
            for distro in running_distros {
                let already_active = {
                    let guard = self.state.inner.read().await;
                    guard.active_collectors.contains_key(distro)
                };
                if already_active {
                    continue;
                }

                let collect_vm = !has_vm_collector;
                let handle = self
                    .spawn_distro_collector(distro.clone(), collect_vm, tx.clone())
                    .await;

                let mut guard = self.state.inner.write().await;
                guard.active_collectors.insert(distro.clone(), handle);
                if collect_vm {
                    has_vm_collector = true;
                }
            }
        })
    }

    fn stop_all<'a>(&'a self) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            self.state.stop_all_collectors().await;
        })
    }
}

/// Stages embedded `collector.py` into `/tmp/wslplane-collector-v1.py` via stdin.
/// Tries `-u root` first for accurate PSS via `/proc/<pid>/smaps_rollup` and
/// `/proc/<pid>/fd` GPU detection, falling back to the distro's default user.
async fn stage_collector(distro: &str) -> Result<bool, String> {
    match stage_collector_as(distro, true).await {
        Ok(()) => Ok(true),
        Err(root_err) => match stage_collector_as(distro, false).await {
            Ok(()) => Ok(false),
            Err(user_err) => Err(format!(
                "Failed to stage collector into {distro} (root: {root_err}; default user: {user_err})"
            )),
        },
    }
}

async fn stage_collector_as(distro: &str, as_root: bool) -> Result<(), String> {
    let mut cmd = wsl_command();
    cmd.arg("-d").arg(distro);
    if as_root {
        cmd.arg("-u").arg("root");
    }
    cmd.arg("--")
        .arg("sh")
        .arg("-c")
        .arg(STAGE_SHELL_CMD)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn wsl.exe for staging: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(COLLECTOR_SCRIPT.as_bytes())
            .await
            .map_err(|e| format!("failed to pipe collector.py to stdin: {e}"))?;
        stdin
            .shutdown()
            .await
            .map_err(|e| format!("failed to close staging stdin: {e}"))?;
    }

    let output = child
        .wait_with_output()
        .await
        .map_err(|e| format!("failed waiting for staging process: {e}"))?;

    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            format!("exit status {}", output.status)
        } else {
            stderr
        })
    }
}

async fn run_distro_loop(
    distro: String,
    collect_vm: bool,
    state: SharedState,
    tx: mpsc::UnboundedSender<ProviderEvent>,
    mut stop_rx: oneshot::Receiver<()>,
) {
    let use_root = match stage_collector(&distro).await {
        Ok(as_root) => as_root,
        Err(message) => {
            let _ = tx.send(ProviderEvent::Error {
                source: format!("wsl_distro:{distro}"),
                message,
            });
            cleanup_collector_entry(&state, &distro).await;
            return;
        }
    };

    let mut cmd = wsl_command();
    cmd.arg("-d").arg(&distro);
    if use_root {
        cmd.arg("-u").arg("root");
    }
    cmd.arg("--")
        .arg("python3")
        .arg("-u")
        .arg(STAGED_COLLECTOR_PATH)
        .arg("--interval")
        .arg(DEFAULT_INTERVAL_SECS);
    if !collect_vm {
        cmd.arg("--no-vm");
    }

    if collect_vm {
        cmd.arg("--governor").stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            let _ = tx.send(ProviderEvent::Error {
                source: format!("wsl_distro:{distro}"),
                message: format!("Failed to launch collector in {distro}: {err}"),
            });
            cleanup_collector_entry(&state, &distro).await;
            return;
        }
    };

    let stdout = match child.stdout.take() {
        Some(out) => out,
        None => {
            let _ = child.kill().await;
            cleanup_collector_entry(&state, &distro).await;
            return;
        }
    };
    let mut stderr = child.stderr.take();
    let mut lines = BufReader::new(stdout).lines();

    let stopped_explicitly = loop {
        tokio::select! {
            _ = &mut stop_rx => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                break true;
            }
            line_result = lines.next_line() => {
                match line_result {
                    Ok(Some(line)) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        match serde_json::from_str::<DistroSnapshot>(trimmed) {
                            Ok(mut snapshot) => {
                                if snapshot.schema != 1 {
                                    let _ = tx.send(ProviderEvent::Error {
                                        source: format!("wsl_distro:{distro}"),
                                        message: format!(
                                            "Unsupported telemetry schema version {}",
                                            snapshot.schema
                                        ),
                                    });
                                    continue;
                                }
                                // Bind the snapshot to the process we started, regardless of
                                // the distro name reported by the guest environment.
                                snapshot.distro = distro.clone();
                                if let Some(pipe) = child.stdin.as_mut() {
                                    crate::governor::process_sample(&state, &snapshot, pipe).await;
                                }
                                let _ = tx.send(ProviderEvent::DistroSnapshot(Box::new(snapshot)));
                            }
                            Err(err) => {
                                let _ = tx.send(ProviderEvent::Error {
                                    source: format!("wsl_distro:{distro}"),
                                    message: format!("NDJSON parse error: {err}"),
                                });
                            }
                        }
                    }
                    Ok(None) => break false,
                    Err(err) => {
                        let _ = tx.send(ProviderEvent::Error {
                            source: format!("wsl_distro:{distro}"),
                            message: format!("Collector stdout read error: {err}"),
                        });
                        break false;
                    }
                }
            }
        }
    };

    if !stopped_explicitly {
        let mut stderr_buf = String::new();
        if let Some(ref mut err_stream) = stderr {
            let _ = err_stream.read_to_string(&mut stderr_buf).await;
        }
        let status = child.wait().await.ok();
        let trimmed_err = stderr_buf.trim();
        if !trimmed_err.is_empty() {
            let _ = tx.send(ProviderEvent::Error {
                source: format!("wsl_distro:{distro}"),
                message: format!(
                    "Collector exited ({}) in {distro}: {trimmed_err}",
                    status
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| "unknown".into())
                ),
            });
        }
        cleanup_collector_entry(&state, &distro).await;
        let _ = tx.send(ProviderEvent::DistroStopped { distro });
    }
}

async fn cleanup_collector_entry(state: &SharedState, distro: &str) {
    let mut guard = state.inner.write().await;
    guard.active_collectors.remove(distro);
}
