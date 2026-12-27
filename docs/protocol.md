# WSLPlane Telemetry & IPC Protocol (Schema v1)

This document defines the versioned NDJSON wire protocol emitted by
the static `wslplane-collector` inside running x64 WSL2 distros and the Tauri v2
events and commands exposed by the Windows host daemon (`src-tauri/`).

## 1. Transport & Staging

- The Windows host embeds the verified `x86_64-unknown-linux-musl` executable with
  `include_bytes!`. Python is a test reference only. The host and collector share
  the measurement types in `shared/telemetry.rs`.
- The host never invokes `wsl.exe` unless `vmmemWSL` (or `vmmem`) is already
  detected in the Windows process table.
- For each distro returned by `wsl.exe --list --running --quiet`, the host pipes
  the executable to `sh -c` over stdin, with no dependency on Windows mounts.
  `agents/linux-agent/stage.sh` uses `mktemp`, checks the received byte count,
  applies mode `0700` and probes the temporary binary with `--help` before
  renaming it into place. This catches `noexec` on shells where root passes
  `test -x` despite the mount restriction. The probe exits before sampling or
  accepting control requests. A failed probe leaves the old file intact. The host tries
  root first, falling back to the default user and a separate `-user` path if
  staging fails. The normal primary launch is:

  ```text
  wsl.exe -d <distro> -u root --exec /tmp/wslplane-collector-v1 --interval 1.5 --governor
  ```

- Secondary distros sharing the same WSL2 utility VM use `--no-vm` in place of `--governor`
  so `/proc/meminfo` and `/proc/pressure/memory` are collected once per tick.
- Every `wsl.exe` invocation sets `CREATE_NO_WINDOW` (`0x08000000`) on Windows.

## 2. Linux Collector NDJSON Contract (`schema: 1`)

Each line written to stdout is a single JSON object matching `DistroSnapshot` in
`src-tauri/src/models.rs` and `src/types/telemetry.ts`.

```json
{
  "schema": 1,
  "ts_ms": 1795555740123,
  "distro": "Ubuntu",
  "is_root": true,
  "root_fs": {
    "total_bytes": 1081101176832,
    "used_bytes": 23622320128,
    "device_bytes": 1099511627776
  },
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
}
```

### Field Notes

- `root_fs` is optional and nullable for every distro, including secondary collectors. The collector multiplies the block counts from `statvfs("/")` by `f_frsize`, using `f_blocks - f_bfree` for usage. If available, `device_bytes` reports the size of the root block device from sysfs. Both capacity and filesystem usage are in bytes.

- `reclaimable_cache_kb`: `max(0, Cached - Shmem) + Buffers`. Linux `/proc/meminfo`'s
  `Cached` includes `Shmem` (`tmpfs`/IPC), which `drop_caches` cannot reclaim.
- `mem_source`: `"pss"` when read from `/proc/<pid>/smaps_rollup`; `"rss_fallback"`
  when reading `/proc/<pid>/smaps_rollup` is denied and `/proc/<pid>/statm`
  is used instead.
- `cpu_pct`: `null` on a process's first observed tick; percentage of one logical
  core on subsequent ticks (`delta_ticks / CLK_TCK / dt_sec * 100`).
- `gpu_active`: `true` if any open file descriptor in `/proc/<pid>/fd` resolves
  to `/dev/dxg*` or `/dev/nvidia*`.

## 3. Tauri Event Payloads (Rust -> Frontend)

| Event Name | Payload Type | Description |
| --- | --- | --- |
| `wslplane://host-metrics` | `HostMetrics` | Passive Windows RAM, `vmmemWSL` working set, unreturned balloon estimate, and running distro list. |
| `wslplane://distro-snapshot` | `DistroSnapshot` | Parsed NDJSON snapshot from a running distro's collector. |
| `wslplane://distro-stopped` | `{ "distro": string }` | Emitted when a previously active distro stops or WSL goes idle. |
| `wslplane://provider-error` | `{ "source": string, "message": string }` | Non-fatal provider staging/parsing diagnostic. |

### `HostMetrics` Payload

```json
{
  "ts_ms": 1795555740500,
  "host_total_kb": 33554432,
  "host_available_kb": 18432000,
  "host_used_kb": 15122432,
  "wsl_running": true,
  "vmmem_pid": 6120,
  "vmmem_name": "vmmemWSL",
  "vmmem_working_set_kb": 6291456,
  "linux_held_kb": 5295000,
  "unreturned_balloon_kb": 996456,
  "running_distros": ["Ubuntu"]
}
```

`linux_held_kb` is the sum of `app_anon_kb + shmem_kb + reclaimable_cache_kb + slab_reclaimable_kb + slab_unreclaimable_kb` from the latest `VmMetrics`.
`unreturned_balloon_kb` is `saturating_sub(vmmem_working_set_kb, linux_held_kb)`, representing guest pages already freed inside Linux that Hyper-V has not yet reclaimed back to Windows.

## 4. Tauri Commands (Frontend -> Rust)

All commands execute strictly in Rust; shell access is never granted to the webview.

| Command | Arguments | Returns | Notes |
| --- | --- | --- | --- |
| `inspect_vhdx` | none | `DiskScan` | Reads local WSL 2 disk metadata on Windows. [Details](storage.md) |
| `get_telemetry_state` | none | `TelemetrySnapshot` | Hydrates the UI immediately when the main window is opened or recreated. |
| `read_config` | `{ file }` | `ConfigDocument` | Reads one Windows configuration file. Missing files return empty text and a null revision. [Details](configuration.md) |
| `save_config` | `{ file, revision, text }` | `ConfigDocument` | Saves one revision and returns the new baseline. A null revision can only create a file. [Details](configuration.md) |
| `kill_process` | `{ distro, pid, signal: "TERM" \| "KILL" }` | `ActionResult` | Rejects `pid <= 1` and inactive distros. |
| `get_governor` | none | `GovernorStatus` | Reads the active rules, current reason and most recent decision. [Details](governor.md) |
| `set_governor` | `{ rules, confirmed }` | `GovernorStatus` | Validates the complete rule set. Automatic mode requires `confirmed: true`. [Details](governor.md) |
| `renice_process` | `{ distro, pid, priority: -20..=19 }` | `ActionResult` | Rejects `pid <= 1`, out-of-range priority, and inactive distros. |
| `list_container_sessions` | none | `string[]` | Reads named sessions from `wslc system info --format json`. [Details](containers.md) |
| `get_container_snapshot` | `{ session }` | `ContainerSnapshot` | Lists all containers, joins running stats by ID and returns up to 20 events from the last five minutes, newest first. [Details](containers.md) |
| `container_action` | `{ session, id, action }` | `string` | Accepts `logs`, `start`, `stop` or `restart`. Checks the 64-digit hex ID against a fresh list. [Details](containers.md) |
| `drop_caches` | `{ distro, level: 1 \| 3 }` | `ActionResult` | Runs `sync` then writes `1` (page cache) or `3` (page cache + dentries/inodes) to `/proc/sys/vm/drop_caches`. |
