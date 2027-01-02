import { getJson } from "./battery";
import { localDayKey } from "./date-utils";
import { legsOf, type DriveRecord } from "./timeline";
import type { Track } from "./tracks";

/** 一天里的一次行程；`points` 为空时还没有路线 */
export interface DayTrip { index: number; drive: DriveRecord; points: Track["points"] }
/** `trips` 从早到晚 */
export interface DailyPath { day: string; trips: DayTrip[]; distanceKm: number }

/** 列出最近多少个有行程的日子 */
export const LISTED_DAYS = 14;

/** 本应用记录到的和从车企读来的行程。其中一种读不到时报错，不然会像那几天没开过车 */
export async function fetchDayDrives(): Promise<DriveRecord[]> {
  const [recorded, earlier] = await Promise.all([
    getJson<DriveRecord[]>("/api/drives?limit=1000", "drives"), getJson<DriveRecord[]>("/api/earlier-drives", "drives"),
  ]);
  return [...recorded, ...legsOf(earlier)];
}

/**
 * 有行程的日子，新的在前。行程和「行程记录」是同一份，包括本应用没有记录到、从车企读来的；
 * 没有路线的也列出来，不然那一天像是没开过车
 */
export function dailyPaths(drives: DriveRecord[], tracks: Track[], count = LISTED_DAYS): DailyPath[] {
  const ways = new Map(tracks.map(track => [track.startAt, track.points]));
  const days = new Map<string, DriveRecord[]>();
  for (const drive of [...drives].sort((a, b) => b.startAt - a.startAt)) {
    const day = localDayKey(drive.startAt);
    const known = days.get(day);
    if (known) known.unshift(drive);
    else if (days.size === count) break;
    else days.set(day, [drive]);
  }
  return [...days].map(([day, list]) => ({
    day,
    trips: list.map((drive, i) => ({ index: i + 1, drive, points: ways.get(drive.startAt) ?? [] })),
    distanceKm: list.reduce((sum, drive) => sum + drive.distanceKm, 0),
  }));
}
