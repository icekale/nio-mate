import assert from "node:assert/strict";
import test from "node:test";
import { carLine, deleteQuestion, type EarlierAccount } from "../src/lib/earlier-accounts.js";

const at = (day: string) => Date.parse(day + "T12:00:00+08:00");
const car = { key: "k", name: null, model: null, brand: "onvo" as const, left: false, elsewhere: false, trips: 1234, firstAt: at("2025-03-01"), lastAt: at("2026-04-02") };
const account: EarlierAccount = { key: "a", brands: ["onvo"], cars: [car], checkins: 9, orders: 2, shared: false, showable: true };

test("删除以前账号的记录前，写明删什么、怎么留一份、备份里还有", () => {
  assert.equal(carLine(car), "乐道 · 1,234 次行程 · 2025-03-01 到 2026-04-02");
  const question = deleteQuestion(account);
  for (const said of [/不能恢复/, /签到记录/, /先点「显示记录」/, /备份里仍然有/]) assert.match(question, said);
  // 同一个人的另一个账号还在用签到记录
  assert.doesNotMatch(deleteQuestion({ ...account, shared: true }), /签到/);
});
