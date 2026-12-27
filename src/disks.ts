import type { DistroSnapshot, HostMetrics } from "./types/telemetry";

export interface Disk {
  distro: string;
  path: string | null;
  file_bytes: number | null;
  allocated_bytes: number | null;
  virtual_bytes: number | null;
  sparse: boolean | null;
  kind: "dynamic" | "fixed" | "differencing" | null;
  warnings: string[];
}

export interface DiskScan {
  disks: Disk[];
  warnings: string[];
}

export const SCAN_INTERVAL_MS = 60_000;
const SAMPLE_MAX_AGE_MS = 10_000;

export function assessDisk(
  disk: Disk,
  host: HostMetrics,
  sample: DistroSnapshot | undefined,
  scannedAt: number,
  now: number,
) {
  const running = host.wsl_running && host.running_distros.includes(disk.distro);
  const age = now - (sample?.ts_ms ?? 0);
  const fs = sample?.root_fs;
  const root =
    running &&
    sample?.distro === disk.distro &&
    age >= 0 &&
    age <= SAMPLE_MAX_AGE_MS &&
    fs &&
    Number.isSafeInteger(fs.total_bytes) &&
    Number.isSafeInteger(fs.used_bytes) &&
    fs.total_bytes > 0 &&
    fs.used_bytes >= 0 &&
    fs.used_bytes <= fs.total_bytes
      ? fs
      : null;
  const allocated = disk.allocated_bytes;
  const fresh = now >= scannedAt && now - scannedAt <= SCAN_INTERVAL_MS + SAMPLE_MAX_AGE_MS;
  // Neither the virtual capacity nor the logical file length represents occupied space.
  const gap =
    fresh && disk.kind === "dynamic" && root && allocated !== null && Number.isSafeInteger(allocated) && allocated >= 0
      ? Math.max(0, allocated - root.used_bytes)
      : null;
  let alert = null;
  if (gap !== null && allocated !== null && gap >= 4 * 1024 ** 3 && gap >= allocated * 0.2) {
    alert = disk.sparse === false
      ? "Review sparse mode and offline compaction."
      : "Review offline compaction.";
  }
  // Only substitute a fresh device size when Windows cannot read the VHDX.
  // Keep the source label with the value, even for a partial disk scan.
  const device = root?.device_bytes;
  const capacity =
    disk.virtual_bytes == null && device != null && Number.isSafeInteger(device) && device > 0
      ? { label: "Linux device capacity", bytes: device }
      : { label: "VHDX capacity", bytes: disk.virtual_bytes };
  return { running, root, gap, alert, capacity };
}
