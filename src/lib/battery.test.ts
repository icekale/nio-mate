import assert from "node:assert/strict";
import test from "node:test";
import { batteryChange, chargeCycles, chargeHabits, dwellAdvice, rangeAt, realRange, seasonRanges, standingLoss, temperatureRanges } from "./battery";
import type { DriveRecord, EnergySessionRecord } from "./timeline";

const drive = (km: number, used: number, temperature: number | null) =>
  ({ distanceKm: km, startSoc: 80, endSoc: 80 - used, startMileage: null, endMileage: null, outsideTempAvg: temperature }) as DriveRecord;

test("the real range follows driven distance and temperature, not single short trips", () => {
  assert.equal(realRange([drive(40, 10, 20), drive(4, 1, 20), drive(30, 2, 20)]), null);
  const range = realRange([drive(40, 10, 21), drive(42, 10, 22), drive(44, 10, 24), drive(30, 10, -3), drive(5, 5, 20)])!;
  assert.equal(range.samples, 4);
  assert.equal(range.full, 410);
  assert.deepEqual(range.temperatures, [{ from: -5, full: 300, samples: 1 }, { from: 20, full: 420, samples: 3 }]);
  // 单次行程不足以代表一档气温，三次也比不过没有气温的几十次
  assert.equal(rangeAt(realRange([...Array.from({ length: 20 }, () => drive(50, 10, null)), drive(42, 10, 22), drive(42, 10, 22), drive(42, 10, 22)])!, 23), 500);
  assert.deepEqual([rangeAt(range, 23), rangeAt(range, -2), rangeAt(range, null)], [420, 410, 410]);
});

test("battery changes are only compared within one battery", () => {
  const days = Array.from({ length: 30 }, (_, i) => ({ day: `2026-03-${String(i + 1).padStart(2, "0")}`, fullRangeKm: i < 10 ? 600 : 500 - i, mileage: null }));
  assert.equal(batteryChange(days.slice(0, 13), []), null);
  assert.deepEqual(batteryChange(days, ["2026-03-10", "2026-03-02"]), { since: "2026-03-11", first: 487, last: 474 });
  assert.equal(batteryChange(days, ["2026-03-20"]), null);
});

test("charging habits leave unknown prices out of the average", () => {
  const charge = (extra: Partial<EnergySessionRecord>) =>
    ({ kind: "charge", startAt: Date.UTC(2026, 2, 1, 15), startSoc: 20, endSoc: 80, energyKwh: 40, maxPowerW: 7000, cost: 20, ...extra }) as EnergySessionRecord;
  const habits = chargeHabits([charge({}), charge({ cost: null, maxPowerW: 90_000, endSoc: null }), charge({ kind: "swap", cost: 90 })]);
  assert.deepEqual([habits.count, habits.fast, habits.slow, habits.energyKwh], [2, 1, 1, 80]);
  assert.equal(habits.pricePerKwh, 0.5);
  assert.deepEqual([habits.averageStart, habits.averageEnd, habits.hours[23]], [20, 80, 2]);
});

test("charging advice depends on the kind of battery", () => {
  const high = [0, 0, 0, 0, 0, 0, 0, 30, 30, 40];
  assert.match(dwellAdvice(high, false), /有 40% 的时间电量在 90% 以上/);
  assert.match(dwellAdvice(high, true), /可以放心充满/);
  assert.match(dwellAdvice([0, 0, 0, 0, 0, 50, 50, 0, 0, 0], true), /每周充满一次/);
  assert.match(dwellAdvice([15, 15, 0, 0, 0, 0, 70, 0, 0, 0], true), /低于 20%/);
});

test("standing loss is weighted by time and leaves out months with few stays", () => {
  const month = (name: string, stays: number, hours: number, lostSoc: number) => ({ month: name, stays, hours, lostSoc });
  const rows = [month("2025-03", 20, 240, 50), month("2025-04", 10, 240, 5), month("2026-02", 4, 48, 20), month("2026-03", 30, 720, 60)];
  const loss = standingLoss(rows, "2026-03-20")!;
  assert.deepEqual(loss.months.map(row => [row.month, row.perDay]), [["2025-04", 0.5], ["2026-03", 2]]);
  assert.equal(loss.average, 1.625);
  assert.equal(standingLoss(rows.slice(2, 3), "2026-03-20"), null);
});

test("each season of the past year has its own range, the current one first", () => {
  const at = (month: number, used: number, year = 2026) => ({ ...drive(40, used, null), startAt: Date.UTC(year, month - 1, 15) });
  const rows = [at(1, 12), at(2, 12), at(12, 12), at(7, 8), at(8, 8), at(7, 8), at(4, 10), at(1, 4, 2025), at(2, 4, 2025), at(2, 4, 2025)];
  const seasons = seasonRanges(rows, Date.UTC(2026, 11, 30));
  assert.deepEqual(seasons.map(row => [row.name, Math.round(row.full), row.samples]), [["冬天", 333, 3], ["夏天", 500, 3]]);
});

test("the ranges by temperature cover the past year, not older trips or single ones", () => {
  const now = Date.UTC(2026, 11, 30);
  const trip = (temperature: number, used: number, daysAgo: number) => ({ ...drive(40, used, temperature), startAt: now - daysAgo * 86_400_000 });
  const rows = [trip(-3, 10, 1), trip(-1, 10, 2), trip(-4, 10, 340), trip(22, 8, 160), trip(21, 8, 170), trip(24, 8, 180), trip(12, 9, 60), trip(-2, 4, 400), trip(-2, 4, 401)];
  assert.deepEqual(temperatureRanges(rows, now), [{ from: -5, full: 400, samples: 3 }, { from: 20, full: 500, samples: 3 }]);
});

test("充电循环只算现在这块电池换上以后充的电，不知道度数的另外说明", () => {
  const session = (kind: string, startAt: number, energyKwh: number | null) => ({ kind, startAt, energyKwh }) as EnergySessionRecord;
  const sessions = [session("charge", 10, 60), session("swap", 20, null), session("charge", 30, 50), session("charge", 40, 25), session("charge", 50, null)];
  assert.deepEqual(chargeCycles(sessions, 75, 20), { kwh: 75, cycles: 1, count: 3, estimated: 0, unknown: 1, since: 20 });
  assert.deepEqual([chargeCycles(sessions, 75, null)?.kwh, chargeCycles(sessions, 75, null)?.since], [135, 10]);
  assert.equal(chargeCycles([...sessions, { ...session("charge", 55, 10), source: "trips" } as EnergySessionRecord], 75, 20)?.estimated, 1);
  assert.equal(chargeCycles(sessions, 75, 60), null, "换上以后没有充过电");
});
