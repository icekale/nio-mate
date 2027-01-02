import { keep, readKept } from "./kept-view";
import { monthEnd, type Span } from "./statistics";
import { shiftMonth } from "./usage";

export const YEAR = "12";
export const ALL = "all";
export const CUSTOM = "custom";

/** 统计总览上选的时间和车。`combined` 只在选车栏没有「所有车」时用。`month` 是在图上点开的月份，`dates` 是自选日期 */
export interface StatsView { chosen: string; month: string | null; combined: boolean; dates: Span | null }

const KEY = "nio-stats-view";
const FIRST: StatsView = { chosen: YEAR, month: null, combined: false, dates: null };

/** 老伙伴（`alone`）不和现在的车合计 */
export const readStatsView = (alone = false): StatsView => ({ ...readKept(KEY, FIRST, alone), ...(alone && { combined: false }) });
export const keepStatsView = (view: StatsView, alone = false) => keep(KEY, view, alone);

/** 用车日历总是十二个整月：到 `last` 那个月为止的一年，或选的年份；点开的月份不在里面时看它那一年 */
export function calendarSpan(year: string | null, last: string, month: string | null): Span {
  const wholeYear = (name: string) => ({ first: `${name}-01-01`, last: `${name}-12-31` });
  const end = last.slice(0, 7);
  const span = year ? wholeYear(year) : { first: `${shiftMonth(end, -11)}-01`, last: monthEnd(end) };
  return month && (month < span.first.slice(0, 7) || month > span.last.slice(0, 7)) ? wholeYear(month.slice(0, 4)) : span;
}
