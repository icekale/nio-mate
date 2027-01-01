import assert from "node:assert/strict";
import test, { afterEach } from "node:test";
import { fetchMaintenance } from "./statistics";
import { fetchChangeData } from "./storage";

const native = globalThis.fetch;
afterEach(() => { globalThis.fetch = native; });
const answer = (reply: () => Promise<Response>) => { globalThis.fetch = reply as typeof fetch; };
Object.assign(globalThis, { window: globalThis });

test("没有订单和读不到订单不一样：读不到时报错，页面才不会当作没有", async () => {
  answer(async () => new Response("{}", { status: 404 }));
  assert.equal(await fetchChangeData(), null);
  assert.deepEqual(await fetchMaintenance(), []);
  answer(async () => new Response("{}", { status: 502 }));
  await assert.rejects(fetchChangeData(), /无法读取服务订单 \(502\)/);
  await assert.rejects(fetchMaintenance(), /无法读取维保记录 \(502\)/);
});

test("连不上服务器时写中文，不写浏览器的 Failed to fetch", async () => {
  answer(async () => { throw new TypeError("Failed to fetch"); });
  await assert.rejects(fetchChangeData(), (err: Error) => /连不上服务器/.test(err.message) && !/fetch/.test(err.message));
});
