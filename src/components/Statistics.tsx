import { useMemo, useState } from "react";
import {
  axisTicks, combineStatistics, odometerGrowth, periodStatistics, periodTotal, statisticsYears, type VehicleEntry,
} from "../lib/statistics";
import { UsageCalendar } from "./UsageCalendar";

const TOP_STATIONS = 8;
const number = (value: number, digits = 0) => value.toLocaleString("zh-CN", { maximumFractionDigits: digits });
const times = (value: number) => `${number(value)} 次`;
const money = (value: number) => `¥${number(value)}`;
const km = (value: number) => `${number(value)} km`;

interface Series { name: string; tone: "charge" | "swap" | "drive"; values: number[] }

function ColumnChart({ title, labels, series, format }: {
  title: string; labels: string[]; series: Series[]; format: (value: number) => string;
}) {
  const totals = labels.map((_, i) => series.reduce((sum, item) => sum + item.values[i], 0));
  const ticks = axisTicks(Math.max(...totals));
  const top = ticks[ticks.length - 1];
  const peak = totals.indexOf(Math.max(...totals));
  return <figure className="stat-chart">
    <figcaption>
      <h2>{title}</h2>
      {series.length > 1 && <ul className="stat-legend">
        {series.map(item => <li key={item.name}><i className={"tone-" + item.tone} />{item.name}</li>)}
      </ul>}
    </figcaption>
    <div className="stat-plot">
      <div className="stat-axis" aria-hidden="true">
        {ticks.map(tick => <span key={tick} style={{ bottom: `${tick / top * 100}%` }}>{number(tick)}</span>)}
      </div>
      <div className="stat-columns" role="group" aria-label={title}>
        {labels.map((label, i) => {
          const parts = series.map(item => `${item.name} ${format(item.values[i])}`);
          return <div key={label} className="stat-column" tabIndex={0} role="img" aria-label={`${label}：${parts.join("，")}`}>
            <div className="stat-stack">
              {totals[i] > 0 && (labels.length <= 6 || i === peak) &&
                <b style={{ bottom: `${totals[i] / top * 100}%` }}>{number(totals[i])}</b>}
              {series.map(item => item.values[i] > 0 &&
                <i key={item.name} className={"tone-" + item.tone} style={{ height: `${item.values[i] / top * 100}%` }} />)}
            </div>
            <span className="stat-label">{label}</span>
            <div className="stat-tip" aria-hidden="true">
              <em>{label}</em>
              {series.map(item => <span key={item.name}>
                <i className={"tone-" + item.tone} /><strong>{format(item.values[i])}</strong>{item.name}
              </span>)}
            </div>
          </div>;
        })}
      </div>
    </div>
  </figure>;
}

export function Statistics({ vehicles }: { vehicles: VehicleEntry[] }) {
  const [combined, setCombined] = useState(false);
  const shown = useMemo(() => {
    const current = vehicles.filter(vehicle => vehicle.selected);
    return combined || !current.length ? vehicles : current;
  }, [vehicles, combined]);
  const stats = useMemo(() => combineStatistics(shown.map(vehicle => vehicle.statistics)), [shown]);
  const years = useMemo(() => statisticsYears(stats), [stats]);
  const [chosen, setChosen] = useState<string | null>(null);
  const year = chosen && years.includes(chosen) ? chosen : null;
  const { buckets, total, stations } = useMemo(() => periodStatistics(stats, year), [stats, year]);
  const scope = vehicles.length > 1 && <div className="timeline-filters-row" role="group" aria-label="统计车辆">
    {[false, true].map(all => <button key={String(all)} type="button" aria-pressed={combined === all}
      className={"timeline-preset" + (combined === all ? " active" : "")} onClick={() => setCombined(all)}>
      {all ? `全部 ${vehicles.length} 辆车` : vehicles.find(vehicle => vehicle.selected)?.name ?? "当前车辆"}</button>)}
  </div>;
  if (!stats.months.length) return <div className="statistics">{scope}
    <p className="empty-state">还没有可以统计的记录。读取车况或订单后会显示在这里。</p></div>;

  const labels = buckets.map(row => row.label);
  const cost = total.chargeCost + total.swapCost;
  const driven = odometerGrowth(shown.map(vehicle => vehicle.statistics), year ?? "");
  const tiles = [
    { label: "换电", value: times(total.swapCount), note: total.swapCount ? `平均每次 ${money(total.swapCost / total.swapCount)}` : "暂无记录" },
    { label: "充电", value: times(total.chargeCount), note: total.chargeCount ? `约 ${number(total.chargeEnergyKwh, 1)} kWh` : "暂无记录" },
    { label: "补能费用", value: money(cost), note: `换电 ${money(total.swapCost)} · 充电 ${money(total.chargeCost)}` },
    ...(total.parkingCost > 0 ? [{ label: "停车费", value: money(total.parkingCost), note: "按围栏的停车规则估算" }] : []),
    { label: "里程增长", value: driven === null ? "—" : km(driven), note: "来自里程表，从开始使用本应用算起" },
    { label: "已记录行程", value: times(total.driveCount), note: total.driveCount ? `${km(total.driveDistanceKm)} · ${number(total.driveMinutes / 60, 1)} 小时` : "暂无记录" },
    { label: "平均能耗", value: total.driveDistanceKm >= 1 && total.driveEnergyKwh > 0
      ? `${number(total.driveEnergyKwh / total.driveDistanceKm * 100, 1)} kWh` : "—", note: "每百公里，按电量变化估算" },
  ];
  const most = stations[0]?.count ?? 1;
  return <div className="statistics">
    {scope}
    <div className="timeline-filters-row" role="group" aria-label="统计时间">
      {[null, ...years].map(value => <button key={value ?? "all"} type="button" aria-pressed={year === value}
        className={"timeline-preset" + (year === value ? " active" : "")} onClick={() => setChosen(value)}>{value ? `${value} 年` : "全部"}</button>)}
    </div>
    <dl className="stat-tiles">
      {tiles.map(tile => <div key={tile.label}><dt>{tile.label}</dt><dd>{tile.value}</dd><dd className="stat-note">{tile.note}</dd></div>)}
    </dl>
    <div className="stat-charts">
      <ColumnChart title="补能次数" labels={labels} format={times} series={[
        { name: "换电", tone: "swap", values: buckets.map(row => row.swapCount) },
        { name: "充电", tone: "charge", values: buckets.map(row => row.chargeCount) },
      ]} />
      <ColumnChart title="补能费用（元）" labels={labels} format={money} series={[
        { name: "换电", tone: "swap", values: buckets.map(row => row.swapCost) },
        { name: "充电", tone: "charge", values: buckets.map(row => row.chargeCost) },
      ]} />
      {total.driveCount > 0 && <ColumnChart title="已记录行程（km）" labels={labels} format={km} series={[
        { name: "里程", tone: "drive", values: buckets.map(row => row.driveDistanceKm) },
      ]} />}
      {stations.length > 0 && <section className="stat-chart">
        <h2>常去的换电站</h2>
        <ol className="stat-stations">
          {stations.slice(0, TOP_STATIONS).map(station => <li key={station.name}>
            <span>{station.name}</span><small>{times(station.count)} · {money(station.cost)}</small>
            <i style={{ width: `${station.count / most * 100}%` }} />
          </li>)}
        </ol>
        {stations.length > TOP_STATIONS && <p className="stat-note">另有 {stations.length - TOP_STATIONS} 个换电站，共 {
          times(stations.slice(TOP_STATIONS).reduce((sum, station) => sum + station.count, 0))}。</p>}
      </section>}
    </div>
    {shown.length > 1 && <section className="stat-chart stat-vehicles">
      <h2>按车辆</h2>
      <div><table>
        <thead><tr>{["车辆", "换电", "充电", "补能费用", "行程里程", "里程增长"].map(name => <th key={name} scope="col">{name}</th>)}</tr></thead>
        <tbody>{shown.map(({ name, statistics }) => {
          const row = periodTotal(statistics, year ?? "");
          const growth = odometerGrowth([statistics], year ?? "");
          return <tr key={name}><th scope="row">{name}</th><td>{number(row.swapCount)}</td><td>{number(row.chargeCount)}</td>
            <td>{money(row.swapCost + row.chargeCost)}</td><td>{km(row.driveDistanceKm)}</td><td>{growth === null ? "—" : km(growth)}</td></tr>;
        })}</tbody>
      </table></div>
    </section>}
    <UsageCalendar stats={stats} year={year ?? years[0]} />
    <details className="stat-table">
      <summary>查看数据表</summary>
      <div><table>
        <thead><tr>{[year ? "月份" : "年份", "换电", "换电费用", "充电", "充电费用", "停车费", "行程", "行程里程"].map(name => <th key={name} scope="col">{name}</th>)}</tr></thead>
        <tbody>{buckets.map(row => <tr key={row.label}>
          <th scope="row">{row.label}</th><td>{number(row.swapCount)}</td><td>{money(row.swapCost)}</td><td>{number(row.chargeCount)}</td>
          <td>{money(row.chargeCost)}</td><td>{money(row.parkingCost)}</td><td>{number(row.driveCount)}</td><td>{km(row.driveDistanceKm)}</td>
        </tr>)}</tbody>
      </table></div>
    </details>
  </div>;
}
