use crate::models::DistroSnapshot;
use crate::providers::{wsl_command, ProviderEvent, WorkloadProvider};
use crate::state::{ActiveCollector, SharedState};
use crate::COLLECTOR_BINARY;
use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

const DEFAULT_INTERVAL_SECS: &str = "1.5";
const STAGE_SHELL_CMD: &str = include_str!("../../../agents/linux-agent/stage.sh");

fn staged_path(as_root: bool) -> &'static str {
    if as_root {
        "/tmp/wslplane-collector-v1"
    } else {
        "/tmp/wslplane-collector-v1-user"
    }
}

pub struct WslDistroProvider {
    state: SharedState,
}

impl WslDistroProvider {
    pub fn new(state: SharedState) -> Self {
        Self { state }
    }

    fn spawn_distro_collector(
        &self,
        distro: String,
        collect_vm: bool,
        tx: mpsc::UnboundedSender<ProviderEvent>,
    ) -> ActiveCollector {
        let (stop_tx, stop_rx) = oneshot::channel::<()>();
        let state = self.state.clone();
        let task = tokio::spawn(async move {
            run_distro_loop(distro.clone(), state, collect_vm, tx.clone(), stop_rx).await;
            // A failed promotion must also remove the old secondary snapshot.
            let _ = tx.send(ProviderEvent::DistroStopped { distro });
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
            // This poll owns the registry. A terminating task must never remove
            // the replacement that has already taken its place.
            let mut guard = self.state.inner.write().await;
            let active = &mut guard.active_collectors;
            let desired: HashSet<_> = running_distros.iter().collect();
            let retired: Vec<_> = active
                .iter()
                .filter(|(name, handle)| !desired.contains(name) || handle.is_finished())
                .map(|(name, _)| name.clone())
                .collect();
            for distro in retired {
                if let Some(old) = active.remove(&distro) {
                    old.stop();
                }
                if !desired.contains(&distro) {
                    let _ = tx.send(ProviderEvent::DistroStopped { distro });
                }
            }

            let primary = super::targets::primary(running_distros, |name| {
                active.get(name).map(|handle| handle.collect_vm)
            });
            for distro in running_distros {
                let collect_vm = Some(distro.as_str()) == primary;
                if active
                    .get(distro)
                    .is_some_and(|handle| handle.collect_vm == collect_vm)
                {
                    continue;
                }
                if let Some(old) = active.remove(distro) {
                    old.stop();
                }
                let handle = self.spawn_distro_collector(distro.clone(), collect_vm, tx.clone());
                active.insert(distro.clone(), handle);
            }
        })
    }

    fn stop_all<'a>(&'a self) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            self.state.stop_all_collectors().await;
        })
    }
}

/// Stage the embedded Linux executable atomically via stdin.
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
    cmd.arg("--exec")
        .arg("sh")
        .arg("-c")
        .arg(STAGE_SHELL_CMD)
        .arg("wslplane-stage")
        .arg(staged_path(as_root))
        .arg(COLLECTOR_BINARY.len().to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn wsl.exe for staging: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(COLLECTOR_BINARY)
            .await
            .map_err(|e| format!("failed to pipe collector to stdin: {e}"))?;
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
    state: SharedState,
    collect_vm: bool,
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
            return;
        }
    };

    let mut cmd = wsl_command();
    cmd.arg("-d").arg(&distro);
    if use_root {
        cmd.arg("-u").arg("root");
    }
    cmd.arg("--exec")
        .arg(staged_path(use_root))
        .arg("--interval")
        .arg(DEFAULT_INTERVAL_SECS);
    if !collect_vm {
        cmd.arg("--no-vm");
    }

    if collect_vm && use_root {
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
            return;
        }
    };

    let stdout = match child.stdout.take() {
        Some(out) => out,
        None => {
            let _ = child.kill().await;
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
                                // Only the host-selected primary has the control pipe.
                                snapshot.distro = distro.clone();
                                if !collect_vm {
                                    snapshot.vm = None;
                                } else if let Some(pipe) = child.stdin.as_mut() {
                                    crate::governor::process_sample(&state, &snapshot, pipe).await;
                                } else {
                                    crate::governor::observe_uncontrolled(&state, &snapshot).await;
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
        if !trimmed_err.is_empty() || !status.is_some_and(|s| s.success()) {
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
    }
}
