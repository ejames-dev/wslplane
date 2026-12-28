# WSLPlane roadmap

Updated 2026-12-27 · Latest release: [v0.1.0](https://github.com/ejames-dev/wslplane/releases/tag/v0.1.0)

**0.2.0 release candidate, not yet published.** All five integrated features are present in the candidate. The core dashboard works without `wslc.exe`. Container inspection is on demand. The governor is off on every launch.

## v0.2.0 — monitoring, configuration and optional controls

### 1. Verify the static collector first

See the [Windows verification guide](windows-verification.md) for reproducible scenarios. [Candidate checks at `e4893f0`](https://github.com/ejames-dev/wslplane/actions/runs/52177793558) covered all three packages, Alpine guest handover, a governor dry run at 27.4% available RAM, Ubuntu storage and multi-session recovery. The [single-session lifecycle job](https://github.com/ejames-dev/wslplane/actions/runs/52177793558/job/161373178125) passed on the same artifact after retrying a stalled runner. The live jobs used Windows build 26100, WSL 3.0.5.0, kernel 6.18.58.1, Alpine 3.22.2 and Ubuntu Base 24.04.5 x64. No automatic cache drop was requested.

- [x] Compare Rust and Python against a shared Schema v1 fixture and live primary and secondary samples. Cover PSS/RSS fallback, CPU deltas, cgroups, GPU detection and per-distro root usage.
- [x] Verify static x64 linkage and atomic stdin staging, including a truncated transfer. Pass the verified Linux artifact to Windows builds. [PR CI passed](https://github.com/ejames-dev/wslplane/actions/runs/51968530770), including native Windows host tests.
- [x] Exercise isolated Python-free Linux roots and `noexec` staging. Test primary selection, failed-primary recovery and stale VM removal separately from live WSL.
- [x] On Windows x64, start the packaged app with WSL stopped. Confirm that opening the dashboard, closing to tray and reopening launch neither `wsl.exe` nor `wslc.exe`.
- [x] Start a test distro manually with no Python and `[automount] enabled=false`. Verify live process and memory updates, then stop it and check that stale rows disappear. Confirm staging errors are visible when `/tmp` cannot execute files.
- [x] Run two distros. Verify one VM-wide memory sample stream, independent root measurements and automatic handover when the primary distro stops.

See [collector build instructions](../README.md#build-and-verify-the-linux-collector-x64-wsl2-or-linux) and the [transport protocol](protocol.md#1-transport--staging).

### 2. Verify the configuration editor

- [x] Open `.wslconfig` and `wslc/settings.yaml` independently, compare CPU and memory, validate syntax and detect conflicting edits. File operations and parser tests run in CI.
- [x] With WSL stopped and a disposable Windows profile, open two missing files. Save one pane and verify only its file is created and WSL stays stopped.
- [x] Round-trip comments, unrelated settings, BOM and line endings. Modify the file externally before saving; confirm that the external edit survives and the draft remains available. Verify discard confirmation.

See the [configuration guide](configuration.md).

### 3. Verify read-only storage — #4

- [x] Reconcile the branch with `main`. Use the existing `root_fs` fields from the Rust collector rather than adding a second measurement path.
- [x] Use native Windows fixtures for dynamic, locked and sparse file measurements.
- [x] Check Ubuntu Base 24.04.5 locked offline, unlocked after refresh, and online. The hosted runner could read the attached VHDX. The offline sharing violation produced a partial scan without an alert.
- [x] Test **Linux device capacity** with simulated unavailable Windows metadata and a fresh, matching sample. Stale, invalid and mismatched samples supply no capacity.
- [ ] Verify the fallback on a host where an attached disk denies metadata access. Do not force a lock on a running guest.
- [x] Test both alert thresholds: the gap must be **at least 4 GiB and at least 20% of allocation**. Suppress estimates for stopped or mismatched distros, stale samples and missing data. Skip fixed and differencing disks.
- [x] Review metadata-only disk access and compare the offline Ubuntu disk hash across refreshes. Explain that the gap includes overhead and is not guaranteed savings.

### 4. Verify the governor — #3

The collector supports an optional request pipe. The Windows host defaults to off; automatic mode requires explicit confirmation.

- [x] Connect only the primary root collector. Start off, provide dry run, require confirmation for automatic mode and show the most recent decision. Never launch a distro to reclaim memory.
- [x] Count fresh Windows memory recovery while WSL is stopped without sending requests. Replay stop, recovery, restart and renewed pressure. Require both recovery and cooldown before another attempt.
- [x] For a late request, reject it and acknowledge the **requested** timestamp so the host distinguishes refusal from timeout. Test errors, missing acknowledgements and EOF with simulated writes.
- [x] Verify stale, incomplete, non-root and secondary samples cannot trigger a write. Run a live dry run first. Limit automatic mode to page-cache requests over the existing pipe; never drop slab caches or kill processes.

### 5. Prove passive container inspection — #1

Use Windows with a compatible `wslc.exe`, an existing test session and a disposable container. The hosted `containers` job creates its own disposable test session.

- [x] With only a container VM running, show the panel without starting an unrelated distro. With an ordinary distro running and no session, expanding the panel must create nothing.
- [x] Check session VM state before queries. Terminate the fixture session, rescan and verify no new CLI launch or VM appears.
- [ ] Force a stop in the exact interval between process observation and CLI launch. The concurrent shutdown test does not guarantee this timing.
- [x] Match live list and stats by full ID in the fixture, check running and exited states, a known log message and recent events in the dashboard.
- [ ] Compare event and log ordering with the CLI across multiple containers.
- [x] Cancel and confirm start, stop and restart. Recheck identity and state before execution.
- [x] Changing sessions clears pending confirmations and logs. With two live sessions, end the selected one during polling, verify polling pauses and recover the surviving session.
- [x] End the session and rescan. Check the idle distro view and verify that no new container queries start while collapsed.

## Release checklist

- [x] **Before tagging:** Align versions in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`. Update the [README](../README.md) and [changelog](../CHANGELOG.md) for what actually ships.
- [x] **On the release candidate:** [CI at `e4893f0`](https://github.com/ejames-dev/wslplane/actions/runs/52177799758) passed collector verification, 11 frontend tests, production build, 39 host tests, the separate native disk fixture and `cargo check`. Live versions and coverage limits are recorded above.
- [ ] **Before publishing:** Smoke-test the draft release’s NSIS, MSI and portable x64 builds, including tray reopen and explicit quit. Verify `SHA256SUMS.txt` against the packaged downloads.
