//! Schema v1 measurements shared by the Linux collector and Windows host.
use serde::{Deserialize, Serialize};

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
pub struct RootFilesystem {
    pub total_bytes: u64,
    pub used_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_bytes: Option<u64>,
}
