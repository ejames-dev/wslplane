# Inspect WSL containers (unreleased)

Even with the distro VM offline, expand **WSL containers** and select an existing session. The panel refreshes CPU, memory, PID counts and recent events five seconds after each snapshot. **Logs** requests the last 100 lines. Start, stop and restart each require confirmation. Collapse the panel to stop polling.

Live queries require a compatible [WSL container CLI](https://learn.microsoft.com/en-us/windows/wsl/tutorials/wsl-containers) with JSON output. If the CLI is missing, the memory and process views still work. For a demo, open the browser preview, choose **Load Sample Snapshot**, then expand **WSL containers**. Preview actions are simulated.

## Tauri commands

| Command | Arguments | Returns | Notes |
| --- | --- | --- | --- |
| `list_container_sessions` | none | `string[]` | Reads named sessions from `wslc system info --format json`. |
| `get_container_snapshot` | `{ session }` | `ContainerSnapshot` | Lists all containers, joins running stats by ID and returns up to 20 events from the last five minutes, newest first. |
| `container_action` | `{ session, id, action }` | `string` | Accepts `logs`, `start`, `stop` or `restart`. Checks the 64-digit hex ID against a fresh list. |

## Container snapshots

These on-demand commands are independent of the Linux collector wire format. The host checks for a session-specific VM process before discovery and matches registered session names to the [WSL hosting process suffix](https://github.com/microsoft/WSL/blob/master/src/windows/service/exe/WSLCVirtualMachineHost.cpp). A normal `vmmemWSL` process is not evidence that a container VM is running. Missing or ambiguous matches suppress queries. For a selected session, the host checks its VM before discovery and again before each scoped command. Losing the selection pauses polling even while another VM remains active. Choose **Rescan sessions** to recover. Switching sessions clears logs and pending confirmations. This is a best-effort check, not an atomic lease: a VM could stop between observation and CLI execution. The [live Windows workflow](windows-verification.md#disposable-live-wsl2-scenarios) covers WSL 3.0.5 on a hosted runner. Other versions may expose different process names and suppress inspection. After discovery, every call passes an explicit `--session` because [the CLI can otherwise create a default session](https://github.com/microsoft/WSL/blob/master/src/windows/wslc/tasks/SessionTasks.cpp).

```ts
interface ContainerSnapshot {
  containers: Array<{
    id: string;
    name: string;
    image: string;
    state: string;
    stats: { cpu: string; memory: string; pids: number } | null;
  }>;
  events: Array<{ time: number; id: string; action: string }>;
  warnings: string[];
}
```

CPU and memory retain CLI units. Event times are Unix seconds. A failed stats or events query adds a warning and leaves the list usable. Discovery and list failures reject the command. Each process has a 20-second timeout. Output over 4 MiB fails the query. Log tails request 100 lines and retain the most recent 128 KiB per stream, marking truncation and appending stderr separately.
