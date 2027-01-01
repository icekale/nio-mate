import assert from "node:assert/strict";
import test from "node:test";
import { importView } from "../apps/web/modules/core.js";
import { recentView } from "../apps/web/recent.js";

const at = (text: string) => Date.parse(text + "+08:00");
const now = at("2026-12-28T20:14:00");
const car = (model: string) => ({ key: model, id: model, name: "我的" + model, model });
const status = (soc: number, km: number, state = 2) => ({ soc_status: { soc, remaining_actual_range: km, charge_state: 0 }, exterior_status: { vehicle_state: state } });
const session = (...models: string[]) => ({ vehicles: models.map(car), verification: { reading: { state: 2 } } });
const data = {
  dispatch: { settings: { homeChargers: 2, chargeBelow: null }, cars: [{ id: "ET7", parkedSince: at("2026-12-28T17:34:00"), atLeast: false, place: "家" }] },
  tray: { account: { vehicleId: "ET7", cars: ["ES9", "ET5T", "ET7"].map(car) },
    cars: [{ id: "ES9", status: status(40.5, 133) }, { id: "ET5T", status: status(69, 261, 1) }, { id: "ET7", status: status(92.5, 470) }] },
  drives: [{ startAt: at("2026-12-28T16:52:00"), endAt: at("2026-12-28T17:34:00"), startPlace: "公司", endPlace: "家", distanceKm: 16, startSoc: 96.5, endSoc: 93 }],
  energy: [{ kind: "charge", startAt: at("2026-12-27T23:02:00"), energyKwh: 14, cost: 5.32 }],
  stats: {
    months: [{ month: "2026-12", driveCount: 4, driveDistanceKm: 35, chargeCount: 2, chargeCost: 16.53, swapCount: 0, swapCost: 0 }],
    days: [{ day: "2026-12-27", driveCount: 2 }, { day: "2026-12-28", driveCount: 2 }],
    bills: [{ day: "2026-12-27", kind: "charge", cost: 11.21 }, { day: "2026-12-27", kind: "charge", cost: 5.32 }],
  },
};

test("首页第二排写出最近动态、本月用车和每辆车该不该充", () => {
  const view = recentView(session("ES9", "ET5T", "ET7"), data, now);
  assert.deepEqual(view.latest, [["上次行程", "今天 16:52–17:34"], ["公司 → 家", "16 km · 耗电 3.5%"], ["上次充电", "昨天 · 14 kWh · ¥5.32"]]);
  const energy = [{ kind: "swap", startAt: now, energyKwh: 42.5, cost: 0 }];
  assert.deepEqual(recentView(session("ET7"), { ...data, energy }, now).latest[2], ["上次换电", "今天 · 42.5 kWh · ¥0"]);
  for (const energyKwh of [0, -1.3]) {
    const order = { ...energy[0], energyKwh, energySource: "order" };
    assert.deepEqual(recentView(session("ET7"), { ...data, energy: [order] }, now).latest[2], ["上次换电", "今天 · " + energyKwh + " kWh · ¥0"]);
  }
  assert.deepEqual(view.month, [["12/27 起行驶", "35 km · 4 次"], ["充电和换电", "充电 2 次"], ["补能花费", "¥16.53"]]);
  assert.equal(view.title, "我的三辆车");
  assert.deepEqual(view.cars.map(row => [row.name, row.tag, row.value].join(" ")), ["ES9 先充 40.5% · 133 km", "ET7 不急 92.5% · 470 km", "ET5T 行驶中 69% · 261 km"]);
});

test("以前的行程补上后整月都有里程，充电仍标明从哪天开始记录", () => {
  const stats = { ...data.stats, recordedSince: "2026-12-26", days: [{ day: "2026-11-30", driveCount: 1 }, ...data.stats.days] };
  assert.deepEqual(recentView(session("ET7"), { ...data, stats }, now).month.slice(0, 2), [["行驶里程", "35 km · 4 次"], ["充电和换电", "充电 2 次（12/26 起）"]]);
});

test("有推算的充电时写度数不写次数，花费写明有些没有记录", () => {
  const months = [{ ...data.stats.months[0], chargeCount: 5, chargeEstimatedCount: 3, chargeEnergyKwh: 180.4 }];
  const stats = { ...data.stats, months, recordedSince: "2026-12-26", chargesSince: "2025-01-03" };
  assert.deepEqual(recentView(session("ET7"), { ...data, stats }, now).month.slice(1), [["充电和换电", "充电 约 180 kWh"], ["补能花费", "¥16.53 · 有些未记录"]]);
  // 新版服务器把推算的也列在 bills 里，不能算两遍
  const guessed = [15, 20, null].map(cost => ({ day: "2026-12-20", kind: "charge", cost, estimated: true }));
  const listed = { ...stats, months: [{ ...months[0], chargeCost: 51.53 }], bills: [...stats.bills, ...guessed] };
  assert.deepEqual(recentView(session("ET7"), { ...data, stats: listed }, now).month[2], ["补能花费", "¥51.53 · 有些未记录"]);
});

test("导入进度写出正在做哪一步、大约还要多久，读完后不显示", () => {
  const progress = { orders: 0, months: 0, lists: 12, tripsRead: 0, trips: 300, secondsLeft: null, keepOpen: true };
  const listing = importView(progress)!;
  assert.equal(listing.left, "正在统计数量");
  assert.match(listing.note, /保持打开/);
  assert.deepEqual(listing.steps.map(step => step.state), ["已完成", "已完成", "正在读取", "等待中"]);
  const reading = importView({ ...progress, lists: 0, tripsRead: 1250, trips: 5000, secondsLeft: 4500, keepOpen: false })!;
  assert.equal(reading.left, "大约还要 1.5 小时");
  assert.doesNotMatch(reading.note, /保持打开/);
  assert.deepEqual([reading.steps[3].state, reading.share], ["1,250 / 5,000", 0.25]);
  assert.equal(importView(null), null);
});

test("只有一辆车不列车辆；不知道的费用不当成 ¥0，没读到的数据照实写", () => {
  const unpriced = { ...data.stats, bills: [...data.stats.bills, { day: "2026-12-28", kind: "charge", cost: null }] };
  const view = recentView(session("ET7"), { ...data, drives: null, energy: [], stats: unpriced }, now);
  assert.deepEqual(view.cars, []);
  assert.deepEqual(view.latest, [["上次行程", "读取失败"], ["上次补能", "还没有记录"]]);
  const unnamed = recentView(session("ET7"), { ...data, drives: [{ ...data.drives[0], endPlace: null }] }, now);
  assert.deepEqual(unnamed.latest[1], ["里程和耗电", "16 km · 耗电 3.5%"]);
  assert.deepEqual(recentView(session("ET7"), { ...data, drives: [] }, now).latest[0], ["上次行程", "还没有记录"]);
  assert.deepEqual(view.month[2], ["补能花费", "¥16.53 · 1 次未记录"]);
});
