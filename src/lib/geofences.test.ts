import assert from "node:assert/strict";
import test from "node:test";
import { formOf, inputOf, knowsPrice, labelSides, nearFences, newestPlace, newTariff, parkingMonths, priceText, zoomFor, type Geofence, type ParkingRecord } from "./geofences";
import type { Place } from "./places";

const home: Geofence = { id: "g", name: "家", lat: 31.2204, lng: 121.4806, radiusM: 200, costPerKwh: 0, costPerMinute: 0, sessionFee: 0, notes: null };
const rule = { freeMinutes: 0, stepMinutes: 0, stepPrice: 0, entryFee: 0, dailyCap: 0, monthlyFee: 0 };
const saved = (form: ReturnType<typeof formOf>) => {
  const result = inputOf(form);
  assert.ok("input" in result, JSON.stringify(result));
  return result.input;
};
const wrong = (form: ReturnType<typeof formOf>) => {
  const result = inputOf(form);
  assert.ok("error" in result);
  return [result.error, result.fold];
};

test("列表里只写填过的价格，电价不四舍五入", () => {
  assert.equal(priceText(home), "没有设置费用");
  assert.equal(priceText({ ...home, free: true }), "充电免费");
  assert.equal(priceText({ ...home, costPerKwh: 0.6172, sessionFee: 0.5 }), "电费 ¥0.6172 / 度 · 每次加 ¥0.50");
  assert.equal(priceText({ ...home, parking: { ...rule, stepMinutes: 60, stepPrice: 8, freeMinutes: 30, dailyCap: 60 } }), "停车每 60 分钟 ¥8，前 30 分钟免费，24 小时封顶 ¥60");
  const tariffs = [{ costPerKwh: 0.6, periods: [] }, { from: "2026-06-01", costPerKwh: 0.62, periods: [{ days: "weekday" as const, start: "22:00", end: "06:00", costPerKwh: 0.31 }] }];
  assert.equal(priceText({ ...home, tariffs }, "2026-05-31"), "电费 ¥0.60");
  assert.equal(priceText({ ...home, tariffs }, "2026-06-01"), "电费 ¥0.62，工作日 22:00–06:00 ¥0.31");
  assert.equal(priceText({ ...home, tariffs: tariffs.slice(1) }, "2026-05-31"), "电费 2026-06-01 起按分时电价");
  assert.deepEqual([home, { ...home, free: true }, { ...home, sessionFee: 1 }, { ...home, tariffs }].map(knowsPrice), [false, true, true, true]);
});

test("打开编辑再保存，什么都不会变", () => {
  const full: Geofence = { ...home, costPerKwh: 0.5, costPerMinute: 0.1, sessionFee: 2, notify: true, notes: "B2 层",
    tariffs: [{ costPerKwh: 0, periods: [{ days: "weekend", start: "00:00", end: "24:00", costPerKwh: 0.3 }] }, { from: "2026-06-01", costPerKwh: 0.62, periods: [] }],
    parking: { ...rule, freeMinutes: 30, stepMinutes: 60, stepPrice: 8, entryFee: 1, dailyCap: 60 } };
  const { id: _, ...input } = full;
  assert.deepEqual(saved(formOf(full)), { ...input, free: false });
  const { id: __, ...plain } = home;
  assert.deepEqual(saved(formOf(home)), { ...plain, tariffs: [], free: false, parking: null, notify: false });
  assert.deepEqual(saved(formOf({ ...home, parking: { ...rule, monthlyFee: 600 } })).parking, { ...rule, monthlyFee: 600 });
});

test("没填电价是不知道，选了免费或填了 0 才是免费", () => {
  const form = formOf(home);
  assert.equal(saved(form).free, false);
  assert.equal(saved({ ...form, costPerKwh: "0" }).free, true);
  assert.equal(saved({ ...form, costPerKwh: "0", sessionFee: "2" }).free, false);
  // 选了免费，以前填的价格就不再算
  const free = saved({ ...form, free: true, costPerKwh: "0.5", sessionFee: "2", tariffs: [newTariff()] });
  assert.deepEqual([free.free, free.costPerKwh, free.sessionFee, free.tariffs], [true, 0, 0, []]);
});

test("填错时写明是哪里，收起的那一项会打开", () => {
  const form = formOf(home);
  assert.deepEqual(wrong({ ...form, name: " " }), ["请填写名称，最多 80 个字", undefined]);
  assert.deepEqual(wrong({ ...form, lat: "", lng: "" }), ["请在地图上选择位置", undefined]);
  assert.equal(wrong({ ...form, lat: "91" })[1], "position");
  assert.equal(wrong({ ...form, lng: "" })[1], "position");
  for (const radiusM of ["", "0", "100001", "-1"]) assert.match(wrong({ ...form, radiusM })[0]!, /半径/);
  assert.match(wrong({ ...form, costPerKwh: "-1" })[0]!, /电费/);
  assert.equal(wrong({ ...form, sessionFee: "100001" })[1], "extra");
  const tariff = newTariff();
  assert.equal(wrong({ ...form, tariffs: [tariff] })[1], "tariffs");
  assert.match(wrong({ ...form, tariffs: [{ ...tariff, costPerKwh: "0.6" }] })[0]!, /第 1 版电价有时段没有填完整/);
  const done = { from: "", costPerKwh: "0.6", periods: [] };
  assert.match(wrong({ ...form, tariffs: [done, done] })[0]!, /生效日期不能相同/);
  const parking = (change: object) => ({ ...form, parking: { ...form.parking, ...change } });
  assert.deepEqual(wrong(parking({ kind: "month" })), ["请填写每月的停车费", "parking"]);
  assert.match(wrong(parking({ kind: "time" }))[0]!, /入场费/);
  assert.match(wrong(parking({ kind: "time", stepPrice: "8" }))[0]!, /每多少分钟/);
  assert.match(wrong(parking({ kind: "time", entryFee: "8", freeMinutes: "1.5" }))[0]!, /整数/);
});

test("停车费用按月分组，月租一个月一行，合计和服务器一致", () => {
  const at = (text: string) => Date.parse(`${text}:00+08:00`);
  const stay = (geofenceId: string, start: string, end: string | null, cost = 0): ParkingRecord => ({ geofenceId, geofenceName: geofenceId, startAt: at(start), endAt: end ? at(end) : null,
    minutes: ((end ? at(end) : at("2027-01-02T12:00")) - at(start)) / 60_000, cost, rented: geofenceId === "公司", approximate: false });
  const fences = [{ ...home, id: "公司", parking: { ...rule, monthlyFee: 600 } }];
  const records = [stay("商场", "2027-01-02T10:00", null, 16), stay("公司", "2026-12-31T22:00", "2027-01-01T10:00"), stay("商场", "2026-12-31T23:00", "2027-01-01T01:00", 8), stay("商场", "2026-12-20T10:00", "2026-12-20T10:00"), stay("公司", "2026-12-30T08:00", "2026-12-30T18:00")];
  const months = parkingMonths({ records, months: { "2026-12": 608, "2027-01": 616 } }, fences, at("2027-01-02T12:00"));
  assert.deepEqual(months.map(({ month, cost, rows }) => [month, cost, rows.map(row => [row.name, row.cost, row.minutes, "stays" in row ? row.stays : null])]), [
    ["2027-01", 616, [["公司", 600, 600, 1], ["商场", 16, 120, null]]],
    ["2026-12", 608, [["公司", 600, 720, 2], ["商场", 8, 120, null]]],
  ]);
  for (const { cost, rows } of months) assert.equal(rows.reduce((sum, row) => sum + row.cost, 0), cost);
});

test("地图上的名称不互相盖住，也不伸出地图", () => {
  const size = { x: 400, y: 300 };
  const at = (x: number, y: number, width = 100) => ({ x, y, width });
  assert.deepEqual(labelSides([at(150, 100), at(170, 105)], size), ["left", "right"]);
  // 左边放不下就写在上面
  assert.deepEqual(labelSides([at(100, 100), at(120, 105)], size), ["top", "right"]);
  assert.deepEqual(labelSides([at(380, 100)], size), ["left"]);
  assert.deepEqual(labelSides([at(200, 100, 260)], size), ["top"]);
  // 叠在一起时左右各写一个，上下的会碰到它们的角，先不写；地图外面的也不写
  assert.deepEqual(labelSides([...Array(4).fill(at(200, 150)), at(900, 100)], size), ["right", "left", null, null, null]);
});

test("缩放级别让整个圆圈都看得见", () => {
  assert.equal(zoomFor(50, 31.2, 220), 17);
  assert.equal(zoomFor(200, 31.2, 200), 16);
  assert.ok(zoomFor(5000, 31.2, 220) < zoomFor(1000, 31.2, 220));
  assert.equal(zoomFor(100000, 31.2, 10), 4);
});

test("外地的围栏不会把家附近的挤成一团，新建从还没有围栏的地点开始", () => {
  const at = (id: string, lat: number) => ({ ...home, id, lat });
  const fences = [at("外地", 35), at("家", 31.2), at("公司", 31.3)];
  assert.deepEqual(nearFences(fences).map(fence => fence.id), ["家", "公司"]);
  assert.deepEqual([nearFences([]), nearFences(fences.slice(0, 1)).length], [[], 1]);
  const place = (name: string | null, lastAt: number) => ({ name, lastAt }) as Place;
  assert.equal(newestPlace([place("家", 9), place(null, 3), place(null, 5)])?.lastAt, 5);
  assert.equal(newestPlace([place("家", 9), place("公司", 3)])?.lastAt, 9);
  assert.equal(newestPlace([]), null);
});
