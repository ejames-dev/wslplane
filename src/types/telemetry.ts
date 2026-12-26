export const EVENT_HOST_METRICS = "wslplane://host-metrics";
export const EVENT_DISTRO_SNAPSHOT = "wslplane://distro-snapshot";
export const EVENT_DISTRO_STOPPED = "wslplane://distro-stopped";
export const EVENT_PROVIDER_ERROR = "wslplane://provider-error";

export interface PsiMemory {
  some_avg10: number | null;
  full_avg10: number | null;
}

export interface VmMetrics {
  cpu_cores: number;
  mem_total_kb: number;
  mem_available_kb: number;
  app_anon_kb: number;
  shmem_kb: number;
  reclaimable_cache_kb: number;
  slab_reclaimable_kb: number;
  slab_unreclaimable_kb: number;
  swap_total_kb: number;
  swap_used_kb: number;
  psi_memory: PsiMemory | null;
}

export interface CgroupSummary {
  path: string;
  proc_count: number;
  mem_kb: number;
  cpu_pct: number;
  gpu_active: boolean;
}

export type MemSource = "pss" | "rss_fallback";

export interface Process {
  pid: number;
  ppid: number;
  name: string;
  cmdline: string;
  cgroup: string;
  mem_kb: number;
  mem_source: MemSource;
  private_dirty_kb: number | null;
  swap_pss_kb: number | null;
  cpu_pct: number | null;
  gpu_active: boolean;
}

export interface DistroSnapshot {
  schema: number;
  ts_ms: number;
  distro: string;
  is_root: boolean;
  root_fs?: { total_bytes: number; used_bytes: number; device_bytes?: number | null } | null;
  vm: VmMetrics | null;
  cgroups: CgroupSummary[];
  processes: Process[];
}

export interface HostMetrics {
  ts_ms: number;
  host_total_kb: number;
  host_available_kb: number;
  host_used_kb: number;
  wsl_running: boolean;
  vmmem_pid: number | null;
  vmmem_name: string | null;
  vmmem_working_set_kb: number;
  linux_held_kb: number | null;
  unreturned_balloon_kb: number;
  running_distros: string[];
}

export interface TelemetrySnapshot {
  host: HostMetrics;
  distros: Record<string, DistroSnapshot>;
  vm: VmMetrics | null;
  last_error: string | null;
}

export interface DistroStoppedPayload {
  distro: string;
}

export interface ProviderErrorPayload {
  source: string;
  message: string;
}

export type KillSignal = "TERM" | "KILL";

export interface ActionResult {
  ok: boolean;
  message: string;
}

export interface SelectedProcess {
  distro: string;
  process: Process;
}

export function formatKb(kb: number | null | undefined): string {
  if (kb === null || kb === undefined || Number.isNaN(kb)) {
    return "—";
  }
  const abs = Math.abs(kb);
  if (abs >= 1024 * 1024) {
    return `${(kb / (1024 * 1024)).toFixed(2)} GiB`;
  }
  if (abs >= 1024) {
    return `${(kb / 1024).toFixed(1)} MiB`;
  }
  return `${Math.round(kb)} KiB`;
}

export function formatPct(value: number | null | undefined, digits = 1): string {
  if (value === null || value === undefined || Number.isNaN(value)) {
    return "—";
  }
  return `${value.toFixed(digits)}%`;
}

export function clampPct(part: number, total: number): number {
  if (total <= 0 || part <= 0) return 0;
  return Math.min(100, (part / total) * 100);
}

export function shortCgroupLabel(path: string): string {
  if (!path || path === "/") return "/ (root)";
  const trimmed = path.replace(/^\/+/, "");
  const parts = trimmed.split("/");
  return parts.length <= 2 ? `/${trimmed}` : `…/${parts.slice(-2).join("/")}`;
}
