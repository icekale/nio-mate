import { t } from "../../apps/web/i18n.js";
import { clock } from "../../apps/web/access.js";
import { shanghaiToday } from "./usage";

const HOUR = 3600_000;
const DAY = 24 * HOUR;
/** 相邻两次不到 24 小时、连续 3 次以上算一趟长途 */
const TRIP_SWAPS = 3;

/** 某一刻的电池：电量（%）和剩余度数 */
export interface Charge { soc: number; kwh: number }

export interface Swap {
  startAt: number;
  station: string | null;
  /** null 表示不知道费用，与 ¥0 不同 */
  cost: number | null;
  /** 权益、优惠券或加电补贴抵掉的钱；没有抵扣时为 null，旧版服务器没有 */
  saved?: number | null;
  /** 用什么抵的，蔚来的叫法；异地加电不写名字 */
  coveredBy?: string | null;
  /** 抵扣用的是车主权益，不是优惠券或加电补贴；旧版服务器没有 */
  benefit?: boolean;
  /** 订单的新增电量，缺失时用行程或车况。旧版服务器只有 reading */
  energyKwh?: number | null;
  energySource?: string;
  /** 换下和换上的电池，取自蔚来记录的前后两段行程；还没读到或蔚来已经没有时为 null */
  reading?: { before: Charge; after: Charge; odometerKm: number; /** 开到换电站的那段行程 */ arrival: { km: number; kwh: number } } | null;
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

/** 一座站现在有哪些电池；`ready`、`total` 只算能给这辆车用的 */
export interface StationLive {
  at: number;
  ready: number;
  total: number;
  /** 正在排队的车 */
  waiting: number;
  /** 正在导航过来的车 */
  coming: number;
  /** `next` 为没有可用电池时最快一块还要充多久，例如“约33分钟” */
  kinds: Array<{ name: string; size: string; ready: number; total: number; next: string | null; /** 能给这辆车用；旧版服务器没有，那时全都能用 */ fits?: boolean }>;
  /** 蔚来没有写明型号的有几块；旧版服务器没有 */
  unnamed?: number;
}

/** 免费换电的权益，`count` 为 null 表示不限次数；还有这一期的首日、末日和用掉、剩下的次数，不限次数时没有首末日 */
export interface PerkUse { /** 蔚来的叫法 */ name: string; count: number | null; highwayOnly: boolean; first: string | null; last: string | null; used: number; left: number | null; /** 最近还在用的另一种没有列出次数的权益 */ other?: string | null }

export interface SwapArchive {
  /** 旧的在前 */
  swaps: Swap[];
  /** 去得多的在前 */
  stations: SwapStation[];
  /** 第一次换电那个月起，每天的里程和耗电（含停车）；旧版服务器没有 */
  days?: Record<string, { km: number; kwh: number }>;
  odometerKm?: number | null;
  /** 设置了电价的地方每度多少钱，通常就是家里 */
  chargePrice?: number | null;
  /** 没有读到时为 null，旧版服务器没有 */
  perk?: PerkUse | null;
}

export interface SwapBill {
  kwh: number;
  /** 不知道费用或电量没有增加时为 null，免费时为 0 */
  perKwh: number | null;
  /** 比在设了电价的地方充同样的度数多花多少，同上 */
  extra: number | null;
}

export function swapBill({ energyKwh, reading, cost }: Swap, chargePrice?: number | null): SwapBill | null {
  const kwh = energyKwh === undefined && reading ? reading.after.kwh - reading.before.kwh : energyKwh;
  if (kwh == null) return null;
  if (cost == null || kwh <= 0) return { kwh, perKwh: null, extra: null };
  return { kwh, perKwh: cost / kwh, extra: chargePrice == null ? null : cost - kwh * chargePrice };
}

/** 电量增加且费用已知的换电合计，含免费换电。一次都没有时为 null */
export function swapBills(swaps: Swap[], chargePrice?: number | null) {
  const rows = swaps.flatMap(swap => {
    const bill = swapBill(swap, chargePrice);
    return bill && bill.perKwh !== null ? [{ ...bill, cost: swap.cost! }] : [];
  });
  if (!rows.length) return null;
  const sum = (pick: (row: typeof rows[number]) => number) => rows.reduce((total, row) => total + pick(row), 0);
  const kwh = sum(row => row.kwh);
  return { count: rows.length, kwh, perKwh: sum(row => row.cost) / kwh, extra: chargePrice == null ? null : sum(row => row.extra!) };
}

export interface BatteryStay {
  from: number;
  /** null 表示还在用 */
  to: number | null;
  km: number | null;
  /** 每百公里几度 */
  consumption: number | null;
  capacityKwh: number | null;
}

/** 换上时电量太低，1% 的误差会让容量差很多 */
const MIN_SOC = 50;
/** 太短的距离算不准电耗 */
const MIN_KM = 50;

/** 每次换上的电池用到下一次换电为止，新的在前。最初那块不知道从什么时候开始，不列出 */
export function batteryStays({ swaps, days = {}, odometerKm }: SwapArchive, now = clock()): BatteryStay[] {
  return swaps.map((swap, i) => {
    const next = swaps[i + 1];
    const { reading } = swap;
    const end = next ? next.reading?.odometerKm : odometerKm;
    const km = reading && end != null && end >= reading.odometerKm ? end - reading.odometerKm : null;
    // 换电那天两块电池都用过，只取中间完整的日子；很快又换电时，看开到下一站的那段行程
    const [first, last] = [shanghaiToday(swap.startAt), shanghaiToday(next?.startAt ?? now)];
    const between = Object.entries(days).filter(([day]) => day > first && day < last).map(([, used]) => used);
    const sum = (pick: (used: { km: number; kwh: number }) => number) => between.reduce((total, used) => total + pick(used), 0);
    const whole = { km: sum(row => row.km), kwh: sum(row => row.kwh) };
    const used = [whole, next?.reading?.arrival].find(part => part && part.km >= MIN_KM && (km === null || part.km <= km + 1));
    return {
      from: swap.startAt, to: next?.startAt ?? null, km, consumption: used && used.kwh > 0 ? used.kwh / used.km * 100 : null,
      capacityKwh: reading && reading.after.soc >= MIN_SOC ? reading.after.kwh / reading.after.soc * 100 : null,
    };
  }).reverse();
}

/** 现在这块之前换上的同容量电池满电各能存几度，旧的在前。和 `kwh` 差一成以上的是另一种容量，不比 */
export const earlierBatteries = (stays: BatteryStay[], kwh: number, most = 12): Array<{ from: number; kwh: number }> =>
  stays.filter(stay => stay.to !== null).flatMap(({ from, capacityKwh }) => capacityKwh !== null && Math.abs(capacityKwh / kwh - 1) < 0.1 ? [{ from, kwh: capacityKwh }] : [])
    .slice(0, most).reverse();

export type LocatedStation = SwapStation & { lat: number; lng: number };
export const isLocated = (station: SwapStation): station is LocatedStation => station.lat !== null && station.lng !== null;

export function gapText(ms: number): string {
  if (ms < HOUR) return t`${Math.max(1, Math.round(ms / 60_000))} 分钟`;
  return ms < 2 * DAY ? t`${Math.round(ms / HOUR)} 小时` : t`${Math.round(ms / DAY)} 天`;
}

export const costOf = (swaps: Swap[]) => swaps.reduce((sum, swap) => sum + (swap.cost ?? 0), 0);

export type SwapCost = Pick<Swap, "cost" | "saved" | "benefit">;

/** 换电的账：原价 `full` = 自费 `paid` + 省下的 `saved`；省下的分成车主权益 `benefit` 和优惠券、补贴 `coupon`。不知道费用的只记次数 */
export function swapCosts(swaps: SwapCost[]) {
  const known = swaps.filter(swap => swap.cost !== null);
  const free = known.filter(swap => swap.cost === 0);
  const cents = (pick: (swap: SwapCost) => number) => Math.round(known.reduce((sum, swap) => sum + pick(swap), 0) * 100);
  const paid = cents(swap => swap.cost!);
  const benefit = cents(swap => swap.benefit === false ? 0 : swap.saved ?? 0);
  const coupon = cents(swap => swap.benefit === false ? swap.saved ?? 0 : 0);
  return {
    count: swaps.length, paid: paid / 100, benefit: benefit / 100, coupon: coupon / 100, saved: (benefit + coupon) / 100, full: (paid + benefit + coupon) / 100,
    free: free.length, /** 免费，但订单里没有原价，不知道省了多少 */ unpriced: free.filter(swap => !swap.saved).length, unknown: swaps.length - known.length,
  };
}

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

/** 只有服务区和停车区里的站算高速站，高速出口外面的不算 */
const onHighway = (station: string) => /服务区|停车区/.test(station);

/** 异地加电的次数，充电也会用掉；其他的是在哪里都能用的免费换电 */
export const isAway = (perk: PerkUse) => perk.name.includes("异地") || !perk.name.includes("换电");

/** 这一期里：免费的省了多少，电还多就用掉的是哪几次，在市区站花了多少 */
export function perkReview(swaps: Swap[], perk: PerkUse) {
  const inside = swaps.filter(({ startAt }) => {
    const day = shanghaiToday(startAt);
    return (!perk.first || day >= perk.first) && (!perk.last || day <= perk.last);
  });
  // 有次数的只看用掉次数的。异地加电在订单里没有名字，免费换电写着“免费换电权益”
  const own = ({ coveredBy }: Swap) => perk.count === null || (isAway(perk) ? !coveredBy || coveredBy.includes("异地") : !!coveredBy?.includes("免费换电"));
  const free = inside.filter(swap => swap.saved != null && swap.benefit !== false && own(swap));
  const city = perk.highwayOnly ? inside.filter(swap => !!swap.cost && swap.station !== null && !onHighway(swap.station)) : [];
  return {
    free: free.length,
    saved: free.reduce((sum, swap) => sum + swap.saved!, 0),
    early: perk.count === null ? [] : free.filter(swap => (swap.reading?.before.soc ?? 0) >= 50),
    city: { count: city.length, cost: costOf(city) },
  };
}
