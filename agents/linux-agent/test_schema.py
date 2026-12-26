"""Replay a deterministic Schema v1 sample with the Python reference agent."""
import io
import json
import os
import unittest
from pathlib import Path
from unittest.mock import patch

import collector

FIXTURES = Path(__file__).resolve().parent / "fixtures"


class SchemaTests(unittest.TestCase):
    def test_reference_frame(self):
        files = {
            "/proc/meminfo": (FIXTURES / "meminfo").read_text(),
            "/proc/pressure/memory": "some avg10=0.25\nfull avg10=0.00",
            "/sys/dev/block/8:48/size": "8192",
            "/proc/42/cmdline": b"web\0--test\0",
            "/proc/42/smaps_rollup": "Pss: 2500 kB\nPrivate_Dirty: 1800 kB\nSwapPss: 64 kB",
            "/proc/43/smaps_rollup": "Pss: 2048 kB",
        }
        for pid, name, parent in [(42, "Web (1)", 1), (43, "worker", 42)]:
            files[f"/proc/{pid}/stat"] = (
                f"{pid} ({name}) S {parent} 0 0 0 0 0 0 0 0 0 250 50 0 0 20 0 4 0 987654"
            )
            files[f"/proc/{pid}/cgroup"] = "12:memory:/legacy\n0::/demo\n"

        def read(path, mode="r", **kwargs):
            if path not in files:
                raise FileNotFoundError(path)
            return (io.BytesIO if "b" in mode else io.StringIO)(files[path])

        with (
            patch("builtins.open", read),
            patch.object(os, "listdir", side_effect=lambda path: {
                "/proc": ["43", "42"], "/proc/42/fd": ["7"]
            }.get(path, [])),
            patch.object(os, "readlink", return_value="/dev/dxg"),
            patch.object(os, "cpu_count", return_value=4),
            patch.object(os, "statvfs", return_value=os.statvfs_result((0, 4096, 1000, 350, 0, 0, 0, 0, 0, 0))),
            patch.object(os, "stat", return_value=os.stat_result((0, 0, os.makedev(8, 48), 0, 0, 0, 0, 0, 0, 0))),
            patch.object(collector, "CLK_TCK", 100),
        ):
            processes, groups, _ = collector.collect_processes({(42, 987654): 275, (43, 1): 100}, 1, 0)
            frame = dict(schema=collector.SCHEMA_VERSION, ts_ms=10000, distro="Fixture", is_root=True,
                         root_fs=collector.root_filesystem(), vm=collector.collect_vm_metrics(),
                         cgroups=groups, processes=processes)
        self.assertEqual(frame, json.loads((FIXTURES / "schema-v1.json").read_text()))
