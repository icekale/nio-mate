import assert from "node:assert/strict";
import test from "node:test";
import { distanceKm } from "../../apps/web/modules/core.js";
import type { Track } from "./tracks";
import { blurred, frameTrails, HIDDEN_KM, passes, visibleTrails } from "./trails";

type Point = [number, number];
/** 虚构的位置：一公里约 0.009 度 */
const HOME: Point = [31, 121];
const east = (km: number, north = 0): Point => [31 + north / 111.2, 121 + km / 111.2 / Math.cos(31 * Math.PI / 180)];
const track = (points: Point[], extra: Partial<Track> = {}): Track => ({
  startAt: 0, points, distanceKm: points.reduce((sum, [lat, lng], i) => i ? sum + distanceKm(...points[i - 1], lat, lng) : 0, 0), ...extra,
});
const nearest = (trails: Point[][], [lat, lng]: Point) => Math.min(...trails.flat().map(point => distanceKm(point[0], point[1], lat, lng)));

test("起点和终点附近不画，空白的正中也不是停车的地方", () => {
  const { trails, skipped } = visibleTrails([track([HOME, east(10)])]);
  assert.equal(skipped, 0);
  assert.equal(trails.length, 1);
  for (const end of [HOME, east(10)]) assert.ok(nearest(trails, end) > HIDDEN_KM * 0.3, `离起终点只有 ${nearest(trails, end)} km`);
  // 中间的路留着
  assert.ok(nearest(trails, east(5)) < 0.06);
  // 四个方向出门，露出来的路离家不一样远
  const gaps = [east(5), east(-5), east(0, 5), east(0, -5)].map(away => nearest(visibleTrails([track([HOME, away])]).trails, HOME));
  assert.ok(Math.max(...gaps) - Math.min(...gaps) > 0.1, gaps.join());
});

test("常去的地方，路过时也不画；只去过一次的地方，别的行程照常经过", () => {
  const through = track([east(-8), east(8)]);
  const visits = (times: number) => Array.from({ length: times }, () => track([HOME, east(0, 9)]));
  assert.ok(nearest(visibleTrails([through, ...visits(1)]).trails, HOME) < 0.06);
  assert.ok(nearest(visibleTrails([through, ...visits(6)]).trails, HOME) > HIDDEN_KM * 0.3);
});

test("轨迹缺了一段的行程不画，并写明有几次", () => {
  const { trails, skipped } = visibleTrails([track([HOME, east(10)], { distanceKm: 20 }), track([HOME]), track([HOME, east(10)])]);
  assert.deepEqual([trails.length, skipped], [1, 2]);
  // 整段都在起点和终点附近时什么也不剩
  assert.deepEqual(visibleTrails([track([HOME, east(0.5)])]), { trails: [], skipped: 0 });
});

test("看常开的城市时，偶尔一次长途不会把市区缩成一个点", () => {
  const city = Array.from({ length: 30 }, (_, i) => [east(0, i / 3), east(10, i / 3)]);
  const trails = [...city, Array.from({ length: 400 }, (_, i) => east(i, 5))];
  const width = (lines: Point[][]) => lines[0][1][0] - lines[0][0][0];
  assert.ok(width(frameTrails(trails, "city", 1000, 1000)) > 800);
  assert.ok(width(frameTrails(trails, "all", 1000, 1000)) < 50);
  // 只有长途时退回全部
  assert.deepEqual(frameTrails(trails.slice(-1), "city", 1000, 1000), frameTrails(trails.slice(-1), "all", 1000, 1000));
  assert.deepEqual(frameTrails([], "city", 1000, 1000), []);
  // 北在上
  const [[south], [north]] = frameTrails([[HOME, east(1)], [east(0, 3), east(1, 3)]], "all", 100, 100);
  assert.ok(north[1] < south[1]);
});

test("走过两次的路亮一倍，画面外的不算，模糊不改变总亮度", () => {
  const line: Point[] = [[10, 20], [30, 20]];
  const total = (values: Float32Array) => values.reduce((sum, value) => sum + value, 0);
  const once = passes([line], 64, 40), twice = passes([line, line, [[-50, -50], [-10, -10]]], 64, 40);
  assert.ok(Math.abs(total(once) - 20) < 1e-3 && Math.abs(total(twice) - 40) < 1e-3);
  assert.ok(Math.abs(total(blurred(once, 64, 40, 2)) - 20) < 1e-2);
});
