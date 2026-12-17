# Manage host memory pressure (unreleased)

Expand **Host-pressure governor** below the Windows memory card. Choose **Start dry run** to see when WSLPlane would drop the Linux page cache. The panel shows the current reason and most recent decision, including the distro, Windows available RAM and estimated reclaimable cache. In browser preview, load a sample snapshot, start a dry run and choose **Simulate pressure**.

The governor starts **off** each time WSLPlane launches. **Enable automatic…** requires confirmation. It continues while the window is closed to the tray. **Turn off** stops future requests. Quitting resets the rules and decision history.

| Rule | Default | Allowed |
| --- | --- | --- |
| Windows available RAM at or below | 10% | 1–30% |
| Minimum WSL reclaimable cache | 512 MiB | 64–65,536 MiB |
| Both conditions sustained for | 10 seconds | 5–120 seconds |
| Cooldown after an attempt | 300 seconds | 60–3,600 seconds |

Automatic mode requests a single VM-wide page-cache drop through the existing root collector. The governor never launches a distro, kills a process, or drops slab caches. It skips stale or incomplete telemetry. Another attempt requires both the cooldown and recovery to three percentage points above the trigger (13% by default), followed by a fresh period of low memory.

Rebuilding the cache can slow workloads. The displayed cache size is an estimate. A successful write does not guarantee that Windows immediately receives that amount of RAM.

## Tauri commands

| Command | Arguments | Returns | Notes |
| --- | --- | --- | --- |
| `get_governor` | none | `GovernorStatus` | Reads the active rules, current reason and most recent decision. |
| `set_governor` | `{ rules, confirmed }` | `GovernorStatus` | Validates the complete rule set. Automatic mode requires `confirmed: true`. |

## Host-pressure governor

```ts
interface GovernorStatus {
  rules: {
    mode: "off" | "dry_run" | "automatic";
    available_pct: number;
    min_cache_mib: number;
    hold_seconds: number;
    cooldown_seconds: number;
  };
  reason: string;
  last: null | {
    ts_ms: number;
    distro: string;
    available_kb: number;
    cache_kb: number;
    result: string;
  };
}
```

Rules are scoped to the daemon lifetime. The [rule table](../README.md#manage-host-memory-pressure-unreleased) lists bounds and defaults. The dashboard polls status every two seconds while enabled. Rust evaluates fresh samples independently of the webview. The trigger compares Windows available RAM to total RAM and uses only the collector’s `reclaimable_cache_kb` estimate. Samples older than five seconds, a gap in VM samples longer than five seconds, a change of target or a failed condition reset the hold. The cooldown uses a monotonic clock. A dry-run decision sends no bytes.

Only the primary collector has piped stdin. Its `--governor` flag enables the transport, while the daemon starts with the policy off. The only accepted line is `drop-page-cache <ts_ms>\n` for the latest snapshot. The root collector checks freshness before and after `sync` and writes `1` to `/proc/sys/vm/drop_caches`. The next Schema v1 snapshot carries an optional `governor_ack` with the original `ts_ms` and an `error` string or null. Rust consumes this field before forwarding telemetry. EOF disables requests and sampling continues.

Pipe delivery has a one-second timeout. A missing acknowledgement after 15 seconds is reported as unconfirmed. Failed and unconfirmed attempts remain subject to the same cooldown and recovery gates. Turning off the governor prevents new requests and cannot undo a request already delivered.
