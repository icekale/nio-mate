import assert from "node:assert/strict";
import test from "node:test";
import { shortStationName } from "./change";
import { batteryStays, costOf, freeSwaps, gapText, longTrips, swapBill, swapBills, usualGap, type Swap } from "./swap-archive";

const HOUR = 3600_000;
const swaps = (...hours: number[]): Swap[] => hours.map(hour => ({ startAt: hour * HOUR, station: "站", cost: hour === 0 ? null : 90 }));

test("长途途中的连续换电算一趟，不影响平时的间隔", () => {
  // 平时每 8 天一次；第 24 天起一趟 4 次；最后一天内换了 2 次不算长途
  const all = swaps(0, 192, 384, 576, 582, 600, 610, 802, 1000, 1005);
  assert.deepEqual(longTrips(all).map(run => run.map(swap => swap.startAt / HOUR)), [[576, 582, 600, 610]]);
  assert.equal(gapText(usualGap(all)!), "8 天");
  assert.equal(costOf(all), 9 * 90);
  assert.equal(usualGap(swaps(5)), null);
  assert.deepEqual([gapText(20 * 60_000), gapText(5.9 * HOUR), gapText(53.4 * 24 * HOUR)], ["20 分钟", "6 小时", "53 天"]);
});

test("免费换电算出次数和省下的钱，没有原价的只算次数", () => {
  const all = [{ cost: 90 }, { cost: 0, saved: 140.18 }, { cost: 0, saved: 82.89 }, { cost: 0, saved: null }, { cost: null }]
    .map((swap, i) => ({ startAt: i * HOUR, station: "站", ...swap }));
  const free = freeSwaps(all)!;
  assert.deepEqual([free.count, free.saved.toFixed(2), free.unpriced, costOf(all)], [3, "223.07", 1, 90]);
  assert.equal(freeSwaps(swaps(0, 1)), null);
});

test("站名去掉前后的“蔚来换电站”", () => {
  assert.equal(shortStationName("蔚来换电站 城北体育中心"), "城北体育中心");
  assert.equal(shortStationName("东湖公园 蔚来换电站"), "东湖公园");
});

test("每次换电算出补了几度和每度的价钱，每块电池算出里程、电耗和容量", () => {
  const at = (day: string) => Date.parse(`${day}+08:00`);
  const swap = (day: string, cost: number | null, before: number, after: number, odometerKm: number, arrivalKm = 10): Swap => ({
    startAt: at(day), station: "站", cost, reading: { before: { soc: before, kwh: before * 0.9 }, after: { soc: after, kwh: after * 0.9 }, odometerKm, arrival: { km: arrivalKm, kwh: arrivalKm / 5 } },
  });
  const swaps = [
    { startAt: at("2026-10-01T09:00"), station: "站", cost: 80 }, swap("2026-10-05T09:00", 126, 10, 90, 5000),
    swap("2026-10-05T14:00", null, 30, 90, 5270, 200), swap("2026-10-10T09:00", 54, 30, 90, 5500),
  ];
  const near = (value: number, expected: number) => assert.ok(Math.abs(value - expected) < 0.005, `${value} ≠ ${expected}`);
  const bill = swapBill(swaps[1], 0.5)!;
  near(bill.kwh, 72); near(bill.perKwh!, 1.75); near(bill.extra!, 90);
  assert.deepEqual([swapBill(swaps[0]), swapBill(swaps[2], 0.5)!.perKwh, swapBill(swaps[2], 0.5)!.extra], [null, null, null]);
  assert.equal(swapBill({ ...swaps[1], cost: 0 }, 0.5)!.perKwh, null);
  // 不知道费用的那次不算进平均
  const all = swapBills(swaps, 0.5)!;
  assert.equal(all.count, 2); near(all.perKwh, 180 / 126); near(all.extra!, 117);

  const days = { "2026-10-05": { km: 300, kwh: 90 }, "2026-10-06": { km: 40, kwh: 8 }, "2026-10-08": { km: 60, kwh: 12 }, "2026-10-10": { km: 50, kwh: 30 } };
  const [current, week, hours, first] = batteryStays({ swaps, stations: [], days, odometerKm: 5512 }, at("2026-10-11T09:00"));
  assert.deepEqual([current.to, current.km, current.consumption], [null, 12, null]);
  assert.equal(week.km, 230); near(week.consumption!, 20); near(week.capacityKwh!, 90);
  assert.equal(hours.km, 270); near(hours.consumption!, 20);
  assert.deepEqual([first.km, first.consumption, first.capacityKwh], [null, null, null]);
});
