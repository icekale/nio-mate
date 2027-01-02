import { locale, t } from "../../apps/web/i18n.js";
import { consumption, drivenKm } from "../../apps/web/modules/core.js";
import type { BatteryDay } from "./battery";
import type { EnergyBill } from "./statistics";
import type { DriveRecord } from "./timeline";
import { shanghaiToday } from "./usage";

/** 只到月份的也有，例如换电最多的月份 */
export const slashDay = (day: string) => {
  const [year, month, date] = day.split("-").map(Number);
  return date ? t`${year}/${month}/${date}‖日期` : t`${year}/${month}‖月份`;
};

const STEP_KM = 10_000;
const number = (value: number, digits = 0) => value.toLocaleString(locale, { maximumFractionDigits: digits });
const hourOf = (time: number) => new Date(time + 8 * 3600_000).getUTCHours();

export interface OwnerData { drives: DriveRecord[]; bills: EnergyBill[]; days: BatteryDay[] }
export interface PersonalRecord { label: string; value: string; day: string; note?: string }
export interface Milestone { label: string; day: string }
/** `share` 是离达成有多近（0–1），只有按累计算的徽章才有 */
export interface Badge { name: string; condition: string; day: string | null; progress: string | null; share: number | null }

function best<T>(rows: T[], value: (row: T) => number | null): T | null {
  let top: T | null = null;
  for (const row of rows) if ((value(row) ?? -Infinity) > (top === null ? -Infinity : value(top)!)) top = row;
  return top;
}

const groupBy = <T>(rows: T[], key: (row: T) => string) => {
  const groups = new Map<string, T[]>();
  for (const row of rows) groups.set(key(row), [...groups.get(key(row)) ?? [], row]);
  return groups;
};

/** 个人纪录，每项取最好的一次；没有数据的不出现 */
export function personalRecords({ drives, bills }: OwnerData): PersonalRecord[] {
  const records: PersonalRecord[] = [];
  const add = (label: string, drive: DriveRecord | null, value: (row: DriveRecord) => string) => {
    if (drive) records.push({ label, value: value(drive), day: shanghaiToday(drive.startAt) });
  };
  const longest = best(drives, drivenKm);
  add(t`单次最远`, longest, row => `${number(drivenKm(row), 1)} km`);
  const day = best([...groupBy(drives, row => shanghaiToday(row.startAt))], ([, rows]) => rows.reduce((sum, row) => sum + drivenKm(row), 0));
  if (day) records.push({ label: t`单日最远`, value: `${number(day[1].reduce((sum, row) => sum + drivenKm(row), 0), 1)} km`, day: day[0], note: t`${day[1].length} 次行程` });
  add(t`开得最久`, best(drives, row => row.durationMin), row => t`${Math.floor(row.durationMin / 60)} 小时 ${row.durationMin % 60} 分`);
  // 合并行程里每段的耗电是分摊出来的，不能当纪录
  const economical = best(drives.filter(row => !row.tripId && consumption(row) !== null && drivenKm(row) >= 20), row => -consumption(row)!);
  add(t`最省电`, economical, row => `${number(consumption(row)!, 1)} kWh / 100 km`);
  const cold = best(drives.filter(row => row.outsideTempAvg != null), row => -row.outsideTempAvg!);
  if (cold) records.push({ label: t`最冷的一次`, value: `${cold.outsideTempAvg} °C`, day: shanghaiToday(cold.startAt), ...(cold.fromNio ? { note: t`当地天气` } : {}) });
  const swaps = bills.filter(bill => bill.kind === "swap");
  const month = best([...groupBy(swaps, bill => bill.day.slice(0, 7))], ([, rows]) => rows.length);
  if (month) records.push({ label: t`换电最多的月份`, value: t`${month[1].length} 次`, day: month[0] });
  const busy = best([...groupBy(swaps, bill => bill.day)], ([, rows]) => rows.length);
  if (busy && busy[1].length > 1) records.push({ label: t`一天换电最多`, value: t`${busy[1].length} 次`, day: busy[0] });
  return records;
}

/** 里程和换电次数的整数节点，新的在前；第 1、50、100 次换电已经有徽章，不再列。开始记录之前的里程取自蔚来的每段行程，没有里程表读数的不算 */
export function milestones({ drives, bills, days }: OwnerData): Milestone[] {
  const list: Milestone[] = [];
  let passed: number | null = null;
  const earlier = drives.filter(drive => drive.fromNio && drive.startMileage != null && drive.endMileage != null).sort((a, b) => a.startAt - b.startAt)
    .flatMap(drive => [{ day: shanghaiToday(drive.startAt), mileage: drive.startMileage }, { day: shanghaiToday(drive.endAt), mileage: drive.endMileage }]);
  for (const { day, mileage } of [...earlier, ...days].sort((a, b) => a.day.localeCompare(b.day))) {
    if (mileage === null) continue;
    const now = Math.floor(mileage / STEP_KM);
    if (passed !== null && now > passed) list.push({ label: t`累计行驶 ${now} 万公里`, day });
    passed = Math.max(now, passed ?? 0);
  }
  const swaps = bills.filter(bill => bill.kind === "swap");
  for (const count of [10, ...Array.from({ length: 19 }, (_, i) => (i + 2) * 100)]) {
    if (swaps.length >= count) list.push({ label: t`第 ${count} 次换电`, day: swaps[count - 1].day });
  }
  return list.sort((a, b) => b.day.localeCompare(a.day));
}

/** 徽章：达成的给出日期，没达成的给出进度 */
export function badges({ drives, bills }: OwnerData): Badge[] {
  const trips = [...drives].sort((a, b) => a.startAt - b.startAt);
  const swaps = bills.filter(bill => bill.kind === "swap");
  const dayOf = (drive: DriveRecord) => shanghaiToday(drive.startAt);
  const list: Badge[] = [];
  /** `count` 是现在多少、要到多少 */
  const add = (name: string, condition: string, day: string | null | undefined, count?: [number, number], unit = "") => {
    const open = day ? undefined : count;
    list.push({ name, condition, day: day ?? null, progress: open ? `${number(open[0])} / ${number(open[1])}${unit}` : null, share: open ? open[0] / open[1] : null });
  };
  const nth = (name: string, count: number) => add(name, t`换电 ${count} 次`, swaps[count - 1]?.day, [swaps.length, count]);
  const trip = (name: string, condition: string, match: (drive: DriveRecord) => boolean) => {
    const hit = trips.find(match);
    add(name, condition, hit && dayOf(hit));
  };
  /** 累计到目标的那一天 */
  const reach = <T>(rows: T[], amount: (row: T) => number, target: number, day: (row: T) => string) => {
    let sum = 0;
    for (const row of rows) if ((sum += amount(row)) >= target) return { day: day(row), sum };
    return { day: null, sum };
  };

  nth(t`初次换电`, 1); nth(t`换电老手`, 50); nth(t`百次换电`, 100); nth(t`换电大师`, 300);
  const byDay = [...groupBy(swaps, bill => bill.day)];
  add(t`一日两换`, t`一天内换电两次`, byDay.find(([, rows]) => rows.length >= 2)?.[0]);
  const seen = new Set<string>();
  const stations = swaps.flatMap(bill => {
    if (!bill.place || seen.has(bill.place)) return [];
    seen.add(bill.place);
    return [bill.day];
  });
  add(t`四处为家`, t`去过 10 个换电站`, stations[9], [stations.length, 10]);
  add(t`换电地图`, t`去过 50 个换电站`, stations[49], [stations.length, 50]);
  const highway = swaps.filter(bill => /高速|服务区/.test(bill.place ?? ""));
  add(t`高速补给`, t`在高速服务区换电 10 次`, highway[9]?.day, [highway.length, 10]);
  const months = [...groupBy(swaps, bill => bill.day.slice(0, 7)).keys()].sort();
  const index = (month: string) => Number(month.slice(0, 4)) * 12 + Number(month.slice(5));
  const streak = months.find((month, i) => i >= 11 && index(month) - index(months[i - 11]) === 11);
  add(t`全年无休`, t`连续 12 个月都有换电`, streak && swaps.find(bill => bill.day.startsWith(streak))?.day);
  add(t`白得一电`, t`有一次 ¥0 的换电`, swaps.find(bill => bill.cost === 0)?.day);

  trip(t`启程`, t`记录第一次行程`, () => true);
  trip(t`说走就走`, t`单次行驶 200 km`, drive => drivenKm(drive) >= 200);
  const daily = [...groupBy(trips, dayOf)].find(([, rows]) => rows.reduce((sum, row) => sum + drivenKm(row), 0) >= 500);
  add(t`日行五百`, t`一天行驶 500 km`, daily?.[0]);
  for (const [name, target] of [[t`千里之行`, 1000], [t`万里长征`, 10_000]] as const) {
    const total = reach(trips, drivenKm, target, dayOf);
    add(name, t`累计记录 ${number(target)} km 行程`, total.day, [total.sum, target], " km");
  }
  trip(t`夜行者`, t`凌晨 0–5 点出发`, drive => hourOf(drive.startAt) < 5);
  trip(t`早起的人`, t`清晨 5–7 点出发`, drive => [5, 6].includes(hourOf(drive.startAt)));
  trip(t`冰雪奇缘`, t`在 -10 °C 以下行驶`, drive => drive.outsideTempAvg != null && drive.outsideTempAvg <= -10);
  trip(t`不惧酷暑`, t`在 38 °C 以上行驶`, drive => drive.outsideTempAvg != null && drive.outsideTempAvg >= 38);
  trip(t`黄金右脚`, t`20 km 以上的行程，电耗低于 12 kWh / 100 km`, drive => !drive.tripId && drivenKm(drive) >= 20 && (consumption(drive) ?? 99) < 12);
  return list;
}

/** 已经得到的，最近得到的在前 */
export const earnedBadges = (all: Badge[]) => all.filter(badge => badge.day).sort((a, b) => b.day!.localeCompare(a.day!));

/** 写进海报的几个：那一年最近得到的，`year` 为空时不限年份。先得到的在前 */
export const posterBadges = (all: Badge[], year: string, count: number) => earnedBadges(all).filter(badge => badge.day!.startsWith(year)).slice(0, count).reverse();

/** 还没得到的里最接近的几个；没有累计数的说不出有多近，不算 */
export const nearestBadges = (all: Badge[], count: number) =>
  all.filter(badge => !badge.day && badge.share !== null).sort((a, b) => b.share! - a.share!).slice(0, count);
