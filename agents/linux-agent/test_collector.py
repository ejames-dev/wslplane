"""Unit tests for the zero-dependency Linux /proc NDJSON collector."""

from __future__ import annotations

import io
import json
import subprocess
import sys
import unittest
from pathlib import Path
from unittest import mock

AGENT_DIR = Path(__file__).resolve().parent
if str(AGENT_DIR) not in sys.path:
    sys.path.insert(0, str(AGENT_DIR))

import collector  # noqa: E402


class CollectorUnitTests(unittest.TestCase):
    def test_governor_pipe_ack_is_emitted_once_and_eof_resumes_sampling(self) -> None:
        stdin = io.StringIO("drop-page-cache 10000\n")
        stdout = io.StringIO()
        with (
            mock.patch.object(sys, "argv", ["collector.py", "--governor"]),
            mock.patch.object(sys, "stdin", stdin),
            mock.patch.object(sys, "stdout", stdout),
            mock.patch.object(collector.signal, "signal"),
            mock.patch.object(collector.os, "geteuid", return_value=0),
            mock.patch.object(collector.time, "time", return_value=10),
            mock.patch.object(collector.select, "select", return_value=([stdin], [], [])),
            mock.patch.object(collector.time, "sleep", side_effect=BrokenPipeError),
            mock.patch.object(collector, "collect_processes", return_value=([], [], {})),
            mock.patch.object(collector, "collect_vm_metrics", return_value={}),
            mock.patch.object(collector, "governor_request", return_value={"ts_ms": 10000, "error": None}) as request,
        ):
            self.assertEqual(collector.main(), 0)
        request.assert_called_once_with("drop-page-cache 10000\n", 10000)
        first, second, third = map(json.loads, stdout.getvalue().splitlines())
        self.assertNotIn("governor_ack", first)
        self.assertEqual(second["governor_ack"], {"ts_ms": 10000, "error": None})
        self.assertNotIn("governor_ack", third)

    def test_governor_can_only_drop_page_cache_for_current_sample(self) -> None:
        with (
            mock.patch.object(collector.os, "geteuid", return_value=0),
            mock.patch.object(collector.os, "sync") as sync,
            mock.patch.object(collector.time, "time", return_value=10),
            mock.patch("builtins.open", mock.mock_open()) as output,
        ):
            self.assertEqual(collector.governor_request("drop-page-cache 9000", 10000)["ts_ms"], 9000)
            for line in ["drop-page-cache 9000", "drop-all 10000", "drop-page-cache 10000; exit"]:
                self.assertTrue(collector.governor_request(line, 10000)["error"])
            sync.assert_not_called()
            output.assert_not_called()
            ack = collector.governor_request("drop-page-cache 10000\r\n", 10000)
            self.assertEqual(ack, {"ts_ms": 10000, "error": None})
            sync.assert_called_once_with()
            output.assert_called_once_with("/proc/sys/vm/drop_caches", "w", encoding="ascii")
            output().write.assert_called_once_with("1\n")

    def test_governor_refuses_non_root_and_expired_samples_and_reports_io_errors(self) -> None:
        with (
            mock.patch.object(collector.os, "geteuid", return_value=1000) as uid,
            mock.patch.object(collector.os, "sync") as sync,
            mock.patch.object(collector.time, "time", side_effect=[20, 10, 16, 10, 10]),
            mock.patch("builtins.open", side_effect=PermissionError("read-only")) as output,
        ):
            def request():
                return collector.governor_request("drop-page-cache 10000", 10000)["error"]

            self.assertIn("root", request())
            uid.return_value = 0
            self.assertIn("expired", request())
            sync.assert_not_called()
            self.assertIn("during sync", request())
            output.assert_not_called()
            self.assertEqual(request(), "read-only")

    def test_collect_vm_metrics_excludes_shmem_from_reclaimable_cache(self) -> None:
        fake_meminfo = {
            "MemTotal": 16384000,
            "MemAvailable": 11200000,
            "AnonPages": 2940000,
            "Cached": 1900000,
            "Shmem": 180000,
            "Buffers": 100000,
            "SReclaimable": 210000,
            "SUnreclaim": 145000,
            "SwapTotal": 4194304,
            "SwapFree": 4181904,
        }
        with (
            mock.patch.object(collector, "read_meminfo", return_value=fake_meminfo),
            mock.patch.object(
                collector,
                "read_psi_memory",
                return_value={"some_avg10": 0.25, "full_avg10": 0.0},
            ),
        ):
            vm = collector.collect_vm_metrics()

        self.assertEqual(vm["mem_total_kb"], 16384000)
        self.assertEqual(vm["reclaimable_cache_kb"], 1820000)
        self.assertEqual(vm["swap_used_kb"], 12400)
        self.assertEqual(vm["psi_memory"], {"some_avg10": 0.25, "full_avg10": 0.0})

    def test_read_proc_stat_handles_spaces_and_parens_in_comm(self) -> None:
        # Fields after ') ': state(0), ppid(1), ..., utime(11), stime(12), ..., starttime(19)
        tail = [
            "S",   # 0: state
            "4800",  # 1: ppid
            "4821", "4800", "0", "-1", "4194304", "100", "0", "0", "0",  # 2..10
            "250",  # 11: utime
            "50",   # 12: stime
            "0", "0", "20", "0", "4", "0",  # 13..18
            "987654",  # 19: starttime
        ]
        raw = f"4821 (Web Content (1)) {' '.join(tail)}\n"
        with mock.patch("builtins.open", mock.mock_open(read_data=raw)):
            parsed = collector.read_proc_stat(4821)

        self.assertEqual(parsed, ("Web Content (1)", 4800, 300, 987654))

    def test_read_cgroup_prefers_unified_v2_hierarchy(self) -> None:
        raw = "12:memory:/legacy\n0::/user.slice/user-1000.slice/session-1.scope\n"
        with mock.patch("builtins.open", mock.mock_open(read_data=raw)):
            self.assertEqual(
                collector.read_cgroup(42),
                "/user.slice/user-1000.slice/session-1.scope",
            )

    def test_read_memory_prefers_pss_and_falls_back_to_statm_on_permission_error(self) -> None:
        smaps = "Rss: 4000 kB\nPss: 2500 kB\nPrivate_Dirty: 1800 kB\nSwapPss: 64 kB\n"
        with mock.patch("builtins.open", mock.mock_open(read_data=smaps)):
            self.assertEqual(collector.read_memory(99), (2500, "pss", 1800, 64))

        def fake_open(path: str, *args: object, **kwargs: object) -> object:
            if path.endswith("/smaps_rollup"):
                raise PermissionError("denied")
            return mock.mock_open(read_data="1024 512 100 0 0 0 0\n")()

        expected_rss_kb = (512 * collector.PAGE_SIZE) // 1024
        with mock.patch("builtins.open", side_effect=fake_open):
            self.assertEqual(
                collector.read_memory(99),
                (expected_rss_kb, "rss_fallback", None, None),
            )

    def test_root_usage_excludes_free_reserved_blocks(self) -> None:
        fs = mock.Mock(f_blocks=1000, f_bfree=350, f_bavail=300, f_frsize=4096)
        with (
            mock.patch.object(collector.os, "statvfs", return_value=fs) as stat,
            mock.patch.object(collector.os, "stat", return_value=mock.Mock(st_dev=collector.os.makedev(8, 48))),
            mock.patch("builtins.open", mock.mock_open(read_data="8192")) as device,
        ):
            self.assertEqual(collector.root_filesystem()["device_bytes"], 4194304)
            device.assert_called_once_with("/sys/dev/block/8:48/size", encoding="ascii")
            stat.assert_called_once_with("/")
            device.side_effect = OSError
            self.assertEqual(
                collector.root_filesystem(),
                {"total_bytes": 4096000, "used_bytes": 2662400},
            )
            fs.f_bfree = 1001
            self.assertIsNone(collector.root_filesystem())
        with mock.patch.object(collector.os, "statvfs", side_effect=OSError):
            self.assertIsNone(collector.root_filesystem())

    def test_secondary_collector_reports_its_own_root(self) -> None:
        output = subprocess.check_output(
            [sys.executable, str(AGENT_DIR / "collector.py"), "--once", "--no-vm", "--top", "1"],
            text=True,
        )
        frame = json.loads(output)
        self.assertIsNone(frame["vm"])
        self.assertGreater(frame["root_fs"]["total_bytes"], 0)
        self.assertLessEqual(frame["root_fs"]["used_bytes"], frame["root_fs"]["total_bytes"])

    def test_live_once_snapshot_matches_schema_v1(self) -> None:
        proc = subprocess.run(
            [sys.executable, str(AGENT_DIR / "collector.py"), "--once", "--top", "10"],
            check=True,
            capture_output=True,
            text=True,
        )
        lines = [line for line in proc.stdout.splitlines() if line.strip()]
        self.assertEqual(len(lines), 1)
        payload = json.loads(lines[0])
        self.assertEqual(payload["schema"], 1)
        self.assertIsInstance(payload["ts_ms"], int)
        self.assertIsInstance(payload["distro"], str)
        self.assertIsInstance(payload["is_root"], bool)
        self.assertIsNotNone(payload["vm"])
        self.assertGreater(payload["vm"]["mem_total_kb"], 0)
        self.assertIsInstance(payload["cgroups"], list)
        self.assertIsInstance(payload["processes"], list)
        self.assertLessEqual(len(payload["processes"]), 10)


if __name__ == "__main__":
    unittest.main()
