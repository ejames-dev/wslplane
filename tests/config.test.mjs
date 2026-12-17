import assert from "node:assert/strict";
import test from "node:test";
import { files, inspectConfig } from "../src/config.ts";

test("both examples show matching resources and empty files use defaults", () => {
  for (const file of ["wsl", "wslc"]) {
    assert.deepEqual(inspectConfig(file, files[file].example), { memory: "8GB", cpu: "4" });
    assert.deepEqual(inspectConfig(file, ""), {});
    assert.deepEqual(inspectConfig(file, "# use defaults\n"), {});
  }
});

test("INI readouts are scoped to wsl2 and ignore comments and other sections", () => {
  const text = [
    "# memory=2GB",
    "[wsl2]",
    "memory = 6GB # limit",
    "processors=3",
    "kernelCommandLine=foo=bar",
    "[experimental]",
    "memory=1GB",
  ].join("\r\n");
  assert.deepEqual(inspectConfig("wsl", text), { memory: "6GB", cpu: "3" });
  assert.match(inspectConfig("wsl", "[wsl2]\nmemory 4GB").error, /Line 2/);
  assert.match(inspectConfig("wsl", "processors=4").error, /Line 1/);
});

test("container values come from the YAML session mapping", () => {
  const text = "session:\n  memorySize: '5GB' # limit\n  cpuCount: 2\nother: [1, 2]\n";
  assert.deepEqual(inspectConfig("wslc", text), { memory: "5GB", cpu: "2" });
  assert.deepEqual(inspectConfig("wslc", "credentialStore: wincred"), {});
  for (const invalid of ["session: [", "- setting", "session: 4", "a: 1\na: 2"]) {
    assert.ok(inspectConfig("wslc", invalid).error);
  }
});

test("size checks count UTF-8 bytes and reject NULs", () => {
  assert.match(inspectConfig("wslc", "# " + "é".repeat(131072)).error, /256 KiB/);
  assert.match(inspectConfig("wsl", "# invalid\0").error, /NUL/);
});
