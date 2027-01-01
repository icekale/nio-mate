import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { RecordTimeline } from "../components/RecordTimeline";
import { buildTimeline, type DriveRecord, type EnergySessionRecord } from "./timeline";

const at = (year: number, month: number, day: number, hour: number) => new Date(year, month - 1, day, hour).getTime();
const swap = { id: "s", kind: "swap", source: "swap_order", startAt: at(2021, 5, 3, 10), endAt: null, cost: 0, stationName: "示例换电站" } as EnergySessionRecord;
const drive = { id: "d", startAt: at(2024, 1, 1, 8), endAt: at(2024, 1, 1, 9), durationMin: 60, distanceKm: 30, startSoc: 80, endSoc: 70, energyKwh: 5 } as DriveRecord;
const show = (drives: DriveRecord[], sessions: EnergySessionRecord[], unlistedKm: Array<[string, number]>) =>
  renderToStaticMarkup(createElement(RecordTimeline, { items: buildTimeline(drives, sessions, []), unlistedKm: new Map(unlistedKm) })).replace(/<[^>]+>/g, "|").replace(/\|+/g, "|");

test("蔚来只有每天里程的日子算进行驶里程，并写明原因", () => {
  const text = show([drive], [swap], [["2020-11-08", 1000], ["2021-05-03", 86]]);
  assert.match(text, /\|行驶\|1,116 km\|1 次行程，另有 1,086 km 只有每天的里程\|/);
  assert.match(text, /\|平均每次 1 小时，只算有单次行程的\|/);
  assert.match(text, /\|2024 年 1 月 1 日以前只有每天的里程。蔚来只提供约三年内的单次行程/);
  // 从最早有里程的那年画起，早于第一次换电
  assert.match(text, /\|2020\|1,000 km\|里程\|只有每天的里程\|/);
  // 那天开了车，不能写成没有开车
  assert.match(text, /开了 86 km，没有单次行程\|/);
  assert.doesNotMatch(text, /没有开车/);
});

test("没有这样的日子时和原来一样；只有每天里程时不写成没有记录", () => {
  const text = show([drive], [swap], []);
  assert.match(text, /\|行驶\|30 km\|1 次\|/);
  assert.doesNotMatch(text, /每天的里程/);
  const only = show([], [], [["2021-05-03", 86]]);
  assert.match(only, /\|行驶\|86 km\|只有每天的里程\|开车时间\|—\|/);
  assert.match(only, /这段时间只有每天的里程，没有单次行程。/);
  assert.match(show([], [], []), /还没有记录/);
});
