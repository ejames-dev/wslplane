# WSLPlane roadmap

Updated 2026-12-26 · Latest release: [v0.1.0](https://github.com/ejames-dev/wslplane/releases/tag/v0.1.0) · [Reviewed `main` at `63d3ff3`](https://github.com/ejames-dev/wslplane/commit/63d3ff3db17e7fc3e78be55018a44c1b3a8d224b)

**Next milestone: verify the packaged Windows app without Python in the guest.** Two of the five roadmap objectives are on `main`. Three have draft implementations that conflict with `main`. The release groupings below are proposals, not published commitments.

| Original objective | Repository status | Next decision |
| --- | --- | --- |
| 1. WSL containers | [Draft #1](https://github.com/ejames-dev/wslplane/pull/1) | Can inspection distinguish a running session from a stopped one without waking it? |
| 2. Configuration editor | [Merged #2](https://github.com/ejames-dev/wslplane/pull/2), unreleased | Verify safe saves and conflict handling on Windows. |
| 3. Host-pressure governor | [Draft #3](https://github.com/ejames-dev/wslplane/pull/3) | Connect the policy to the Rust collector and test recovery across WSL restarts. |
| 4. VHDX storage | [Draft #4](https://github.com/ejames-dev/wslplane/pull/4) | Reuse the merged root measurements and test native Windows disk queries. |
| 5. Static Rust collector | [Merged #5](https://github.com/ejames-dev/wslplane/pull/5), unreleased | Verify the packaged binary on a Python-free x64 distro. |

## v0.2.0 proposal — Python-free monitoring and configuration

Ship the two merged features together. Do not require `wslc.exe` for the core dashboard. Add read-only storage inspection only if it passes its own checks before release.

### 1. Verify the static collector first

Use the [Windows verification guide](windows-verification.md) for test packages and the disposable-profile checklist.

- [x] Compare Rust and Python against a shared Schema v1 fixture and live primary and secondary samples. Cover PSS/RSS fallback, CPU deltas, cgroups, GPU detection and per-distro root usage.
- [x] Verify static x64 linkage and atomic stdin staging, including a truncated transfer. Pass the verified Linux artifact to Windows builds. [PR CI passed](https://github.com/ejames-dev/wslplane/actions/runs/51968530770), including native Windows host tests.
- [x] Exercise isolated Python-free Linux roots and `noexec` staging. Test primary selection, failed-primary recovery and stale VM removal separately from live WSL.
- [ ] On Windows x64, start the packaged app with WSL stopped. Confirm that opening the dashboard, closing to tray and reopening launch neither `wsl.exe` nor `wslc.exe`.
- [ ] Start a test distro manually with no Python and `automount=false`. Verify live process and memory updates, then stop it and check that stale rows disappear. Confirm staging errors are visible when `/tmp` cannot execute files.
- [ ] Run two distros. Verify one VM-wide memory sample stream, independent root measurements and automatic handover when the primary distro stops.

See [collector build instructions](../README.md#build-and-verify-the-linux-collector-x64-wsl2-or-linux) and the [transport protocol](protocol.md#1-transport--staging).

### 2. Verify the configuration editor

- [x] Open `.wslconfig` and `wslc/settings.yaml` independently, compare CPU and memory, validate syntax and detect conflicting edits. File operations and parser tests run in CI.
- [ ] With WSL stopped and a disposable Windows profile, open two missing files. Save one pane and verify only its file is created and WSL stays stopped.
- [ ] Round-trip comments, unrelated settings, BOM and line endings. Modify the file externally before saving; confirm that the external edit survives and the draft remains available. Verify discard confirmation.

See the [configuration guide](configuration.md).

### 3. Integrate read-only storage if ready — draft #4

- [ ] Reconcile the branch with `main`. Use the existing `root_fs` fields from the Rust collector rather than adding a second measurement path.
- [ ] Add Windows tests for a successful dynamic VHDX query and sparse allocation. Repeat the locked-file fallback check with running Ubuntu. Label Linux device capacity separately from Windows allocation, file length and virtual capacity.
- [ ] Test both alert thresholds: the gap must be **at least 4 GiB and at least 20% of allocation**. Suppress estimates for stopped or mismatched distros, stale samples and missing data. Skip fixed and differencing disks.
- [ ] Verify the dashboard never attaches, compacts or changes a disk. Explain that the allocation gap includes overhead and is not guaranteed savings.

## v0.3.0 proposal — opt-in controls and container inspection

Review each draft separately against the latest `main`. Keep the static collector and its CI artifact path when resolving conflicts. Neither feature should block the other if its live tests need more time.

### 4. Connect the governor — draft #3

The collector supports an optional request pipe. The merged Windows host does **not** enable automatic reclaim.

- [ ] Connect only the primary root collector. Start off, provide dry run, require confirmation for automatic mode and show the most recent decision. Never launch a distro to reclaim memory.
- [ ] Count fresh Windows memory recovery while WSL is stopped without sending requests. Replay stop, recovery, restart and renewed pressure. Require both recovery and cooldown before another attempt.
- [ ] For a late request, reject it and acknowledge the **requested** timestamp so the host distinguishes refusal from timeout. Test errors, missing acknowledgements and EOF with simulated writes.
- [ ] Verify stale, incomplete, non-root and secondary samples cannot trigger a write. Run a live dry run first. Limit automatic mode to page-cache requests over the existing pipe; never drop slab caches or kill processes.

### 5. Prove passive container inspection — draft #1

Use Windows with a compatible `wslc.exe`, an existing test session and a disposable container. The current development machine lacks the CLI; preview data alone cannot validate this feature.

- [ ] With only a container VM running, show the panel without starting an unrelated distro. With an ordinary distro running and no session, expanding the panel must create nothing.
- [ ] Check the selected session's VM state passively before reads. Prove that listing, polling, logs and events do not wake a stopped persistent session. If the state is unknown, pause queries.
- [ ] Compare running and exited containers with `wslc --session <name> container list --all --no-trunc --format json`. Match stats by full ID and compare events and logs with the CLI.
- [ ] Cancel and confirm start, stop and restart. Recheck identity and state before execution. Changing sessions must clear pending confirmations and logs.
- [ ] End the session and rescan. Confirm the distro dashboard remains usable. Collapse the panel or close to tray and verify that no new container queries start.

## Release checklist

- [ ] **Before tagging:** Align versions in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`. Update the [README](../README.md) and [changelog](../CHANGELOG.md) for what actually ships.
- [ ] **On the release candidate:** Run collector verification, frontend tests and production build, Windows host tests and `cargo check`. Record Windows, WSL and distro versions plus any skipped scenarios.
- [ ] **Before publishing:** Smoke-test the draft release’s NSIS, MSI and portable x64 builds, including tray reopen and explicit quit. Verify `SHA256SUMS.txt` against the packaged downloads.
