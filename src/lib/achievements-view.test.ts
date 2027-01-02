import assert from "node:assert/strict";
import test from "node:test";
import { keepAchievementsView, readAchievementsView } from "./achievements-view";

test("成就与海报记住选的标签、年份和海报样式，老伙伴分开记", () => {
  const kept = new Map<string, string>();
  Object.defineProperty(globalThis, "sessionStorage", { configurable: true, value: { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => kept.set(key, value) } });
  const first = readAchievementsView();
  assert.deepEqual([first.tab, first.year, first.kind], ["year", null, "recap"]);
  keepAchievementsView({ ...first, tab: "poster", year: "2025", theme: "dark" });
  assert.deepEqual([readAchievementsView().tab, readAchievementsView().year, readAchievementsView().theme], ["poster", "2025", "dark"]);
  assert.equal(readAchievementsView(true).tab, "year");
});
