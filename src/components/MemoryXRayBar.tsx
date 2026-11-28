import { clampPct, formatKb, formatPct, type VmMetrics } from "../types/telemetry";

interface MemoryXRayBarProps {
  vm: VmMetrics | null;
}

interface XRaySegment {
  key: string;
  label: string;
  hint: string;
  kb: number;
  className: string;
}

export function MemoryXRayBar({ vm }: MemoryXRayBarProps) {
  if (!vm) {
    return (
      <section className="card xray-card" aria-label="Linux VM Memory X-Ray">
        <div className="card-header">
          <div>
            <h2 className="card-title">Linux VM Memory X-Ray</h2>
            <p className="card-subtitle">Waiting for first /proc/meminfo snapshot from collector…</p>
          </div>
        </div>
      </section>
    );
  }

  const total = vm.mem_total_kb;
  const held =
    vm.app_anon_kb +
    vm.shmem_kb +
    vm.reclaimable_cache_kb +
    vm.slab_reclaimable_kb +
    vm.slab_unreclaimable_kb;
  const freeKb = Math.max(0, total - held);

  const segments: XRaySegment[] = [
    {
      key: "anon",
      label: "App Anon",
      hint: "Process heap & anonymous pages (not droppable)",
      kb: vm.app_anon_kb,
      className: "seg-anon",
    },
    {
      key: "shmem",
      label: "Shmem / tmpfs",
      hint: "IPC & tmpfs memory (excluded from drop_caches)",
      kb: vm.shmem_kb,
      className: "seg-shmem",
    },
    {
      key: "cache",
      label: "Reclaimable Cache",
      hint: "max(0, Cached - Shmem) + Buffers — freed by Drop Cache (1/3)",
      kb: vm.reclaimable_cache_kb,
      className: "seg-cache",
    },
    {
      key: "slab-reclaim",
      label: "Slab Reclaimable",
      hint: "Kernel dentries & inodes — freed by Drop Cache (3)",
      kb: vm.slab_reclaimable_kb,
      className: "seg-slab-reclaim",
    },
    {
      key: "slab-unreclaim",
      label: "Slab Unreclaimable",
      hint: "Pinned kernel objects",
      kb: vm.slab_unreclaimable_kb,
      className: "seg-slab-unreclaim",
    },
    {
      key: "free",
      label: "Linux Free",
      hint: "Unused guest pages inside WSL2 VM",
      kb: freeKb,
      className: "seg-free",
    },
  ];

  const psiSome = vm.psi_memory?.some_avg10 ?? null;
  const psiFull = vm.psi_memory?.full_avg10 ?? null;
  const psiPressure = (psiSome ?? 0) > 1 || (psiFull ?? 0) > 0.5;

  return (
    <section className="card xray-card" aria-label="Linux VM Memory X-Ray">
      <div className="card-header">
        <div>
          <h2 className="card-title">Linux VM Memory X-Ray</h2>
          <p className="card-subtitle">
            VM allocation breakdown across {vm.cpu_cores} vCPU cores •{" "}
            <span className="mono">{formatKb(vm.mem_available_kb)}</span> available of{" "}
            <span className="mono">{formatKb(total)}</span>
          </p>
        </div>

        <div className="xray-badges">
          <span className="pill pill-muted mono">
            Swap: {formatKb(vm.swap_used_kb)} / {formatKb(vm.swap_total_kb)}
          </span>
          <span className={`pill mono ${psiPressure ? "pill-warn" : "pill-muted"}`}>
            PSI avg10: some {formatPct(psiSome, 2)} • full {formatPct(psiFull, 2)}
          </span>
        </div>
      </div>

      <div className="stacked-bar stacked-bar-lg" role="img" aria-label="Linux memory breakdown">
        {segments.map((seg) => {
          const pct = clampPct(seg.kb, total);
          return (
            <div
              key={seg.key}
              className={`seg ${seg.className}`}
              style={{ width: `${pct}%` }}
              title={`${seg.label}: ${formatKb(seg.kb)} (${formatPct(pct)}) — ${seg.hint}`}
            />
          );
        })}
      </div>

      <div className="xray-legend-grid">
        {segments.map((seg) => {
          const pct = clampPct(seg.kb, total);
          return (
            <div key={seg.key} className="xray-legend-card" title={seg.hint}>
              <div className="xray-legend-top">
                <span className={`swatch ${seg.className}`} />
                <span className="xray-legend-name">{seg.label}</span>
              </div>
              <div className="xray-legend-val mono">
                {formatKb(seg.kb)} <span className="muted">({formatPct(pct)})</span>
              </div>
            </div>
          );
        })}
      </div>
    </section>
  );
}
