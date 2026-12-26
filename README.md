# WSLPlane

**WSLPlane v0.1.0** is a lightweight Tauri v2 Windows desktop utility for inspecting Windows vs. WSL2 memory attribution, cgroup/PSS process trees, `/dev/dxg` GPU usage, and triggering safe manual memory/process controls without ever waking a stopped WSL2 VM.

## What Ships in v0.1.0

- **Passive `vmmemWSL` + Windows Host RAM Watcher:** Monitors Windows host memory and `vmmemWSL` working set purely via Windows process inspection (`sysinfo`) and never spawns `wsl.exe` while WSL2 is stopped.
- **Unreturned Balloon Visibility:** Separates Windows Free RAM, active Linux-held memory, and guest pages still held by `vmmemWSL` awaiting Hyper-V balloon reclaim.
- **Memory X-Ray Bar:** Live stacked breakdown of `Anon`, `Shmem` (tmpfs/IPC, non-droppable), `Reclaimable Cache` (`max(0, Cached - Shmem) + Buffers`), and `Slab` (`SReclaimable` + `SUnreclaim`), plus swap and Linux PSI memory pressure (`avg10`).
- **Collapsible Cgroup + PSS Workload Tree:** Groups running Linux processes by cgroup v2 path, prefers proportional set size (`PSS`) via `/proc/<pid>/smaps_rollup` with automatic `RSS` fallback, and marks processes holding `/dev/dxg` or `/dev/nvidia*` file descriptors with GPU badges.
- **Manual Controls:** Trigger `drop_caches` (`1` page cache or `3` all caches), `SIGTERM` / `SIGKILL`, and `renice` (`-20` to `19`) directly through validated Rust Tauri commands.
- **Low-Overhead System Tray:** Live `vmmem` GB tooltip, quick cache-drop actions, and destroy-window-on-close so WebView2 RAM is reclaimed completely when closed to tray.

### [Roadmap](docs/roadmap.md) (v0.2.0 / v0.3.0)

- **In progress, unreleased** — `wslc` container events, stats, logs, and lifecycle controls. [Guide](docs/containers.md)

- **Implemented, unreleased** — side-by-side editor for `.wslconfig` and `wslc/settings.yaml`. [Guide](docs/configuration.md)

- **Implemented, unreleased** — opt-in host-pressure governor with a dry run. [Guide](docs/governor.md)

- **Implemented, unreleased** — read-only VHDX storage alerts. [Guide](docs/storage.md)

- **Implemented, unreleased** — static x64 Rust `musl` collector, with Python retained as a test reference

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

1. **Tauri v2 `lib.rs` + `capabilities/` split:** All `wsl.exe` orchestration stays strictly inside Rust (`providers/wsl_distro.rs` and `commands.rs`). No shell execution permission is exposed to the webview.
2. **Embedded collector staging:** The host embeds a static Linux x64 executable and stages it over stdin inside each running distro. No Python, shared libraries or `/mnt/c` mount is required at runtime. Staging uses `sh`, standard file utilities and an executable `/tmp`.
3. **Windowless `wsl.exe` calls:** Every Windows `wsl.exe` invocation sets `CREATE_NO_WINDOW` (`0x08000000`).
4. **Workload providers:** `WorkloadProvider` manages background distro collectors. The `wslc` provider queries existing container sessions on demand while the container panel is open.

## Download

Pre-built Windows x64 binaries (NSIS installer `.exe`, MSI installer `.msi`, and a portable `.zip` archive) are published on [GitHub Releases](https://github.com/ejames-dev/wslplane/releases).

Verify downloads against `SHA256SUMS.txt`:

```powershell
# PowerShell (Windows)
Get-FileHash .\WSLPlane_0.1.0_x64-setup.exe -Algorithm SHA256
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
