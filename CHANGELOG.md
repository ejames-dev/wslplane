# Changelog

All notable changes to **WSLPlane** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.0] - Unreleased

### Added
- A side-by-side editor for `.wslconfig` and `wslc/settings.yaml`, with validation, external edit detection and independent saves.
- Read-only VHDX measurements and allocation-gap alerts for dynamic disks with fresh, matching Linux samples. No automatic disk maintenance.
- An optional host-pressure governor with dry-run decisions, sustained thresholds and cooldown. Automatic reclaim is off on launch and requires confirmation.
- On-demand `wslc` session inspection, container stats, recent events, log tails and confirmed start, stop and restart actions. Requires a compatible Windows container CLI.

### Changed
- Replaced the runtime Python collector with an embedded static x64 Linux executable. The Schema v1 protocol stays compatible. Python remains a development reference only.
- One primary distro supplies VM memory counters. Each running distro reports its own processes and root usage. A surviving collector takes over after the primary exits.

### Fixed
- Failed staging on a `noexec` mount now reports the execution problem before replacing a previous collector. Distro-specific errors remain visible alongside healthy guests.
- Unavailable or ambiguous container VM evidence suppresses queries. Checks are repeated before scoped commands, but cannot guarantee atomicity with concurrent shutdown.

## [0.1.0] - 2026-11-28

### Added
- **Passive Windows Host & `vmmemWSL` Watcher (`src-tauri/src/watcher.rs`):** Polls Windows physical RAM and `vmmemWSL` / `vmmem` working set via `sysinfo` and strictly refuses to invoke `wsl.exe` while WSL2 is stopped.
- **Unreturned Hyper-V Balloon Attribution (`src-tauri/src/models.rs`, `src/components/HostMemoryCard.tsx`):** Separates Windows Free RAM, active Linux-held RAM, and guest pages still held by `vmmemWSL` awaiting Hyper-V balloon reclaim.
- **Linux VM Memory X-Ray (`agents/linux-agent/collector.py`, `src/components/MemoryXRayBar.tsx`):** Zero-dependency Python `/proc` NDJSON collector (Schema v1) staged atomically into `/tmp/wslplane-collector-v1.py` over stdin (works with `automount=false`), reporting `Anon`, `Shmem` (excluded from reclaimable cache), `Reclaimable Cache`, `Slab` (`SReclaimable` / `SUnreclaim`), swap, and Linux PSI memory pressure (`avg10`).
- **Collapsible Cgroup + PSS Workload Tree (`src/components/WorkloadTree.tsx`):** Groups processes by cgroup v2 path, prefers `PSS` via `/proc/<pid>/smaps_rollup` with automatic `RSS` fallback, supports search/sort/GPU-only filtering, and badges processes holding `/dev/dxg` or `/dev/nvidia*` file descriptors.
- **Validated Manual Controls (`src-tauri/src/commands.rs`, `src/components/ActionBar.tsx`):** Rust-side Tauri v2 commands with strict input validation (`pid > 1`, active distro check, `nice -20..=19`, `drop_caches` `1` or `3`) and zero shell permissions exposed to the webview.
- **Low-Overhead System Tray (`src-tauri/src/tray.rs`):** Live `vmmem` / balloon / host-free tooltip, quick cache-drop menu actions, and destroy-window-on-close so WebView2 memory is released when closed to tray.
- **Windows Release Packaging (`.github/workflows/release.yml`):** Automated Windows builds producing NSIS installer (`.exe`), MSI installer (`.msi`), portable archive (`.zip`), and `SHA256SUMS.txt`.
