import { t } from "../../apps/web/i18n.js";
import { useMemo, useState } from "react";
import { checkinDays, type CheckinHistoryEntry } from "../lib/checkin-history";
import { monthWeeks, shanghaiToday, shiftMonth } from "../lib/usage";

const WEEKDAYS = [t`一`, t`二`, t`三`, t`四`, t`五`, t`六`, t`日`];

export function CheckinCalendar({ history }: { history: CheckinHistoryEntry[] }) {
  const days = useMemo(() => checkinDays(history), [history]);
  const today = shanghaiToday();
  const thisMonth = today.slice(0, 7);
  const [month, setMonth] = useState(thisMonth);
  const firstMonth = [...days.keys()].reduce((first, day) => (day < first ? day : first), today).slice(0, 7);
  // 今天还没签到不算漏签
  const stateOf = (day: string) => days.get(day) ? "done" : days.has(day) && day < today ? "missed" : day > today ? "future" : "none";
  const cells = monthWeeks(month).flat();
  const count = (state: string) => cells.filter((day) => day && stateOf(day) === state).length;
  const missed = count("missed");

  return (
    <section className="checkin-calendar" aria-label={t`签到日历`}>
      <header className="checkin-calendar-head">
        <button type="button" className="step-btn prev" aria-label={t`上个月`} disabled={month <= firstMonth}
          onClick={() => setMonth(shiftMonth(month, -1))} />
        <div aria-live="polite">
          <h4>{t`${month.slice(0, 4)} 年 ${Number(month.slice(5))} 月`}</h4>
          <p className="muted">{t`已签到 ${count("done")} 天${missed ? t` · 漏签 ${missed} 天` : ""}`}</p>
        </div>
        <button type="button" className="step-btn" aria-label={t`下个月`} disabled={month >= thisMonth}
          onClick={() => setMonth(shiftMonth(month, 1))} />
      </header>
      <div className="checkin-weekdays" aria-hidden="true">{WEEKDAYS.map((name) => <span key={name}>{name}</span>)}</div>
      <div className="checkin-grid" role="list">
        {cells.map((day, index) => {
          if (!day) return <span key={`gap-${index}`} aria-hidden="true" />;
          const state = stateOf(day);
          const text = state === "done" ? t`已签‖日历` : state === "missed" ? t`漏签` : day === today ? t`今天` : "";
          return <span key={day} role="listitem" className={`checkin-day day-${state}`} aria-current={day === today ? "date" : undefined}>
            {Number(day.slice(8))}<small>{text}</small>
          </span>;
        })}
      </div>
    </section>
  );
}
