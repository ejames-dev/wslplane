import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { formatKb, formatPct, type HostMetrics, type VmMetrics } from "../types/telemetry";

type Mode = "off" | "dry_run" | "automatic";

const fields = [
  ["available_pct", "Available RAM (%)", 1, 30],
  ["min_cache_mib", "Minimum cache (MiB)", 64, 65536],
  ["hold_seconds", "Sustain for (s)", 5, 120],
  ["cooldown_seconds", "Cooldown (s)", 60, 3600],
] as const;

type Thresholds = Record<(typeof fields)[number][0], number>;
type Rules = Thresholds & { mode: Mode };
interface Status {
  rules: Rules;
  reason: string;
  last: {
    ts_ms: number;
    distro: string;
    available_kb: number;
    cache_kb: number;
    result: string;
  } | null;
}

const previewStatus: Status = {
  rules: {
    mode: "off",
    available_pct: 10,
    min_cache_mib: 512,
    hold_seconds: 10,
    cooldown_seconds: 300,
  },
  reason: "Automatic reclaim is disabled.",
  last: null,
};
const modeLabels = { off: "Off", dry_run: "Dry run", automatic: "Automatic" };

interface Props {
  preview: boolean;
  host: HostMetrics;
  vm: VmMetrics | null;
}

export function Governor({ preview, host, vm }: Props) {
  const [status, setStatus] = useState<Status | null>(preview ? previewStatus : null);
  const [draft, setDraft] = useState<Thresholds | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [readError, setReadError] = useState("");
  const mode = status?.rules.mode;

  useEffect(() => {
    if (preview || saving || mode === "off") return;
    let active = true;
    let timer: number;
    async function refresh() {
      try {
        const current = await invoke<Status>("get_governor");
        if (!active) return;
        setStatus(current);
        setReadError("");
      } catch (err) {
        if (active) setReadError(String(err));
      }
      if (active) timer = window.setTimeout(refresh, 2000);
    }
    void refresh();
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [preview, saving, mode]);

  if (!status || !mode)
    return readError ? (
      <p role="alert" className="accent-amber">
        {readError}
      </p>
    ) : null;

  const values = draft ?? status.rules;
  const invalid = fields.find(
    ([key, , min, max]) => !Number.isInteger(values[key]) || values[key] < min || values[key] > max,
  );
  const changed = fields.some(([key]) => values[key] !== status.rules[key]);
  const last = status.last;

  async function apply(next: Mode) {
    if (!status || saving || (next !== "off" && invalid)) return;
    if (next === "automatic" && !confirming) {
      setConfirming(true);
      return;
    }
    const rules = { ...(next === "off" ? status.rules : values), mode: next };
    setSaving(true);
    setConfirming(false);
    setError("");
    try {
      const updated = preview
        ? {
            ...status,
            rules,
            reason:
              next === "off"
                ? previewStatus.reason
                : "Preview · simulate a low-memory sample below.",
          }
        : await invoke<Status>("set_governor", { rules, confirmed: next === "automatic" });
      setStatus(updated);
      setReadError("");
      setDraft(null);
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  }

  function simulate() {
    if (!preview || !status || !vm || !host.wsl_running) return;
    const cache = vm.reclaimable_cache_kb;
    const enough = cache >= status.rules.min_cache_mib * 1024;
    setStatus({
      ...status,
      reason: enough
        ? "Preview · simulated sustained pressure."
        : "Preview · cache is below the minimum.",
      last: enough
        ? {
            ts_ms: Date.now(),
            distro: host.running_distros[0],
            available_kb: Math.floor((host.host_total_kb * status.rules.available_pct) / 100),
            cache_kb: cache,
            result: "Preview · would drop page cache.",
          }
        : null,
    });
  }

  return (
    <details
      className="card governor"
      onToggle={(event) => {
        if (!event.currentTarget.open) setConfirming(false);
      }}
    >
      <summary>
        <span className="card-title">Host-pressure governor</span>
        <span
          className={`pill ${mode === "automatic" ? "pill-warn" : mode === "dry_run" ? "pill-active" : "pill-muted"}`}
        >
          {modeLabels[mode]}
        </span>
        <span className="card-subtitle">{readError ? "Status unavailable" : status.reason}</span>
      </summary>
      <p>
        When Windows available RAM stays at or below the limit and WSL has enough reclaimable cache,
        the governor can drop the VM’s page cache once. Dry run records the decision without
        changing memory.
      </p>
      <div className="governor-fields">
        {fields.map(([key, label, min, max]) => (
          <label key={key}>
            {label}
            <input
              type="number"
              min={min}
              max={max}
              step={1}
              className="renice-input mono"
              value={Number.isNaN(values[key]) ? "" : values[key]}
              disabled={saving}
              aria-invalid={invalid?.[0] === key}
              onChange={(e) => {
                setDraft({ ...values, [key]: e.currentTarget.valueAsNumber });
                setConfirming(false);
              }}
            />
          </label>
        ))}
      </div>
      {invalid && (
        <p role="alert" className="accent-amber">
          {invalid[1]} requires a whole number from {invalid[2]} to {invalid[3]}.
        </p>
      )}
      <p className="muted">
        Available now{" "}
        <strong>
          {host.host_total_kb
            ? formatPct((host.host_available_kb * 100) / host.host_total_kb)
            : "—"}
        </strong>
        {" · "}Reclaimable cache <strong>{formatKb(vm?.reclaimable_cache_kb)}</strong>
        {" · "}Before another trigger, available RAM must reach {status.rules.available_pct + 3}%
        and the cooldown must expire.
      </p>
      {changed && (
        <p className="accent-amber">
          Edits are pending. The current mode keeps its previous settings until you apply them.
        </p>
      )}
      {confirming && (
        <p className="accent-amber" role="alert">
          Enable automatic page-cache drops across WSL? Rebuilding the cache can slow workloads. The
          governor stays active in the tray until you turn it off or quit WSLPlane.
        </p>
      )}
      <div className="governor-controls">
        <button
          className="btn btn-emerald"
          disabled={!!invalid || saving || (mode === "dry_run" && !changed)}
          onClick={() => void apply("dry_run")}
        >
          {mode === "dry_run" ? "Apply dry run" : "Start dry run"}
        </button>
        {preview ? (
          <button
            className="btn"
            disabled={!vm || !host.wsl_running || mode !== "dry_run" || changed}
            onClick={simulate}
          >
            Simulate pressure
          </button>
        ) : (
          <button
            className="btn btn-warn"
            disabled={!!invalid || saving || (mode === "automatic" && !changed)}
            onClick={() => void apply("automatic")}
          >
            {confirming
              ? "Confirm automatic reclaim"
              : mode === "automatic"
                ? "Apply automatic rules"
                : "Enable automatic…"}
          </button>
        )}
        {confirming && (
          <button className="btn" onClick={() => setConfirming(false)}>
            Cancel
          </button>
        )}
        {changed && (
          <button
            className="btn btn-ghost"
            disabled={saving}
            onClick={() => {
              setDraft(null);
              setConfirming(false);
            }}
          >
            Reset edits
          </button>
        )}
        {mode !== "off" && (
          <button
            className="btn btn-danger-outline"
            disabled={saving}
            onClick={() => void apply("off")}
          >
            Turn off
          </button>
        )}
      </div>
      <p className="card-subtitle">
        {preview
          ? "Browser preview only. Load a sample snapshot to simulate pressure."
          : "Runs in the tray. Each app launch starts with the governor off."}
      </p>
      {(error || readError) && (
        <p role="alert" className="accent-amber">
          {error || readError}
        </p>
      )}
      {last && (
        <div className="governor-last" role="status">
          <strong>{last.result}</strong>{" "}
          <span className="muted">
            {new Date(last.ts_ms).toLocaleTimeString()} · {last.distro} ·{" "}
            {formatKb(last.available_kb)} available · {formatKb(last.cache_kb)} cache
          </span>
        </div>
      )}
    </details>
  );
}
