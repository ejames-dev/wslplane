# WSLPlane

WSLPlane is a Windows x64 tray app for understanding how much memory WSL2 holds, which Linux workloads use it, and how much space distro disks occupy on Windows. It watches Windows processes first instead of starting WSL to check its status.

**0.2.0 release candidate.** This README describes the candidate, not necessarily the [latest published release](https://github.com/ejames-dev/wslplane/releases/latest). See the [changelog](CHANGELOG.md) and [verification checklist](docs/roadmap.md).

## Monitoring

- **Memory:** Compare Windows available RAM and the `vmmemWSL` working set with Linux anonymous memory, shared memory, reclaimable cache, slab, swap and memory pressure. The balloon estimate is not a promise of immediate Windows reclaim.
- **Workloads:** Browse processes by distro and cgroup, with PSS where available, RSS fallback and GPU device indicators. One guest reports VM-wide counters; another takes over when the primary stops.
- **[Storage](docs/storage.md):** Compare Windows VHDX allocation with fresh Linux root usage. The gap includes filesystem overhead. Inspection is read-only and never compacts a disk.
- **[Containers](docs/containers.md):** Expand the panel to inspect existing `wslc` sessions, stats, recent events and log tails. The panel requires a compatible `wslc.exe`; the rest of the dashboard does not. Queries pause when the session VM cannot be confirmed. Process checks cannot eliminate a race with a concurrent shutdown.

## Controls

- **[Configuration](docs/configuration.md):** Edit `.wslconfig` and `wslc/settings.yaml` independently, including while WSL is stopped. Saving does not restart WSL.
- **Manual actions:** Signal or renice Linux processes, drop caches, or confirm start, stop and restart for individual containers.
- **[Host-pressure governor](docs/governor.md):** Off on every launch. Try dry run first. Automatic mode requires confirmation and requests only a page-cache drop through the existing primary root collector. Cache rebuilds can slow workloads.
- **Tray:** Closing the window releases the dashboard, not the background monitor. Use **Quit** to stop the app, including any enabled governor.

## Requirements

Windows x64 with WebView2 and WSL2. For Linux telemetry, start an x64 distro with `sh`, standard file utilities and an executable `/tmp`. No guest Python installation or Windows drive automount is required. If policy blocks execution in `/tmp`, monitoring reports a staging error; do not weaken the policy to run the app.

## Architecture

```text
wslplane/
├── agents/linux-agent/               # Rust /proc collector, Python reference and parity tests
├── shared/telemetry.rs               # Schema v1 measurements used by both Rust binaries
├── docs/protocol.md                  # Schema v1 contract + Tauri event payloads
├── src/                              # React + TypeScript frontend (Vite)
└── src-tauri/                        # Tauri v2 Rust host daemon
```

Key design choices:

1. **Tauri v2 `lib.rs` + `capabilities/` split:** All `wsl.exe` orchestration stays strictly inside Rust (including `watcher.rs`, `providers/wsl_distro.rs` and `commands.rs`). No shell execution permission is exposed to the webview.
2. **Embedded collector staging:** The host embeds a static Linux x64 executable and stages it over stdin inside each running distro. No Python, shared libraries or `/mnt/c` mount is required at runtime. Staging uses `sh`, standard file utilities and an executable `/tmp`.
3. **Windowless `wsl.exe` calls:** Every Windows `wsl.exe` invocation sets `CREATE_NO_WINDOW` (`0x08000000`).
4. **Workload providers:** `WorkloadProvider` manages background distro collectors. The `wslc` provider queries existing container sessions on demand while the container panel is open.

## Download

Pre-built Windows x64 binaries (NSIS installer `.exe`, MSI installer `.msi`, and a portable `.zip` archive) are published on [GitHub Releases](https://github.com/ejames-dev/wslplane/releases).

Verify downloads against `SHA256SUMS.txt`:

```powershell
# PowerShell (Windows)
Get-FileHash .\WSLPlane_*_x64-setup.exe -Algorithm SHA256
```

```bash
# WSL / Linux
sha256sum -c SHA256SUMS.txt --ignore-missing
```

## Development

### Build and verify the Linux collector (x64 WSL2 or Linux)

Before building the Windows host, run these commands **in the same checkout** using stable Rust with rustfmt, Python 3.10+, a C linker and `readelf` (binutils):

```bash
rustup target add x86_64-unknown-linux-musl
python3 agents/linux-agent/verify.py
```

This runs the Python and Rust fixture tests, checks static linkage, exercises stdin staging, and compares live primary and secondary samples. It writes the verified binary to `agents/linux-agent/bin/wslplane-collector` (ignored by Git). Rerun after collector or shared schema changes. CI and release builds transfer this file from Linux to Windows as the `linux-collector-x64` artifact. On a Windows-only development machine, extract that artifact from a trusted build of the same revision into `agents/linux-agent/bin/`.

### Run the Frontend

Use Node.js 22.6+ for the frontend tests.

```bash
npm install
npm test
npm run dev
```

When opened in a regular browser outside Tauri, WSLPlane runs in preview mode and offers a **Load Sample Snapshot** toggle to inspect the UI layout without a Windows host.

### Build the Windows Desktop App (Tauri v2)

With the verified collector in place, use Windows x64 with Rust (`msvc`), Visual Studio C++ build tools and the Windows SDK, Node.js 22.6+, and WebView2:

```bash
npm install
npm run tauri dev
# or build installers (NSIS / MSI):
npm run tauri build
```

## Protocol

See [docs/protocol.md](docs/protocol.md) for the full Schema v1 NDJSON contract, Tauri event names, and command payloads.

## License

MIT — see [LICENSE](LICENSE).
