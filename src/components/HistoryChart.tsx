import { t } from "../../apps/web/i18n.js";
import { useState, type CSSProperties, type KeyboardEvent, type PointerEvent } from "react";
import { lineParts, timeTicks, type HistoryPoint } from "../lib/history-lines";

export interface HistorySeries<K extends string> { key: K; name: string; color: string }
const MAX_DOTS = 40;
const line = (color: string) => ({ "--line": color }) as CSSProperties;

/** 随时间变化的折线，可以指着或用左右方向键逐个查看。`silence` 是断开折线的间隔，`marks` 是横轴上的文字 */
export function HistoryChart<K extends string>({ title, series, points, from, to, silence, ticks, marks = timeTicks(from, to), unit, detail }: {
  title: string; series: Array<HistorySeries<K>>; points: Array<HistoryPoint<K>>; from: number; to: number; silence?: number;
  ticks: number[]; marks?: Array<{ at: number; label: string }>; unit: string; detail: (point: HistoryPoint<K>, key: K) => string;
}) {
  const [active, setActive] = useState<number | null>(null);
  const [bottom, top] = [ticks[0], ticks[ticks.length - 1]];
  const x = (at: number) => (at - from) / (to - from) * 100;
  const y = (value: number) => 100 - (value - bottom) / (top - bottom) * 100;
  const point = active === null ? null : points[Math.min(active, points.length - 1)];
  const lines = series.map(item => ({ ...item, parts: lineParts(points, item.key, silence) }));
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
  return <div className="history-chart">
    <div className="history-plot" tabIndex={0} role="group" aria-label={t`${title}，按左右方向键逐个查看`}
      onPointerMove={follow} onPointerDown={follow} onPointerLeave={() => setActive(null)} onKeyDown={step} onBlur={() => setActive(null)}>
      {ticks.map(tick => <span key={tick} className="history-y" style={{ top: `${y(tick)}%` }}>{tick}{unit}</span>)}
      <svg viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
        {ticks.map(tick => <line key={tick} x1="0" x2="100" y1={y(tick)} y2={y(tick)} />)}
        {lines.map(({ key, color, parts }) => parts.map(part => part.length > 1 &&
          <polyline key={key + part[0].at} style={line(color)} points={part.map(row => `${x(row.at)},${y(row[key]!)}`).join(" ")} />))}
        {point && <line className="history-cross" x1={x(point.at)} x2={x(point.at)} y1="0" y2="100" />}
      </svg>
      {/* 点不多时都标出；多了只标前后都没有相邻读数、画不成线的 */}
      {lines.map(({ key, color, parts }) => parts.filter(part => points.length <= MAX_DOTS || part.length === 1).flat().map(row =>
        <i key={key + row.at} style={{ ...line(color), left: `${x(row.at)}%`, top: `${y(row[key]!)}%` }} />))}
      {point && series.map(({ key, color }) => point[key] !== null &&
        <i key={key} className="active" style={{ ...line(color), left: `${x(point.at)}%`, top: `${y(point[key]!)}%` }} />)}
      {point && <div className={"history-tip" + (x(point.at) > 55 ? " left" : "")} style={{ left: `${x(point.at)}%` }} role="status">
        <em>{point.label}</em>
        {series.map(({ key, name, color }) => <span key={key}><i style={line(color)} /><strong>{detail(point, key)}</strong>{name}</span>)}
      </div>}
    </div>
    <div className={"history-x" + (marks.length > 7 ? " close" : "")} aria-hidden="true">{marks.map(tick => <span key={tick.at} className={x(tick.at) > 96 ? "end" : undefined} style={{ left: `${x(tick.at) > 96 ? 100 : x(tick.at)}%` }}>{tick.label}</span>)}</div>
  </div>;
}
