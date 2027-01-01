/** 车辆采样的温度和电量；`soc` 旧版服务器没有 */
import { t } from "../../apps/web/i18n.js";
export type Reading = "outside" | "inside" | "soc";
export type Sample = { at: number } & Partial<Record<Reading, number | null>>;
export interface DaySpan { low: number; high: number; mean: number }
export type SampleDay = { day: string } & Partial<Record<Reading, DaySpan | null>>;
export interface SampleHistory {
  samples: Sample[];
  days: SampleDay[];
  /** 车辆采样从哪天开始，更早的来自蔚来的行程；旧版服务器没有，也没有更早的 */
  recordedSince?: string | null;
}

/** 折线上的一个点，每条线一个值，null 表示没有读数 */
export type HistoryPoint<K extends string> = { at: number; label: string } & Record<K, number | null>;

/** 超过这么久没有采样时折线断开，不把两头连起来 */
const SILENCE = 6 * 3600_000;
const HOUR = 3600_000;
const DAY = 24 * HOUR;
const CHINA = 8 * HOUR;

/** 连在一起画的几段；没有读数的点跳过 */
export function lineParts<K extends string, P extends { at: number } & Record<K, number | null>>(points: P[], key: K, silence = SILENCE): P[][] {
  const parts: P[][] = [];
  for (const point of points) {
    if (point[key] === null) continue;
    const last = parts.at(-1);
    if (last && point.at - last.at(-1)!.at <= silence) last.push(point);
    else parts.push([point]);
  }
  return parts;
}

export const dayStart = (day: string) => Date.parse(`${day}T00:00:00+08:00`);

/** 每天一个点，取当天平均；相隔一天以上断开 */
export const dayPoints = (days: SampleDay[]): Array<HistoryPoint<Reading>> => days.map(({ day, outside, inside, soc }) => ({
  at: dayStart(day), label: t`${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`,
  outside: outside?.mean ?? null, inside: inside?.mean ?? null, soc: soc?.mean ?? null,
}));
export const DAY_SILENCE = 1.5 * DAY;

/** 横轴刻度：一天以内每 6 小时，三个月以内取几个日期，更长时取几个月份，一月写年份 */
export function timeTicks(from: number, to: number): Array<{ at: number; label: string }> {
  const ticks = [];
  if (to - from > 100 * DAY) {
    const [first, last] = [from, to].map(at => new Date(at + CHINA));
    const index = (date: Date) => date.getUTCFullYear() * 12 + date.getUTCMonth();
    const step = [1, 2, 3, 6, 12, 24].find(size => (index(last) - index(first)) / size <= 7) ?? 60;
    for (let month = Math.ceil(index(first) / step) * step; month <= index(last); month += step) {
      const at = Date.UTC(Math.floor(month / 12), month % 12) - CHINA;
      if (at >= from && at <= to) ticks.push({ at, label: month % 12 ? t`${month % 12 + 1}月` : t`${month / 12}年` });
    }
    return ticks;
  }
  const step = to - from <= DAY ? 6 * HOUR : Math.ceil((to - from) / DAY / 7) * DAY;
  for (let at = Math.ceil((from + CHINA) / step) * step - CHINA; at <= to; at += step) {
    const local = new Date(at + CHINA).toISOString();
    ticks.push({ at, label: step < DAY ? local.slice(11, 16) : `${Number(local.slice(5, 7))}/${Number(local.slice(8, 10))}` });
  }
  return ticks;
}

/** 整齐的刻度，盖住全部读数，最多 6 个，可以是负数 */
export function evenTicks(values: number[]): number[] {
  const [low, high] = [Math.min(...values), Math.max(...values)];
  const step = [2, 5, 10, 20, 50].find(size => Math.ceil(high / size) - Math.floor(low / size) <= 5) ?? 100;
  const from = Math.floor(low / step);
  const to = Math.max(Math.ceil(high / step), from + 1);
  return Array.from({ length: to - from + 1 }, (_, i) => (from + i) * step);
}

export interface Extreme { value: number; label: string }

/** 车外的最低和最高，以及各出现在什么时候；没有读数时为 null */
export function extremes(rows: Array<{ low: number | null; high: number | null; label: string }>): { low: Extreme; high: Extreme } | null {
  const known = rows.filter(row => row.low !== null && row.high !== null);
  if (!known.length) return null;
  const low = known.reduce((best, row) => row.low! < best.low! ? row : best);
  const high = known.reduce((best, row) => row.high! > best.high! ? row : best);
  return { low: { value: low.low!, label: low.label }, high: { value: high.high!, label: high.label } };
}
