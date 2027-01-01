import assert from "node:assert/strict";
import test, { afterEach } from "node:test";
import { fetchRewardAccounts } from "./local-api";
import { fetchMaintenance } from "./statistics";
import { fetchChangeData } from "./storage";
import { fetchWelfareSnapshot } from "./welfare";

const native = globalThis.fetch;
afterEach(() => { globalThis.fetch = native; });
const answer = (reply: () => Promise<Response>) => { globalThis.fetch = reply as typeof fetch; };
Object.assign(globalThis, { window: globalThis });

test("没有订单和读不到订单不一样：读不到时报错，页面才不会当作没有", async () => {
  answer(async () => new Response("{}", { status: 404 }));
  assert.equal(await fetchChangeData(), null);
  assert.deepEqual(await fetchMaintenance(), []);
  answer(async () => new Response("{}", { status: 401 }));
  assert.deepEqual(await fetchMaintenance(), [], "还没有登录");
  answer(async () => new Response("{}", { status: 502 }));
  await assert.rejects(fetchChangeData(), /无法读取服务订单 \(502\)/);
  await assert.rejects(fetchMaintenance(), /无法读取维保记录 \(502\)/);
});

test("连不上服务器时写中文，不写浏览器的 Failed to fetch", async () => {
  answer(async () => { throw new TypeError("Failed to fetch"); });
  await assert.rejects(fetchChangeData(), (err: Error) => /连不上服务器/.test(err.message) && !/fetch/.test(err.message));
});

test("没有读到账号或福利时报错，不当作没有：不然看的和改的会换成默认的账号", async () => {
  let status = 502;
  answer(async () => new Response("{}", { status }));
  await assert.rejects(fetchRewardAccounts("tasks"), /无法读取账号 \(502\)/);
  await assert.rejects(fetchWelfareSnapshot(), /无法读取福利 \(502\)/);
  status = 200;
  assert.deepEqual(await fetchRewardAccounts("tasks"), { accounts: [], expired: "" }, "旧版服务器不说");
  assert.equal(await fetchWelfareSnapshot(), null, "还没有检查过");
});

test("蔚来账号都失效了才算失效，并分清正在看的是不是它", async () => {
  const real = globalThis.fetch;
  const ask = async (results: string[], shown: string) => {
    const accounts = results.map((result, i) => ({ key: `n${i}`, title: "蔚来", name: null, brand: "nio", result, cars: 1, tasks: true }));
    globalThis.fetch = async () => Response.json({ accounts: [...accounts, { key: "o", title: "乐道", name: null, brand: "onvo", result: "unchanged", cars: 1, tasks: true }], session: { nioAccount: "n0", result: shown } });
    const found = await fetchRewardAccounts("checkin");
    return [found.accounts.length, found.expired];
  };
  try {
    assert.deepEqual(await ask(["unchanged"], "unchanged"), [1, ""]);
    assert.deepEqual(await ask(["reauth"], "unchanged"), [0, "other"], "正在看乐道的车");
    assert.deepEqual(await ask(["reauth"], "reauth"), [0, "shown"], "页面上方写着");
    assert.deepEqual(await ask(["reauth", "unchanged"], "unchanged"), [1, ""]);
  } finally { globalThis.fetch = real; }
});
