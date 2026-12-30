import assert from "node:assert/strict";
import fs from "node:fs";
import test from "node:test";

test("Mac 应用的页面不用 confirm()、alert() 和 prompt()，那里不显示，点了没反应", () => {
  const pages = ["../", "../../apps/web/modules/"].map(path => new URL(path, import.meta.url));
  const found = pages.flatMap(folder => fs.readdirSync(folder, { recursive: true, encoding: "utf8" })
    .filter(name => /\.(tsx?|js)$/.test(name) && !name.endsWith(".test.ts"))
    .filter(name => /(?<![\w.])(window\.)?(confirm|alert|prompt)\((?!\))/.test(fs.readFileSync(new URL(name, folder), "utf8"))));
  assert.deepEqual(found, []);
});
