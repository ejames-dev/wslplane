#!/usr/bin/env python3
"""
Milestone 1 Linux /proc telemetry collector.
Emits one NDJSON snapshot per interval to stdout.
Zero third-party dependencies (Python 3.10+ stdlib only).
"""

from __future__ import annotations

import argparse
import json
import os
import select
import signal
import sys
import time
from collections import defaultdict
from typing import Any

SCHEMA_VERSION = 1
CLK_TCK = os.sysconf(os.sysconf_names["SC_CLK_TCK"])
PAGE_SIZE = os.sysconf("SC_PAGE_SIZE")
GPU_DEV_PREFIXES = ("/dev/dxg", "/dev/nvidia")


def read_meminfo() -> dict[str, int]:
    info: dict[str, int] = {}
    with open("/proc/meminfo", "r", encoding="utf-8") as f:
        for line in f:
            parts = line.split(":", 1)
            if len(parts) != 2:
                continue
            key = parts[0].strip()
            val_parts = parts[1].strip().split()
            if val_parts:
                try:
                    info[key] = int(val_parts[0])
                except ValueError:
                    pass
    return info


def read_psi_memory() -> dict[str, float] | None:
    try:
        with open("/proc/pressure/memory", "r", encoding="utf-8") as f:
            result: dict[str, float] = {}
            for line in f:
                parts = line.strip().split()
                if not parts:
                    continue
                kind = parts[0]  # "some" or "full"
                for kv in parts[1:]:
                    if kv.startswith("avg10="):
                        result[f"{kind}_avg10"] = float(kv.split("=", 1)[1])
            return result if result else None
    except (FileNotFoundError, PermissionError, OSError, ValueError):
        return None


def root_filesystem() -> dict[str, int] | None:
    """Measure this distro's root, including when another distro reports VM RAM."""
    try:
        fs = os.statvfs("/")
    except OSError:
        return None
    if fs.f_frsize <= 0 or fs.f_blocks <= 0 or not 0 <= fs.f_bfree <= fs.f_blocks:
        return None
    result = {
        "total_bytes": fs.f_blocks * fs.f_frsize,
        # Reserved but free blocks are not used space.
        "used_bytes": (fs.f_blocks - fs.f_bfree) * fs.f_frsize,
    }
    # Windows may lock the VHDX while running. Report the Linux root device
    # separately from its filesystem size. sysfs counts 512-byte sectors.
    try:
        dev = os.stat("/").st_dev
        with open(f"/sys/dev/block/{os.major(dev)}:{os.minor(dev)}/size", encoding="ascii") as f:
            capacity = int(f.read()) * 512
        if capacity >= result["total_bytes"]:
            result["device_bytes"] = capacity
    except (OSError, ValueError):
        pass
    return result


def collect_vm_metrics() -> dict[str, Any]:
    m = read_meminfo()
    cached = m.get("Cached", 0)
    shmem = m.get("Shmem", 0)
    buffers = m.get("Buffers", 0)
    swap_total = m.get("SwapTotal", 0)
    swap_free = m.get("SwapFree", 0)

    # Cached includes Shmem (tmpfs/IPC), which drop_caches cannot free.
    reclaimable_cache_kb = max(0, cached - shmem) + buffers

    return {
        "cpu_cores": os.cpu_count() or 1,
        "mem_total_kb": m.get("MemTotal", 0),
        "mem_available_kb": m.get("MemAvailable", 0),
        "app_anon_kb": m.get("AnonPages", 0),
        "shmem_kb": shmem,
        "reclaimable_cache_kb": reclaimable_cache_kb,
        "slab_reclaimable_kb": m.get("SReclaimable", 0),
        "slab_unreclaimable_kb": m.get("SUnreclaim", 0),
        "swap_total_kb": swap_total,
        "swap_used_kb": max(0, swap_total - swap_free),
        "psi_memory": read_psi_memory(),
    }


def read_proc_stat(pid: int) -> tuple[str, int, int, int] | None:
    """Returns (comm, ppid, total_cpu_ticks, starttime)."""
    try:
        with open(f"/proc/{pid}/stat", "r", encoding="utf-8") as f:
            raw = f.read()
    except (FileNotFoundError, ProcessLookupError, PermissionError, OSError):
        return None

    lparen = raw.find("(")
    rparen = raw.rfind(")")
    if lparen == -1 or rparen == -1 or rparen <= lparen:
        return None

    comm = raw[lparen + 1 : rparen]
    fields = raw[rparen + 2 :].split()
    if len(fields) < 20:
        return None

    try:
        ppid = int(fields[1])
        utime = int(fields[11])
        stime = int(fields[12])
        starttime = int(fields[19])
        return comm, ppid, utime + stime, starttime
    except ValueError:
        return None


def read_cmdline(pid: int, fallback_comm: str) -> str:
    try:
        with open(f"/proc/{pid}/cmdline", "rb") as f:
            raw = f.read()
        if not raw:
            return fallback_comm
        return " ".join(p.decode("utf-8", "replace") for p in raw.split(b"\x00") if p)[:256]
    except (FileNotFoundError, ProcessLookupError, PermissionError, OSError):
        return fallback_comm


def read_cgroup(pid: int) -> str:
    try:
        with open(f"/proc/{pid}/cgroup", "r", encoding="utf-8") as f:
            fallback = "/"
            for line in f:
                parts = line.strip().split(":", 2)
                if len(parts) != 3:
                    continue
                hier_id, _, path = parts
                if hier_id == "0":  # cgroup v2 unified hierarchy
                    return path or "/"
                if path and path != "/" and fallback == "/":
                    fallback = path
            return fallback
    except (FileNotFoundError, ProcessLookupError, PermissionError, OSError):
        return "/"


def read_memory(pid: int) -> tuple[int, str, int | None, int | None] | None:
    """
    Returns (mem_kb, source, private_dirty_kb, swap_pss_kb).
    Prefers PSS via smaps_rollup; falls back to RSS via statm if permission denied.
    """
    try:
        pss = 0
        private_dirty = 0
        swap_pss = 0
        found_pss = False
        with open(f"/proc/{pid}/smaps_rollup", "r", encoding="utf-8") as f:
            for line in f:
                if line.startswith("Pss:"):
                    pss = int(line.split()[1])
                    found_pss = True
                elif line.startswith("Private_Dirty:"):
                    private_dirty = int(line.split()[1])
                elif line.startswith("SwapPss:"):
                    swap_pss = int(line.split()[1])
        if found_pss:
            return pss, "pss", private_dirty, swap_pss
        # Empty smaps_rollup usually means a kernel thread
        return None
    except PermissionError:
        pass
    except (FileNotFoundError, ProcessLookupError, OSError, ValueError):
        return None

    # Fallback: RSS from /proc/<pid>/statm (world-readable)
    try:
        with open(f"/proc/{pid}/statm", "r", encoding="utf-8") as f:
            fields = f.read().split()
        if len(fields) >= 2:
            rss_kb = (int(fields[1]) * PAGE_SIZE) // 1024
            if rss_kb > 0:
                return rss_kb, "rss_fallback", None, None
    except (FileNotFoundError, ProcessLookupError, PermissionError, OSError, ValueError):
        pass

    return None


def has_gpu_fd(pid: int) -> bool:
    fd_dir = f"/proc/{pid}/fd"
    try:
        for entry in os.listdir(fd_dir):
            try:
                target = os.readlink(f"{fd_dir}/{entry}")
                if target.startswith(GPU_DEV_PREFIXES):
                    return True
            except OSError:
                continue
    except (FileNotFoundError, ProcessLookupError, PermissionError, OSError):
        return False
    return False


def collect_processes(
    prev_cpu: dict[tuple[int, int], int],
    dt_sec: float | None,
    top_n: int,
) -> tuple[list[dict[str, Any]], list[dict[str, Any]], dict[tuple[int, int], int]]:
    next_cpu: dict[tuple[int, int], int] = {}
    processes: list[dict[str, Any]] = []
    cgroup_agg: dict[str, dict[str, Any]] = defaultdict(
        lambda: {"proc_count": 0, "mem_kb": 0, "cpu_pct": 0.0, "gpu_active": False}
    )

    try:
        entries = os.listdir("/proc")
    except OSError:
        return [], [], next_cpu

    for name in entries:
        if not name.isdigit():
            continue
        pid = int(name)

        stat = read_proc_stat(pid)
        if stat is None:
            continue
        comm, ppid, cpu_ticks, starttime = stat

        mem = read_memory(pid)
        if mem is None:
            continue
        mem_kb, mem_source, private_dirty_kb, swap_pss_kb = mem

        key = (pid, starttime)
        next_cpu[key] = cpu_ticks

        cpu_pct: float | None = None
        if dt_sec and dt_sec > 0 and key in prev_cpu:
            delta_ticks = max(0, cpu_ticks - prev_cpu[key])
            cpu_pct = round((delta_ticks / CLK_TCK / dt_sec) * 100.0, 2)

        cgroup = read_cgroup(pid)
        gpu_active = has_gpu_fd(pid)

        proc_record = {
            "pid": pid,
            "ppid": ppid,
            "name": comm,
            "cmdline": read_cmdline(pid, comm),
            "cgroup": cgroup,
            "mem_kb": mem_kb,
            "mem_source": mem_source,
            "private_dirty_kb": private_dirty_kb,
            "swap_pss_kb": swap_pss_kb,
            "cpu_pct": cpu_pct,
            "gpu_active": gpu_active,
        }
        processes.append(proc_record)

        cg = cgroup_agg[cgroup]
        cg["proc_count"] += 1
        cg["mem_kb"] += mem_kb
        if cpu_pct is not None:
            cg["cpu_pct"] += cpu_pct
        if gpu_active:
            cg["gpu_active"] = True

    processes.sort(key=lambda p: p["mem_kb"], reverse=True)
    if top_n > 0:
        processes = processes[:top_n]

    cgroups = [
        {
            "path": path,
            "proc_count": data["proc_count"],
            "mem_kb": data["mem_kb"],
            "cpu_pct": round(data["cpu_pct"], 2),
            "gpu_active": data["gpu_active"],
        }
        for path, data in sorted(
            cgroup_agg.items(), key=lambda kv: kv[1]["mem_kb"], reverse=True
        )
    ]

    return processes, cgroups, next_cpu


def governor_request(line: str, sample_ms: int) -> dict[str, Any]:
    """Accept one fixed action, bound to the sample just sent on this pipe."""
    ack = {"ts_ms": sample_ms, "error": None}
    if line.rstrip("\r\n") != f"drop-page-cache {sample_ms}":
        command, _, request_id = line.rstrip("\r\n").partition(" ")
        if command == "drop-page-cache" and request_id.isascii() and request_id.isdecimal():
            ack["ts_ms"] = int(request_id)
        ack["error"] = "Unrecognized or expired request"
    elif os.geteuid() != 0:
        ack["error"] = "Collector is not running as root"
    else:
        try:
            if not 0 <= int(time.time() * 1000) - sample_ms <= 5000:
                raise OSError("Sample expired before sync")
            os.sync()
            if not 0 <= int(time.time() * 1000) - sample_ms <= 5000:
                raise OSError("Sample expired during sync")
            with open("/proc/sys/vm/drop_caches", "w", encoding="ascii") as output:
                output.write("1\n")
        except OSError as exc:
            ack["error"] = str(exc)
    return ack


def main() -> int:
    parser = argparse.ArgumentParser(description="WSL2 /proc NDJSON telemetry collector")
    parser.add_argument("--interval", type=float, default=1.5, help="Sample interval in seconds")
    parser.add_argument("--top", type=int, default=0, help="Limit emitted processes to top N by memory (0 = all)")
    parser.add_argument("--no-vm", action="store_true", help="Skip VM-wide /proc/meminfo & PSI collection")
    parser.add_argument("--governor", action="store_true", help="Listen for page-cache requests from the host pipe")
    parser.add_argument("--once", action="store_true", help="Emit a single snapshot and exit")
    parser.add_argument("--pretty", action="store_true", help="Pretty-print JSON for manual inspection")
    args = parser.parse_args()

    # Exit quietly if the Windows host closes our stdout pipe
    signal.signal(signal.SIGPIPE, signal.SIG_DFL)

    distro = os.environ.get("WSL_DISTRO_NAME", "unknown")
    is_root = os.geteuid() == 0
    control = args.governor and not args.no_vm and is_root and not sys.stdin.isatty()
    ack = None
    prev_cpu: dict[tuple[int, int], int] = {}
    prev_ts: float | None = None

    try:
        while True:
            now_mono = time.monotonic()
            dt_sec = (now_mono - prev_ts) if prev_ts is not None else None

            processes, cgroups, prev_cpu = collect_processes(prev_cpu, dt_sec, args.top)
            prev_ts = now_mono

            payload: dict[str, Any] = {
                "schema": SCHEMA_VERSION,
                "ts_ms": int(time.time() * 1000),
                "distro": distro,
                "is_root": is_root,
                "root_fs": root_filesystem(),
                "vm": None if args.no_vm else collect_vm_metrics(),
                "cgroups": cgroups,
                "processes": processes,
            }

            if ack is not None:
                payload["governor_ack"] = ack
                ack = None
            if args.pretty:
                sys.stdout.write(json.dumps(payload, indent=2) + "\n")
            else:
                sys.stdout.write(json.dumps(payload, separators=(",", ":")) + "\n")
            sys.stdout.flush()

            if args.once:
                return 0

            elapsed = time.monotonic() - now_mono
            sleep_for = max(0.05, args.interval - elapsed)
            if control and select.select([sys.stdin], [], [], sleep_for)[0]:
                line = sys.stdin.readline(80)
                if line:
                    ack = governor_request(line, payload["ts_ms"])
                else:
                    control = False
            elif not control:
                time.sleep(sleep_for)
    except (KeyboardInterrupt, BrokenPipeError):
        return 0


if __name__ == "__main__":
    raise SystemExit(main())
