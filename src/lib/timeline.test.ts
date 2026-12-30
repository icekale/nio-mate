import assert from "node:assert/strict";
import test from "node:test";
import {
  buildTimeline,
  filterTimeline,
  fmtDurationFromMin,
  groupTimelineByDay,
  parkedLoss,
  parkedLossPerDay,
  type DriveRecord,
  type EnergySessionRecord,
  type VehicleStateRecord,
} from "./timeline";

const at = (day: number, hour: number, minute = 0) => new Date(2026, 11, day, hour, minute).getTime();

const drive: DriveRecord = {
  id: "d1",
  startAt: at(25, 8, 10),
  endAt: at(25, 8, 40),
  startLat: 31.2,
  startLng: 121.4,
  endLat: 31.25,
  endLng: 121.45,
  distanceKm: 12.5,
  durationMin: 30,
  startSoc: 80,
  endSoc: 76,
  startRangeKm: 400,
  endRangeKm: 380,
  startMileage: 10000,
  endMileage: 10012.5,
  avgSpeedKmh: 25,
  maxSpeedKmh: 60,
  energyKwh: 2.5,
  outsideTempAvg: 10,
  insideTempAvg: 21,
};

const session = (overrides: Partial<EnergySessionRecord>): EnergySessionRecord => ({
  id: "s1",
  kind: "swap",
  source: "swap_order",
  startAt: at(25, 12),
  endAt: null,
  durationMin: null,
  startSoc: null,
  endSoc: null,
  startRangeKm: null,
  endRangeKm: null,
  startMileage: null,
  endMileage: null,
  energyKwh: null,
  energySource: "none",
  maxPowerW: null,
  stationName: "服务区",
  address: null,
  lat: null,
  lng: null,
  geofenceName: null,
  orderNo: "o1",
  orderCost: 140,
  cost: 140,
  costSource: "order",
  currency: "CNY",
  notes: null,
  confidence: "low",
  ...overrides,
});

const state = (overrides: Partial<VehicleStateRecord>): VehicleStateRecord => ({
  id: "st1", state: "parked", startAt: at(24, 20), endAt: at(25, 7), startSoc: 80, endSoc: 78.5, startRangeKm: 400, endRangeKm: 392,
  lat: 31.2, lng: 121.4, place: "家", moved: false, guarded: true, ...overrides,
});
const states = [state({}), state({ id: "st2", state: "charging", startAt: at(25, 9), endAt: at(25, 10) })];

test("buildTimeline merges drives, energy sessions and parked states newest first", () => {
  const items = buildTimeline(
    [drive],
    [session({ id: "swap1" }), session({ id: "charge1", kind: "charge", startAt: at(25, 14), stationName: "家充", energyKwh: 10 })],
    states,
  );
  assert.deepEqual(items.map((item) => item.kind), ["charge", "swap", "drive", "parked"]);
  const driveItem = items.find((item) => item.kind === "drive");
  assert.equal(driveItem?.distanceKm, 12.5);
  assert.equal(driveItem?.startSoc, 80);
  const parked = items.find((item) => item.kind === "parked");
  assert.equal(parked?.durationMin, 660);
  assert.equal(items.some((item) => item.id === "st2"), false);
});

test("以前的行程和停车排进时间线，充电和换电期间的停车不重复", () => {
  const earlier = (id: string, day: number, hour: number) => ({ ...drive, id: `nio-${id}`, startAt: at(day, hour), endAt: at(day, hour + 1), fromNio: true });
  const stay = (id: string, from: number, to: number) => state({ id: `nio-${id}`, startAt: from, endAt: to, startSoc: 60, endSoc: 59 });
  const items = buildTimeline(
    [drive, earlier("a", 20, 8), earlier("b", 20, 18), earlier("c", 21, 8), earlier("d", 21, 10)],
    [session({ id: "nio-b", kind: "charge", source: "trips", startAt: at(20, 19), endAt: at(21, 8) }), session({ id: "swap", startAt: at(21, 8, 58) })],
    [stay("a", at(20, 9), at(20, 18)), stay("b", at(20, 19), at(21, 8)), stay("c", at(21, 9), at(21, 9, 6)), stay("d", at(21, 11), at(24, 9))],
  );
  assert.deepEqual(items.map(item => item.id), ["d1", "nio-d", "nio-d", "swap", "nio-c", "nio-b", "nio-b", "nio-a", "nio-a"]);
  assert.deepEqual(items.map(item => item.kind).filter(kind => kind === "parked").length, 2);
});

test("filterTimeline applies kind and inclusive local-day range", () => {
  const items = buildTimeline([drive], [session({ id: "swap1" }), session({ id: "swap2", startAt: at(23, 9) })], states);
  assert.equal(filterTimeline(items, "swap", "", "").length, 2);
  assert.equal(filterTimeline(items, "swap", "2026-12-24", "2026-12-25").length, 1);
  assert.equal(filterTimeline(items, "all", "2026-12-25", "2026-12-25").map((item) => item.kind).join(","), "swap,drive");
  assert.equal(filterTimeline(items, "drive", "2026-12-26", "").length, 0);
});

test("groupTimelineByDay groups descending by local day", () => {
  const items = buildTimeline([drive], [session({ id: "swap2", startAt: at(23, 9) })], states);
  const groups = groupTimelineByDay(items);
  assert.deepEqual(groups.map((group) => group.day), ["2026-12-25", "2026-12-24", "2026-12-23"]);
  assert.equal(groups[0].items.length, 1);
  assert.equal(groups[1].items[0].kind, "parked");
});

test("duration formatting handles missing and sub-minute values", () => {
  assert.equal(fmtDurationFromMin(null), "—");
  assert.equal(fmtDurationFromMin(0), "不足 1 分钟");
  assert.equal(fmtDurationFromMin(95), "1 小时 35 分");
});

test("parking loss is left out when the car was driven unseen, and per day only for long stays", () => {
  assert.equal(parkedLoss(state({})), 1.5);
  assert.equal(parkedLoss(state({ moved: true })), null);
  assert.equal(parkedLoss(state({ endSoc: 85 })), null);
  assert.equal(parkedLossPerDay(state({})), null);
  assert.equal(parkedLossPerDay(state({ endAt: at(26, 20) })), 0.75);
});
