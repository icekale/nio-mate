import assert from "node:assert/strict";
import fs from "node:fs";
import test from "node:test";

test("登录后，签到页的每个开关和输入框都会保存", () => {
  const source = fs.readFileSync(new URL("../components/ApiSettings.tsx", import.meta.url), "utf8");
  const between = (from: string, to: string) => {
    const start = source.indexOf(from);
    const end = source.indexOf(to, start);
    assert.ok(start >= 0 && end > start, from);
    return source.slice(start, end);
  };
  const names = (text: string, pattern: RegExp) => [...new Set([...text.matchAll(pattern)].map(match => match[1]))].sort();
  // 手动配置接口的部分只在没有登录时显示
  const shown = names(between('{activePanel === "checkin" && (', "手动配置签到接口"), /\.\.\.vehicleDraft, (NIO_\w+):/g);
  const saved = names(between('if (signedIn && activePanel === "checkin") {', "} else if (signedIn)"), /(NIO_\w+): vehicleDraft\./g);
  assert.ok(shown.length > 10);
  assert.deepEqual(saved, shown);
});
