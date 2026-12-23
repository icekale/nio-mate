import type { CheckinHistoryEntry } from "../lib/checkin-history";

const WEEKDAYS = ["一", "二", "三", "四", "五", "六", "日"];
const WEEKS = 13;

function dayKey(date: Date): string {
  return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
}

function buildDays(today: Date): Date[] {
  const end = new Date(today.getFullYear(), today.getMonth(), today.getDate());
  // 网格按周一开头，向前补足到完整列。
  const offset = (end.getDay() + 6) % 7;
  const start = new Date(end);
  start.setDate(end.getDate() - offset - (WEEKS - 1) * 7);
  const days: Date[] = [];
  for (let index = 0; index < WEEKS * 7; index++) {
    const date = new Date(start);
    date.setDate(start.getDate() + index);
    days.push(date);
  }
  return days;
}

interface Props {
  history: CheckinHistoryEntry[];
}

export function CheckinCalendar({ history }: Props) {
  const byDay = new Map(history.map((entry) => [entry.day, entry]));
  const today = new Date();
  const todayKey = dayKey(today);
  const days = buildDays(today);
  const done = days.filter((date) => byDay.get(dayKey(date))?.checkedIn).length;
  const missed = days.filter((date) => {
    const key = dayKey(date);
    const entry = byDay.get(key);
    return key < todayKey && entry && !entry.checkedIn;
  }).length;

  return (
    <section className="checkin-calendar" aria-label="签到历史">
      <header className="checkin-calendar-head">
        <div>
          <h4>最近 {WEEKS} 周</h4>
          <p className="muted">
            已签到 {done} 天{missed ? ` · 漏签 ${missed} 天` : ""}
          </p>
        </div>
        <span className="checkin-legend" aria-hidden="true">
          <i className="day-empty" /> 未记录
          <i className="day-missed" /> 漏签
          <i className="day-done" /> 已签到
        </span>
      </header>
      <div className="checkin-calendar-body">
        <div className="checkin-weekdays" aria-hidden="true">
          {WEEKDAYS.map((name, index) => <span key={name} className={index % 2 ? "" : "strong"}>{name}</span>)}
        </div>
        <div className="checkin-grid" role="list">
          {days.map((date) => {
            const key = dayKey(date);
            const entry = byDay.get(key);
            const state = entry?.checkedIn ? "done" : entry ? "missed" : "none";
            const future = key > todayKey;
            const label = `${key} ${entry ? (entry.checkedIn ? "已签到" : "漏签") : future ? "未到" : "未记录"}${entry ? ` · 连续 ${entry.continuousDays} 天` : ""}`;
            return <span key={key} role="listitem" className={`checkin-day day-${future ? "future" : state}${key === todayKey ? " today" : ""}`}
              title={label} aria-label={label} />;
          })}
        </div>
      </div>
    </section>
  );
}
