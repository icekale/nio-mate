import { locale, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useMemo, useState, type ReactNode } from "react";
import { clock } from "../../apps/web/access.js";
import { getJson } from "../lib/battery";
import {
  DAY_SILENCE, dayPoints, dayStart, evenTicks, extremes, type HistoryPoint, type Reading, type SampleDay, type SampleHistory,
} from "../lib/history-lines";
import { inPeriod, type VehicleStatistics } from "../lib/statistics";
import { TREND_RANGES, trendsOf, type TrendRange, type Trends } from "../lib/trends";
import type { TyreHistory } from "../lib/tyre";
import { shanghaiToday } from "../lib/usage";
import { fmtTime } from "../lib/vehicle";
import { ColumnChart } from "./ColumnChart";
import { HistoryChart, type HistorySeries } from "./HistoryChart";
import { ImportCard } from "./ImportCard";
import { LoadNote, useLoaded } from "./SimpleCharts";
import { TyreChart } from "./TyreChart";

const DAY = 86_400_000;
/** 停着不动时电量几乎不变，隔得久一些也连起来 */
const PARKED_SILENCE = DAY;
const MONTH_SILENCE = 32 * DAY;
const LEVELS = [0, 25, 50, 75, 100];
const LEVEL: Array<HistorySeries<"soc">> = [{ key: "soc", name: t`电量`, color: "var(--stat-charge)" }];
const TEMPERATURES: Array<HistorySeries<"outside" | "inside">> = [
  { key: "outside", name: t`车外`, color: "var(--temp-outside)" }, { key: "inside", name: t`车内`, color: "var(--temp-inside)" },
];
const ENERGY: Array<HistorySeries<"per100">> = [{ key: "per100", name: t`每百公里`, color: "var(--blue)" }];
const UNITS: Record<Reading, string> = { soc: "%", outside: " °C", inside: " °C" };

const number = (value: number, digits = 0) => value.toLocaleString(locale, { maximumFractionDigits: digits });
const km = (value: number) => `${number(value)} km`;
const times = (value: number) => t`${number(value)} 次`;
const money = (value: number) => `¥${number(value)}`;
const energy = (value: number | null) => value === null ? "—" : `${number(value, 1)} kWh`;
const dayName = (day: string) => t`${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;
const reading = (value: number | null | undefined, key: Reading) => value == null ? "—" : `${number(value, 1)}${UNITS[key]}`;
const lowHigh = (day: SampleDay | undefined, key: Reading) => {
  const span = day?.[key];
  return !span ? "—" : span.low === span.high ? reading(span.low, key) : t`${reading(span.low, key)} 至 ${reading(span.high, key)}`;
};

const load = async () => {
  const [statistics, samples, tyres] = await Promise.all([
    getJson<VehicleStatistics>("/api/statistics", "statistics"), getJson<SampleHistory>("/api/temperatures", "temperatures"),
    // 旧版服务器没有胎压
    getJson<TyreHistory>("/api/tyres", "tyres").catch(() => null),
  ]);
  return { statistics, samples, tyres };
};

const Figure = ({ value, children }: { value: string; children: ReactNode }) =>
  <p className="trend-figure"><strong>{value}</strong><span className="stat-note">{children}</span></p>;

/** 比去年同期多还是少 */
function yearChange({ km: now, before }: Trends): string {
  if (before === null) return "";
  if (!before) return t`，去年同期没有开`;
  const percent = Math.round((now / before - 1) * 100);
  return t`，${percent ? t`比去年同期${percent > 0 ? t`多` : t`少`} ${Math.abs(percent)}%` : t`与去年同期持平`}（${km(before)}）`;
}

function Consumption({ trends }: { trends: Trends }) {
  const { daily, buckets, per100 } = trends;
  const points = buckets.map(row => ({ at: dayStart(row.first), label: row.label, per100: row.per100 }));
  const known = points.flatMap(point => point.per100 ?? []);
  const half = daily ? DAY / 2 : 15 * DAY;
  return <section className="stat-chart">
    <h2>{daily ? t`行驶电耗` : t`综合电耗`}</h2>
    {known.length ? <>
      <Figure value={energy(per100)}>{t`每百公里，${daily ? t`只算行驶时的耗电，每天开 10 km 以上才显示` : t`含停车耗电，按每次行程前后的电量算`}`}</Figure>
      <HistoryChart title={daily ? t`行驶电耗` : t`综合电耗`} series={ENERGY} points={points} from={points[0].at - half} to={points[points.length - 1].at + half}
        silence={daily ? DAY_SILENCE : MONTH_SILENCE} ticks={evenTicks(known)} marks={buckets.flatMap(row => row.tick ? [{ at: dayStart(row.first), label: row.tick }] : [])} unit="" detail={point => energy(point.per100)} />
      {!daily && buckets[buckets.length - 1].per100 === null && <p className="stat-note">{t`本月还不到 100 km，或行程还没有读完。`}</p>}
    </> : <p className="empty-state">{daily ? t`这段时间没有足够长的行程。` : t`还没有读到足够的行程。`}</p>}
  </section>;
}

/** 车辆采样的读数：近 7 天按每次采样，更长时按每日平均 */
function Readings<K extends Reading>({ title, series, ticks, silence, history, first, today, children }: {
  title: string; series: Array<HistorySeries<K>>; ticks?: number[]; silence?: number; history: SampleHistory; first: string; today: string;
  children?: (days: SampleDay[], daily: boolean) => ReactNode;
}) {
  const daily = first < shanghaiToday(clock() - 6 * DAY);
  const has = (row: Partial<Record<Reading, unknown>>) => series.some(({ key }) => row[key] != null);
  const days = history.days.filter(row => row.day >= first && row.day <= today && has(row));
  const points: Array<HistoryPoint<Reading>> = daily ? dayPoints(days) : history.samples.filter(row => row.at >= dayStart(first) && has(row))
    .map(row => ({ at: row.at, label: fmtTime(row.at), outside: row.outside ?? null, inside: row.inside ?? null, soc: row.soc ?? null }));
  const last = points[points.length - 1];
  const byLabel = new Map(dayPoints(days).map((point, i) => [point.label, days[i]]));
  return <section className="stat-chart">
    <h2>{title}</h2>
    {last ? <>
      <ul className="stat-legend">{series.map(({ key, name, color }) => <li key={key}><i style={{ background: color }} />{name}{daily ? t`（每日平均）` : t`，最近 ${reading(last[key], key)}`}</li>)}</ul>
      <HistoryChart title={title} series={series} points={points} silence={daily ? DAY_SILENCE : silence}
        from={daily ? points[0].at - DAY / 2 : Math.min(points[0].at, clock() - DAY)} to={daily ? last.at + DAY / 2 : clock()}
        ticks={ticks ?? evenTicks(points.flatMap(point => series.flatMap(({ key }) => point[key] ?? [])))} unit={UNITS[series[0].key].trim().slice(0, 1)}
        detail={(point, key) => daily ? lowHigh(byLabel.get(point.label), key) : reading(point[key], key)} />
      {children?.(days, daily)}
    </> : <p className="empty-state">{t`这段时间没有记录。`}</p>}
  </section>;
}

function OutsideExtremes({ days }: { days: SampleDay[] }) {
  const found = extremes(days.map(row => ({ low: row.outside?.low ?? null, high: row.outside?.high ?? null, label: dayName(row.day) })));
  return found && <p className="stat-note">{t`车外最低 ${reading(found.low.value, "outside")}（${found.low.label}），最高 ${reading(found.high.value, "outside")}（${found.high.label}）。 停车时采样较少，可能漏掉当天真正的最低或最高。`}</p>;
}

export function TrendsPage({ stamp }: { stamp: unknown }) {
  const { data, error } = useLoaded(load, stamp);
  const [range, setRange] = useState<TrendRange>("12");
  const today = shanghaiToday();
  const trends = useMemo(() => data && trendsOf(data.statistics, range, today), [data, range, today]);
  if (!data || !trends) return <LoadNote error={error} />;

  const { statistics: stats, samples, tyres } = data;
  const { buckets, swaps, charges, chargeKwh, estimated, unpriced } = trends;
  const labels = buckets.map(row => row.label);
  const ticks = buckets.map(row => row.tick);
  const first = buckets[0].first;
  const recorded = samples.recordedSince ?? samples.days[0]?.day;
  const earlier = !!recorded && samples.days[0].day < recorded;
  const byWeather = earlier && samples.days.some(row => row.day < recorded && row.outside);
  const partly = !!stats.chargesSince && first < stats.chargesSince && stats.days.some(row => row.driveDistanceKm > 0 && row.day >= first && row.day < stats.chargesSince!);
  const sampled = samples.days.filter(row => inPeriod(row.day, { first, last: today }));
  return <div className="statistics trends">
    {error && <LoadNote error={error} kept />}
    <div className="timeline-filters-row" role="group" aria-label={t`时间范围`}>
      {(["7", "30", "12", "all"] as TrendRange[]).map(key => <button key={key} type="button" aria-pressed={range === key}
        className={"timeline-preset" + (range === key ? " active" : "")} onClick={() => setRange(key)}>{TREND_RANGES[key]}</button>)}
    </div>
    <div className="stat-notes">
      <ImportCard brief />
      {partly && <p className="stat-note">{t`${dayName(stats.chargesSince!)}以前的充电不全。`}</p>}
      {recorded && first < recorded && <p className="stat-note">{earlier ? t`车辆的读数从 ${dayName(recorded)}开始记录。更早的电量按每次行程前后的读数推算，不含充电的过程；更早的车内温度蔚来没有保存。`
        : t`电量和温度从 ${dayName(recorded)}开始记录，更早的蔚来没有保存。`}
        {byWeather && <>{say`更早的车外温度是开车那几天出发地和目的地的当地天气，数据来自 ${<a href="https://open-meteo.com/" target="_blank" rel="noreferrer">Open-Meteo</a>}。`}</>}</p>}
    </div>
    <div className="stat-charts">
      <ColumnChart title={t`里程`} labels={labels} ticks={ticks} format={km} series={[{ name: range === "12" ? t`这一年` : t`里程`, tone: "drive", values: buckets.map(row => row.km) }]}
        before={{ name: t`去年同月`, values: buckets.map(row => row.before) }}>
        <Figure value={km(trends.km)}>{range === "all" ? t`从 ${buckets[0].label}开始` : TREND_RANGES[range]}{yearChange(trends)}</Figure>
      </ColumnChart>
      <Consumption trends={trends} />
      <ColumnChart title={t`补能次数`} labels={labels} ticks={ticks} format={times} detail={i => buckets[i].estimated ? t`含推算共充约 ${number(buckets[i].chargeKwh)} kWh` : ""} series={[
        { name: t`换电`, tone: "swap", values: buckets.map(row => row.swaps) }, { name: t`充电`, tone: "charge", values: buckets.map(row => row.charges) },
      ]}>
        <Figure value={times(swaps + charges)}>{say`换电 ${number(swaps)}，充电 ${number(charges)}${estimated > 0 && t`；加上按行程推算的，共充约 ${number(chargeKwh)} kWh`}`}</Figure>
      </ColumnChart>
      <ColumnChart title={t`补能花费（元）`} labels={labels} ticks={ticks} format={money} detail={i => buckets[i].unpriced ? t`有些没有花费记录` : ""} series={[
        { name: t`换电`, tone: "swap", values: buckets.map(row => row.swapCost) }, { name: t`充电`, tone: "charge", values: buckets.map(row => row.chargeCost) },
      ]}>
        <Figure value={money(trends.cost)}>{unpriced ? t`有些补能没有花费记录` : swaps + charges + estimated ? t`每次都有花费` : t`这段时间没有补能`}</Figure>
      </ColumnChart>
      <Readings title={t`电量`} series={LEVEL} ticks={LEVELS} silence={PARKED_SILENCE} history={samples} first={first} today={today} />
      <Readings title={t`温度`} series={TEMPERATURES} history={samples} first={first} today={today}>{days => <OutsideExtremes days={days} />}</Readings>
      {tyres && <TyreChart history={tyres} first={first} today={today} />}
    </div>
    <details className="stat-table">
      <summary>{t`查看数据表`}</summary>
      <div><table>
        <thead><tr>{[trends.daily ? t`日期` : t`月份`, t`里程`, ...(range === "12" ? [t`去年同月`] : []), t`每百公里电耗`, t`换电`, t`充电`, t`补能花费`].map(name => <th key={name} scope="col">{name}</th>)}</tr></thead>
        <tbody>{[...buckets].reverse().map(row => <tr key={row.label}><th scope="row">{row.label}</th><td>{km(row.km)}</td>
          {range === "12" && <td>{row.before === null ? "—" : km(row.before)}</td>}<td>{energy(row.per100)}</td><td>{number(row.swaps)}</td><td>{row.estimated ? t`约 ${number(row.chargeKwh)} kWh` : t`${number(row.charges)} 次`}</td>
          <td>{money(row.swapCost + row.chargeCost)}</td></tr>)}</tbody>
      </table></div>
    </details>
    {sampled.length > 0 && <details className="stat-table">
      <summary>{t`查看每天的电量和温度`}</summary>
      <div tabIndex={0} role="group" aria-label={t`每天的电量和温度`}><table>
        <thead><tr>{[t`日期`, t`电量`, t`车外`, t`车内`].map(name => <th key={name} scope="col">{name}</th>)}</tr></thead>
        <tbody>{[...sampled].reverse().map(row => <tr key={row.day}><th scope="row">{row.day}</th>
          {(["soc", "outside", "inside"] as Reading[]).map(key => <td key={key}>{lowHigh(row, key)}</td>)}</tr>)}</tbody>
      </table></div>
    </details>}
  </div>;
}
