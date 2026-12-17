use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const EVENT_HOST_METRICS: &str = "wslplane://host-metrics";
pub const EVENT_DISTRO_SNAPSHOT: &str = "wslplane://distro-snapshot";
pub const EVENT_DISTRO_STOPPED: &str = "wslplane://distro-stopped";
pub const EVENT_PROVIDER_ERROR: &str = "wslplane://provider-error";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PsiMemory {
    #[serde(default)]
    pub some_avg10: Option<f64>,
    #[serde(default)]
    pub full_avg10: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct VmMetrics {
    pub cpu_cores: u32,
    pub mem_total_kb: u64,
    pub mem_available_kb: u64,
    pub app_anon_kb: u64,
    pub shmem_kb: u64,
    pub reclaimable_cache_kb: u64,
    pub slab_reclaimable_kb: u64,
    pub slab_unreclaimable_kb: u64,
    pub swap_total_kb: u64,
    pub swap_used_kb: u64,
    pub psi_memory: Option<PsiMemory>,
}

impl VmMetrics {
    /// Total RAM currently held by Linux (active anonymous pages, non-droppable
    /// shmem, reclaimable page cache/buffers, and kernel slab allocations).
    pub fn linux_held_kb(&self) -> u64 {
        self.app_anon_kb
            .saturating_add(self.shmem_kb)
            .saturating_add(self.reclaimable_cache_kb)
            .saturating_add(self.slab_reclaimable_kb)
            .saturating_add(self.slab_unreclaimable_kb)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CgroupSummary {
    pub path: String,
    pub proc_count: u32,
    pub mem_kb: u64,
    pub cpu_pct: f64,
    pub gpu_active: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MemSource {
    Pss,
    RssFallback,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Process {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub cmdline: String,
    pub cgroup: String,
    pub mem_kb: u64,
    pub mem_source: MemSource,
    pub private_dirty_kb: Option<u64>,
    pub swap_pss_kb: Option<u64>,
    pub cpu_pct: Option<f64>,
    pub gpu_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DistroSnapshot {
    pub schema: u32,
    pub ts_ms: u64,
    pub distro: String,
    pub is_root: bool,
    #[serde(default)]
    pub root_fs: Option<RootFilesystem>,
    pub vm: Option<VmMetrics>,
    pub cgroups: Vec<CgroupSummary>,
    pub processes: Vec<Process>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct HostMetrics {
    pub ts_ms: u64,
    pub host_total_kb: u64,
    pub host_available_kb: u64,
    pub host_used_kb: u64,
    pub wsl_running: bool,
    pub vmmem_pid: Option<u32>,
    pub vmmem_name: Option<String>,
    pub vmmem_working_set_kb: u64,
    pub linux_held_kb: Option<u64>,
    pub unreturned_balloon_kb: u64,
    pub running_distros: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RootFilesystem {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub device_bytes: Option<u64>,
}

impl HostMetrics {
    pub fn recompute_balloon(&mut self, linux_held_kb: Option<u64>) {
        self.linux_held_kb = linux_held_kb;
        self.unreturned_balloon_kb = match (self.wsl_running, linux_held_kb) {
            (true, Some(held)) => self.vmmem_working_set_kb.saturating_sub(held),
            _ => 0,
        };
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    pub host: HostMetrics,
    pub distros: HashMap<String, DistroSnapshot>,
    pub vm: Option<VmMetrics>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DistroStoppedPayload {
    pub distro: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderErrorPayload {
    pub source: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub enum KillSignal {
    Term,
    Kill,
}

impl KillSignal {
    pub fn as_kill_flag(self) -> &'static str {
        match self {
            KillSignal::Term => "-TERM",
            KillSignal::Kill => "-KILL",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            KillSignal::Term => "SIGTERM",
            KillSignal::Kill => "SIGKILL",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionResult {
    pub ok: bool,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_schema_v1_snapshot_contract() {
        let sample = r#"{
          "schema": 1,
          "ts_ms": 1795555740123,
          "distro": "Ubuntu",
          "is_root": true,
          "vm": {
            "cpu_cores": 16,
            "mem_total_kb": 16384000,
            "mem_available_kb": 11200000,
            "app_anon_kb": 2940000,
            "shmem_kb": 180000,
            "reclaimable_cache_kb": 1820000,
            "slab_reclaimable_kb": 210000,
            "slab_unreclaimable_kb": 145000,
            "swap_total_kb": 4194304,
            "swap_used_kb": 12400,
            "psi_memory": {
              "some_avg10": 0.0,
              "full_avg10": 0.0
            }
          },
          "cgroups": [
            {
              "path": "/user.slice/user-1000.slice/session-1.scope",
              "proc_count": 14,
              "mem_kb": 1482000,
              "cpu_pct": 12.4,
              "gpu_active": true
            }
          ],
          "processes": [
            {
              "pid": 4821,
              "ppid": 4800,
              "name": "python3",
              "cmdline": "python3 train.py --epochs 10",
              "cgroup": "/user.slice/user-1000.slice/session-1.scope",
              "mem_kb": 1240320,
              "mem_source": "pss",
              "private_dirty_kb": 1210400,
              "swap_pss_kb": 0,
              "cpu_pct": 11.8,
              "gpu_active": true
            }
          ]
        }"#;

        let snapshot: DistroSnapshot = serde_json::from_str(sample).expect("valid schema v1");
        assert_eq!(snapshot.schema, 1);
        assert_eq!(snapshot.distro, "Ubuntu");
        assert_eq!(snapshot.root_fs, None);
        assert!(snapshot.is_root);
        let vm = snapshot.vm.expect("vm metrics present");
        assert_eq!(vm.linux_held_kb(), 5_295_000);
        assert_eq!(snapshot.processes[0].mem_source, MemSource::Pss);
        assert!(snapshot.processes[0].gpu_active);
    }

    #[test]
    fn carries_per_distro_root_usage_without_a_vm_sample() {
        let frame: DistroSnapshot = serde_json::from_str(r#"{
            "schema":1, "ts_ms":1, "distro":"Ubuntu", "is_root":false,
            "root_fs":{"total_bytes":1081101176832,"used_bytes":123681554432,"device_bytes":1099511627776},
            "vm":null, "cgroups":[], "processes":[]
        }"#).unwrap();
        let payload = serde_json::to_value(frame).unwrap();
        assert_eq!(payload["root_fs"]["device_bytes"], 1099511627776_u64);
        assert_eq!(payload["root_fs"]["used_bytes"], 123681554432_u64);
    }

    #[test]
    fn recomputes_unreturned_balloon_safely() {
        let mut host = HostMetrics {
            wsl_running: true,
            vmmem_working_set_kb: 6_000_000,
            ..Default::default()
        };

        host.recompute_balloon(None);
        assert_eq!(host.unreturned_balloon_kb, 0);

        host.recompute_balloon(Some(4_200_000));
        assert_eq!(host.unreturned_balloon_kb, 1_800_000);

        host.recompute_balloon(Some(7_000_000));
        assert_eq!(host.unreturned_balloon_kb, 0);
    }
}
