# WSLPlane roadmap

Updated 2026-12-27 · Latest release: [v0.1.0](https://github.com/ejames-dev/wslplane/releases/tag/v0.1.0)

**Next milestone: review the verified preview for release scope.** All five objectives have been integrated for testing. Integration does not imply release readiness.

| Original objective | Repository status | Next decision |
| --- | --- | --- |
| 1. WSL containers | [Integrated #1](https://github.com/ejames-dev/wslplane/pull/1) | Check concurrent session shutdown and switching. |
| 2. Configuration editor | [Merged #2](https://github.com/ejames-dev/wslplane/pull/2), unreleased | Repeat editor checks on the release candidate. |
| 3. Host-pressure governor | [Integrated #3](https://github.com/ejames-dev/wslplane/pull/3) | Keep automatic reclaim off by default. |
| 4. VHDX storage | [Integrated #4](https://github.com/ejames-dev/wslplane/pull/4) | Check locked-disk fallback with running Ubuntu. |
| 5. Static Rust collector | [Merged #5](https://github.com/ejames-dev/wslplane/pull/5), unreleased | Repeat the Alpine handover test on the release candidate. |

## v0.2.0 proposal — Python-free monitoring and configuration

Prioritize monitoring and configuration. Do not require `wslc.exe` for the core dashboard. Add read-only storage inspection only if it passes its own checks before release.

### 1. Verify the static collector first

See the [Windows verification guide](windows-verification.md) for reproducible scenarios. [Installer and editor checks](https://github.com/ejames-dev/wslplane/actions/runs/52159925222) used the `e57099b` preview. [Live guest, governor and container checks](https://github.com/ejames-dev/wslplane/actions/runs/52160998488) used the `73ea378` portable build. The live jobs ran on Windows build 26100 with WSL 3.0.5.0, kernel 6.18.58.1 and Alpine 3.22.2 x64.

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
- [ ] Repeat the locked-file fallback check with running Ubuntu. Label Linux device capacity separately from Windows allocation, file length and virtual capacity.
- [x] Test both alert thresholds: the gap must be **at least 4 GiB and at least 20% of allocation**. Suppress estimates for stopped or mismatched distros, stale samples and missing data. Skip fixed and differencing disks.
- [ ] Verify the dashboard never attaches, compacts or changes a disk. Explain that the allocation gap includes overhead and is not guaranteed savings.

## v0.3.0 proposal — opt-in controls and container inspection

Both features are integrated early for verification. Check them independently before shipping.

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
- [ ] Check a session stopping between discovery and a concurrent poll or logs request. An observed process is not an atomic lease.
- [x] Match live list and stats by full ID in the fixture, check running and exited states, a known log message and recent events in the dashboard.
- [ ] Compare event and log ordering with the CLI across multiple containers.
- [x] Cancel and confirm start, stop and restart. Recheck identity and state before execution.
- [ ] Changing sessions must clear pending confirmations and logs.
- [x] End the session and rescan. Check the idle distro view and verify that no new container queries start while collapsed.

## Release checklist

- [ ] **Before tagging:** Align versions in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`. Update the [README](../README.md) and [changelog](../CHANGELOG.md) for what actually ships.
- [ ] **On the release candidate:** Run collector verification, frontend tests and production build, Windows host tests and `cargo check`. Record Windows, WSL and distro versions plus any skipped scenarios.
- [ ] **Before publishing:** Smoke-test the draft release’s NSIS, MSI and portable x64 builds, including tray reopen and explicit quit. Verify `SHA256SUMS.txt` against the packaged downloads.
