# WSLPlane roadmap

The [README](../README.md) lists five objectives for v0.2.0 and v0.3.0. This checklist tracks work after v0.1.0 in that order. Individual release assignments are still open.

## 1. WSL containers

Planned.

## 2. Side-by-side configuration editor

Planned.

## 3. Automated host-pressure governor — implemented, unreleased

- [x] Replay Windows and VM samples in dry-run mode. Verify that stopped WSL, stale samples and non-root collectors produce no requests.
- [x] Add configurable pressure, cache, duration and cooldown rules. Require recovery before rearming.
- [x] Keep the governor off by default, require confirmation for automatic mode and show the most recent result.
- [x] Send only page-cache requests over the existing collector pipe. Test acknowledgements, errors and timeouts with simulated writes.

See the [governor guide](governor.md) and [protocol](governor.md#host-pressure-governor). Live performance and the amount of RAM returned to Windows depend on the workload.

## 4. VHDX bloat detection and sparse or compact alerts

Planned.

## 5. Static Rust musl collector

Compare output against the Python collector and Schema v1 fixtures before switching the embedded agent.
