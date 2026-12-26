"""Opt-in Linux smoke tests. No distro installation, shutdown or host mount changes."""
import json
from pathlib import Path
import subprocess
import tempfile
import unittest

AGENT = Path(__file__).resolve().parent
BINARY = AGENT / "bin/wslplane-collector"


class GuestTests(unittest.TestCase):
    def test_no_python_or_windows_mounts(self):
        # The only executable in either guest filesystem is the collector.
        # Different root sizes distinguish the two independent measurements.
        for name, size, flags in [
            ("Primary", 16 << 20, []),
            ("Secondary", 32 << 20, ["--no-vm"]),
        ]:
            with self.subTest(name=name):
                result = subprocess.check_output([
                    "bwrap", "--unshare-all", "--die-with-parent", "--clearenv",
                    "--size", str(size), "--tmpfs", "/", "--proc", "/proc",
                    "--ro-bind", BINARY, "/collector", "--setenv", "WSL_DISTRO_NAME", name,
                    "--", "/collector", "--once", *flags,
                ], timeout=15)
                frame = json.loads(result)
                self.assertEqual(frame["schema"], 1)
                self.assertEqual(frame["distro"], name)
                self.assertEqual(frame["root_fs"]["total_bytes"], size)
                self.assertEqual(frame["vm"] is None, "--no-vm" in flags)
                self.assertTrue(any(p["name"] == "collector" for p in frame["processes"]))

    def test_noexec_reports_cause_and_does_not_replace_previous_file(self):
        # Mount inside a new, private mount namespace only. The fixture and
        # tmpfs disappear on exit, even if staging fails unexpectedly.
        with tempfile.TemporaryDirectory() as root:
            command = r'''
                mount -t tmpfs -o noexec,size=4m tmpfs "$1"
                printf previous > "$1/collector"
                if sh -c "$2" wslplane-stage "$1/collector" "$3"; then exit 1; fi
                test "$(cat "$1/collector")" = previous
                test "$(ls -A "$1")" = collector
            '''
            data = BINARY.read_bytes()
            result = subprocess.run([
                "unshare", "--map-root-user", "--mount", "--propagation", "private",
                "sh", "-ec", command, "noexec-test", root,
                (AGENT / "stage.sh").read_text(), str(len(data)),
            ], input=data, capture_output=True, timeout=15)
            self.assertEqual(result.returncode, 0, result.stderr.decode())
            self.assertIn(b"noexec mount option", result.stderr)


if __name__ == "__main__":
    unittest.main(verbosity=2)
