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
  for (const file of ["README.md", "README.en.md"]) assert.ok(read(file).includes(`badge/version-${version}-`), file);
});

test("英文 README 的更新日志和中文版列出同样的版本", () => {
  const versions = (file: string) => [...read(file).matchAll(/^### (v\d+\.\d+\.\d+)$/gm)].map(([, version]) => version);
  const expected = versions("README.md");
  assert.ok(expected.length > 40);
  assert.deepEqual(versions("README.en.md"), expected);
});
