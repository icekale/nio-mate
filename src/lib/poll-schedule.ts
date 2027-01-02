/** 多久读一次。真正按它读的是 crates/nio-fetch/src/poll.rs，规则要一致；页面用来写给人看 */
import { t } from "../../apps/web/i18n.js";

type Pace = "driving" | "day" | "night";

/** `usual` 是没有填写时的间隔，`tracked` 是记录行程时最长的间隔，单位都是秒 */
const PACES = {
  driving: { key: "NIO_VEHICLE_POLL_DRIVING_SEC", usual: 900, tracked: 60 },
  day: { key: "NIO_VEHICLE_POLL_DAY_SEC", usual: 1800, tracked: 300 },
  night: { key: "NIO_VEHICLE_POLL_NIGHT_SEC", usual: 3600, tracked: 300 },
} as const;
const SHORTEST_SEC = 15;

/** `NIO_DRIVE_TRACKING` 只有写成 "0" 才是关 */
type VehiclePollEnv = Partial<Record<typeof PACES[Pace]["key"] | "NIO_DRIVE_TRACKING", string>>;

/** 没有填写的写上默认值 */
export function normalizeVehiclePollEnv(env: VehiclePollEnv): Required<VehiclePollEnv> {
  const written = (key: keyof VehiclePollEnv, otherwise: unknown) => env[key]?.trim() || String(otherwise);
  return {
    NIO_VEHICLE_POLL_DRIVING_SEC: written(PACES.driving.key, PACES.driving.usual),
    NIO_VEHICLE_POLL_DAY_SEC: written(PACES.day.key, PACES.day.usual),
    NIO_VEHICLE_POLL_NIGHT_SEC: written(PACES.night.key, PACES.night.usual),
    NIO_DRIVE_TRACKING: written("NIO_DRIVE_TRACKING", 1),
  };
}

export function parsePollSec(written: string | undefined, otherwise: number): number {
  const sec = Math.floor(Number(written));
  return Number(written) > 0 && Number.isFinite(sec) ? Math.max(SHORTEST_SEC, sec) : otherwise;
}

const tracking = (env: VehiclePollEnv) => env.NIO_DRIVE_TRACKING?.trim() !== "0";
/** 自己填的间隔 */
const ownSec = (env: VehiclePollEnv, pace: Pace) => parsePollSec(env[PACES[pace].key], PACES[pace].usual);
/** 真正用的间隔 */
const usedSec = (env: VehiclePollEnv, pace: Pace) => tracking(env) ? Math.min(ownSec(env, pace), PACES[pace].tracked) : ownSec(env, pace);
const intervalsOf = (env: VehiclePollEnv): Record<Pace, number> =>
  ({ driving: usedSec(env, "driving"), day: usedSec(env, "day"), night: usedSec(env, "night") });

/** 填的间隔有没有用：记录行程时，只有比它更短的才算数 */
export const intervalsMatter = (env: VehiclePollEnv) =>
  !tracking(env) || (["driving", "day", "night"] as const).some(pace => ownSec(env, pace) < PACES[pace].tracked);

/* ---------- 设置页 ---------- */

export const DEFAULT_CHANGE_POLL_SEC = 86_400;
export const CHANGE_POLL_OPTIONS = [
  { sec: DEFAULT_CHANGE_POLL_SEC, label: t`每 1 天` },
  { sec: 43_200, label: t`每 12 小时` },
  { sec: 21_600, label: t`每 6 小时` },
];

/** 设置里按分钟填，存的仍是秒 */
export const toMinutes = (sec: string) => String(Number((Number(sec) / 60).toFixed(2)));
/** 填得不对时返回 null */
export function toSeconds(minutes: string): string | null {
  const sec = Math.round(Number(minutes) * 60);
  return minutes.trim() && Number.isFinite(sec) && sec >= SHORTEST_SEC ? String(sec) : null;
}

export function changePollLabel(sec: number | undefined): string {
  if (!sec) return "—";
  return CHANGE_POLL_OPTIONS.find(option => option.sec === sec)?.label
    ?? (sec % 3600 === 0 ? t`每 ${sec / 3600} 小时` : sec % 60 === 0 ? t`每 ${sec / 60} 分钟` : t`每 ${sec} 秒`);
}

/** 现在实际多久读一次 */
export function readingPace(env: VehiclePollEnv): string {
  const { driving, day, night } = intervalsOf(env);
  return day === night ? t`行驶中${changePollLabel(driving)}，其他时间${changePollLabel(day)}`
    : t`行驶中${changePollLabel(driving)}，白天${changePollLabel(day)}，夜间${changePollLabel(night)}`;
}
