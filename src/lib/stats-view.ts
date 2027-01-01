import { monthEnd, type Span } from "./statistics";
import { shiftMonth } from "./usage";

export const YEAR = "12";
export const ALL = "all";
export const CUSTOM = "custom";

/** 统计总览上选的时间和车。`month` 是在图上点开的月份，`dates` 是自选日期 */
export interface StatsView { chosen: string; month: string | null; combined: boolean; dates: Span | null }

const KEY = "nio-stats-view";
const FIRST: StatsView = { chosen: YEAR, month: null, combined: false, dates: null };

/** 切到别的页面再回来时，仍是上次选的。网页版换页会重新载入，所以记在这个标签页里，关掉就没有了 */
export function readStatsView(): StatsView {
  try {
    return { ...FIRST, ...JSON.parse(sessionStorage.getItem(KEY) ?? "{}") as Partial<StatsView> };
  } catch { return FIRST; }
}
export function keepStatsView(view: StatsView): void {
  try { sessionStorage.setItem(KEY, JSON.stringify(view)); } catch { /* 这次打开仍然生效 */ }
}

/** 用车日历总是十二个整月：到 `last` 那个月为止的一年，或选的年份；点开的月份不在里面时看它那一年 */
export function calendarSpan(year: string | null, last: string, month: string | null): Span {
  const wholeYear = (name: string) => ({ first: `${name}-01-01`, last: `${name}-12-31` });
  const end = last.slice(0, 7);
  const span = year ? wholeYear(year) : { first: `${shiftMonth(end, -11)}-01`, last: monthEnd(end) };
  return month && (month < span.first.slice(0, 7) || month > span.last.slice(0, 7)) ? wholeYear(month.slice(0, 4)) : span;
}
