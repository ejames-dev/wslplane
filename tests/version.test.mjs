import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

test("desktop, collector and lockfiles agree on the release version", () => {
  const { version } = JSON.parse(read("package.json"));
  assert.match(version, /^\d+\.\d+\.\d+$/);
  const lock = JSON.parse(read("package-lock.json"));
  assert.equal(lock.version, version);
  assert.equal(lock.packages[""].version, version);
  assert.equal(JSON.parse(read("src-tauri/tauri.conf.json")).version, version);
  for (const dir of ["src-tauri", "agents/linux-agent"]) {
    const manifest = read(`${dir}/Cargo.toml`);
    const name = manifest.match(/^name = "([^"]+)"/m)[1];
    assert.equal(manifest.match(/^version = "([^"]+)"/m)[1], version, dir);
    const entry = read(`${dir}/Cargo.lock`).split("[[package]]").find((pkg) =>
      pkg.trimStart().startsWith(`name = "${name}"`),
    );
    assert.equal(entry?.match(/^version = "([^"]+)"/m)?.[1], version, `${dir}/Cargo.lock`);
  }
});
