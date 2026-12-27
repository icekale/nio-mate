import assert from "node:assert/strict";
import test from "node:test";
import { shortStationName } from "./change";
import { costOf, gapText, longTrips, usualGap, type Swap } from "./swap-archive";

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

test("站名去掉前后的“蔚来换电站”", () => {
  assert.equal(shortStationName("蔚来换电站 城北体育中心"), "城北体育中心");
  assert.equal(shortStationName("东湖公园 蔚来换电站"), "东湖公园");
});
