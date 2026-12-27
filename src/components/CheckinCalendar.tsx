import { useMemo, useState } from "react";
import { checkinDays, type CheckinHistoryEntry } from "../lib/checkin-history";
import { monthWeeks, shanghaiToday, shiftMonth } from "../lib/usage";

const WEEKDAYS = ["一", "二", "三", "四", "五", "六", "日"];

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
    <section className="checkin-calendar" aria-label="签到日历">
      <header className="checkin-calendar-head">
        <button type="button" className="timeline-preset" aria-label="上个月" disabled={month <= firstMonth}
          onClick={() => setMonth(shiftMonth(month, -1))}>‹</button>
        <div aria-live="polite">
          <h4>{month.slice(0, 4)} 年 {Number(month.slice(5))} 月</h4>
          <p className="muted">已签到 {count("done")} 天{missed ? ` · 漏签 ${missed} 天` : ""}</p>
        </div>
        <button type="button" className="timeline-preset" aria-label="下个月" disabled={month >= thisMonth}
          onClick={() => setMonth(shiftMonth(month, 1))}>›</button>
      </header>
      <div className="checkin-weekdays" aria-hidden="true">{WEEKDAYS.map((name) => <span key={name}>{name}</span>)}</div>
      <div className="checkin-grid" role="list">
        {cells.map((day, index) => {
          if (!day) return <span key={`gap-${index}`} aria-hidden="true" />;
          const state = stateOf(day);
          const text = state === "done" ? "已签" : state === "missed" ? "漏签" : day === today ? "今天" : "";
          return <span key={day} role="listitem" className={`checkin-day day-${state}`} aria-current={day === today ? "date" : undefined}>
            {Number(day.slice(8))}<small>{text}</small>
          </span>;
        })}
      </div>
    </section>
  );
}
