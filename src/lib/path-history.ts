import { distanceKm } from "../../apps/web/modules/core.js";
import { dayLabel, fmtClock, localDayKey } from "./date-utils";
import { mapCoordsFromGcj02 } from "./gcj02";
import { isDrivingVehicleState } from "./poll-schedule";
import type { JourneyHistoryItem } from "./trip";
import { isValidGps, type VehicleSnapshot } from "./vehicle";

export { fmtClock, localDayKey };

/** 一段行程，`index` 从 1 数起 */
export interface DrivingTrip extends Record<"index" | "startTime" | "endTime" | "distanceKm" | "startLat" | "startLng" | "endLat" | "endLng", number> {
  points: VehicleSnapshot[];
}

export interface DailyPath {
  day: string;
  label: string;
  trips: DrivingTrip[];
  distanceKm: number;
}

type Points = VehicleSnapshot[];

/** 停着时定位会飘，近于这个距离不算动 */
const DRIFT_KM = 0.025;
const PAUSE_MS = 30 * 60_000;
/** 很早的采样没有行驶状态，只能看相邻两点：离得够远的是在开，加起来太短的不算行程 */
const MOVING_KM = 0.08;

const between = (a: VehicleSnapshot, b: VehicleSnapshot) => distanceKm(a.lat, a.lng, b.lat, b.lng);
const lengthOf = (points: Points) => points.reduce((km, point, i) => i ? km + between(points[i - 1], point) : 0, 0);

/** 去掉没有动的点；隔了半小时以上的留着 */
const thinned = (points: Points) => points.reduce<Points>((kept, point) => {
  const last = kept[kept.length - 1];
  if (!last || between(last, point) >= DRIFT_KM || point.ts - last.ts >= PAUSE_MS) kept.push(point);
  return kept;
}, []);

/** 行驶中的采样连在一起是一段，中间停过就分开 */
function byState(points: Points): Points[] {
  const runs: Points[] = [];
  let driving = false;
  for (const point of points) {
    const now = isDrivingVehicleState(point.vehicleState ?? null);
    if (now && !driving) runs.push([]);
    if (now) runs[runs.length - 1].push(point);
    driving = now;
  }
  return runs;
}

function byMovement(points: Points): Points[] {
  const runs: Points[] = [[]];
  for (const point of points) {
    const run = runs[runs.length - 1], last = run[run.length - 1];
    const km = last ? between(last, point) : 0;
    if (!last || (km >= MOVING_KM && point.ts - last.ts < PAUSE_MS)) run.push(point);
    else runs.push(km >= DRIFT_KM ? [point] : []);
  }
  return runs.filter(run => run.length > 1 && lengthOf(run) >= MOVING_KM);
}

/** 一天的采样（按时间排好）分成几段行程。只采到一个点的画不出路线，不算 */
function tripsOf(points: Points): DrivingTrip[] {
  const runs = points.some(point => point.vehicleState !== undefined) ? byState(points) : byMovement(points);
  return runs.map(thinned).filter(run => run.length > 1).map((run, i) => {
    const from = run[0], to = run[run.length - 1];
    return {
      index: i + 1, points: run, distanceKm: lengthOf(run),
      startTime: from.ts, startLat: from.lat, startLng: from.lng,
      endTime: to.ts, endLat: to.lat, endLng: to.lng,
    };
  });
}

/** 每天开过的路，新的在前 */
export function buildDailyPaths(history: Points): DailyPath[] {
  const days = new Map<string, Points>();
  for (const point of history.filter(({ lat, lng }) => isValidGps(lat, lng)).sort((a, b) => a.ts - b.ts)) {
    const day = localDayKey(point.ts), points = days.get(day);
    if (points) points.push(point);
    else days.set(day, [point]);
  }
  return [...days].reverse().map(([day, points]) => {
    const trips = tripsOf(points);
    return { day, label: dayLabel(day), trips, distanceKm: trips.reduce((km, trip) => km + trip.distanceKm, 0) };
  });
}

/** 蔚来的行程只有起点和终点，换成采样：前后各加一个停着的点，几段行程才不会连成一段 */
export const journeySnapshots = (journeys: JourneyHistoryItem[]): Points => journeys.flatMap(({ start, end, start_time, end_time }) => {
  const sample = (ts: number, place: { lat: number; lng: number }, vehicleState: number): VehicleSnapshot =>
    ({ ts, ...place, vehicleState, soc: 0, range: 0, actualRange: 0, mileage: 0, insideTemp: 0, outsideTemp: 0 });
  const from = mapCoordsFromGcj02(start.lat, start.lng), to = mapCoordsFromGcj02(end.lat, end.lng);
  return [sample(start_time - 1, from, 2), sample(start_time, from, 1), sample(end_time, to, 1), sample(end_time + 1, to, 2)];
});

export const formatCoordLabel = (lat: number, lng: number) => `${lat.toFixed(4)}°N, ${lng.toFixed(4)}°E`;
