import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const read = (file: string) => fs.readFileSync(path.join(root, file), "utf8");
const sources = execFileSync("git", ["ls-files", "crates", "src-tauri", "apps", "scripts", "src", "deploy"], { cwd: root, encoding: "utf8" })
  .split("\n")
  .filter(file => /\.(rs|ts|tsx|mjs|ya?ml)$/.test(file) && !/\.test\.|\/tests\//.test(file) && fs.existsSync(path.join(root, file)))
  .map(file => ({ file, text: read(file) }));

const schema = JSON.parse(read("docs/contracts/env.schema.json")) as {
  variables: Array<{ name: string; source: string[] }>;
  aliases: Array<{ name: string; source: string[] }>;
};
const entries = [...schema.variables, ...schema.aliases];
const documented = new Set(entries.map(entry => entry.name));

test("every environment variable the code reads is documented", () => {
  // 换电参数由 change.rs 以 NIO_CHANGE_ 加后缀读取，这里的后缀本身不是变量名
  const suffixes = new Set(["NIO_APP_VERSION"]);
  const missing = new Set<string>();
  for (const { text } of sources) {
    for (const [, name] of text.matchAll(/["'.](NIO_[A-Z0-9_]*[A-Z0-9])\b(?!_)/g)) {
      if (!documented.has(name) && !suffixes.has(name)) missing.add(name);
    }
  }
  assert.deepEqual([...missing], []);
});

test("every documented variable is still read where the contract says", () => {
  const doc = read("docs/contracts/env.md");
  for (const { name, source } of entries) {
    assert.ok(doc.includes("`" + name + "`"), `env.md 缺少 ${name}`);
    assert.ok(source.length > 0, `${name} 没有读取位置`);
    for (const file of source) {
      const text = read(file);
      const suffix = name.replace(/^NIO_CHANGE_/, "");
      assert.ok(text.includes(name) || (file.endsWith("change.rs") && text.includes(`"${suffix}"`)), `${file} 不再读取 ${name}`);
    }
  }
});

test("every OpenAPI route exists in the Rust service", () => {
  const paths = Object.keys((JSON.parse(read("docs/contracts/http-api.openapi.json")) as { paths: object }).paths);
  const rust = sources.filter(({ file }) => file.startsWith("crates/")).map(({ text }) => text).join("\n");
  const missing = paths.filter(route => {
    const literal = route.split("{")[0];
    return !rust.includes(`"${literal}"`) && !rust.includes(`"${literal.replace(/^\/api/, "")}"`)
      && !rust.includes(`"${literal.replace(/\/$/, "")}"`);
  });
  assert.deepEqual(missing, []);
});
