import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { assessDisk, SCAN_INTERVAL_MS, type DiskScan } from "../disks";
import { formatKb, type TelemetrySnapshot } from "../types/telemetry";

type Props = Pick<TelemetrySnapshot, "host" | "distros"> & { preview: boolean };

const sample: DiskScan = {
  warnings: [],
  disks: [
    {
      distro: "Ubuntu",
      path: "C:\\WSL\\Ubuntu\\ext4.vhdx",
      file_bytes: 40 * 1024 ** 3,
      allocated_bytes: 40 * 1024 ** 3,
      virtual_bytes: 1024 ** 4,
      sparse: false,
      kind: "dynamic",
      warnings: [],
    },
  ],
};

function bytes(value: number | null | undefined) {
  return value == null ? "—" : formatKb(value / 1024);
}

export function DiskUsage({ preview, host, distros }: Props) {
  const [scan, setScan] = useState<(DiskScan & { at: number }) | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [revision, setRevision] = useState(0);
  const running = JSON.stringify([...host.running_distros].sort());
  const refresh = () => setRevision((n) => n + 1);

  useEffect(() => {
    if (preview) return;
    let cancelled = false;
    let timer: number | undefined;
    const at = Date.now();
    setBusy(true);
    invoke<DiskScan>("inspect_vhdx")
      .then((result) => {
        if (cancelled) return;
        setScan({ ...result, at });
        setError(null);
      })
      .catch((err) => {
        if (cancelled) return;
        setScan(null);
        setError(String(err));
      })
      .finally(() => {
        if (cancelled) return;
        setBusy(false);
        timer = window.setTimeout(refresh, SCAN_INTERVAL_MS);
      });
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [preview, running, revision]);

  const now = preview ? host.ts_ms : Date.now();
  const report = preview ? (host.wsl_running ? sample : null) : scan;
  const rows = (report?.disks ?? []).map((disk) => ({
    disk,
    ...assessDisk(disk, host, distros[disk.distro], scan?.at ?? now, now),
  }));
  const alerts = rows.filter((row) => row.alert).length;
  const partial = report?.warnings.length || rows.some(({ disk }) => disk.warnings.length);

  return (
    <details className="card disks">
      <summary>
        <span className="card-title">VHDX storage</span>
        <span className="pill pill-muted">
          {error
            ? "Scan failed"
            : report
              ? rows.length + (rows.length === 1 ? " disk" : " disks")
              : preview
                ? "Preview"
                : "Scanning…"}
        </span>
        {alerts > 0 && (
          <span className="pill pill-warn" role="status">
            {alerts} to review
          </span>
        )}
        <span className="card-subtitle">{partial ? "Partial measurements" : "Read-only"}</span>
      </summary>
      <div className="disk-heading">
        <span className="card-subtitle">
          {preview
            ? report
              ? "Sample measurements"
              : "Load Sample Snapshot to preview storage alerts."
            : scan
              ? "Windows scan at " + new Date(scan.at).toLocaleTimeString()
              : "Windows disk inspection"}
        </span>
        {!preview && (
          <button className="btn btn-sm" type="button" disabled={busy} onClick={refresh}>
            {busy ? "Scanning…" : "Refresh disks"}
          </button>
        )}
      </div>
      {error && <p role="alert">{error}</p>}
      {report?.warnings.map((warning, i) => (
        <p key={i}>{warning}</p>
      ))}
      {report && !rows.length && !partial && <p>No registered WSL 2 disks found.</p>}
      {rows.map(({ disk, root, gap, alert, running }) => (
        <section key={disk.distro} className="disk-row">
          <div className="disk-heading">
            <strong>{disk.distro}</strong>
            <span className="pill pill-muted">{disk.kind ?? "Unknown type"}</span>
            <span className="pill pill-muted">
              Sparse {disk.sparse == null ? "unknown" : disk.sparse ? "on" : "off"}
            </span>
            {!running && <span className="card-subtitle">Stopped</span>}
          </div>
          {disk.path && <p className="card-subtitle mono">{disk.path}</p>}
          <dl className="disk-metrics">
            <div>
              <dt>Windows allocated</dt>
              <dd>{bytes(disk.allocated_bytes)}</dd>
            </div>
            <div>
              <dt>File length</dt>
              <dd>{bytes(disk.file_bytes)}</dd>
            </div>
            <div>
              <dt>
                {disk.virtual_bytes == null && root?.device_bytes
                  ? "Linux device capacity"
                  : "VHDX capacity"}
              </dt>
              <dd>{bytes(disk.virtual_bytes ?? root?.device_bytes)}</dd>
            </div>
            <div>
              <dt>Linux root used / total</dt>
              <dd>{root ? bytes(root.used_bytes) + " / " + bytes(root.total_bytes) : "—"}</dd>
            </div>
            <div>
              <dt>Allocation gap</dt>
              <dd className={alert ? "accent-amber" : ""}>{bytes(gap)}</dd>
            </div>
          </dl>
          {alert && (
            <p className="accent-amber">
              <strong>Possible bloat.</strong> {alert} Back up the distro before maintenance.
            </p>
          )}
          {!root && (
            <p className="card-subtitle">
              {running
                ? "Waiting for a fresh Linux root sample."
                : "Bloat checks resume when the distro runs."}
            </p>
          )}
          {disk.warnings.map((warning, i) => (
            <p key={i} className="card-subtitle">
              {warning}
            </p>
          ))}
        </section>
      ))}
      {rows.length > 0 && (
        <p className="card-subtitle">
          The gap measures Windows allocation above Linux root usage. It includes overhead, so
          actual savings may be smaller. Alerts require at least 4 GiB and 20% of allocated space.
          WSLPlane never changes the disk.
        </p>
      )}
    </details>
  );
}
