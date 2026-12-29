import assert from "node:assert/strict";
import test from "node:test";
import { DAY_SILENCE, dayPoints, evenTicks, extremes, lineParts, timeTicks } from "./history-lines";

const span = (low: number, high: number) => ({ low, high, mean: (low + high) / 2 });

test("温度折线在长时间没有采样时断开，没有读数的点跳过", () => {
  const hour = 3600_000;
  const at = (hours: number, outside: number | null) => ({ at: hours * hour, label: "", outside, inside: null });
  const parts = lineParts([at(0, 1), at(1, null), at(2, 3), at(20, 4)], "outside");
  assert.deepEqual(parts.map(part => part.map(point => point.outside)), [[1, 3], [4]]);
  assert.deepEqual(lineParts([at(0, 1)], "inside"), []);
  const days = dayPoints([{ day: "2026-02-28", outside: span(0, 4), inside: null }, { day: "2026-03-01", outside: span(2, 6), inside: null },
    { day: "2026-03-05", outside: span(2, 4), inside: null }]);
  assert.deepEqual(lineParts(days, "outside", DAY_SILENCE).map(part => part.length), [2, 1]);
});

test("温度刻度可以是负数，并盖住全部读数", () => {
  assert.deepEqual(evenTicks([-6.5, 20.5]), [-10, 0, 10, 20, 30]);
  assert.deepEqual(evenTicks([8, 8]), [8, 10]);
  assert.deepEqual(evenTicks([21, 28.5]), [20, 22, 24, 26, 28, 30]);
});

test("最低和最高各自写明时间，没有读数的不算", () => {
  const rows = [{ low: -3, high: 9, label: "周一" }, { low: null, high: null, label: "周二" }, { low: -12, high: 2, label: "周三" }];
  assert.deepEqual(extremes(rows), { low: { value: -12, label: "周三" }, high: { value: 9, label: "周一" } });
  assert.equal(extremes([rows[1]]), null);
});

test("横轴在一周内写日期，一年写月份，跨年的一月写年份", () => {
  const at = (day: string) => Date.parse(`${day}T00:00:00+08:00`);
  const labels = (from: string, to: string) => timeTicks(at(from), at(to)).map(tick => tick.label);
  assert.deepEqual(labels("2026-12-28", "2027-01-02"), ["12/28", "12/29", "12/30", "12/31", "1/1", "1/2"]);
  assert.deepEqual(labels("2026-04-01", "2027-03-16"), ["5月", "7月", "9月", "11月", "2027年", "3月"]);
  assert.deepEqual(labels("2022-12-01", "2026-12-16"), ["2023年", "2024年", "2025年", "2026年"]);
});
