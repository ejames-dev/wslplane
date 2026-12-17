use crate::models::{DistroSnapshot, HostMetrics, TelemetrySnapshot, VmMetrics};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::{oneshot, RwLock};
use tokio::task::JoinHandle;

/// Tracks a running background collector process task for a single WSL distro.
pub struct ActiveCollector {
    pub collect_vm: bool,
    stop_tx: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

impl ActiveCollector {
    pub fn new(collect_vm: bool, stop_tx: oneshot::Sender<()>, task: JoinHandle<()>) -> Self {
        Self {
            collect_vm,
            stop_tx: Some(stop_tx),
            task,
        }
    }

    /// Signals the collector task to terminate its child process and exits cleanly.
    pub fn stop(mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        // Fallback safety net if the child is stuck before checking stop_rx.
        self.task.abort();
    }

    pub fn is_finished(&self) -> bool {
        self.task.is_finished()
    }
}

#[derive(Default)]
pub struct AppState {
    pub governor: crate::governor::Governor,
    pub host: HostMetrics,
    pub distros: HashMap<String, DistroSnapshot>,
    pub vm: Option<VmMetrics>,
    pub last_error: Option<String>,
    pub active_collectors: HashMap<String, ActiveCollector>,
}

impl AppState {
    pub fn snapshot(&self) -> TelemetrySnapshot {
        TelemetrySnapshot {
            host: self.host.clone(),
            distros: self.distros.clone(),
            vm: self.vm.clone(),
            last_error: self.last_error.clone(),
        }
    }

    pub fn stop_all_collectors(&mut self) {
        for (_, collector) in self.active_collectors.drain() {
            collector.stop();
        }
    }
}

#[derive(Clone)]
pub struct SharedState {
    pub inner: Arc<RwLock<AppState>>,
    allow_exit: Arc<AtomicBool>,
}

impl SharedState {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(RwLock::new(AppState::default())),
            allow_exit: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn allow_exit(&self) {
        self.allow_exit.store(true, Ordering::SeqCst);
    }

    pub fn is_exit_allowed(&self) -> bool {
        self.allow_exit.load(Ordering::SeqCst)
    }

    pub async fn stop_all_collectors(&self) {
        let mut state = self.inner.write().await;
        state.stop_all_collectors();
    }
}

impl Default for SharedState {
    fn default() -> Self {
        Self::new()
    }
}
