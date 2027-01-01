import { distanceKm } from "../../apps/web/modules/core.js";
import type { Track } from "./tracks";

/* 光轨：把走过的路叠成一张图，走得越多越亮。图上没有地图和地名，常去的地方附近不画。 */

type Point = [number, number];
/** 画面里的一段路，单位是像素 */
export type Line = Point[];
export type TrailView = "city" | "all";

/** 相距这么近的起点和终点算同一个地方 */
const SAME_PLACE_KM = 0.3;
/** 起点、终点附近这么远以内不画 */
export const HIDDEN_KM = 0.6;
/** 来去这么多次的地方，路过时也不画，不然几条路会把它围出来 */
const REGULAR_ENDS = 6;
/** 轨迹上的长直线按这个间隔补点，避开一个地方时才不会整段去掉或者漏掉 */
const STEP_KM = 0.1;
/** 轨迹短于里程的这么多时，中间缺了一段，画出来是穿过楼房的直线 */
const COMPLETE = 0.8;
/** 两个不画的地方之间剩下的一小截，看上去只是一个点 */
const SHORTEST_KM = 0.4;
/** 看市区时：这么远以内的行程决定看哪里，画面不超过这个范围 */
const LOCAL_KM = 50;

interface Hidden { lat: number; lng: number; ends: number; /** 实际不画的圆心，故意不在正中 */ center: Point }

/** 按格子存放，查一个位置时只看周围的 */
class Places {
  private readonly cells = new Map<string, Hidden[]>();
  private near(lat: number, lng: number): Hidden[] {
    const [row, column] = [Math.floor(lat * 100), Math.floor(lng * 100)];
    const found: Hidden[] = [];
    for (let i = -1; i <= 1; i++) for (let j = -1; j <= 1; j++) found.push(...this.cells.get(`${row + i},${column + j}`) ?? []);
    return found;
  }
  add([lat, lng]: Point): Hidden {
    const known = this.near(lat, lng).find(place => distanceKm(place.lat, place.lng, lat, lng) <= SAME_PLACE_KM);
    if (known) { known.ends += 1; return known; }
    // 圆心偏开一些，空白的正中就不是停车的地方；同一个地方每次偏得一样，多张图拼起来也算不出来
    const seed = Math.abs(Math.sin(lat * 12_989.8 + lng * 78_233.3) * 43_758.5453);
    const [turn, away] = [(seed % 1) * 2 * Math.PI, (0.3 + (seed * 7.13 % 1) * 0.3) * HIDDEN_KM];
    const place: Hidden = { lat, lng, ends: 1, center: [lat + Math.sin(turn) * away / 111.2, lng + Math.cos(turn) * away / 111.2 / Math.cos(lat * Math.PI / 180)] };
    const cell = `${Math.floor(lat * 100)},${Math.floor(lng * 100)}`;
    this.cells.set(cell, [...this.cells.get(cell) ?? [], place]);
    return place;
  }
  regularAt(lat: number, lng: number): boolean {
    return this.near(lat, lng).some(place => place.ends >= REGULAR_ENDS && hides(place, lat, lng));
  }
}
const hides = ({ center }: Hidden, lat: number, lng: number) => distanceKm(center[0], center[1], lat, lng) < HIDDEN_KM;

const lengthKm = (points: Point[]) => points.reduce((sum, [lat, lng], i) => i ? sum + distanceKm(points[i - 1][0], points[i - 1][1], lat, lng) : 0, 0);

function dense(points: Point[]): Point[] {
  const all: Point[] = [];
  points.forEach(([lat, lng], i) => {
    if (i) {
      const [fromLat, fromLng] = points[i - 1];
      const parts = Math.ceil(distanceKm(fromLat, fromLng, lat, lng) / STEP_KM);
      for (let n = 1; n < parts; n++) all.push([fromLat + (lat - fromLat) * n / parts, fromLng + (lng - fromLng) * n / parts]);
    }
    all.push([lat, lng]);
  });
  return all;
}

/** 可以画出来的路：去掉轨迹不完整的行程，以及起点、终点和常去的地方附近。`skipped` 是没画的次数 */
export function visibleTrails(tracks: Track[]): { trails: Point[][]; skipped: number } {
  const places = new Places();
  const complete = tracks.filter(track => track.points.length >= 2 && lengthKm(track.points) >= track.distanceKm * COMPLETE);
  const ends = complete.map(({ points }) => [places.add(points[0]), places.add(points[points.length - 1])]);
  const trails: Point[][] = [];
  complete.forEach(({ points }, i) => {
    let piece: Point[] = [];
    const close = () => { if (lengthKm(piece) >= SHORTEST_KM) trails.push(piece); piece = []; };
    for (const point of dense(points)) {
      const [lat, lng] = point;
      if (ends[i].some(place => hides(place, lat, lng)) || places.regularAt(lat, lng)) close();
      else piece.push(point);
    }
    close();
  });
  return { trails, skipped: tracks.length - complete.length };
}

const project = ([lat, lng]: Point): Point => {
  const sin = Math.sin(lat * Math.PI / 180);
  return [(lng + 180) / 360, 0.5 - Math.log((1 + sin) / (1 - sin)) / (4 * Math.PI)];
};
const quantile = (sorted: number[], part: number) => sorted[Math.round((sorted.length - 1) * part)];

/** 开得最多的那个城市：先找短途行程最密的一格，再取它周围的路 */
function localPoints(trails: Point[][]): Point[] {
  const local = trails.filter(trail => lengthKm(trail) <= LOCAL_KM);
  const cells = new Map<string, Point[]>();
  for (const trail of local) for (const point of trail) {
    const cell = `${Math.floor(point[0] / 0.4)},${Math.floor(point[1] / 0.4)}`;
    const inside = cells.get(cell);
    if (inside) inside.push(point); else cells.set(cell, [point]);
  }
  const busiest = [...cells.values()].reduce<Point[]>((most, points) => points.length > most.length ? points : most, []);
  if (!busiest.length) return [];
  const [lat, lng] = [0, 1].map(axis => quantile(busiest.map(point => point[axis]).sort((a, b) => a - b), 0.5));
  return local.flat().filter(point => distanceKm(lat, lng, point[0], point[1]) <= LOCAL_KM);
}

/** 换算成画面里的像素。`city` 看开得最多的城市，少数跑得远的伸到画面外；没有短途行程时看全部 */
export function frameTrails(trails: Point[][], view: TrailView, width: number, height: number): Line[] {
  const local = view === "city" ? localPoints(trails) : [];
  const shown = (local.length ? local : trails.flat()).map(project);
  if (!shown.length) return [];
  const [xs, ys] = [0, 1].map(axis => shown.map(point => point[axis]).sort((a, b) => a - b));
  const edge = local.length ? 0.02 : 0;
  const [left, right, top, bottom] = [quantile(xs, edge), quantile(xs, 1 - edge), quantile(ys, edge), quantile(ys, 1 - edge)];
  const scale = Math.min(width / (right - left || 1e-9), height / (bottom - top || 1e-9));
  return trails.map(trail => trail.map(point => {
    const [x, y] = project(point);
    return [width / 2 + (x - (left + right) / 2) * scale, height / 2 + (y - (top + bottom) / 2) * scale];
  }));
}

/** 每个像素上经过的次数。每条线按半个像素一步把亮度分给相邻的四个像素，边缘因此是平滑的 */
export function passes(lines: Line[], width: number, height: number): Float32Array {
  const sum = new Float32Array(width * height);
  for (const line of lines) for (let i = 1; i < line.length; i++) {
    const [[x1, y1], [x2, y2]] = [line[i - 1], line[i]];
    if (Math.max(x1, x2) < 0 || Math.max(y1, y2) < 0 || Math.min(x1, x2) >= width || Math.min(y1, y2) >= height) continue;
    const length = Math.hypot(x2 - x1, y2 - y1);
    const steps = Math.max(1, Math.ceil(length * 2));
    for (let n = 0; n < steps; n++) {
      const [x, y] = [x1 + (x2 - x1) * (n + 0.5) / steps - 0.5, y1 + (y2 - y1) * (n + 0.5) / steps - 0.5];
      const [column, row] = [Math.floor(x), Math.floor(y)];
      if (column < 0 || row < 0 || column >= width - 1 || row >= height - 1) continue;
      const [right, down, at, part] = [x - column, y - row, row * width + column, length / steps];
      sum[at] += (1 - right) * (1 - down) * part;
      sum[at + 1] += right * (1 - down) * part;
      sum[at + width] += (1 - right) * down * part;
      sum[at + width + 1] += right * down * part;
    }
  }
  return sum;
}

/** 左右、上下各做一遍滑动平均，重复三次接近高斯模糊 */
export function blurred(source: Float32Array, width: number, height: number, radius: number): Float32Array {
  let from = Float32Array.from(source);
  let to = new Float32Array(source.length);
  const along = (count: number, length: number, start: (i: number) => number, step: number) => {
    for (let i = 0; i < count; i++) {
      const first = start(i);
      let sum = 0;
      for (let n = 0; n <= radius && n < length; n++) sum += from[first + n * step];
      for (let n = 0; n < length; n++) {
        to[first + n * step] = sum / (2 * radius + 1);
        if (n + radius + 1 < length) sum += from[first + (n + radius + 1) * step];
        if (n - radius >= 0) sum -= from[first + (n - radius) * step];
      }
    }
    [from, to] = [to, from];
  };
  for (let turn = 0; turn < 3; turn++) {
    along(height, width, i => i * width, 1);
    along(width, height, i => i, width);
  }
  return from;
}
