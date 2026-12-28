import { version } from "../package.json";
import { lazy, Suspense, useEffect, useMemo, useState } from "react";
import { ActionBar } from "./components/ActionBar";
import { Containers } from "./components/Containers";
import { HostMemoryCard } from "./components/HostMemoryCard";
import { Governor } from "./components/Governor";
import { MemoryXRayBar } from "./components/MemoryXRayBar";
import { DiskUsage } from "./components/DiskUsage";
import { WorkloadTree } from "./components/WorkloadTree";
import { useTelemetry } from "./hooks/useTelemetry";
import type { SelectedProcess } from "./types/telemetry";

const ConfigEditor = lazy(() => import("./components/ConfigEditor"));

export function App() {
  const {
    inTauri,
    loading,
    host,
    distros,
    vm,
    lastError,
    busyAction,
    feedback,
    previewSampleEnabled,
    dismissFeedback,
    dismissError,
    togglePreviewSample,
    killProcess,
    reniceProcess,
    dropCaches,
  } = useTelemetry();

  const [activeDistro, setActiveDistro] = useState<string | null>(null);
  const [selected, setSelected] = useState<SelectedProcess | null>(null);
  const [editingConfig, setEditingConfig] = useState(false);

  const distroNames = useMemo(() => Object.keys(distros).sort(), [distros]);

  // Keep activeDistro pointing to a live distro whenever distros change.
  useEffect(() => {
    if (distroNames.length === 0) {
      setActiveDistro(null);
      setSelected(null);
      return;
    }
    if (!activeDistro || !distros[activeDistro]) {
      setActiveDistro(distroNames[0]);
    }
  }, [distroNames, activeDistro, distros]);

  // Refresh selected process metrics on every tick or clear if process exited.
  useEffect(() => {
    if (!selected) return;
    const snap = distros[selected.distro];
    if (!snap) {
      setSelected(null);
      return;
    }
    const updated = snap.processes.find((p) => p.pid === selected.process.pid);
    if (!updated) {
      setSelected(null);
    } else if (updated !== selected.process) {
      setSelected({ distro: selected.distro, process: updated });
    }
  }, [distros, selected]);

  const updatedLabel =
    host.ts_ms > 0
      ? new Date(host.ts_ms).toLocaleTimeString([], {
          hour: "2-digit",
          minute: "2-digit",
          second: "2-digit",
        })
      : "—";

  const targetDistro = activeDistro ?? host.running_distros[0] ?? null;

  return (
    <div className="app-shell">
      <header className="top-bar">
        <div className="brand">
          <svg
            className="brand-mark"
            viewBox="0 0 32 32"
            width="28"
            height="28"
            aria-hidden="true"
          >
            <rect
              x="1.5"
              y="1.5"
              width="29"
              height="29"
              rx="7"
              fill="#111827"
              stroke="#38bdf8"
              strokeWidth="1.5"
            />
            <rect x="6" y="7" width="20" height="4" rx="1.5" fill="#3b82f6" />
            <rect x="6" y="14" width="14" height="4" rx="1.5" fill="#10b981" />
            <rect x="21.5" y="14" width="4.5" height="4" rx="1.5" fill="#a855f7" />
            <rect x="6" y="21" width="10" height="4" rx="1.5" fill="#f59e0b" />
            <rect x="17.5" y="21" width="8.5" height="4" rx="1.5" fill="#334155" />
          </svg>
          <div>
            <div className="brand-row">
              <h1 className="brand-title">WSLPlane</h1>
              <span className="version-tag mono">{`v${version}`}</span>
            </div>
            <p className="brand-sub">WSL2 Memory X-Ray &amp; Workload Control Plane</p>
          </div>
        </div>

        <div className="top-status">
          <button
            type="button"
            className="btn btn-sm"
            aria-haspopup="dialog"
            onClick={() => setEditingConfig(true)}
          >
            Configuration
          </button>
          {!inTauri && (
            <button
              type="button"
              className={`btn btn-sm ${previewSampleEnabled ? "btn-emerald" : "btn-secondary"}`}
              onClick={togglePreviewSample}
            >
              {previewSampleEnabled ? "Preview: Active Sample" : "Load Sample Snapshot"}
            </button>
          )}
          <span className={`pill ${host.wsl_running ? "pill-active" : "pill-idle"}`}>
            <span className={`dot ${host.wsl_running ? "dot-green" : "dot-slate"}`} />
            {host.wsl_running ? "WSL2 Online" : "WSL2 Idle"}
          </span>
          <span className="updated-at mono" title="Last host metrics poll">
            {updatedLabel}
          </span>
        </div>
      </header>

      {editingConfig && (
        <Suspense fallback={<span role="status">Loading configuration editor…</span>}>
          <ConfigEditor preview={!inTauri} onClose={() => setEditingConfig(false)} />
        </Suspense>
      )}

      {feedback && (
        <div
          className={`banner ${feedback.kind === "success" ? "banner-success" : "banner-error"}`}
          role="status"
        >
          <span>{feedback.message}</span>
          <button type="button" className="banner-close" onClick={dismissFeedback}>
            ✕
          </button>
        </div>
      )}

      {lastError && (
        <div className="banner banner-error" role="alert">
          <span>{lastError}</span>
          <button type="button" className="banner-close" onClick={dismissError}>
            ✕
          </button>
        </div>
      )}

      <main className="main-content">
        <HostMemoryCard host={host} />
        <Governor preview={!inTauri} host={host} vm={vm} />

        <Containers preview={!inTauri} />
        <DiskUsage preview={!inTauri} host={host} distros={distros} />
        {loading ? (
          <section className="card idle-state">
            <h2 className="idle-title">Connecting to WSLPlane host daemon…</h2>
            <p className="idle-copy">Reading passive Windows memory counters.</p>
          </section>
        ) : !host.wsl_running ? (
          <section className="card idle-state" aria-label="WSL Idle State">
            <div className="idle-icon" aria-hidden="true">
              ⏻
            </div>
            <h2 className="idle-title">Distro VM is stopped — passive watch active</h2>
            <p className="idle-copy">
              <code>vmmemWSL</code> is not running on Windows. WSLPlane will{" "}
              <strong>never</strong> invoke <code>wsl.exe</code> while the VM is stopped, so
              the distro VM stays offline. Container sessions are checked separately.
            </p>
            <div className="idle-hints">
              <div className="idle-hint">
                <strong>Automatic attach</strong>
                <span>
                  Start a WSL2 distro and WSLPlane will automatically stage its embedded
                  collector in <code>/tmp</code>. No Python installation is needed.
                </span>
              </div>
              <div className="idle-hint">
                <strong>Tray-friendly footprint</strong>
                <span>
                  Closing this window destroys WebView2 completely while keeping the live GB
                  tooltip running in your system tray.
                </span>
              </div>
            </div>
          </section>
        ) : (
          <>
            <MemoryXRayBar vm={vm} />
            <ActionBar
              activeDistro={targetDistro}
              vm={vm}
              selected={selected}
              busyAction={busyAction}
              onDropCaches={dropCaches}
              onKillProcess={killProcess}
              onReniceProcess={reniceProcess}
              onClearSelection={() => setSelected(null)}
            />
            <WorkloadTree
              distros={distros}
              activeDistro={activeDistro}
              onSelectDistro={setActiveDistro}
              selected={selected}
              onSelectProcess={setSelected}
            />
          </>
        )}
      </main>
    </div>
  );
}

export default App;
