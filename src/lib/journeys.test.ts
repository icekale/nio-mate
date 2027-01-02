import assert from "node:assert/strict";
import test from "node:test";
import { badges, earnedBadges, milestones, nearestBadges, personalRecords, posterBadges } from "./achievements";
import { recapTotals, yearRecap } from "./recap";
import { arrivedAt, citiesOnTheWay, findJourneys, journeyDays, journeyName, journeyTimes, type Journey } from "./journeys";
import type { EnergyBill, VehicleStatistics } from "./statistics";
import { legsOf, type DriveRecord, type EnergySessionRecord } from "./timeline";

/** `hour` 为 2026-03-01 起的北京时间小时数 */
const drive = (hour: number, endLat: number, km: number, extra: Partial<DriveRecord> = {}): DriveRecord => {
  const startAt = Date.UTC(2026, 1, 28, 16) + hour * 3600_000;
  return {
    id: "d" + hour, startAt, endAt: startAt + 3600_000, durationMin: 60, distanceKm: km, startLat: null, startLng: null, endLat, endLng: 121,
    startSoc: null, endSoc: null, startRangeKm: null, endRangeKm: null, startMileage: null, endMileage: null, avgSpeedKmh: null, maxSpeedKmh: null,
    energyKwh: null, outsideTempAvg: null, insideTempAvg: null, ...extra,
  };
};
/** 每天早出晚归，第 4 天出门，第 6 天回来 */
const month = [
  ...[1, 2, 3].flatMap(day => [drive(day * 24 + 8, 31.05, 8), drive(day * 24 + 18, 31, 8)]),
  drive(4 * 24 + 9, 33, 220), drive(5 * 24 + 10, 33.2, 40), drive(6 * 24 + 15, 31, 230),
  ...[7, 8].flatMap(day => [drive(day * 24 + 8, 31.05, 8), drive(day * 24 + 18, 31, 8)]),
];

const HOME = "江苏省苏州市某区某小区";
/** 在外面的两晚分别住在两个地方 */
const named = (first: string, second: string) => month.map((row, i) => ({
  ...row, startAddress: i === 7 ? first : i === 8 ? second : HOME, endAddress: i === 6 ? first : i === 7 ? second : HOME,
}));

test("离家过夜的出行自动成为旅途，名称和途经的城市取自蔚来给的地名", () => {
  const drives = named("浙江省宁波市某区某酒店", "海南省海南省直辖县琼中黎族苗族自治县某酒店");
  assert.deepEqual(findJourneys(drives, []), [{ id: "auto-2026-03-05", name: "海南琼中", from: "2026-03-05", to: "2026-03-07", note: "" }]);
  assert.deepEqual(citiesOnTheWay(journeyDays({ from: "2026-03-05", to: "2026-03-07" }, drives, [])), ["宁波", "琼中"]);
  assert.deepEqual([arrivedAt(drives[6]), arrivedAt(drives[7])], ["宁波 · 某酒店", "琼中 · 某酒店"]);
  assert.equal(arrivedAt({ ...month[6], endAddress: "广东省东莞市某某小区" }), "东莞 · 某某小区");
  // 同一个市里写区县；没有地名时用日期
  assert.equal(findJourneys(named("江苏省苏州市昆山市某路", "江苏省苏州市昆山市某路"), [])[0].name, "昆山");
  assert.equal(findJourneys(month, [])[0].name, "3 月 5 日出行");
  // 自己添加时不填名称，当天来回的取最远的地方
  assert.equal(journeyName({ from: "2026-03-05", to: "2026-03-05" }, drives), "宁波");
  const saved: Journey = { id: "a", name: "x", from: "2026-03-07", to: "2026-03-07", note: "" };
  assert.deepEqual(findJourneys(drives, [saved]), []);
  assert.deepEqual(findJourneys(drives.slice(0, 2), []), []);
});

test("a journey lists its days with driving and spending", () => {
  const session = { startAt: month[7].startAt, cost: 90 } as EnergySessionRecord;
  const days = journeyDays({ from: "2026-03-05", to: "2026-03-07" }, month, [session]);
  assert.deepEqual(days.map(row => [row.day, row.drives.length, row.km, row.cost]), [["2026-03-05", 1, 220, 0], ["2026-03-06", 1, 40, 90], ["2026-03-07", 1, 230, 0]]);
});

test("旅途的时间分成行驶、补能和停车，过夜慢充只算记录到的充电时间", () => {
  const trips = [drive(9, 33, 200, { energyKwh: 36 }), drive(10.5, 33.2, 50, { energyKwh: 9 }), drive(24, 31, 100, { fromNio: true })];
  const swap = { kind: "swap", startAt: trips[0].endAt - 120_000, durationMin: null } as EnergySessionRecord;
  const overnight = { kind: "charge", startAt: trips[1].endAt + 3600_000, durationMin: 300 } as EnergySessionRecord;
  const times = (sessions: EnergySessionRecord[]) => journeyTimes(journeyDays({ from: "2026-03-01", to: "2026-03-02" }, trips, sessions));
  assert.deepEqual(times([swap, overnight]), { driving: 180, refilling: 30 + 300, parked: 750 - 300, per100: 18 });
  // 推算的充电不知道插了多久
  assert.deepEqual([times([{ ...overnight, durationMin: null }]).refilling, times([{ ...overnight, durationMin: null }]).parked], [0, 780]);
});

test("records, milestones and badges carry the day they were reached", () => {
  const bills = Array.from({ length: 12 }, (_, i): EnergyBill => ({
    day: `2026-${String(i + 1).padStart(2, "0")}-05`, kind: "swap", place: `G${i} 高速服务区`, cost: i === 3 ? 0 : 90,
  }));
  const days = [["2026-01-01", 29_000], ["2026-01-02", null], ["2026-01-03", 30_100], ["2026-01-04", 30_200]]
    .map(([day, mileage]) => ({ day: day as string, mileage: mileage as number | null, fullRangeKm: null }));
  const data = { drives: month, bills, days };
  assert.deepEqual(milestones(data).map(row => [row.label, row.day]), [["第 10 次换电", "2026-10-05"], ["累计行驶 3 万公里", "2026-01-03"]]);
  const records = new Map(personalRecords(data).map(row => [row.label, row]));
  assert.deepEqual([records.get("单次最远")?.value, records.get("单次最远")?.day], ["230 km", "2026-03-07"]);
  assert.equal(records.has("最省电"), false);
  const earned = new Map(badges(data).map(row => [row.name, row]));
  assert.equal(earned.get("白得一电")?.day, "2026-04-05");
  assert.equal(earned.get("四处为家")?.day, "2026-10-05");
  assert.equal(earned.get("全年无休")?.day, "2026-12-05");
  assert.equal(earned.get("说走就走")?.day, "2026-03-05");
  assert.deepEqual([earned.get("百次换电")?.day, earned.get("百次换电")?.progress], [null, "12 / 100"]);
  assert.equal(new Map(badges({ ...data, bills: bills.filter((_, i) => i !== 6) }).map(row => [row.name, row])).get("全年无休")?.day, null);
  // 第 1、50、100 次换电有徽章，里程碑不再重复
  const many = Array.from({ length: 205 }, () => bills[0]);
  assert.deepEqual(milestones({ drives: [], bills: many, days: [] }).map(row => row.label), ["第 10 次换电", "第 200 次换电"]);
});

test("徽章从最近得到的排起，没得到的先列最接近的", () => {
  const bills = Array.from({ length: 12 }, (_, i): EnergyBill => ({ day: `2026-03-${String(i + 10)}`, kind: "swap", place: `G${i % 4} 服务区`, cost: 90 }));
  const all = badges({ drives: month, bills, days: [] });
  const earned = earnedBadges(all);
  const days = earned.map(badge => badge.day!);
  assert.deepEqual(days, [...days].sort().reverse());
  // 代码里最后一个是行程的徽章，最近得到的却是高速服务区换电 10 次
  assert.deepEqual([earned[0].name, earned[0].day], ["高速补给", "2026-03-19"]);
  assert.deepEqual(posterBadges(all, "", 2).map(badge => badge.name), [earned[1].name, "高速补给"], "海报写最近得到的，不是代码里排在最后的");
  assert.deepEqual(posterBadges(all, "2025", 2), []);
  assert.deepEqual(nearestBadges(all, 3).map(badge => [badge.name, badge.progress]), [["千里之行", "570 / 1,000 km"], ["四处为家", "4 / 10"], ["换电老手", "12 / 50"]]);
  assert.ok(nearestBadges(all, 99).every(badge => badge.day === null && badge.share! < 1));
});

test("蔚来 APP 里合并过的行程按每一段算纪录、徽章和旅途", () => {
  const leg = (hour: number, endLat: number, km: number, from: number) => {
    const { startAt, endAt, durationMin, distanceKm, endLng } = drive(hour, endLat, km);
    return { startAt, endAt, durationMin, distanceKm, endLat, endLng, energyKwh: km * 0.05, startMileage: from, endMileage: from + km, startLat: 31, startLng: 121 };
  };
  const legs = [{ ...leg(4 * 24 + 9, 33, 220, 9_700), startAddress: HOME }, leg(5 * 24 + 10, 33.2, 40, 9_920), { ...leg(6 * 24 + 15, 31, 230, 9_960), endAddress: HOME }];
  const whole = drive(4 * 24 + 9, 31, 490, {
    id: "nio-1", fromNio: true, legs, endAt: legs[2].endAt, startAddress: HOME, endAddress: HOME, startSoc: 90, endSoc: 50, energyKwh: 24.5, startMileage: 9_700, endMileage: 10_190,
  });
  const drives = legsOf([...month.filter((_, i) => i < 6 || i > 8), whole]);
  assert.deepEqual(drives.filter(row => row.tripId).map(row => [row.id, row.tripId, row.startAddress, row.endAddress, row.startSoc]),
    [["nio-1:2", "nio-1", null, HOME, null], ["nio-1:1", "nio-1", null, null, null], ["nio-1:0", "nio-1", HOME, null, null]]);
  const records = new Map(personalRecords({ drives, bills: [], days: [] }).map(row => [row.label, row]));
  assert.deepEqual([records.get("单次最远")?.value, records.get("单日最远")?.value, records.get("开得最久")?.value], ["230 km", "230 km", "1 小时 0 分"]);
  assert.equal(records.has("最省电"), false, "每段的耗电是分摊出来的");
  assert.deepEqual(milestones({ drives, bills: [], days: [] }), [{ label: "累计行驶 1 万公里", day: "2026-03-07" }]);
  const earned = new Map(badges({ drives, bills: [], days: [] }).map(row => [row.name, row.day]));
  assert.deepEqual([earned.get("日行五百"), earned.get("黄金右脚"), earned.get("说走就走")], [null, null, "2026-03-05"]);
  assert.deepEqual(findJourneys(drives, []).map(row => [row.from, row.to]), [["2026-03-05", "2026-03-07"]]);
  // 中途的地名查过以后，旅途和年度回顾都能用
  const hotel = "浙江省宁波市某区某酒店";
  const looked = legsOf([...month.filter((_, i) => i < 6 || i > 8),
    { ...whole, legs: [{ ...legs[0], startAddress: HOME, endAddress: hotel }, { ...legs[1], endAddress: hotel }, { ...legs[2], endAddress: HOME }] }]);
  assert.equal(findJourneys(looked, [])[0].name, "宁波");
  assert.deepEqual(citiesOnTheWay(journeyDays({ from: "2026-03-05", to: "2026-03-07" }, looked, [])), ["宁波"]);
});

test("mileage passed before the app was installed gets the day of NIO's trip", () => {
  const nio = (hour: number, from: number, km: number) => drive(hour, 31, km, { fromNio: true, startMileage: from, endMileage: from + km });
  const days = [{ day: "2026-03-20", mileage: 30_100, fullRangeKm: null }];
  const data = { drives: [nio(200, 19_990, 30), nio(30, 9_990, 20), nio(1, 9_900, 90)], bills: [], days };
  assert.deepEqual(milestones(data).map(row => [row.label, row.day]), [["累计行驶 3 万公里", "2026-03-20"], ["累计行驶 2 万公里", "2026-03-09"], ["累计行驶 1 万公里", "2026-03-02"]]);
});

test("the year in review compares with the same days of the year before and names no place on the poster", () => {
  const day = (key: string, km: number) => ({ day: key, driveDistanceKm: km });
  const statistics = {
    months: [{ month: "2025-01", driveDistanceKm: 100 }, { month: "2026-03", driveDistanceKm: 490 }, { month: "2026-04", driveDistanceKm: 10 }],
    days: [day("2025-01-05", 400), day("2025-12-31", 600), day("2026-03-05", 490), day("2026-04-02", 10)], bills: [],
  } as unknown as VehicleStatistics;
  const drives = month.map((row, i) => ({ ...row, endAddress: i % 2 ? "浙江省宁波市某路" : "江苏省苏州市某路" }));
  const capacity = [{ month: "2025-11", kwh: 80, km: 1 }, { month: "2026-01", kwh: 75, km: 1 }, { month: "2026-04", kwh: 72, km: 1 }];
  const recap = yearRecap({ statistics, drives, bills: [], days: [], capacity, standing: [] }, "2026", "2026-04-30");
  assert.deepEqual(recap.months.slice(0, 5), [0, 0, 490, 10, 0]);
  const shown = new Map(recap.highlights.map(row => [row.label, row.value]));
  assert.deepEqual([...shown], [["和 2025 年比", "多 25%"], ["开得最多的月份", "3 月"], ["最远一次", "230 km"], ["开车的日子", "2 天"], ["到过的城市", "2 个"], ["电池满电能存的电", "72 度"]]);
  assert.doesNotMatch(recap.highlights.map(row => row.poster).join(), /宁波|苏州/);
  assert.deepEqual(yearRecap({ statistics, drives, bills: [], days: [], capacity, standing: [] }, "2024"), { months: [], highlights: [], compared: "" });
  assert.equal(recap.compared, "比 2025 年同期多 25%");
  const earlier = yearRecap({ statistics, drives, bills: [], days: [], capacity, standing: [] }, "2026", "2027-01-02");
  assert.equal(earlier.compared, "比 2025 年少 50%", "过完的一年和上一整年比");
});

test("合计只算选中的那一年；有的日子只有里程时不写行程次数", () => {
  const row = (name: string, extra: object) => ({ month: name, driveDistanceKm: 1_200, driveCount: 30, driveUnlistedKm: 0, swapCount: 2, ...extra });
  const swap = (day: string, place: string | null): EnergyBill => ({ day, kind: "swap", place, cost: 90 });
  const statistics = { months: [row("2025-12", { driveUnlistedKm: 400 }), row("2026-03", {})], days: [], bills: [] } as unknown as VehicleStatistics;
  const bills = [swap("2025-12-01", "甲"), swap("2026-03-01", "乙"), swap("2026-03-02", "乙"), swap("2026-03-03", null)];
  const of = (year: string) => { const { distance, trips, stations } = recapTotals({ statistics, bills }, year); return [distance, trips, stations]; };
  assert.deepEqual([of("2026"), of("2025"), of("")], [["1,200 km", "30", 1], ["1,200 km", "", 1], ["2,400 km", "", 2]]);
});
