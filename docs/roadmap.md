# WSLPlane roadmap

The [README](../README.md) lists five objectives for v0.2.0 and v0.3.0. This checklist tracks work after v0.1.0 in that order. Individual release assignments are still open.

## 1. WSL containers

Planned.

## 2. Side-by-side configuration editor

Planned.

## 3. Automated host-pressure governor

Planned.

## 4. VHDX bloat detection and sparse or compact alerts — implemented, unreleased

- [x] Inspect registered local WSL 2 disks without attaching them or starting a distro.
- [x] Separate Windows allocation, file length, virtual capacity and Linux root usage.
- [x] Show sparse status and advisory alerts. Suppress comparisons for stopped distros and stale samples.
- [x] Test threshold boundaries, unavailable measurements and path checks. Verify the locked-disk fallback with running Ubuntu.

See the [storage guide](storage.md) and [protocol](storage.md#vhdx-storage).

## 5. Static Rust musl collector

Compare output against the Python collector and Schema v1 fixtures before switching the embedded agent.
