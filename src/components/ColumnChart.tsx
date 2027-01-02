import { locale, t } from "../../apps/web/i18n.js";
import type { ReactNode } from "react";
import { axisTicks } from "../lib/statistics";

const number = (value: number) => value.toLocaleString(locale, { maximumFractionDigits: 0 });

export interface Series { name: string; tone: "charge" | "swap" | "drive" | "battery" | "parking" | "insurance" | "other"; values: number[] }

/** 堆叠的柱状图。`ticks` 是横轴上的短标签，不给就用 `labels`；`before` 是画在旁边的上一期，null 表示那时没有记录 */
export function ColumnChart({ title, labels, ticks: shown, series, before, format, detail, onPick, back, children }: {
  title: string; labels: string[]; ticks?: string[]; series: Series[]; format: (value: number) => string;
  before?: { name: string; values: Array<number | null> };
  /** 提示里附加的说明 */
  detail?: (index: number) => string;
  /** 给出时柱子可以点 */
  onPick?: (index: number) => void;
  /** 点柱子进来以后的返回按钮。页面顶上的在手机上看不到，所以放在图上 */
  back?: ReactNode;
  children?: ReactNode;
}) {
  const totals = labels.map((_, i) => series.reduce((sum, item) => sum + item.values[i], 0));
  const past = before?.values.some(value => value !== null) ? before : null;
  const ticks = axisTicks(Math.max(...totals, ...(past?.values ?? []).map(value => value ?? 0)));
  const top = ticks[ticks.length - 1];
  const peak = totals.indexOf(Math.max(...totals));
  const share = (value: number) => `${value / top * 100}%`;
  return <figure className="stat-chart">
    <figcaption>
      <h2>{title}</h2>
      {(series.length > 1 || past) && <ul className="stat-legend">
        {past && <li><i className="tone-before" />{past.name}</li>}
        {series.map(item => <li key={item.name}><i className={"tone-" + item.tone} />{item.name}</li>)}
      </ul>}
    </figcaption>
    {back}
    {children}
    <div className="stat-plot">
      <div className="stat-axis" aria-hidden="true">
        {ticks.map(tick => <span key={tick} style={{ bottom: share(tick) }}>{number(tick)}</span>)}
      </div>
      <div className={"stat-columns" + (labels.length > 12 ? " dense" : labels.length > 7 ? " close" : "")} role="group" aria-label={title}>
        {labels.map((label, i) => {
          const then = past?.values[i] ?? null;
          const extra = detail?.(i);
          const parts = series.map(item => `${item.name} ${format(item.values[i])}`);
          // 柱子很细时，提示从半边展开，不会超出卡片
          const side = labels.length > 12 ? i < labels.length / 2 ? " from-left" : " from-right" : "";
          return <div key={label} className={"stat-column" + side + (onPick ? " pick" : "")} tabIndex={0} role={onPick ? "button" : "img"}
            onClick={onPick && (() => onPick(i))}
            onKeyDown={onPick && (event => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); onPick(i); } })}
            aria-label={t`${label}：${[...parts, ...(then === null ? [] : [`${past!.name} ${format(then)}`]), ...(extra ? [extra] : [])].join(t`，`)}`}>
            <div className={past ? "stat-pair" : undefined}>
              {past && <div className="stat-stack">{then !== null && then > 0 && <i className="tone-before" style={{ height: share(then) }} />}</div>}
              <div className="stat-stack">
                {totals[i] > 0 && (labels.length <= 6 || i === peak) && <b style={{ bottom: share(totals[i]) }}>{number(totals[i])}</b>}
                {series.map(item => item.values[i] > 0 &&
                  <i key={item.name} className={"tone-" + item.tone} style={{ height: share(item.values[i]) }} />)}
              </div>
            </div>
            <span className="stat-label">{shown ? shown[i] : labels.length <= 12 || (labels.length - 1 - i) % 5 === 0 ? label : ""}</span>
            <div className="stat-tip" aria-hidden="true">
              <em>{label}</em>
              {series.map(item => <span key={item.name}>
                <i className={"tone-" + item.tone} /><strong>{format(item.values[i])}</strong>{item.name}
              </span>)}
              {then !== null && <span><i className="tone-before" /><strong>{format(then)}</strong>{past!.name}</span>}
              {extra && <em>{extra}</em>}
            </div>
          </div>;
        })}
      </div>
    </div>
  </figure>;
}
