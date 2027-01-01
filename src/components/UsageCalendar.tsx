import { t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useMemo, useState } from "react";
import { lookingBack } from "../../apps/web/access.js";
import { recordedCharges, type DayStatistics, type VehicleStatistics } from "../lib/statistics";
import { dayText, heatLevel, NO_RECORD, monthWeeks, periodReview, shanghaiToday, shiftMonth, weekOf, weeksBetween } from "../lib/usage";

const METRICS = {
  distance: { label: t`行驶里程`, value: (row: DayStatistics) => row.driveDistanceKm, text: (value: number) => `${Math.round(value)} km` },
  energy: { label: t`补能次数`, value: (row: DayStatistics) => row.swapCount + recordedCharges(row), text: (value: number) => t`${value} 次` },
  cost: { label: t`补能费用`, value: (row: DayStatistics) => row.energyCost, text: (value: number) => `¥${Math.round(value)}` },
};
type Metric = keyof typeof METRICS;

const dayName = (day: string) => t`${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;
const monthName = (month: string) => t`${month.slice(0, 4)} 年 ${Number(month.slice(5))} 月`;

function Review({ title, lines }: { title: string; lines: string[] }) {
  return <section className="usage-review">
    <h3>{title}</h3>
    {lines.length ? <ul>{lines.map(line => <li key={line}>{line}</li>)}</ul> : <p className="stat-note">{t`没有行程或补能记录。`}</p>}
  </section>;
}

export function UsageCalendar({ stats, year }: { stats: VehicleStatistics; year: string }) {
  const days = useMemo(() => new Map(stats.days.map(row => [row.day, row])), [stats]);
  const inYear = useMemo(() => stats.days.filter(row => row.day.startsWith(year) && dayText(row) !== NO_RECORD), [stats, year]);
  const [chosenMetric, setMetric] = useState<Metric | null>(null);
  const [chosenDay, setDay] = useState<string | null>(null);
  const [chosenMonth, setMonth] = useState<string | null>(null);

  const metric = METRICS[chosenMetric ?? (inYear.some(row => row.driveDistanceKm) ? "distance" : "energy")];
  const lastMonth = inYear[inYear.length - 1]?.day.slice(0, 7) ?? `${year}-01`;
  const month = chosenMonth?.startsWith(year) ? chosenMonth : lastMonth;
  const day = chosenDay?.startsWith(month) ? chosenDay : null;
  const value = (key: string) => {
    const row = days.get(key);
    return row ? metric.value(row) : 0;
  };
  const max = Math.max(0, ...inYear.map(metric.value));
  const weeks = weeksBetween(`${year}-01-01`, `${year}-12-31`);
  const today = shanghaiToday();
  const soFar = lookingBack() ? "" : t`（至今）`;
  const [previous, next] = [shiftMonth(month, -1), shiftMonth(month, 1)];
  // 没有点选日期时，看这个月最近有记录的一周
  const week = weekOf(day ?? (today.startsWith(month) ? today : inYear.filter(row => row.day.startsWith(month)).pop()?.day ?? `${month}-01`));

  return <section className="stat-chart usage">
    <header>
      <h2>{t`${year} 年用车日历`}</h2>
      <div className="timeline-filters-row" role="group" aria-label={t`颜色表示`}>
        {(Object.keys(METRICS) as Metric[]).map(key => <button key={key} type="button" aria-pressed={METRICS[key] === metric}
          className={"timeline-preset" + (METRICS[key] === metric ? " active" : "")} onClick={() => setMetric(key)}>{METRICS[key].label}</button>)}
      </div>
    </header>
    <div className="usage-year">
      <div className="usage-months" aria-hidden="true">{Array.from({ length: 12 }, (_, i) => <span key={i}>{t`${i + 1}月`}</span>)}</div>
      <div className="usage-heat" role="img" aria-label={t`${year} 年每天的${metric.label}，有记录的共 ${inYear.length} 天。每天的数值见下方月历。`}>
        {weeks.flat().map((key, i) => key
          ? <i key={key} data-level={heatLevel(value(key), max)} data-month={key.startsWith(month) || undefined}
            title={t`${dayName(key)}：${dayText(days.get(key))}`} onClick={() => { setMonth(key.slice(0, 7)); setDay(key); }} />
          : <span key={`gap-${i}`} />)}
      </div>
      <p className="usage-scale" aria-hidden="true">{say`少${[0, 1, 2, 3, 4].map(level => <i key={level} data-level={level} />)}多`}</p>
    </div>
    <div className="usage-detail">
      <div>
        <div className="usage-month-head">
          <button type="button" className="step-btn prev" disabled={!previous.startsWith(year)} aria-label={t`上个月`} onClick={() => setMonth(previous)} />
          <h3 aria-live="polite">{monthName(month)}</h3>
          <button type="button" className="step-btn" disabled={!next.startsWith(year)} aria-label={t`下个月`} onClick={() => setMonth(next)} />
        </div>
        <div className="usage-month">
          {[t`一`, t`二`, t`三`, t`四`, t`五`, t`六`, t`日`].map(name => <span key={name} className="stat-note">{name}</span>)}
          {monthWeeks(month).flat().map((key, i) => key
            ? <button key={key} type="button" data-level={heatLevel(value(key), max)} aria-pressed={day === key}
              aria-label={t`${dayName(key)}，${dayText(days.get(key))}`} aria-current={key === today ? "date" : undefined} onClick={() => setDay(key)}>
              {Number(key.slice(8))}{value(key) > 0 && <small>{metric.text(value(key))}</small>}
            </button>
            : <span key={`gap-${i}`} />)}
        </div>
        <p className="stat-note" role="status">{day ? t`${dayName(day)}：${dayText(days.get(day))}` : t`点选日期查看当天和那一周的记录`}</p>
      </div>
      <div>
        <Review title={t`${dayName(week.first)} – ${dayName(week.last)}一周回顾${today >= week.first && today <= week.last ? soFar : ""}`} lines={periodReview(stats, week)} />
        <Review title={t`${monthName(month)}回顾${today.startsWith(month) ? soFar : ""}`} lines={periodReview(stats, month)} />
        <Review title={t`${year} 年回顾${today.startsWith(year) ? soFar : ""}`} lines={periodReview(stats, year)} />
      </div>
    </div>
  </section>;
}
