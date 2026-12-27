import assert from "node:assert/strict";
import test from "node:test";
import { mapOf, type EnergyStop } from "./tracks";

test("地图只含所选时间，同一地点的补能合成一个点，没有位置的如实计数", () => {
  const at = (day: string) => Date.parse(`${day}T12:00:00+08:00`);
  const stop = (day: string, kind: EnergyStop["kind"], lat: number | null, place: string | null = null): EnergyStop =>
    ({ kind, startAt: at(day), lat, lng: lat === null ? null : 120, place });
  const track = (day: string) => ({ startAt: at(day), distanceKm: 5, points: [[30, 120], [30.1, 120]] as Array<[number, number]> });
  const map = {
    tracks: [track("2026-03-02"), track("2025-12-30")],
    stops: [stop("2026-03-02", "charge", 30.001), stop("2026-03-01", "charge", 30, "家"), stop("2026-03-01", "swap", 30), stop("2026-02-01", "swap", null), stop("2025-12-30", "swap", null)],
  };
  const year = mapOf(map, "2026");
  assert.deepEqual([year.tracks.length, year.unplaced], [1, 1]);
  assert.deepEqual(year.spots.map(spot => [spot.kind, spot.count, spot.place]), [["charge", 2, "家"], ["swap", 1, null]]);
  assert.deepEqual([mapOf(map, null).tracks.length, mapOf(map, null).unplaced], [2, 2]);
});
