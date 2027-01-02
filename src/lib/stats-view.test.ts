import assert from "node:assert/strict";
import test from "node:test";
import { calendarSpan, keepStatsView, openYear, readStatsView, stepBack } from "./stats-view";

test("用车日历总是十二个整月，年初打开也不是空的", () => {
  assert.deepEqual(calendarSpan(null, "2027-01-01", null), { first: "2026-02-01", last: "2027-01-31" });
  assert.deepEqual(calendarSpan("2025", "2027-01-01", "2025-06"), { first: "2025-01-01", last: "2025-12-31" });
  assert.deepEqual(calendarSpan(null, "2027-01-01", "2026-10"), { first: "2026-02-01", last: "2027-01-31" });
  // 往前翻到一年以前
  assert.deepEqual(calendarSpan(null, "2027-01-01", "2026-01"), { first: "2026-01-01", last: "2026-12-31" });
});

test("切到别的页面再回来时还是上次选的，第一次看近 12 个月", () => {
  const kept = new Map<string, string>();
  Object.defineProperty(globalThis, "sessionStorage", { configurable: true, value: { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => kept.set(key, value) } });
  const first = readStatsView();
  assert.deepEqual(first, { chosen: "12", month: null, combined: false, dates: null, from: null });
  keepStatsView({ ...first, chosen: "2026", month: "2026-10" });
  assert.deepEqual(readStatsView(), { chosen: "2026", month: "2026-10", combined: false, dates: null, from: null });
  // 看老伙伴时不带上“全部车辆”，看完回来还在
  keepStatsView({ ...first, combined: true });
  assert.deepEqual(readStatsView(true), first);
  keepStatsView({ ...first, chosen: "2024" }, true);
  assert.deepEqual([readStatsView(true).chosen, readStatsView().combined], ["2024", true]);
  kept.set("nio-stats-view", "{");
  assert.deepEqual(readStatsView(), first);
});

test("从全部点到某一年、某个月，能一步步退回全部", () => {
  const all = { chosen: "all", month: null, combined: false, dates: null, from: null };
  const year = openYear(all, "2026");
  assert.deepEqual(stepBack({ ...year, month: "2026-04" }), year);
  assert.deepEqual(stepBack(year), all);
  assert.equal(stepBack(all), null);
});
