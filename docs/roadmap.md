# WSLPlane roadmap

The [README](../README.md) lists five objectives for v0.2.0 and v0.3.0. This checklist tracks work after v0.1.0 in that order. Individual release assignments are still open.

## 1. WSL containers — in progress

- [x] Discover existing sessions on demand and explicitly target the selected session.
- [x] Match CPU, memory and PID statistics to containers by full ID. Show recent events and fetch logs on request.
- [x] Confirm start, stop and restart in the UI. Recheck the target and its state in Rust.
- [x] Add sample data and tests for missing data, malformed output, command arguments and the stopped-host guard.
- [ ] Verify on Windows with a compatible `wslc.exe` before release.

See the [container guide](containers.md) for usage and commands.

### Live verification

1. With WSL stopped, verify that opening WSLPlane starts neither CLI. With a running distro and no container session, expand the panel and verify that it creates no session.
2. In an existing test session, compare running and exited containers with `wslc --session <name> container list --all --no-trunc --format json`. Check statistics, events and log output against the CLI.
3. Use a disposable container to cancel and confirm each lifecycle action. Check that changing sessions clears pending confirmation and log output.
4. End the session, rescan and confirm the distro dashboard stays live. Collapse the panel or close to tray and check that no new container queries start.

## 2. Side-by-side configuration editor

Planned.

## 3. Automated host-pressure governor

Planned.

## 4. VHDX bloat detection and sparse or compact alerts

Planned.

## 5. Static Rust musl collector

Compare output against the Python collector and Schema v1 fixtures before switching the embedded agent.
