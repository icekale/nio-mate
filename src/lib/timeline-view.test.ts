import assert from "node:assert/strict";
import test from "node:test";
import { dayLabel } from "./date-utils";
import { keepTimelineView, readTimelineView } from "./timeline-view";

test("切到别的页面再回来时，时间线还是上次选的", () => {
  const kept = new Map<string, string>();
  Object.defineProperty(globalThis, "sessionStorage", { configurable: true, value: { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => kept.set(key, value) } });
  const first = readTimelineView();
  assert.deepEqual(first, { kind: "all", range: null, dates: null, listed: true, from: null });
  keepTimelineView({ ...first, range: "7", listed: false });
  assert.deepEqual(readTimelineView(), { kind: "all", range: "7", dates: null, listed: false, from: null });
  // 老伙伴分开记
  assert.deepEqual(readTimelineView(true), first);
  kept.set("nio-timeline-view", "{");
  assert.deepEqual(readTimelineView(), first);
});

test("年份只在和前面不同时才写", () => {
  const year = new Date().getFullYear(), before = `${year - 1}-12-31`;
  assert.ok(!dayLabel(`${year}-01-02`).includes(String(year)));
  assert.ok(dayLabel(before).includes(String(year - 1)));
  assert.ok(!dayLabel(before, year - 1).includes(String(year - 1)));
  assert.ok(dayLabel(`${year}-01-02`, year - 1).includes(String(year)));
});
