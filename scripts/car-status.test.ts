import assert from "node:assert/strict";
import test from "node:test";
import { carFacts, freeSwaps, parkedAt, stateLine } from "../apps/web/car-status.js";
import type { CarStanding } from "../apps/web/dispatch.js";
import type { PerkUse } from "../src/lib/swap-archive";
import type { VehicleResponse } from "../src/lib/vehicle";

const now = Date.parse("2027-01-01T20:00:00+08:00"), HOUR = 3600_000;
const car = (status: Record<string, Record<string, number>>) => ({ data: { status } }) as unknown as VehicleResponse;
const position_status = { latitude: 31.2, longitude: 121.5 };
const standing = (place: string | null, hours: number, atLeast = false) => ({ id: "a", parkedSince: now - hours * HOUR, atLeast, place }) as CarStanding;

test("停着的车写明停在哪里、多久，点开是地图；没有权限看位置时不写", () => {
  const parked = car({ exterior_status: { vehicle_state: 2 }, position_status });
  assert.deepEqual(parkedAt(parked, standing("家", 3), now), { text: "停在 家 · 3 小时", href: "https://uri.amap.com/marker?position=121.5,31.2&coordinate=gaode" });
  assert.equal(parkedAt(parked, standing(null, 50, true), now)?.text, "停了 至少 2 天");
  assert.equal(parkedAt(parked, undefined, now)?.text, "在地图上查看位置");
  const driving = car({ exterior_status: { vehicle_state: 1 }, position_status });
  assert.equal(parkedAt(driving, standing("家", 3), now)?.text, "在地图上查看位置", "开着时不写上次停的地方");
  assert.equal(parkedAt(car({ exterior_status: { vehicle_state: 2 } }), standing("家", 3), now), null);
  assert.equal(parkedAt(null, undefined, now), null);
});

test("充电时写明功率和几点充满，采样时间是秒或毫秒都一样", () => {
  const charging = (sample_time: number) => stateLine(car({ exterior_status: { vehicle_state: 3 },
    soc_status: { charge_state: 1, charging_power: 6980, estimate_charge_time: 90, sample_time } }));
  assert.equal(charging(now), "充电中 · 7 kW · 预计充满 21:30，约 1 小时 30 分钟");
  assert.equal(charging(now / 1000), charging(now));
});

test("已暂停或登录失效的车读数是旧的，照样列出但不提醒", () => {
  const unlocked = car({ exterior_status: { vehicle_state: 2 }, door_status: { vehicle_lock_status: 0 }, tyre_status: { front_left_wheel_press_bar: 2 } });
  const warned = (old: boolean) => carFacts(unlocked, old).filter(({ warn }) => warn).map(({ label }) => label);
  assert.deepEqual(warned(false), ["车锁", "胎压"]);
  assert.deepEqual(warned(true), []);
  assert.equal(carFacts(unlocked, true)[0].value, "没锁");
});

test("免费换电写明还剩几次、哪天到期，最后 3 天提醒", () => {
  const perk = (left: number | null, last: string | null = "2027-01-19", name = "免费换电") => ({ name, left, last }) as PerkUse;
  const line = (value: PerkUse | null, at: string, old = false) => {
    const found = freeSwaps(value, old, Date.parse(at + "+08:00"));
    return found && [found.label, found.value, found.warn].join("|");
  };
  assert.equal(line(perk(4), "2027-01-15T23:59:00"), "免费换电|还剩 4 次 · 1 月 19 日到期|false");
  assert.equal(line(perk(4), "2027-01-16T00:00:00"), "免费换电|还剩 4 次 · 还有 3 天到期|true");
  assert.equal(line(perk(1), "2027-01-19T23:59:00"), "免费换电|还剩 1 次 · 今天到期|true");
  assert.equal(line(perk(1), "2027-01-20T00:00:00"), null, "过期后，新一期的次数还没读到");
  assert.equal(line(perk(0), "2027-01-18T12:00:00"), "免费换电|已用完 · 这一期到 1 月 19 日|false");
  assert.equal(line(perk(4), "2027-01-18T12:00:00", true), "免费换电|还剩 4 次 · 明天到期|false", "已暂停的车次数是旧的");
  assert.equal(line(perk(2, "2027-01-19", "全年异地加电"), "2026-12-20T12:00:00"), "异地加电|还剩 2 次 · 2027 年 1 月 19 日到期|false");
  assert.equal(line(perk(2, null), "2027-01-18T12:00:00"), "免费换电|还剩 2 次|false");
  for (const none of [null, perk(null)]) assert.equal(line(none, "2027-01-18T12:00:00"), null);
});
