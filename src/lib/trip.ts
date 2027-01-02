import { localDayKey, toMillis } from "./date-utils";
import type { DriveRecord } from "./timeline";

export type TripLocation = Partial<Record<"poi" | "road_name" | "district" | "city", string>>;

/** 服务器存的一个文件：读到的内容，和读取有没有成功 */
type Read<Content> = { ok: boolean; at: number; error: string | null } & Content;

/** 当天的里程、总里程和提车到现在的天数 */
export type DailyFile = Read<Partial<Record<"daily_mileage" | "mileage" | "activate_days", number>>>;

/** 最近一段行程，字段是蔚来的。时间有的是秒，用 `tripTimeMs` 读 */
export type JourneyFile = Read<{
  month?: string;
  journey?: Partial<Record<"start_time" | "end_time" | "trip_odometer" | "journey_duration_by_minutes" | "avg_speed" | "max_speed"
    | "rapid_acceleration" | "rapid_deceleration" | "rapid_swerve", number>> & { start_location?: TripLocation; end_location?: TripLocation } | null;
}>;

const wasRead = (raw: unknown) => typeof (raw as { at?: unknown } | null)?.at === "number";
export const isDailyFile = (raw: unknown): raw is DailyFile => wasRead(raw);
export const isJourneyFile = (raw: unknown): raw is JourneyFile => wasRead(raw);

type JourneyPlace = { lat: number; lng: number; label?: string };
/** 蔚来的一段行程，只有起点和终点。时间是毫秒，坐标是 GCJ-02 */
export interface JourneyHistoryItem {
  trip_id: string;
  start_time: number;
  end_time: number;
  trip_odometer?: number;
  start: JourneyPlace;
  end: JourneyPlace;
}

/** 自己记录的行程换成「当日里程」和「最近行程」卡片的数据；行程从新到旧 */
export function recordedTrips(
  drives: DriveRecord[],
  mileage: number | undefined,
  now = Date.now(),
): { daily: DailyFile | null; journey: JourneyFile | null } {
  const last = drives[0];
  if (!last) return { daily: null, journey: null };
  const today = drives.filter((drive) => localDayKey(drive.startAt) === localDayKey(now));
  const place = (name?: string | null, address?: string | null) => ({ poi: name || address || undefined });
  return {
    daily: { ok: true, at: now, error: null, mileage, daily_mileage: today.reduce((sum, drive) => sum + drive.distanceKm, 0) },
    journey: { ok: true, at: now, error: null, journey: {
      start_time: last.startAt,
      end_time: last.endAt,
      trip_odometer: Math.round(last.distanceKm * 10) / 10,
      journey_duration_by_minutes: last.durationMin,
      avg_speed: last.avgSpeedKmh ?? undefined,
      max_speed: last.maxSpeedKmh ?? undefined,
      start_location: place(last.startPlace, last.startAddress),
      end_location: place(last.endPlace, last.endAddress),
    } },
  };
}

export const tripTimeMs = (at: number | undefined) => at && Number.isFinite(at) && at > 0 ? toMillis(at) : null;

/** 地名、区和路名；都没有时写城市 */
export const placeLabel = ({ poi, district, road_name, city }: TripLocation = {}) =>
  [poi, district, road_name].filter(part => part).join(" · ") || city || "—";
