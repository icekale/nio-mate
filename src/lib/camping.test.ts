import assert from "node:assert/strict";
import test from "node:test";
import { campingPoster, endurance, hourlyUse, periodOf, titleOf, type CampingRecord } from "./camping";

const at = (text: string) => Date.parse(`${text}:00+08:00`);
const night = (overrides: Partial<CampingRecord> = {}): CampingRecord => ({
  startAt: at("2026-10-01T18:00"), endAt: at("2026-10-02T08:00"), lastAt: at("2026-10-02T08:00"), lat: 30.5, lng: 119.5, place: "浙江省湖州市安吉县示例营地",
  minutes: 840, campingMinutes: 840, dischargeMinutes: 0, nights: 1, startSoc: 80, endSoc: 66, usedSoc: 14, usedMinutes: 840, usedKwh: 10.5,
  charged: false, dischargeKwh: null, maxDischargeW: null, outside: [3.2, 12.6], ...overrides,
});

test("每小时用多少按几次合计，太短或没掉电的不算", () => {
  assert.equal(hourlyUse([night()]), 1);
  assert.equal(hourlyUse([night(), night({ usedSoc: 28 })]), 1.5);
  assert.equal(hourlyUse([night({ usedMinutes: 90 })]), null);
  assert.equal(hourlyUse([night({ usedSoc: 0.5 })]), null);
  assert.equal(hourlyUse([]), null);
});

test("还能撑多久先按这一次算，刚开始时按以前露营的平均", () => {
  const now = night({ endAt: null, endSoc: 60, usedSoc: 4, usedMinutes: 120 });
  assert.deepEqual(endurance(now, [night()]), { perHour: 2, own: true, left: [{ floor: 20, minutes: 1200 }, { floor: 10, minutes: 1500 }] });
  const fresh = { ...now, usedSoc: 0, usedMinutes: 5 };
  assert.deepEqual(endurance(fresh, [night()]), { perHour: 1, own: false, left: [{ floor: 20, minutes: 2400 }, { floor: 10, minutes: 3000 }] });
  assert.equal(endurance(fresh, []), null);
  assert.deepEqual(endurance({ ...now, endSoc: 15 }, [])?.left.map(row => row.floor), [10]);
  // 只放电的：接的电器不同，露营的平均用不上
  assert.equal(endurance({ ...fresh, campingMinutes: 0, dischargeMinutes: 5 }, [night()]), null);
  assert.equal(endurance(fresh, [night({ campingMinutes: 0, dischargeMinutes: 840 })]), null);
});

test("名称和时间", () => {
  assert.equal(titleOf(night()), "露营 1 晚");
  assert.equal(titleOf(night({ nights: 0 })), "露营");
  assert.equal(titleOf(night({ nights: 0, campingMinutes: 0, dischargeMinutes: 30 })), "对外放电");
  assert.match(periodOf(night()), /^10 月 1 日 .+ – 10 月 2 日 /);
  assert.equal(periodOf(night({ endAt: at("2026-10-01T20:00") })).match(/10 月 1 日/g)?.length, 1);
});

test("分享图片只在选择后写地点，没有上报的不写", () => {
  const plain = campingPoster(night(), "萤火虫车主", false);
  assert.equal(plain.subtitle, "萤火虫车主 · 2026 年 10 月 1 日 – 10 月 2 日");
  assert.ok(!JSON.stringify(plain).includes("安吉") && !JSON.stringify(plain).includes("119.5"));
  assert.deepEqual(plain.figures.map(row => row.label), ["开了多久", "用电", "电量", "车外气温"]);
  assert.deepEqual(campingPoster(night(), "萤火虫车主", true).lines, ["在 湖州 · 示例营地"]);
  const given = campingPoster(night({ dischargeMinutes: 60, dischargeKwh: 1.7, maxDischargeW: 2100 }), "乐道车主", false);
  assert.deepEqual(given.lines, ["放出的电够烧开大约 10 壶水"]);
  assert.deepEqual(given.figures.slice(3, 5), [{ label: "对外放电", value: "1.7 kWh" }, { label: "最大功率", value: "2.1 kW" }]);
});
