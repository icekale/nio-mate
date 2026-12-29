import assert from "node:assert/strict";
import test from "node:test";
import { pressureTicks, tyreDayPoints } from "./tyre";

test("胎压刻度盖住全部读数，没有浮点数尾巴", () => {
  assert.deepEqual(pressureTicks([2.3, 2.5]), [2.3, 2.4, 2.5]);
  assert.deepEqual(pressureTicks([2.45, 2.45]), [2.4, 2.5]);
  assert.deepEqual(pressureTicks([0.4, 2.9]), [0, 1, 2, 3]);
});

test("每天一个点，没有读数的轮胎为 null", () => {
  const span = (mean: number) => ({ low: mean - 0.1, high: mean + 0.1, mean });
  const [point] = tyreDayPoints([{ day: "2026-12-29", press: [span(2.5), null, span(2.6), span(2.7)], temp: [null, null, null, null] }]);
  assert.deepEqual(point, { at: Date.parse("2026-12-29T00:00:00+08:00"), label: "2026 年 12 月 29 日", fl: 2.5, fr: null, rl: 2.6, rr: 2.7 });
});
