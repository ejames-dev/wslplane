import assert from "node:assert/strict";
import test from "node:test";
import { assessDisk } from "../src/disks.ts";

const gib = 1024 ** 3;
const now = 100_000;
const host = { wsl_running: true, running_distros: ["Ubuntu"] };
const sample = {
  ts_ms: now,
  distro: "Ubuntu",
  root_fs: { total_bytes: 1000 * gib, used_bytes: 16 * gib },
};
const disk = {
  distro: "Ubuntu",
  kind: "dynamic",
  sparse: false,
  virtual_bytes: 1024 * gib,
  file_bytes: 200 * gib,
  allocated_bytes: 20 * gib,
};
function check(change = {}, frame = sample, current = host, scannedAt = now) {
  return assessDisk({ ...disk, ...change }, current, frame, scannedAt, now);
}

test("the gap must reach both 4 GiB and 20% of allocation", () => {
  assert.equal(check().gap, 4 * gib);
  assert.match(check().alert, /sparse mode and offline compaction/);
  for (const [allocated, used] of [
    [8, 5],
    [100, 90],
  ]) {
    const frame = { ...sample, root_fs: { ...sample.root_fs, used_bytes: used * gib } };
    assert.equal(check({ allocated_bytes: allocated * gib }, frame).alert, null);
  }
});

test("large file length and virtual capacity never substitute for Windows allocation", () => {
  for (const allocated_bytes of [16 * gib, 12 * gib, 0, null]) {
    const result = check({ sparse: true, allocated_bytes });
    assert.equal(result.alert, null);
    assert.equal(result.gap, allocated_bytes === null ? null : 0);
  }
});

test("sparse and disk type determine which advice is safe", () => {
  for (const sparse of [true, null]) {
    assert.equal(check({ sparse }).alert, "Review offline compaction.");
  }
  for (const kind of ["fixed", "differencing", null]) {
    assert.equal(check({ kind }).gap, null);
    assert.equal(check({ kind }).alert, null);
  }
});

test("a stopped or different distro cannot supply root usage", () => {
  assert.equal(check({}, sample, { ...host, wsl_running: false }).gap, null);
  assert.equal(check({}, sample, { ...host, running_distros: ["Debian"] }).gap, null);
  assert.equal(check({}, { ...sample, distro: "Debian" }).gap, null);
  assert.equal(assessDisk(disk, host, undefined, now, now).gap, null);
});

test("missing, invalid and stale measurements suppress alerts", () => {
  for (const root_fs of [
    null,
    undefined,
    { total_bytes: 10, used_bytes: 11 },
    { total_bytes: 10, used_bytes: -1 },
  ]) {
    assert.equal(check({}, { ...sample, root_fs }).gap, null);
  }
  for (const ts_ms of [now - 10_001, now + 1]) {
    assert.equal(check({}, { ...sample, ts_ms }).gap, null);
  }
  assert.equal(check({}, sample, host, now - 70_001).gap, null);
});

test("a locked VHDX can show a fresh Linux device size but not a gap", () => {
  const locked = { kind: null, virtual_bytes: null };
  const frame = { ...sample, root_fs: { ...sample.root_fs, device_bytes: 1001 * gib } };
  const result = check(locked, frame);
  assert.deepEqual(result.capacity, { label: "Linux device capacity", bytes: 1001 * gib });
  assert.equal(result.gap, null);
  assert.equal(result.alert, null);
  assert.deepEqual(check({}, frame).capacity, { label: "VHDX capacity", bytes: 1024 * gib });
  for (const invalid of [
    sample,
    { ...frame, ts_ms: now - 10_001 },
    { ...frame, distro: "Debian" },
    { ...frame, root_fs: { ...frame.root_fs, device_bytes: -1 } },
  ]) {
    assert.deepEqual(check(locked, invalid).capacity, { label: "VHDX capacity", bytes: null });
  }
  assert.equal(check(locked, frame, { ...host, wsl_running: false }).capacity.bytes, null);
});
