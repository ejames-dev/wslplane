"""Build, check and stage the Linux x64 collector for the Windows host."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile

AGENT = Path(__file__).resolve().parent
TARGET = "x86_64-unknown-linux-musl"


def snapshot(command, *args):
    data = subprocess.check_output([*command, "--once", *args], timeout=30)
    assert len(data.splitlines()) == 1, "expected one NDJSON line"
    result = json.loads(data)
    assert result["schema"] == 1 and result["ts_ms"] > 0
    assert "governor_ack" not in result
    assert result["processes"] and result["cgroups"]
    assert all(p["cpu_pct"] is None for p in result["processes"])
    return result


def compare(binary):
    # Live counters and process lists change between invocations. Compare
    # stable measurements and wire keys here; the fixture tests exact values.
    reference = [sys.executable, "collector.py"]
    for args in [(), ("--no-vm", "--top", "1")]:
        py = snapshot(reference, *args)
        rs = snapshot([binary], *args)
        assert py.keys() == rs.keys()
        for key in ["distro", "is_root"]:
            assert py[key] == rs[key], key
        for key in ["total_bytes", "device_bytes"]:
            assert py["root_fs"].get(key) == rs["root_fs"].get(key), key
        for key in ["processes", "cgroups"]:
            assert py[key][0].keys() == rs[key][0].keys(), key
        if args:
            assert py["vm"] is rs["vm"] is None
            assert len(rs["processes"]) == 1
        else:
            assert py["vm"].keys() == rs["vm"].keys()
            for key in ["cpu_cores", "mem_total_kb", "swap_total_kb"]:
                assert py["vm"][key] == rs["vm"][key], key


def check_stream(binary):
    # An invalid request is safe even as root. EOF must leave sampling active.
    with subprocess.Popen(
        [binary, "--governor", "--interval", "0.1"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE,
    ) as child:
        signal.alarm(30)
        try:
            child.stdin.write(b"invalid\n")
            child.stdin.close()
            first, second, third = [json.loads(child.stdout.readline()) for _ in range(3)]
            assert any(p["cpu_pct"] is not None for p in third["processes"])
            assert "governor_ack" not in first and "governor_ack" not in third
            if first["is_root"]:
                assert second["governor_ack"]["ts_ms"] == first["ts_ms"]
                assert second["governor_ack"]["error"]
            else:
                assert "governor_ack" not in second
            child.stdout.close()
            assert child.wait(timeout=10) == 0, "collector did not exit cleanly on closed stdout"
        finally:
            signal.alarm(0)
            if child.poll() is None:
                child.kill()


def main():
    os.chdir(AGENT)
    # A failed verification must not leave an older binary for include_bytes!.
    dest = AGENT / "bin" / "wslplane-collector"
    dest.unlink(missing_ok=True)
    if not __debug__:
        sys.exit("Run verification without Python optimization")
    subprocess.run([sys.executable, "-m", "unittest", "discover", "-v"], check=True)
    subprocess.run(["cargo", "fmt", "--", "--check"], check=True)
    flags = ["--locked", "--target", TARGET]
    subprocess.run(["cargo", "test", *flags], check=True)
    subprocess.run(["cargo", "build", "--release", *flags], check=True)
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"
    ]))
    binary = Path(metadata["target_directory"]) / TARGET / "release" / dest.name
    headers = subprocess.check_output(["readelf", "-lW", "-dW", binary])
    if b"INTERP" in headers or b"NEEDED" in headers:
        sys.exit("The collector must not require a dynamic loader or shared libraries")
    with tempfile.TemporaryDirectory() as directory:
        staged = Path(directory) / binary.name
        data = binary.read_bytes()
        command = ["sh", "-c", Path("stage.sh").read_text(), "wslplane-stage", staged, str(len(data))]
        subprocess.run(command, input=data, check=True)
        assert staged.stat().st_mode & 0o777 == 0o700
        truncated = subprocess.run(command, input=data[:32], capture_output=True)
        assert truncated.returncode != 0 and b"Incomplete collector transfer" in truncated.stderr
        # Simulate an executable mode bit with an unusable program. Mode checks
        # alone do not catch this on all guest shells when running as root.
        denied = b"#!/bin/sh\nexit 126\n"
        probe = subprocess.run([*command[:-1], str(len(denied))], input=denied, capture_output=True)
        assert probe.returncode != 0 and b"noexec mount option" in probe.stderr
        assert staged.read_bytes() == data and list(staged.parent.iterdir()) == [staged]
        compare(staged)
        check_stream(staged)
    dest.parent.mkdir(exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=dest.parent, delete=False) as output:
        output.write(data)
    ready = Path(output.name)
    ready.chmod(0o755)
    ready.replace(dest)
    print(f"Verified static collector: {dest} ({dest.stat().st_size:,} bytes)")


if __name__ == "__main__":
    main()
