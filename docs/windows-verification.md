# Windows x64 verification

Use a disposable Windows profile and test distros. Do not shut down a working WSL VM or edit a real profile to run these checks. Record the commit, Windows and WSL versions, distro names, package type, and observed result for each case. Do not include process command lines or personal settings in shared logs.

## Build without publishing

Open **Actions → Release → Run workflow** and select the revision to test. A manual run builds the NSIS, MSI and portable packages but cannot run the draft-release job. It does not change version numbers, push a tag or publish a release. Download the `wslplane-windows-<version>-preview-<sha>` artifact. The installers retain their normal package names and internal version, so keep the extracted directory separate from release downloads.

Leave `preview_run` blank for a new build. To retest the same artifacts with an updated harness, supply the numeric Actions run ID of a completed manual Release run from `main`. The logs identify the original package commit.

The default `live_wsl: installers` selection downloads the artifact on three fresh GitHub-hosted Windows runners. The jobs verify checksums, install or extract one package each, inspect the real WebView2 dashboard and editor via Windows UI Automation, and drive the native tray callback and Quit menu command. They watch for WSL CLI child processes and verify both settings files survive removal. These tests require an idle runner with no existing settings. They do not simulate a live WSL distro, validate shell icon placement, or cover interactive installer prompts.

From the extracted artifact directory, verify all downloads before running them:

```powershell
Get-Content .\SHA256SUMS.txt | ForEach-Object {
    $expected, $name = $_ -split '  ', 2
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $name -ErrorAction Stop).Hash -ne $expected) {
        throw "Checksum mismatch: $name"
    }
}
```

## Disposable live WSL2 scenarios

Choose **Actions → Release → Run workflow**. For a release candidate, select `candidate` to build once and run **all seven checks** on separate Windows hosts. With the GitHub CLI:

```sh
gh workflow run release.yml --ref main -f live_wsl=candidate
```

The default `installers` checks NSIS, MSI and portable packages. Each of the four live scenarios below checks the portable app through UI Automation. Select an individual scenario, `both` for `guests` + `containers`, or `edge` for `ubuntu` + `sessions`. To repeat checks without rebuilding, supply `preview_run` with a completed manual Release run ID from `main` containing the Windows preview artifact. This tests the **original binary**, not newer app changes on the selected branch.

Use only fresh GitHub-hosted Windows x64 runners. Do not run these scripts on a development PC. The runner needs working WSL2, WebView2 and the Windows container CLI. All seven jobs check package hashes and the displayed version against the portable filename. Live jobs also verify the pinned x64 rootfs SHA-256. Host Python edits the tar archive without extracting symlinks on Windows.

- **`guests`** imports the Python-free Alpine 3.22.2 minirootfs as `PlaneFirst`, `PlaneNext` and `PlaneNoExec` with Windows automount disabled. It checks the live memory view, single primary and secondary command lines, distinct root usage after a 128 MiB write, removal and promotion after stopping `PlaneFirst`, and a visible diagnostic with no leftover binary on a private `noexec` mount. Before stopping `PlaneFirst`, the harness sets the disposable runner’s default to `PlaneNext`. A [control run without WSLPlane](https://github.com/ejames-dev/wslplane/actions/runs/52160845452) also observed the stopped default guest running again while a runner service invoked WSL. The harness checks the stopped guest stays absent after handover. Only successfully imported guests are unregistered. The test waits for normal WSL idle, without `wsl --shutdown`.
- **Governor:** the guest scenario selects **dry run only**, 30% available, 64 MiB cache, five seconds sustained. It touches memory in bounded chunks on the disposable runner, targeting 28% available. It aborts on the allocation/time limits or inadequate headroom. The test checks the recorded decision, turns the governor off and releases the allocation. It never requests a cache drop.
- **`containers`** intentionally creates a fresh session by importing the same local tar and launching a single test container. It compares CLI and UI observations, checks logs, recent events, cancel/confirm actions and polling on collapse, then terminates only the fixture session and rescans. Process-start events distinguish the app's CLI calls from fixture setup. No distro VM should appear.
- **`ubuntu`** imports Ubuntu Base 24.04.5. While running, the guest may allow Windows to read VHDX metadata. In that case expect **VHDX capacity**, not **Linux device capacity**. Before stopping Ubuntu, the harness switches the runner default to a disposable `PlaneStandby` import to isolate background probes. The UI checks target the named Ubuntu disk. After it detaches, the harness takes an exclusive read handle, checks that metadata becomes unavailable without a bloat alert, releases the handle, refreshes, and compares the offline disk SHA-256 before and after. It never forces a lock on an attached disk.
- **`sessions`** prepares storage by importing the local Alpine image, terminating the fixture session, and moving only its newly created storage. It runs two sessions, switches with a log tail and pending Stop confirmation open, and checks neither survives the switch. It ends the selected session during active polling, checks that polling pauses and rescans to recover the other session without starting a distro.

These checks do not force a stop in the exact interval between the process check and CLI execution. They do not exercise automatic cache drops or prove that every Windows build locks attached disks the same way.

## Packaged app checks

1. **Cold start.** With WSL already stopped, monitor Windows process creation for `wsl.exe` and `wslc.exe` launched by WSLPlane. Open the portable app, wait through several host polls, close to tray and reopen. Expect the idle view and no launches. Do not run a WSL CLI to check idle status during the measurement.
2. **Offline editing.** In the disposable profile, start with both configuration files absent. Open Configuration, save one example and verify that only that file appears. Repeat with comments, unrelated keys, a BOM and CRLF. Modify the file externally after loading it, then try to save. The external change must survive and the draft must remain available. Check Cancel, Keep editing and Discard. Leave the test settings out of subsequent distro tests. See the [editor guide](configuration.md).
3. **Python-free guest.** Manually start a test x64 distro without Python and with Windows automount disabled. Confirm live process and VM telemetry. In a separate test image with `/tmp` mounted `noexec`, expect a visible permission diagnostic, not a silent empty table. Do not weaken mount policy to make the test pass.
4. **Handover.** Start two working distros. Close the primary test distro and confirm its rows vanish, the other distro remains selectable and the VM graph resumes. Also check a failing first distro alongside a working second one: the working distro must supply VM telemetry without hiding the failed distro's error. Stop both test distros and verify the idle view returns.
5. **Packaging.** Quit explicitly from the tray. Repeat the cold-start, close, reopen and quit checks for NSIS and MSI installs in separate clean profiles or VM snapshots. Check that uninstalling does not remove the two user configuration files.

## Linux preflight, not a substitute for the packaged tests

After [building the collector](../README.md#build-and-verify-the-linux-collector-x64-wsl2-or-linux), run `python3 agents/linux-agent/verify_guest.py` on Linux x64 with Bubblewrap, `unshare`, `mount` and unprivileged user namespaces available. The tests run the binary as the only executable in two isolated filesystems with different root capacities and check the staging error on a private `noexec` tmpfs. They do not register, start or stop WSL distros. If the machine prohibits user namespaces, use a compatible test machine rather than changing the host policy.
