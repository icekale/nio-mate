import { locale, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { dayStart, DAY_SILENCE } from "../lib/history-lines";
import { CORNERS, pressureTicks, tyreDayPoints, tyrePoint, type Corner, type TyreHistory } from "../lib/tyre";
import { shanghaiToday } from "../lib/usage";
import { fmtTime } from "../lib/vehicle";
import { HistoryChart, type HistorySeries } from "./HistoryChart";

const DAY = 86_400_000;
const SERIES: Array<HistorySeries<Corner>> = [
  { key: "fl", name: t`左前`, color: "var(--tyre-fl)" }, { key: "fr", name: t`右前`, color: "var(--tyre-fr)" },
  { key: "rl", name: t`左后`, color: "var(--tyre-rl)" }, { key: "rr", name: t`右后`, color: "var(--tyre-rr)" },
];
const bar = (value: number | null) => value === null ? "—" : `${value.toLocaleString(locale, { maximumFractionDigits: 2 })} bar`;

/** 四个轮胎的胎压：近 7 天按每次采样，更长时按每日平均 */
export function TyreChart({ history, first, today }: { history: TyreHistory; first: string; today: string }) {
  const daily = first < shanghaiToday(Date.now() - 6 * DAY);
  const days = history.days.filter(row => row.day >= first && row.day <= today && row.press.some(span => span));
  const samples = history.samples.filter(row => row.at >= dayStart(first) && row.press.some(value => value !== null));
  const points = daily ? tyreDayPoints(days) : samples.map(row => tyrePoint(row.at, fmtTime(row.at), row.press));
  const last = points[points.length - 1];
  const detail = (at: number, corner: number) => {
    if (!daily) {
      const row = samples.find(sample => sample.at === at)!;
      return bar(row.press[corner]) + (row.temp[corner] === null ? "" : t`，${Math.round(row.temp[corner])} °C`);
    }
    const span = days.find(row => dayStart(row.day) === at)!.press[corner];
    return span ? t`${bar(span.low)} 至 ${bar(span.high)}` : "—";
  };
  return <section className="stat-chart">
    <h2>{t`胎压`}</h2>
    {last ? <>
      <ul className="stat-legend">{SERIES.map(({ key, name, color }) => <li key={key}><i style={{ background: color }} />{name}{daily ? "" : ` ${bar(last[key])}`}</li>)}</ul>
      <HistoryChart title={t`胎压`} series={SERIES} points={points} silence={daily ? DAY_SILENCE : DAY}
        from={daily ? points[0].at - DAY / 2 : Math.min(points[0].at, Date.now() - DAY)} to={daily ? last.at + DAY / 2 : Date.now()}
        ticks={pressureTicks(points.flatMap(point => CORNERS.flatMap(key => point[key] ?? [])))} unit=""
        detail={(point, key) => detail(point.at, CORNERS.indexOf(key))} />
      <p className="stat-note">{say`单位 bar。${daily && t`每天取平均。`}行驶时轮胎变热，胎压会升高，比较时看停车后的读数。`}</p>
    </> : <p className="empty-state">{t`这段时间没有胎压记录。`}</p>}
  </section>;
}
