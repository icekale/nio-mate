import { distanceKm } from "../../apps/web/modules/core.js";
import { inPeriod, type Period } from "./statistics";
import { shanghaiToday } from "./usage";

export interface Track { startAt: number; distanceKm: number; points: Array<[number, number]> }
export interface EnergyStop { kind: "charge" | "swap"; startAt: number; lat: number | null; lng: number | null; place: string | null }
export interface TrackMap { tracks: Track[]; stops: EnergyStop[] }
export interface EnergySpot { kind: EnergyStop["kind"]; lat: number; lng: number; place: string | null; count: number; lastAt: number }

const SAME_SPOT_KM = 0.2;

/** 一段时间内的轨迹和补能地点。同一地点的多次补能合成一个点，`unplaced` 是没有位置、标不出来的次数 */
export function mapOf(map: TrackMap, period: Period): { tracks: Track[]; spots: EnergySpot[]; unplaced: number } {
  const within = (row: { startAt: number }) => inPeriod(shanghaiToday(row.startAt), period);
  const spots: EnergySpot[] = [];
  let unplaced = 0;
  // 新的在前，合并后显示最近一次的地名和时间
  for (const { kind, startAt, lat, lng, place } of map.stops.filter(within)) {
    if (lat === null || lng === null) { unplaced += 1; continue; }
    const spot = spots.find(known => known.kind === kind && distanceKm(known.lat, known.lng, lat, lng) <= SAME_SPOT_KM);
    if (spot) { spot.count += 1; spot.place ??= place; }
    else spots.push({ kind, lat, lng, place, count: 1, lastAt: startAt });
  }
  return { tracks: map.tracks.filter(within), spots, unplaced };
}
