export interface TemperatureSample { at: number; outside: number | null; inside: number | null }
export interface TemperatureSpan { low: number; high: number; mean: number }
export interface TemperatureDay { day: string; outside: TemperatureSpan | null; inside: TemperatureSpan | null }
export interface TemperatureHistory { samples: TemperatureSample[]; days: TemperatureDay[] }

export type Side = "outside" | "inside";
export interface TemperaturePoint { at: number; label: string; outside: number | null; inside: number | null }

/** 超过这么久没有采样时折线断开，不把两头连起来 */
const SILENCE = 6 * 3600_000;
const DAY = 86_400_000;

/** 连在一起画的几段；没有读数的点跳过 */
export function lineParts(points: TemperaturePoint[], side: Side, silence = SILENCE): TemperaturePoint[][] {
  const parts: TemperaturePoint[][] = [];
  for (const point of points) {
    if (point[side] === null) continue;
    const last = parts.at(-1);
    if (last && point.at - last.at(-1)!.at <= silence) last.push(point);
    else parts.push([point]);
  }
  return parts;
}

/** 每天一个点，取当天平均；相隔一天以上断开 */
export const dayPoints = (days: TemperatureDay[]): TemperaturePoint[] => days.map(({ day, outside, inside }) => ({
  at: Date.parse(`${day}T00:00:00+08:00`), label: `${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`,
  outside: outside?.mean ?? null, inside: inside?.mean ?? null,
}));
export const DAY_SILENCE = 1.5 * DAY;

/** 整齐的刻度，盖住全部读数，最多 6 个，可以是负数 */
export function temperatureTicks(values: number[]): number[] {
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
