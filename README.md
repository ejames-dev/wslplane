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

- `wslc` container events, stats, logs, and lifecycle controls (plugs into `src-tauri/src/providers/mod.rs`)

- **Implemented, unreleased** — side-by-side editor for `.wslconfig` and `wslc/settings.yaml`. [Guide](docs/configuration.md)

- Automated host-pressure governor rules

- `.vhdx` bloat detection and sparse/compact alerts

- Compiling `linux-agent` into a static Rust `musl` binary

## Architecture

```text
wslplane/
├── agents/linux-agent/collector.py   # Zero-dep Python /proc NDJSON collector
├── docs/protocol.md                  # Schema v1 contract + Tauri event payloads
├── src/                              # React + TypeScript frontend (Vite)
└── src-tauri/                        # Tauri v2 Rust host daemon
```

Key design choices:

1. **Tauri v2 `lib.rs` + `capabilities/` split:** All `wsl.exe` orchestration stays strictly inside Rust (`providers/wsl_distro.rs` and `commands.rs`). No shell execution permission is exposed to the webview.
2. **Embedded collector staging:** `collector.py` is embedded with `include_str!("../../agents/linux-agent/collector.py")` and staged once into `/tmp/wslplane-collector-v1.py` over stdin—no `/mnt/c` 9P paths required, so `automount=false` works out of the box.
3. **Windowless `wsl.exe` calls:** Every Windows `wsl.exe` invocation sets `CREATE_NO_WINDOW` (`0x08000000`).
4. **Extensible provider trait:** `src-tauri/src/providers/mod.rs` defines `WorkloadProvider` so v0.2 `wslc` support plugs in alongside `wsl_distro.rs`.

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

### Test the Linux Collector (inside WSL2 / Linux)

```bash
python3 agents/linux-agent/collector.py --once --pretty
python3 -m unittest discover -s agents/linux-agent -p "test_*.py"
```

### Run the Frontend

Use Node.js 22.6+ for the frontend tests.

```bash
npm install
npm test
npm run dev
```

When opened in a regular browser outside Tauri, WSLPlane runs in preview mode and offers a **Load Sample Snapshot** toggle to inspect the UI layout without a Windows host.

### Build the Windows Desktop App (Tauri v2)

On Windows with Rust (`msvc`), Node.js 20+, and WebView2 installed:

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
