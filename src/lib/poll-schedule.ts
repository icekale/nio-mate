/** 与 crates/nio-fetch/src/poll.rs 对齐的纯函数（浏览器可用） */

import { t } from "../../apps/web/i18n.js";
export const VEHICLE_POLL_DEFAULTS = {
  driving: 900,
  day: 1800,
  night: 3600,
} as const;

export const VEHICLE_POLL_KEYS = [
  "NIO_VEHICLE_POLL_DRIVING_SEC",
  "NIO_VEHICLE_POLL_DAY_SEC",
  "NIO_VEHICLE_POLL_NIGHT_SEC",
  "NIO_DRIVE_TRACKING",
] as const;

/** 行程记录开启时的最长间隔，与 crates/nio-fetch/src/poll.rs 一致 */
export const TRACK_DRIVING_SEC = 60;
export const TRACK_PARKED_SEC = 300;

export function parsePollSec(value: string | undefined, fallback: number): number {
  const n = Number(value);
  if (!Number.isFinite(n) || n <= 0) return fallback;
  return Math.max(15, Math.floor(n));
}

export function isDaytime(now = new Date()): boolean {
  const minutes = now.getHours() * 60 + now.getMinutes();
  return minutes >= 9 * 60 && minutes <= 17 * 60;
}

/** 蔚来 vehicle_state：1 = 行驶中 */
export function isDrivingVehicleState(vehicleState: number | null): boolean {
  return vehicleState === 1;
}

/** 行驶中不论几点都用行驶间隔；非行驶才按白天/夜间 */
export function vehiclePollReason(
  vehicleState: number | null,
  now = new Date(),
): "driving" | "day" | "night" {
  if (isDrivingVehicleState(vehicleState)) return "driving";
  return isDaytime(now) ? "day" : "night";
}

export const FOTA_POLL_SEC = 120;

export function isFotaUpdating(fota: { fota_status?: number } | null | undefined): boolean {
  return typeof fota?.fota_status === "number" && fota.fota_status !== 0;
}

export function vehiclePollLabel(reason: "driving" | "day" | "night" | "fota"): string {
  return { driving: t`行驶中`, day: t`白天`, night: t`夜间`, fota: t`系统更新` }[reason];
}

export interface VehiclePollEnv {
  NIO_VEHICLE_POLL_DRIVING_SEC?: string;
  NIO_VEHICLE_POLL_DAY_SEC?: string;
  NIO_VEHICLE_POLL_NIGHT_SEC?: string;
  /** 除 "0" 外均视为开启 */
  NIO_DRIVE_TRACKING?: string;
}

export interface VehiclePollIntervals {
  driving: number;
  day: number;
  night: number;
}

/** 将设置页/env 中的拉取间隔规范化为字符串（空值用默认） */
export function normalizeVehiclePollEnv(env: VehiclePollEnv): Required<VehiclePollEnv> {
  return {
    NIO_VEHICLE_POLL_DRIVING_SEC:
      env.NIO_VEHICLE_POLL_DRIVING_SEC?.trim() || String(VEHICLE_POLL_DEFAULTS.driving),
    NIO_VEHICLE_POLL_DAY_SEC:
      env.NIO_VEHICLE_POLL_DAY_SEC?.trim() || String(VEHICLE_POLL_DEFAULTS.day),
    NIO_VEHICLE_POLL_NIGHT_SEC:
      env.NIO_VEHICLE_POLL_NIGHT_SEC?.trim() || String(VEHICLE_POLL_DEFAULTS.night),
    NIO_DRIVE_TRACKING: env.NIO_DRIVE_TRACKING?.trim() || "1",
  };
}

export function getVehiclePollIntervals(env: VehiclePollEnv): VehiclePollIntervals {
  const n = normalizeVehiclePollEnv(env);
  const tracking = n.NIO_DRIVE_TRACKING !== "0";
  const cap = (sec: number, max: number) => (tracking ? Math.min(sec, max) : sec);
  return {
    driving: cap(parsePollSec(n.NIO_VEHICLE_POLL_DRIVING_SEC, VEHICLE_POLL_DEFAULTS.driving), TRACK_DRIVING_SEC),
    day: cap(parsePollSec(n.NIO_VEHICLE_POLL_DAY_SEC, VEHICLE_POLL_DEFAULTS.day), TRACK_PARKED_SEC),
    night: cap(parsePollSec(n.NIO_VEHICLE_POLL_NIGHT_SEC, VEHICLE_POLL_DEFAULTS.night), TRACK_PARKED_SEC),
  };
}

export function getVehiclePollIntervalSec(
  env: VehiclePollEnv,
  vehicleState: number | null,
  now = new Date(),
  fota?: { fota_status?: number } | null,
): number {
  return getVehiclePollInfo(env, vehicleState, now, fota).intervalSec;
}

export function getVehiclePollInfo(
  env: VehiclePollEnv,
  vehicleState: number | null,
  now = new Date(),
  fota?: { fota_status?: number } | null,
): {
  intervalSec: number;
  reason: "driving" | "day" | "night" | "fota";
  reasonLabel: string;
  intervals: VehiclePollIntervals;
} {
  const intervals = getVehiclePollIntervals(env);
  if (isFotaUpdating(fota)) {
    return {
      intervalSec: FOTA_POLL_SEC,
      reason: "fota",
      reasonLabel: vehiclePollLabel("fota"),
      intervals,
    };
  }
  const reason = vehiclePollReason(vehicleState, now);
  const intervalSec =
    reason === "driving" ? intervals.driving : reason === "day" ? intervals.day : intervals.night;
  return { intervalSec, reason, reasonLabel: vehiclePollLabel(reason), intervals };
}

export function minVehiclePollSec(env: VehiclePollEnv): number {
  const intervals = getVehiclePollIntervals(env);
  return Math.min(intervals.driving, intervals.day, intervals.night);
}

export function isVehiclePollKey(key: string): boolean {
  return (VEHICLE_POLL_KEYS as readonly string[]).includes(key);
}

export const DEFAULT_CHANGE_POLL_SEC = 86400;

export const CHANGE_POLL_OPTIONS = [
  { sec: 86400, label: t`每 1 天` },
  { sec: 43200, label: t`每 12 小时` },
  { sec: 21600, label: t`每 6 小时` },
] as const;

/** 设置里按分钟填，存的仍是秒 */
export const toMinutes = (sec: string) => String(Number((Number(sec) / 60).toFixed(2)));
/** 填得不对时返回 null；最短 15 秒 */
export function toSeconds(minutes: string): string | null {
  const sec = Math.round(Number(minutes) * 60);
  return minutes.trim() && Number.isFinite(sec) && sec >= 15 ? String(sec) : null;
}

/** 填的间隔有没有用：记录行程时，只有比它更短的才算数 */
export function intervalsMatter(env: VehiclePollEnv): boolean {
  const own = getVehiclePollIntervals({ ...env, NIO_DRIVE_TRACKING: "0" });
  return env.NIO_DRIVE_TRACKING === "0" || own.driving < TRACK_DRIVING_SEC || own.day < TRACK_PARKED_SEC || own.night < TRACK_PARKED_SEC;
}

/** 现在实际多久读一次 */
export function readingPace(env: VehiclePollEnv): string {
  const { driving, day, night } = getVehiclePollIntervals(env);
  return day === night ? t`行驶中${changePollLabel(driving)}，其他时间${changePollLabel(day)}`
    : t`行驶中${changePollLabel(driving)}，白天${changePollLabel(day)}，夜间${changePollLabel(night)}`;
}

export function changePollLabel(sec: number | undefined): string {
  if (!sec) return "—";
  const preset = CHANGE_POLL_OPTIONS.find((o) => o.sec === sec);
  if (preset) return preset.label;
  if (sec % 3600 === 0) return t`每 ${sec / 3600} 小时`;
  if (sec % 60 === 0) return t`每 ${sec / 60} 分钟`;
  return t`每 ${sec} 秒`;
}

export function formatPollSummary(
  intervals: VehiclePollIntervals | null | undefined,
  reasonLabel: string | undefined,
  vehiclePollSec: number | undefined,
  changePollSec: number | undefined,
): string {
  if (intervals) {
    return t`行驶 ${intervals.driving}s · 白天 ${intervals.day}s · 夜间 ${intervals.night}s · 当前「${reasonLabel ?? "—"}」${vehiclePollSec ?? "—"}s · 换电${changePollLabel(changePollSec)}`;
  }
  return t`页面重读 ${vehiclePollSec ?? "—"}s · 换电${changePollLabel(changePollSec)}`;
}
