import { locale, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { assistedSteps, assistedSummary, type AssistedDriving as Assisted } from "../lib/assisted";
import type { Period, Span, VehicleStatistics } from "../lib/statistics";
import { ColumnChart, type Series } from "./ColumnChart";
import { Bars } from "./SimpleCharts";

const number = (value: number, digits = 0) => value.toLocaleString(locale, { maximumFractionDigits: digits });
const km = (value: number) => `${number(value)} km`;
const dayName = (day: string) => t`${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;

/** 统计总览里的辅助驾驶。`keys` 是图上每一格的年份、月份，或若干天的起止日期 */
export function AssistedDriving({ cars, period, keys, labels, ticks, today, onPick }: {
  cars: VehicleStatistics[]; period: Period; keys: Array<string | Span>; labels: string[]; ticks: string[]; today: string; onPick?: (index: number) => void;
}) {
  const found = assistedSummary(cars, period, keys, today);
  if (!found) return null;
  const { counts, rows, split } = found;
  const series: Series[] = split ? [
    { name: t`高速 NOP+`, tone: "charge" as const, values: rows.map(row => row.highwayKm) },
    { name: t`城区 NOP+`, tone: "swap" as const, values: rows.map(row => row.cityKm) },
    { name: t`未细分 NOP+`, tone: "battery" as const, values: rows.map(row => row.unsplitKm) },
    { name: t`其他`, tone: "drive" as const, values: rows.map(row => Math.max(0, row.km - row.highwayKm - row.cityKm - row.unsplitKm)) },
  ].filter(item => item.values.some(value => value > 0)) : [{ name: t`里程`, tone: "charge", values: rows.map(row => row.km) }];
  const share = found.share === null ? "" : t`占总里程 ${number(found.share * 100, 1)}%`;
  return <ColumnChart title={t`辅助驾驶（km）`} labels={labels} ticks={ticks} format={km} onPick={onPick} series={found.km > 0 && series.length ? series : [{ name: t`里程`, tone: "charge", values: labels.map(() => 0) }]}>
    <dl className="stat-tiles plain pairs">
      <div><dt>{t`里程`}</dt><dd>{km(found.km)}</dd>{share && <dd className="stat-note">{share}</dd>}</div>
      <div><dt>{t`时长`}</dt><dd>{t`${number(found.hours, 1)} 小时`}</dd><dd className="stat-note">{t`${number(found.days)} 天用过`}</dd></div>
      {counts && <div><dt>{t`智能泊车`}</dt><dd>{t`${number(counts.parkings)} 次`}</dd><dd className="stat-note">{t`一把泊入 ${number(counts.oneGo)} 次`}</dd></div>}
      {counts && <div><dt>{t`零介入行程`}</dt><dd>{t`${number(counts.zeroTouch)} 次`}</dd><dd className="stat-note">{t`零重刹 ${number(counts.zeroBrake)} 次`}</dd></div>}
    </dl>
    <p className="stat-note">{t`由蔚来统计，次日更新。${counts ? t`高速和城区从 2026 年 3 月 20 日起才分开，零介入从 4 月底或 5 月初起才有；泊车和零重刹要等车机升级到支持的版本后才开始统计。`
      : t`高速、城区和泊车次数只按月统计，选月份、年份、「近 12 个月」或「全部」可以看到。`}`}</p>
  </ColumnChart>;
}

/** 成就页里的连续打卡和里程碑进度 */
export function AssistedMilestones({ use }: { use: Assisted }) {
  const steps = assistedSteps(use);
  if (!steps.length || !(use.total.km > 0 || use.total.parkings > 0)) return null;
  const open = steps.filter(step => step.next !== null);
  const done = steps.flatMap(step => step.last ? [{ ...step, last: step.last }] : []);
  return <section className="stat-chart cost-review">
    <h2>{t`辅助驾驶里程碑`}</h2>
    <dl><div><dt>{t`NOP+ 连续打卡`}</dt><dd>{say`${number(use.streak)} 天${<small>{t`最长 ${number(use.bestStreak)} 天`}</small>}`}</dd></div></dl>
    {open.length > 0 && <><h3>{t`离下一个还差多少`}</h3>
      <Bars rows={open.map(step => ({ label: step.name, value: `${number(step.progress ?? 0)} / ${number(step.next!)} ${step.unit}`, share: (step.progress ?? 0) / step.next! }))} /></>}
    {done.length > 0 && <><h3>{t`最近获得`}</h3>
      <dl>{done.map(step => <div key={step.name}><dt>{step.name}</dt><dd>{number(step.last.value)} {step.unit}
        <small>{dayName(step.last.day)}{step.last.percent ? t` · ${step.last.percent}% 的车主做到` : ""}</small></dd></div>)}</dl></>}
    <p className="stat-note">{t`由蔚来统计，次日更新。没开车的日子不会中断打卡，开了车没用 NOP+ 才会。`}</p>
  </section>;
}
