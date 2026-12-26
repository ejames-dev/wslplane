# WSLPlane roadmap

The [README](../README.md) lists five objectives for v0.2.0 and v0.3.0. This checklist tracks work after v0.1.0 in that order. Individual release assignments are still open.

## 1. WSL containers

Planned.

## 2. Side-by-side configuration editor — implemented, unreleased

- [x] Open `.wslconfig` and `wslc/settings.yaml` independently with WSL online or offline. Missing files stay absent until explicitly saved.
- [x] Compare CPU and memory settings while editing the full text. Check INI structure and YAML syntax.
- [x] Preserve comments and unrelated settings. Check for conflicting disk edits and confirm discarding a draft.
- [x] Exercise file operations with temporary files and test the frontend settings parser in CI.

See the [editor guide](configuration.md) for usage and [protocol](configuration.md#configuration-files) for file limits and save behavior.

## 3. Automated host-pressure governor

Planned.

## 4. VHDX bloat detection and sparse or compact alerts

Planned.

## 5. Static Rust musl collector — implemented, unreleased

- [x] Compare Rust and Python against the same Schema v1 fixture and live primary and secondary snapshots.
- [x] Preserve PSS/RSS fallback, CPU deltas, cgroups, GPU detection, root storage and the opt-in governor pipe.
- [x] Verify static x64 linkage and atomic stdin staging, including a truncated transfer.
- [x] Embed the verified binary in the host and connect Linux verification to Windows CI and release builds.
- [ ] Verify the packaged Windows app on a running x64 distro without Python, including live updates and secondary collection.

See the [build instructions](../README.md#build-and-verify-the-linux-collector-x64-wsl2-or-linux) and [transport protocol](protocol.md#1-transport--staging).
