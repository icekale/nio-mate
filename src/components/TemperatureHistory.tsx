import { useMemo, useState, type KeyboardEvent, type PointerEvent } from "react";
import { getJson } from "../lib/battery";
import { inPeriod } from "../lib/statistics";
import {
  dayPoints, DAY_SILENCE, extremes, lineParts, temperatureTicks,
  type Side, type TemperatureDay, type TemperatureHistory as History, type TemperaturePoint,
} from "../lib/temperature";
import { lastDays, shanghaiToday } from "../lib/usage";
import { fmtTime } from "../lib/vehicle";
import { useLoaded } from "./SimpleCharts";

const RANGES = { "1": "近 24 小时", "7": "近 7 天", "30": "近 30 天", all: "全部" };
type Range = keyof typeof RANGES;
const SIDES: Array<{ side: Side; name: string }> = [{ side: "outside", name: "车外" }, { side: "inside", name: "车内" }];
const HOUR = 3600_000;
const DAY = 24 * HOUR;
const CHINA = 8 * HOUR;
const degrees = (value: number | null | undefined) => value == null ? "—" : `${value.toLocaleString("zh-CN", { maximumFractionDigits: 1 })} °C`;
const dayName = (day: string) => `${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;
const lowHigh = (day: TemperatureDay, side: Side) => day[side] ? `${degrees(day[side]!.low)} 至 ${degrees(day[side]!.high)}` : "—";

/** 横轴刻度：一天以内每 6 小时，一周以内每天零点，更长时取几个日期 */
function timeTicks(from: number, to: number): Array<{ at: number; label: string }> {
  const step = to - from <= DAY ? 6 * HOUR : Math.ceil((to - from) / DAY / 7) * DAY;
  const ticks = [];
  for (let at = Math.ceil((from + CHINA) / step) * step - CHINA; at <= to; at += step) {
    const local = new Date(at + CHINA).toISOString();
    ticks.push({ at, label: step < DAY ? local.slice(11, 16) : `${Number(local.slice(5, 7))}/${Number(local.slice(8, 10))}` });
  }
  return ticks;
}

function Chart({ points, from, to, silence, detail }: {
  points: TemperaturePoint[]; from: number; to: number; silence?: number; detail: (point: TemperaturePoint, side: Side) => string;
}) {
  const [active, setActive] = useState<number | null>(null);
  const ticks = temperatureTicks(points.flatMap(point => SIDES.flatMap(({ side }) => point[side] ?? [])));
  const [bottom, top] = [ticks[0], ticks[ticks.length - 1]];
  const x = (at: number) => (at - from) / (to - from) * 100;
  const y = (value: number) => 100 - (value - bottom) / (top - bottom) * 100;
  const point = active === null ? null : points[Math.min(active, points.length - 1)];
  const follow = (event: PointerEvent<HTMLDivElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    const at = from + (event.clientX - box.left) / box.width * (to - from);
    setActive(points.reduce((best, row, i) => Math.abs(row.at - at) < Math.abs(points[best].at - at) ? i : best, 0));
  };
  const step = (event: KeyboardEvent) => {
    const by = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    if (!by) return;
    event.preventDefault();
    setActive(current => Math.max(0, Math.min(points.length - 1, (current ?? points.length) + by)));
  };
  return <div className="temp-chart">
    <div className="temp-plot" tabIndex={0} role="group" aria-label="温度变化，按左右方向键查看每次读数"
      onPointerMove={follow} onPointerDown={follow} onPointerLeave={() => setActive(null)} onKeyDown={step} onBlur={() => setActive(null)}>
      {ticks.map(tick => <span key={tick} className="temp-y" style={{ top: `${y(tick)}%` }}>{tick}°</span>)}
      <svg viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
        {ticks.map(tick => <line key={tick} x1="0" x2="100" y1={y(tick)} y2={y(tick)} />)}
        {SIDES.map(({ side }) => lineParts(points, side, silence).map(part => part.length > 1 &&
          <polyline key={side + part[0].at} className={"temp-" + side} points={part.map(row => `${x(row.at)},${y(row[side]!)}`).join(" ")} />))}
        {point && <line className="temp-cross" x1={x(point.at)} x2={x(point.at)} y1="0" y2="100" />}
      </svg>
      {/* 前后都没有相邻读数的点画不成线，单独标出 */}
      {SIDES.map(({ side }) => lineParts(points, side, silence).filter(part => part.length === 1).map(([row]) =>
        <i key={side + row.at} className={"temp-" + side} style={{ left: `${x(row.at)}%`, top: `${y(row[side]!)}%` }} />))}
      {point && SIDES.map(({ side }) => point[side] !== null &&
        <i key={side} className={`temp-${side} active`} style={{ left: `${x(point.at)}%`, top: `${y(point[side]!)}%` }} />)}
      {point && <div className={"temp-tip" + (x(point.at) > 55 ? " left" : "")} style={{ left: `${x(point.at)}%` }} role="status">
        <em>{point.label}</em>
        {SIDES.map(({ side, name }) => <span key={side}><i className={"temp-" + side} /><strong>{detail(point, side)}</strong>{name}</span>)}
      </div>}
    </div>
    <div className="temp-x" aria-hidden="true">{timeTicks(from, to).map(tick => <span key={tick.at} style={{ left: `${x(tick.at)}%` }}>{tick.label}</span>)}</div>
  </div>;
}

export function TemperatureHistory({ stamp }: { stamp: unknown }) {
  const { data, error } = useLoaded(() => getJson<History>("/api/temperatures", "temperatures"), stamp);
  const [range, setRange] = useState<Range>("7");
  const today = shanghaiToday();
  const daily = range === "30" || range === "all";
  const shown = useMemo(() => {
    if (!data) return null;
    const now = Date.now();
    const from = now - Number(range) * DAY;
    const period = range === "all" ? null : daily ? lastDays(Number(range), today) : { first: shanghaiToday(from), last: today };
    const days = data.days.filter(row => inPeriod(row.day, period));
    const points = daily ? dayPoints(days)
      : data.samples.filter(row => row.at >= from).map(row => ({ ...row, label: fmtTime(row.at) }));
    // 只有一天时左右各留半天，避免除以零
    const span = daily && points.length ? { from: points[0].at - DAY / 2, to: points[points.length - 1].at + DAY / 2 } : { from, to: now };
    const outside = extremes(daily ? days.map(row => ({ low: row.outside?.low ?? null, high: row.outside?.high ?? null, label: dayName(row.day) }))
      : points.map(row => ({ low: row.outside, high: row.outside, label: row.label })));
    return { points, days, span, outside };
  }, [data, range, daily, today]);
  if (error) return <p className="problem" role="alert">{error}</p>;
  if (!shown) return <p className="muted" role="status">正在读取…</p>;

  const { points, days, span, outside } = shown;
  const byLabel = new Map(days.map(row => [dayName(row.day), row]));
  const last = points[points.length - 1];
  return <div className="statistics temperatures"><section className="stat-chart">
    <header className="places-head">
      <h2>温度</h2>
      <div className="timeline-filters-row" role="group" aria-label="温度时间范围">
        {(["1", "7", "30", "all"] as Range[]).map(key => <button key={key} type="button" aria-pressed={range === key}
          className={"timeline-preset" + (range === key ? " active" : "")} onClick={() => setRange(key)}>{RANGES[key]}</button>)}
      </div>
    </header>
    {last ? <>
      <ul className="stat-legend">{SIDES.map(({ side, name }) => <li key={side}><i className={"temp-" + side} />{name}{daily ? "（每日平均）" : ` ${degrees(last[side])}`}</li>)}</ul>
      <Chart key={range} points={points} {...span} silence={daily ? DAY_SILENCE : undefined}
        detail={(point, side) => daily ? lowHigh(byLabel.get(point.label)!, side) : degrees(point[side])} />
      {outside && <p className="stat-note">车外最低 {degrees(outside.low.value)}（{outside.low.label}），最高 {degrees(outside.high.value)}（{outside.high.label}）。
        数据来自每次车况采样，停车时采样较少，可能漏掉当天真正的最低或最高。</p>}
      <details className="temp-table"><summary>查看每天的最低和最高</summary>
        <div tabIndex={0} role="group" aria-label="每天的温度"><table>
          <thead><tr>{["日期", "车外", "车内"].map(name => <th key={name} scope="col">{name}</th>)}</tr></thead>
          <tbody>{[...days].reverse().map(row => <tr key={row.day}><th scope="row">{row.day}</th><td>{lowHigh(row, "outside")}</td><td>{lowHigh(row, "inside")}</td></tr>)}</tbody>
        </table></div></details>
    </> : <p className="empty-state">这段时间没有温度记录。</p>}
  </section></div>;
}
