import { t } from "../../apps/web/i18n.js";
import { inPeriod, wholeMonths, type Period, type Span, type VehicleStatistics } from "./statistics";

/** 蔚来统计的辅助驾驶用量，里程为公里 */
export interface AssistedUse {
  /** 所有会转向的辅助驾驶，包括 NOP+ */
  km: number;
  highwayKm: number;
  cityKm: number;
  /** 2026-03-20 以前蔚来没有区分高速和城区 */
  unsplitKm: number;
  drivenKm: number;
  zeroTouch: number;
  zeroBrake: number;
  parkings: number;
  oneGo: number;
}

export interface AssistedMilestone {
  kind: string;
  /** 离下一级还差多少；全部获得后为 null */
  progress: number | null;
  levels: Array<{ value: number; reached: string | null; percent: number | null }>;
}

export interface AssistedDriving {
  /** 提车至今 */
  total: AssistedUse;
  /** 用过的日子：公里和秒 */
  days: Record<string, [number, number]>;
  months: Record<string, AssistedUse>;
  /** 蔚来统计的连续打卡天数 */
  streak: number;
  bestStreak: number;
  milestones: AssistedMilestone[];
}

const EMPTY: AssistedUse = { km: 0, highwayKm: 0, cityKm: 0, unsplitKm: 0, drivenKm: 0, zeroTouch: 0, zeroBrake: 0, parkings: 0, oneGo: 0 };
const FIELDS = Object.keys(EMPTY) as Array<keyof AssistedUse>;

const add = (rows: AssistedUse[]) => rows.reduce((sum, row) => {
  const next = { ...sum };
  for (const field of FIELDS) next[field] += row[field];
  return next;
}, EMPTY);

export interface AssistedSummary {
  km: number;
  /** 占同期总里程，0–1；没有里程时为 null */
  share: number | null;
  hours: number;
  days: number;
  /** 蔚来只按月给出次数和高速、城区，不是整月的若干天时为 null */
  counts: AssistedUse | null;
  /** 每一格是不是也分得出高速和城区 */
  split: boolean;
  /** 与 `keys` 一一对应 */
  rows: AssistedUse[];
}

/** `keys` 是图上的每一格：年份、月份，或若干天的起止日期。没有车读到过、或从来没有用过时为 null */
export function assistedSummary(all: VehicleStatistics[], period: Period, keys: Array<string | Span>, today = ""): AssistedSummary | null {
  const cars = all.flatMap(stats => stats.assistedDriving ? [{ stats, use: stats.assistedDriving }] : []);
  if (!cars.some(({ use }) => use.total.km > 0 || use.total.parkings > 0)) return null;
  const days = cars.flatMap(({ use }) => Object.entries(use.days).map(([day, [km, seconds]]) => ({ day, km, seconds })));
  const shown = days.filter(row => inPeriod(row.day, period));
  const months = cars.flatMap(({ use }) => Object.entries(use.months));
  const whole = (key: Period) => key === null || typeof key === "string" || wholeMonths(key, today);
  const split = whole(period) && keys.every(whole);
  const within = (key: string | Span) => add(months.filter(([month]) => typeof key === "string" ? month.startsWith(key)
    : month >= key.first.slice(0, 7) && month <= key.last.slice(0, 7)).map(([, use]) => use));
  const counts = !whole(period) ? null : period === null ? add(cars.map(({ use }) => use.total)) : within(period);
  const km = counts?.km ?? shown.reduce((sum, row) => sum + row.km, 0);
  const driven = counts?.drivenKm
    ?? cars.reduce((sum, { stats }) => sum + stats.days.reduce((part, row) => part + (inPeriod(row.day, period) ? row.driveDistanceKm : 0), 0), 0);
  return {
    km, counts, split,
    share: driven > 0 ? Math.min(1, km / driven) : null,
    hours: shown.reduce((sum, row) => sum + row.seconds, 0) / 3600,
    days: new Set(shown.map(row => row.day)).size,
    rows: keys.map(key => typeof key === "string" || split ? within(key)
      : { ...EMPTY, km: days.reduce((sum, row) => sum + (inPeriod(row.day, key) ? row.km : 0), 0) }),
  };
}

const KINDS: Record<string, { name: string; unit: string }> = {
  nop_distance: { name: t`NOP+ 里程`, unit: "km" },
  nop_duration: { name: t`NOP+ 时长`, unit: t`小时‖单位` },
  zero_nop_brake_trip_count: { name: t`零重刹行程`, unit: t`次‖辅助驾驶` },
  zero_touch_trip_count: { name: t`零介入行程`, unit: t`次‖辅助驾驶` },
  sapa_count: { name: t`智能泊车`, unit: t`次‖辅助驾驶` },
};

export interface AssistedStep {
  name: string;
  unit: string;
  progress: number | null;
  next: number | null;
  /** 最近获得的一级 */
  last: { value: number; day: string; percent: number | null } | null;
}

/** 每一类里程碑现在到哪了；不认识的类型不列 */
export function assistedSteps(use: AssistedDriving): AssistedStep[] {
  return use.milestones.flatMap(({ kind, progress, levels }) => {
    const known = KINDS[kind];
    if (!known || !levels.length) return [];
    const reached = levels.filter(level => level.reached).sort((a, b) => a.value - b.value).at(-1);
    const next = levels.filter(level => !level.reached).sort((a, b) => a.value - b.value)[0];
    return [{ ...known, progress, next: next?.value ?? null, last: reached ? { value: reached.value, day: reached.reached!, percent: reached.percent } : null }];
  });
}
