import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { RecordTimeline } from "../components/RecordTimeline";
import { Statistics } from "../components/Statistics";
import { buildTimeline } from "./timeline";

const kept = new Map<string, string>();
Object.defineProperty(globalThis, "sessionStorage", { configurable: true, value: { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => kept.set(key, value) } });
const text = (html: string) => html.replace(/<[^>]+>/g, "|").replace(/\|+/g, "|");

const month = { month: "2026-04", chargeCount: 1, chargeCost: 10, chargeEnergyKwh: 10, swapCount: 0, swapCost: 0, parkingCost: 0, driveCount: 1, driveDistanceKm: 30, driveMinutes: 60, driveEnergyKwh: 5 };
const { month: _, ...amounts } = month;
const statistics = { months: [month], days: [{ day: "2026-04-02", ...amounts }], bills: [], maintenance: [] };
const overview = (view: object) => {
  kept.set("nio-stats-view", JSON.stringify(view));
  return text(renderToStaticMarkup(createElement(Statistics, { vehicles: [{ name: "示例", selected: true, statistics }], began: 0, reload: async () => {}, onDrives: () => {} } as never)));
};

test("统计总览：点柱子进来以后，每张图上都能返回", () => {
  for (const title of ["行驶里程（km）", "补能费用（元）", "补能次数"]) {
    const after = (view: object, to: string) => assert.match(overview(view), new RegExp(`\\|${title}\\|(换电\\|充电\\|)?返回“${to}”\\|`), title);
    after({ chosen: "2026", month: "2026-04", from: "all" }, "2026 年");
    after({ chosen: "2026", from: "all" }, "全部");
  }
  assert.doesNotMatch(overview({ chosen: "all" }), /返回“/);
});

test("行程记录：点开的那段没有数值时，图和返回按钮也还在", () => {
  const show = (view: object) => {
    kept.set("nio-timeline-view", JSON.stringify(view));
    return text(renderToStaticMarkup(createElement(RecordTimeline, { items: buildTimeline([], [], []), unlistedKm: new Map([["2021-05-03", 86]]) })));
  };
  const dates = { first: "2022-01-01", last: "2022-01-31" };
  assert.match(show({ range: "custom", dates, from: { range: "", dates } }), /返回“全部”\|/);
  assert.doesNotMatch(show({ range: "" }), /返回“/);
});
