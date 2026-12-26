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

    /// Ignore late frames from a stopped distro or a superseded secondary.
    pub fn record_sample(&mut self, sample: &DistroSnapshot) -> bool {
        let Some(active) = self.active_collectors.get(&sample.distro) else {
            return false;
        };
        if active.collect_vm != sample.vm.is_some() {
            return false;
        }
        if let Some(vm) = &sample.vm {
            self.vm = Some(vm.clone());
            self.host.recompute_balloon(Some(vm.linux_held_kb()));
        }
        self.distros.insert(sample.distro.clone(), sample.clone());
        // A working neighbour is not evidence that this distro recovered.
        if let Some(message) = &self.last_error {
            if !message.starts_with("wsl_distro:")
                || message.starts_with(&format!("wsl_distro:{}: ", sample.distro))
            {
                self.last_error = None;
            }
        }
        true
    }

    pub fn remove_sample(&mut self, distro: &str) {
        if self.distros.remove(distro).is_some_and(|s| s.vm.is_some()) {
            self.vm = None;
            self.host.recompute_balloon(None);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn collector(primary: bool) -> ActiveCollector {
        let (tx, rx) = oneshot::channel();
        ActiveCollector::new(
            primary,
            tx,
            tokio::spawn(async move {
                let _ = rx.await;
            }),
        )
    }

    #[tokio::test]
    async fn handover_drops_stale_vm_data_but_keeps_secondary_processes() {
        let mut state = AppState::default();
        state.host.wsl_running = true;
        let primary: DistroSnapshot = serde_json::from_str(include_str!(
            "../../agents/linux-agent/fixtures/schema-v1.json"
        ))
        .unwrap();
        let mut secondary = primary.clone();
        secondary.distro = "Other".into();
        secondary.vm = None;
        state
            .active_collectors
            .insert(primary.distro.clone(), collector(true));
        state
            .active_collectors
            .insert(secondary.distro.clone(), collector(false));
        assert!(state.record_sample(&primary));
        assert!(state.record_sample(&secondary));
        assert!(state.host.linux_held_kb.is_some());
        state
            .active_collectors
            .remove(&primary.distro)
            .unwrap()
            .stop();
        state.remove_sample(&primary.distro);
        assert!(!state.record_sample(&primary));
        assert_eq!(state.vm, None);
        assert_eq!(state.host.linux_held_kb, None);
        assert_eq!(state.distros["Other"], secondary);

        state.active_collectors.get_mut("Other").unwrap().collect_vm = true;
        assert!(!state.record_sample(&secondary));
        secondary.vm = primary.vm;
        state.last_error = Some("wsl_distro:Fixture: noexec".into());
        assert!(state.record_sample(&secondary));
        assert!(state.last_error.is_some());
        assert!(state.vm.is_some());
        state.last_error = Some("wsl_distro:Other: noexec".into());
        assert!(state.record_sample(&secondary));
        assert!(state.last_error.is_none());
        state.stop_all_collectors();
    }
}
