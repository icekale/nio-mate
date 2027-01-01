import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { Reconcile } from "../components/Reconcile";
import { ordersText, reason, totals, type MonthCheck, type OrderCheck } from "./reconcile";
import type { VehicleEntry } from "./statistics";

const month = (name: string, rest: Partial<MonthCheck> = {}): MonthCheck => ({
  month: name, km: { here: 1000.4, nio: 1001 }, swaps: { here: 2, nio: 2 }, charge: { here: 100, nio: 104 }, charged: null, differences: [], ...rest,
});
const car = (name: string, checks?: MonthCheck[], orderCheck: OrderCheck | null = null) => ({ name, selected: true, statistics: { months: [], days: [], bills: [], maintenance: [], checks, orderCheck } }) as VehicleEntry;
const show = (...cars: VehicleEntry[]) => renderToStaticMarkup(createElement(Reconcile, { cars })).replace(/<[^>]+>/g, "|").replace(/\|+/g, "|");
const orders: OrderCheck = { orders: 87, paid: 148.49, missing: [], changed: 0, changedBy: 0, unsettled: 0, charges: 0, chargesPaid: 0 };

test("都对得上时写明两边的合计和订单，还没有核对过的车不显示", () => {
  const old = month("2023-12", { km: null, charge: null, charged: 80.4 });
  const text = show(car("甲", [old, month("2024-01"), month("2024-02")], orders));
  // 里程和充电从有得比的那个月算起
  assert.match(text, /\|里程 · 2024 年 1 月起\|2,001 km\|蔚来 2,002 km，相差不到 0\.1%\|/);
  assert.match(text, /\|换电 · 2023 年 12 月起\|6 次\|蔚来也是 6 次\|/);
  assert.match(text, /\|充电 · 2024 年 1 月起\|200 kWh\|蔚来 208 kWh，相差 3\.8%\|/);
  assert.match(text, /\|3 个月都对得上。\|87 笔换电订单都记上了，实付合计 ¥148\.49。\|/);
  // 新的在前；这里不知道的充电写出蔚来的度数
  assert.match(text, /\|2024\/02\|1,000\|蔚来 1,001\|2\|蔚来 2\|100\|蔚来 104\|2024\/01\|/);
  assert.match(text, /\|2023\/12\|—\|2\|蔚来 2\|—\|蔚来 80\|/);
  assert.equal(show(car("甲"), car("乙", [], orders)), "");
  assert.doesNotMatch(text, /甲/);
});

test("对不上的月份列出两边的数和原因，新的在前", () => {
  const off = (name: string) => month(name, { charge: { here: 165.5, nio: 85.4 }, differences: [{ of: "charge", why: [{ kind: "uncounted", here: 2, nio: 1 }] }] });
  const unknown = month("2026-05", { swaps: { here: 1, nio: 2 }, differences: [{ of: "swaps", why: [] }] });
  const text = show(car("甲", [unknown, month("2026-10"), off("2026-11")]), car("乙", [month("2026-11")]));
  assert.match(text, /\|甲\|.*\|3 个月里 1 个月对得上，2 个月相差较多：\|2026 年 11 月\|充电：这里 166 kWh，蔚来 85 kWh\|按电量变化充了 2 次，蔚来的月报只记了 1 次。\|2026 年 5 月\|换电：这里 1 次，蔚来 2 次\|原因还查不出来。\|查不出原因的，可以在/);
  assert.match(text, /\|乙\|.*\|1 个月都对得上。\|/);
  // 多的先收起
  const many = show(car("甲", ["01", "02", "03", "04", "05", "06", "07"].map(name => off(`2026-${name}`))));
  assert.match(many, /\|显示全部 7 处\|/);
  assert.equal(many.match(/蔚来的月报只记了/g)?.length, 5);
});

test("没有这一项的两边都不列进合计；从没换过电的不写 0 次", () => {
  const none = month("2026-10", { swaps: { here: 0, nio: 0 }, charge: null });
  assert.deepEqual(totals([none]).map(row => row.of), ["km"]);
});

test("每种原因各有一句话", () => {
  const at = (day: number) => new Date(2026, 4, day, 10).getTime();
  const swaps = [3, 3, 8].map(day => ({ kind: "unordered" as const, at: at(day), kwh: 52 }));
  assert.equal(reason({ of: "swaps", why: swaps }), "5 月 3 日、5 月 8 日的电量像换过电一样突然变多，但账号里没有订单，可能是用别的账号下的单。");
  const gaps = [1, 2, 3, 4].map(day => ({ kind: "gap" as const, from: at(day), to: at(day), km: 12.4 }));
  assert.equal(reason({ of: "km", why: gaps }), "里程表显示 5 月 1 日、5 月 2 日、5 月 3 日等 4 天还开了 50 km，蔚来的行程列表里没有。");
  assert.equal(reason({ of: "km", why: [{ kind: "across" }] }), "有一次行程跨过月底，两边算在不同的月份。");
  assert.equal(reason({ of: "charge", why: [{ kind: "across" }] }), "有一次充电跨过月底，两边算在不同的月份。");
  assert.equal(reason({ of: "swaps", why: [{ kind: "alone", count: 1 }] }), "有 1 次换电没有对应的订单。");
  assert.equal(reason({ of: "charge", why: [{ kind: "parked", days: 4 }] }), "充电前后停了 4 天，停着时用掉又充回来的电这里算不出来。");
  assert.equal(reason({ of: "charge", why: [{ kind: "since", day: "2026-06-16" }] }), "6 月 16 日以前的充电这里不知道。");
});

test("订单写明漏记的、改过的和没读到实付的", () => {
  const text = ordersText({ ...orders, missing: [new Date(2025, 4, 3, 10).getTime()], changed: 2, changedBy: -30, unsettled: 1 });
  assert.equal(text, "87 笔换电订单里有 1 笔没有记上（2025 年 5 月 3 日）。其中 2 笔的花费你改过，合计比订单少 ¥30.00。有 1 笔还没读到实付，先按原价算。");
  assert.equal(ordersText({ ...orders, orders: 0, charges: 2, chargesPaid: 41.95 }), "2 笔充电订单的实付 ¥41.95 也算进了花费。");
});
