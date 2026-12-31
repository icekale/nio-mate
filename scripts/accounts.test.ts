import assert from "node:assert/strict";
import test from "node:test";
import { accountLines, leaveQuestion } from "../apps/web/accounts.js";

const account = { key: "k", title: "乐道", name: null, brand: "onvo" as const, result: "unchanged", cars: 0 };
const time = () => "12/30 10:00";

test("只有订单的账号说明提车后出现，不当成出错", () => {
  assert.deepEqual(accountLines({ ...account, checkedAt: 1, ordered: ["L90 六座版Pro"] }, time),
    ["已登录 · 检查于 12/30 10:00", "L90 六座版Pro：提车后自动出现"]);
  assert.deepEqual(accountLines({ ...account, result: "reauth", ordered: [] }, time), ["登录已失效"]);
});

test("解除绑定的账号写明记录还能看，不说成登录失效", () => {
  assert.deepEqual(accountLines({ ...account, result: "reauth", unbound: true, cars: 1, checkedAt: 1 }, time), ["已解除绑定，停止更新，记录照常查看"]);
});

test("解除绑定前写明，另一个账号也有的车会接着读取", () => {
  assert.match(leaveQuestion({ ...account, overlaps: true }), /改由那个账号接着读取/);
  assert.doesNotMatch(leaveQuestion(account), /另一个账号/);
});
