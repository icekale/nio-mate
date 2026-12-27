const HOUR = 3600_000;
const DAY = 24 * HOUR;
/** 相邻两次不到 24 小时、连续 3 次以上算一趟长途 */
const TRIP_SWAPS = 3;

export interface Swap {
  startAt: number;
  station: string | null;
  /** null 表示不知道费用，与 ¥0 不同 */
  cost: number | null;
}

export interface SwapStation {
  name: string;
  count: number;
  cost: number;
  firstAt: number;
  lastAt: number;
  lat: number | null;
  lng: number | null;
  /** 车主标的、蔚来充电地图查到的，或换电时车辆记录的 */
  source: "manual" | "nio" | "recorded" | null;
  /** 已经向蔚来充电地图查询过 */
  searched: boolean;
}

export interface SwapArchive {
  /** 旧的在前 */
  swaps: Swap[];
  /** 去得多的在前 */
  stations: SwapStation[];
}

export type LocatedStation = SwapStation & { lat: number; lng: number };
export const isLocated = (station: SwapStation): station is LocatedStation => station.lat !== null && station.lng !== null;

export function gapText(ms: number): string {
  if (ms < HOUR) return `${Math.max(1, Math.round(ms / 60_000))} 分钟`;
  return ms < 2 * DAY ? `${Math.round(ms / HOUR)} 小时` : `${Math.round(ms / DAY)} 天`;
}

export const costOf = (swaps: Swap[]) => swaps.reduce((sum, swap) => sum + (swap.cost ?? 0), 0);

/** 长途途中的连续换电，旧的在前 */
export function longTrips(swaps: Swap[]): Swap[][] {
  const runs: Swap[][] = [];
  for (const swap of swaps) {
    const run = runs[runs.length - 1];
    if (run && swap.startAt - run[run.length - 1].startAt < DAY) run.push(swap);
    else runs.push([swap]);
  }
  return runs.filter(run => run.length >= TRIP_SWAPS);
}

/** 平时隔多久换一次电（中位数），不算长途途中的；没有可算的间隔时为 null */
export function usualGap(swaps: Swap[]): number | null {
  const onTrip = new Set(longTrips(swaps).flatMap(run => run.slice(1)));
  const gaps = swaps.flatMap((swap, i) => i > 0 && !onTrip.has(swap) ? [swap.startAt - swaps[i - 1].startAt] : []).sort((a, b) => a - b);
  if (!gaps.length) return null;
  const middle = gaps.length >> 1;
  return gaps.length % 2 ? gaps[middle] : (gaps[middle - 1] + gaps[middle]) / 2;
}
