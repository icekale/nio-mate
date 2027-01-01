import { t } from "../../apps/web/i18n.js";
import { dayStart, type DaySpan, type HistoryPoint } from "./history-lines";

export type Corner = "fl" | "fr" | "rl" | "rr";
/** 每个数组依次为左前、右前、左后、右后 */
type Four<T> = [T, T, T, T];
export interface TyreSample { at: number; press: Four<number | null>; temp: Four<number | null> }
export interface TyreDay { day: string; press: Four<DaySpan | null>; temp: Four<DaySpan | null> }
export interface TyreHistory { samples: TyreSample[]; days: TyreDay[] }

export const CORNERS: Corner[] = ["fl", "fr", "rl", "rr"];

export const tyrePoint = (at: number, label: string, press: Array<number | null>): HistoryPoint<Corner> =>
  ({ at, label, fl: press[0], fr: press[1], rl: press[2], rr: press[3] });

/** 每天一个点，取当天平均 */
export const tyreDayPoints = (days: TyreDay[]) => days.map(({ day, press }) => tyrePoint(dayStart(day),
  t`${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`, press.map(span => span?.mean ?? null)));

/** 整齐的刻度，盖住全部胎压，最多 6 个；胎压通常在 2 到 3 bar */
export function pressureTicks(values: number[]): number[] {
  const [low, high] = [Math.min(...values), Math.max(...values)].map(value => Math.round(value * 100));
  const step = [10, 20, 50, 100].find(size => Math.ceil(high / size) - Math.floor(low / size) <= 5) ?? 200;
  const from = Math.floor(low / step);
  const to = Math.max(Math.ceil(high / step), from + 1);
  return Array.from({ length: to - from + 1 }, (_, i) => (from + i) * step / 100);
}
