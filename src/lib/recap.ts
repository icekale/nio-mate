import { locale, t } from "../../apps/web/i18n.js";
import { drivenKm } from "../../apps/web/modules/core.js";
import type { OwnerData } from "./achievements";
import { standingLoss, type CapacityMonth, type StandingMonth } from "./battery";
import { cityOf } from "./places";
import { periodTotal, type VehicleStatistics } from "./statistics";
import { shanghaiToday } from "./usage";

export interface RecapData extends OwnerData { statistics: VehicleStatistics; capacity: CapacityMonth[]; standing: StandingMonth[] }
export interface Recap {
  /** 12 个月各开了多少公里；没有行程时为空 */
  months: number[];
  /** `poster` 是写进海报的一句，不含地点 */
  highlights: Array<{ label: string; value: string; note?: string; poster: string }>;
}

const number = (value: number, digits = 0) => value.toLocaleString(locale, { maximumFractionDigits: digits });
const dayName = (day: string) => t`${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;
const monthName = (month: string) => t`${Number(month.slice(5, 7))} 月`;
const change = (now: number, before: number) => Math.round((now / before - 1) * 100);

/** 一打开先看哪一年：今年刚开始时，要回顾的是去年 */
export function reviewedYear(years: string[], today: string): string {
  const [latest = "", before] = years;
  return today.startsWith(latest + "-01") && Number(before) === Number(latest) - 1 ? before : latest;
}

/** 一年的用车回顾；数据不够的项不出现 */
export function yearRecap({ statistics, drives, capacity, standing }: RecapData, year: string, today = shanghaiToday()): Recap {
  const highlights: Recap["highlights"] = [];
  const add = (label: string, value: string, note: string | undefined, poster: string) => highlights.push({ label, value, note, poster });
  const months = Array.from({ length: 12 }, (_, i) =>
    statistics.months.find(row => row.month === `${year}-${String(i + 1).padStart(2, "0")}`)?.driveDistanceKm ?? 0);
  const total = periodTotal(statistics, year);
  if (!total.driveDistanceKm) return { months: [], highlights };

  // 去年只算到同一天，不然年中看总是少
  const last = String(Number(year) - 1);
  const until = year === today.slice(0, 4) ? last + today.slice(4) : `${last}-12-31`;
  const before = statistics.days.filter(row => row.day.startsWith(last) && row.day <= until).reduce((sum, row) => sum + row.driveDistanceKm, 0);
  const firstDay = statistics.days.find(row => row.driveDistanceKm > 0)?.day ?? today;
  if (before && firstDay <= `${last}-01-31`) {
    const percent = change(total.driveDistanceKm, before);
    const text = percent ? t`${percent > 0 ? t`多` : t`少`} ${Math.abs(percent)}%` : t`持平`;
    add(t`和 ${last} 年比`, text, t`${last} 年${until.endsWith("12-31") ? "" : t`同期`}开了 ${number(before)} km`, t`里程比 ${last} 年${until.endsWith("12-31") ? "" : t`同期`}${percent ? text : t`基本持平`}`);
  }
  const most = months.indexOf(Math.max(...months));
  add(t`开得最多的月份`, t`${most + 1} 月`, `${number(months[most])} km`, t`开得最多的是 ${most + 1} 月，${number(months[most])} km`);
  const trips = drives.filter(drive => shanghaiToday(drive.startAt).startsWith(year));
  if (trips.length) {
    const farthest = trips.reduce((best, drive) => drivenKm(drive) > drivenKm(best) ? drive : best);
    const day = dayName(shanghaiToday(farthest.startAt));
    add(t`最远一次`, `${number(drivenKm(farthest), 1)} km`, day, t`最远一次开了 ${number(drivenKm(farthest), 1)} km，${day}`);
  }
  const days = statistics.days.filter(row => row.day.startsWith(year) && row.driveDistanceKm > 0);
  const busiest = days.reduce((best, row) => row.driveDistanceKm > best.driveDistanceKm ? row : best);
  add(t`开车的日子`, t`${days.length} 天`, t`开得最多的一天是 ${dayName(busiest.day)}，${number(busiest.driveDistanceKm)} km`, t`有 ${days.length} 天开了车，一天最多 ${number(busiest.driveDistanceKm)} km`);
  const cities = new Set(trips.flatMap(drive => cityOf(drive.endAddress)?.city ?? []));
  if (cities.size > 1) add(t`到过的城市`, t`${cities.size} 个`, [...cities].slice(0, 8).join(t`、`) + (cities.size > 8 ? t` 等` : ""), t`到过 ${cities.size} 个城市`);
  if (total.usedKm && total.usedKwh && total.usedKm >= 100) {
    const per100 = `${number(total.usedKwh / total.usedKm * 100, 1)} kWh`;
    add(t`综合电耗`, per100, t`每百公里，含停车耗电`, t`每百公里用 ${per100}，含停车耗电`);
  }
  // 只有现在这块电池的
  const own = capacity.filter(row => row.month.startsWith(year));
  if (own.length > 1) {
    const [first, now] = [own[0], own[own.length - 1]];
    const percent = (now.kwh / first.kwh - 1) * 100;
    const text = Math.abs(percent) < 0.5 ? t`基本没变` : `${percent < 0 ? t`减少` : t`增加`} ${number(Math.abs(percent), 1)}%`;
    add(t`电池满电能存的电`, t`${number(now.kwh, 1)} 度`, t`${monthName(first.month)}为 ${number(first.kwh, 1)} 度，${text}。换过电时只看现在这块`,
      t`满电能存 ${number(now.kwh, 1)} 度电，从 ${monthName(first.month)}到 ${monthName(now.month)}${text}`);
  }
  const loss = standingLoss(standing.filter(row => row.month.startsWith(year)), `${year}-12-31`);
  if (loss) add(t`停车掉电`, t`每天 ${number(loss.average, 2)}%`, t`停 6 小时以上时的平均`, t`停着时平均每天掉 ${number(loss.average, 2)}% 的电`);
  return { months, highlights };
}
