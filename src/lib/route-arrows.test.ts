import assert from "node:assert/strict";
import test from "node:test";
import { arrowsAlong, type Point } from "./route-arrows";

test("箭头朝着开的方向", () => {
  const from: Point = [31, 121];
  const turn = (to: Point) => Math.round(arrowsAlong([from, to])[0].turn);
  assert.deepEqual([[31.1, 121], [31, 121.1], [30.9, 121], [31, 120.9]].map(to => turn(to as Point)), [0, 90, 180, 270]);
  // 31° 处，经度差 0.1° 比纬度差 0.1° 短，所以比 45° 更偏北
  assert.equal(turn([31.1, 121.1]), 41);
});

test("长路线最多 12 个，只有定位飘动的小段不放，整条都很短也有一个", () => {
  const line = Array.from({ length: 500 }, (_, i): Point => [31 + i / 1000, 121]);
  assert.ok(arrowsAlong(line).length <= 12 && arrowsAlong(line).length >= 10);
  const still = (i: number): Point => [31.5 + (i % 2) / 1e5, 121];
  assert.equal(arrowsAlong([[31, 121], [31.5, 121], still(1), still(2)]).length, 1);
  assert.equal(arrowsAlong([still(0), still(1)]).length, 1);
  assert.deepEqual([arrowsAlong([]), arrowsAlong([[31, 121]])], [[], []]);
});
