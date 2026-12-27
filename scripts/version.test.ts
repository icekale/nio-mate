import assert from "node:assert/strict";
import fs from "node:fs";
import test from "node:test";

const read = (file: string) => fs.readFileSync(new URL("../" + file, import.meta.url), "utf8");

test("各处的版本号一致，否则更新提示会比较错版本", () => {
  const version = JSON.parse(read("package.json")).version;
  assert.match(version, /^\d+\.\d+\.\d+$/);
  assert.equal(JSON.parse(read("package-lock.json")).version, version);
  assert.equal(JSON.parse(read("src-tauri/tauri.conf.json")).version, version);
  assert.equal(/\[workspace\.package\]\nversion = "(.+)"/.exec(read("Cargo.toml"))?.[1], version);
  assert.match(read("src-tauri/Cargo.toml"), /^version\.workspace = true$/m);
  assert.ok(read("README.md").includes(`badge/version-${version}-`));
});
