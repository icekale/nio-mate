import assert from "node:assert/strict";
import test from "node:test";
import { AUTH_SLOTS } from "./auth-slots";
import { stockLogin } from "./capture-request";
import { importLines, slotProblem, slotToFix, type AuthSlot } from "./quick-auth";

const slots = (broken: Record<string, AuthSlot["kind"]>): AuthSlot[] => AUTH_SLOTS.map(slot => ({ ...slot, ok: slot.id in broken ? false : true, kind: broken[slot.id] ?? null }));

test("手动导入先选签名失效的接口，都正常时选第一个", () => {
  assert.equal(slotToFix(slots({ widget: "auth", journey: "sign" })).id, "journey");
  assert.equal(slotToFix(slots({ daily: "generic" })).id, "daily");
  assert.equal(slotToFix(slots({})).id, AUTH_SLOTS[0].id);
  assert.deepEqual(slots({ widget: null, daily: "sign" }).map(slotProblem).filter(Boolean), ["拉取失败", "签名失效"]);
  // 还没有读过的不算失败
  assert.equal(slotProblem(AUTH_SLOTS[0]), "");
});

test("导入后写明换了什么，和接着刷新的结果", () => {
  assert.deepEqual(importLines({ result: { tokenUpdated: false, updated: ["车况 widget", "当日里程"], power: "3 条充电记录", warnings: ["有一条没有认出来"] }, runs: { vehicle: "ok", change: "登录已失效" } }),
    ["Token 未变", "地址已更新：车况 widget、当日里程", "加电：3 条充电记录", "车况：已刷新", "换电订单：刷新失败 · 登录已失效", "有一条没有认出来"]);
});

test("库存登录信息只从库存的请求里取，写明少了什么", () => {
  const goods = "GET https://vtravel.link2shops.com/goodsDetail?id=1\n";
  assert.deepEqual(stockLogin(`${goods}Cookie: a=1; SZCRtoken=abc`), { cookie: "a=1; SZCRtoken=abc", token: "abc", summary: "GET vtravel.link2shops.com/goodsDetail · 已读取 Token · 已读取 Cookie" });
  assert.throws(() => stockLogin(`${goods}Host: x`), /没有找到 Cookie 或 token/);
  assert.throws(() => stockLogin("GET https://app.nio.com/app/api/icar/v2/widget/info\nCookie: a=1"), /这不是库存请求/);
});
