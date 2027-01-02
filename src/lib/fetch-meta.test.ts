import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { runInNewContext } from "node:vm";

const words = runInNewContext(`window = {}; ${readFileSync(new URL("../../apps/web/lang/en.js", import.meta.url), "utf8")}; window`) as object;

test("英文界面上，上次读取失败的原因也是英文", async () => {
  Object.assign(globalThis, words);
  const { loadCheckinFetchMeta, loadFetchMeta, loadChangeFetchMeta } = await import("./storage");
  const error = "连不上 app.nio.com，请检查运行 NIO Mate 的设备能否上网";
  globalThis.fetch = async () => new Response(JSON.stringify({ ok: false, at: 1, error }));
  for (const load of [loadCheckinFetchMeta, loadFetchMeta, loadChangeFetchMeta]) {
    assert.equal((await load())?.error, "Can't reach app.nio.com. Check that the device running NIO Mate is online");
  }
});
