import { clampPct, formatKb, formatPct, type HostMetrics } from "../types/telemetry";

interface HostMemoryCardProps {
  host: HostMetrics;
}

export function HostMemoryCard({ host }: HostMemoryCardProps) {
  const total = host.host_total_kb;
  const available = host.host_available_kb;
  const vmmem = host.wsl_running ? host.vmmem_working_set_kb : 0;
  const balloon = host.wsl_running ? host.unreturned_balloon_kb : 0;
  const linuxActive = Math.max(0, vmmem - balloon);
  const otherWindows = Math.max(0, host.host_used_kb - vmmem);

  const freePct = clampPct(available, total);
  const vmmemPct = clampPct(vmmem, total);
  const balloonPct = clampPct(balloon, total);
  const otherWinPct = clampPct(otherWindows, total);
  const linuxActivePct = clampPct(linuxActive, total);

  const balloonElevated = balloon > 256 * 1024;

  return (
    <section className="card host-card" aria-label="Windows Host Memory">
      <div className="card-header">
        <div>
          <h2 className="card-title">Host vs. WSL2 Memory</h2>
          <p className="card-subtitle">
            Windows physical RAM ({formatKb(total)}) compared against{" "}
            <code>{host.vmmem_name ?? "vmmemWSL"}</code> working set and unreturned Hyper-V balloon
          </p>
        </div>
        <div className="distro-pills">
          {host.wsl_running ? (
            host.running_distros.length > 0 ? (
              host.running_distros.map((distro) => (
                <span key={distro} className="pill pill-active">
                  <span className="dot dot-green" />
                  {distro}
                </span>
              ))
            ) : (
              <span className="pill pill-muted">VM active • attaching collector…</span>
            )
          ) : (
            <span className="pill pill-idle">
              <span className="dot dot-slate" />
              Passive Watch • VM Stopped
            </span>
          )}
        </div>
      </div>

      <div className="kpi-grid">
        <div className="kpi-tile">
          <div className="kpi-label">Windows Free RAM</div>
          <div className="kpi-value mono">{formatKb(available)}</div>
          <div className="kpi-meta mono">
            {total > 0 ? `${formatPct(freePct)} available of ${formatKb(total)}` : "Waiting for host sample"}
          </div>
        </div>

        <div className="kpi-tile">
          <div className="kpi-label">
            {host.vmmem_name ?? "vmmemWSL"} Working Set
          </div>
          <div className="kpi-value mono accent-blue">
            {host.wsl_running ? formatKb(vmmem) : "0.0 MiB"}
          </div>
          <div className="kpi-meta mono">
            {host.wsl_running
              ? `PID ${host.vmmem_pid ?? "—"} • ${formatPct(vmmemPct)} of host RAM`
              : "No vmmemWSL process detected"}
          </div>
        </div>

        <div className={`kpi-tile ${balloonElevated ? "kpi-tile-warn" : ""}`}>
          <div className="kpi-label">Unreturned Balloon</div>
          <div className={`kpi-value mono ${balloonElevated ? "accent-amber" : ""}`}>
            {host.wsl_running ? formatKb(balloon) : "0.0 MiB"}
          </div>
          <div className="kpi-meta">
            {host.wsl_running
              ? host.linux_held_kb !== null
                ? `Freed in Linux (${formatKb(host.linux_held_kb)} held), awaiting Hyper-V reclaim`
                : "Awaiting first Linux /proc/meminfo tick"
              : "Zero host RAM pinned by WSL"}
          </div>
        </div>
      </div>

      <div className="stacked-bar-wrap">
        <div className="stacked-bar" role="img" aria-label="Windows host memory allocation bar">
          <div
            className="seg seg-win-other"
            style={{ width: `${otherWinPct}%` }}
            title={`Other Windows processes: ${formatKb(otherWindows)}`}
          />
          <div
            className="seg seg-anon"
            style={{ width: `${linuxActivePct}%` }}
            title={`WSL2 Linux-held RAM: ${formatKb(linuxActive)}`}
          />
          <div
            className="seg seg-balloon"
            style={{ width: `${balloonPct}%` }}
            title={`Unreturned Hyper-V balloon: ${formatKb(balloon)}`}
          />
          <div
            className="seg seg-free"
            style={{ width: `${freePct}%` }}
            title={`Windows available RAM: ${formatKb(available)}`}
          />
        </div>

        <div className="legend-row">
          <span className="legend-item">
            <span className="swatch seg-win-other" />
            Windows Apps <strong className="mono">{formatKb(otherWindows)}</strong>
          </span>
          <span className="legend-item">
            <span className="swatch seg-anon" />
            Linux Held <strong className="mono">{formatKb(linuxActive)}</strong>
          </span>
          <span className="legend-item">
            <span className="swatch seg-balloon" />
            Unreturned Balloon <strong className="mono">{formatKb(balloon)}</strong>
          </span>
          <span className="legend-item">
            <span className="swatch seg-free" />
            Windows Free <strong className="mono">{formatKb(available)}</strong>
          </span>
        </div>
      </div>
    </section>
  );
}
