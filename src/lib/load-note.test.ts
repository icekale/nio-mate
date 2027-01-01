import assert from "node:assert/strict";
import fs from "node:fs";
import test from "node:test";

test("刷新失败一次，页面上已有的内容、选好的和填了一半的都留着", () => {
  const folder = new URL("../components/", import.meta.url);
  const pages = fs.readdirSync(folder).filter(name => name.endsWith(".tsx"))
    .map(name => ({ name, text: fs.readFileSync(new URL(name, folder), "utf8") })).filter(page => /\buseLoaded\(/.test(page.text));
  assert.ok(pages.length > 10);
  assert.deepEqual(pages.filter(page => /^\s*if \(error\) return/m.test(page.text)).map(page => page.name), []);
});
