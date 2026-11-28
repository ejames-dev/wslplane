import { useEffect, useState } from "react";
import {
  formatKb,
  type ActionResult,
  type KillSignal,
  type SelectedProcess,
  type VmMetrics,
} from "../types/telemetry";

interface ActionBarProps {
  activeDistro: string | null;
  vm: VmMetrics | null;
  selected: SelectedProcess | null;
  busyAction: string | null;
  onDropCaches: (distro: string, level: 1 | 3) => Promise<ActionResult>;
  onKillProcess: (distro: string, pid: number, signal: KillSignal) => Promise<ActionResult>;
  onReniceProcess: (distro: string, pid: number, priority: number) => Promise<ActionResult>;
  onClearSelection: () => void;
}

export function ActionBar({
  activeDistro,
  vm,
  selected,
  busyAction,
  onDropCaches,
  onKillProcess,
  onReniceProcess,
  onClearSelection,
}: ActionBarProps) {
  const [reniceValue, setReniceValue] = useState<number>(10);
  const [confirmKillPid, setConfirmKillPid] = useState<number | null>(null);

  useEffect(() => {
    setConfirmKillPid(null);
  }, [selected?.distro, selected?.process.pid]);

  const busy = busyAction !== null;
  const pageCacheHint = vm ? formatKb(vm.reclaimable_cache_kb) : "—";
  const allCacheHint = vm
    ? formatKb(vm.reclaimable_cache_kb + vm.slab_reclaimable_kb)
    : "—";

  const isProtectedPid = selected ? selected.process.pid <= 1 : true;

  const handleApplyRenice = async (priority: number) => {
    if (!selected || isProtectedPid) return;
    const clamped = Math.max(-20, Math.min(19, Math.trunc(priority)));
    setReniceValue(clamped);
    await onReniceProcess(selected.distro, selected.process.pid, clamped);
  };

  return (
    <section className="card action-bar" aria-label="Manual Controls">
      <div className="action-group">
        <div className="action-group-label">VM Cache Reclaim</div>
        <div className="action-controls">
          <button
            type="button"
            className="btn btn-emerald"
            disabled={!activeDistro || busy}
            onClick={() => activeDistro && void onDropCaches(activeDistro, 1)}
            title="Writes 1 to /proc/sys/vm/drop_caches after sync (frees page cache only)"
          >
            {busyAction === "drop:1" ? "Dropping…" : `Drop Page Cache (1) • ${pageCacheHint}`}
          </button>

          <button
            type="button"
            className="btn btn-secondary"
            disabled={!activeDistro || busy}
            onClick={() => activeDistro && void onDropCaches(activeDistro, 3)}
            title="Writes 3 to /proc/sys/vm/drop_caches after sync (frees page cache + reclaimable slab)"
          >
            {busyAction === "drop:3" ? "Dropping…" : `Drop All Caches (3) • ${allCacheHint}`}
          </button>
        </div>
      </div>

      <div className="action-divider" aria-hidden="true" />

      <div className="action-group action-group-proc">
        <div className="action-group-label">
          <span>Selected Process Controls</span>
          {selected && (
            <button type="button" className="btn-link" onClick={onClearSelection}>
              Clear
            </button>
          )}
        </div>

        {!selected ? (
          <div className="action-placeholder">
            Click any process in the Workload Tree below to send <code>SIGTERM</code>,{" "}
            <code>SIGKILL</code>, or adjust its <code>nice</code> priority.
          </div>
        ) : (
          <div className="action-proc-row">
            <div className="selected-pill mono" title={selected.process.cmdline}>
              <span className="pill-distro">{selected.distro}</span>
              <strong>PID {selected.process.pid}</strong>
              <span className="selected-name">{selected.process.name}</span>
              <span className="muted">{formatKb(selected.process.mem_kb)}</span>
            </div>

            <div className="action-controls">
              <button
                type="button"
                className="btn btn-warn"
                disabled={busy || isProtectedPid}
                title={
                  isProtectedPid
                    ? "PID 1 cannot be targeted"
                    : `Send SIGTERM to PID ${selected.process.pid}`
                }
                onClick={() =>
                  void onKillProcess(selected.distro, selected.process.pid, "TERM")
                }
              >
                SIGTERM
              </button>

              {confirmKillPid === selected.process.pid ? (
                <div className="confirm-group">
                  <button
                    type="button"
                    className="btn btn-danger"
                    disabled={busy || isProtectedPid}
                    onClick={() => {
                      setConfirmKillPid(null);
                      void onKillProcess(selected.distro, selected.process.pid, "KILL");
                    }}
                  >
                    Confirm SIGKILL
                  </button>
                  <button
                    type="button"
                    className="btn btn-ghost"
                    onClick={() => setConfirmKillPid(null)}
                  >
                    Cancel
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  className="btn btn-danger-outline"
                  disabled={busy || isProtectedPid}
                  title={
                    isProtectedPid
                      ? "PID 1 cannot be targeted"
                      : "Arm SIGKILL (requires second click)"
                  }
                  onClick={() => setConfirmKillPid(selected.process.pid)}
                >
                  SIGKILL
                </button>
              )}

              <div className="renice-control">
                <label className="renice-label" htmlFor="renice-input">
                  Nice
                </label>
                <input
                  id="renice-input"
                  type="number"
                  min={-20}
                  max={19}
                  value={reniceValue}
                  disabled={busy || isProtectedPid}
                  onChange={(e) => setReniceValue(Number(e.target.value))}
                  className="renice-input mono"
                />
                <button
                  type="button"
                  className="btn btn-secondary btn-sm"
                  disabled={busy || isProtectedPid}
                  onClick={() => void handleApplyRenice(reniceValue)}
                >
                  Renice
                </button>
                <button
                  type="button"
                  className="btn btn-ghost btn-sm"
                  disabled={busy || isProtectedPid}
                  title="Deprioritize background workload (nice +19)"
                  onClick={() => void handleApplyRenice(19)}
                >
                  +19
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
    </section>
  );
}
