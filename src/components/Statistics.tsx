import { useMemo, useState } from "react";
import {
  axisTicks, combineStatistics, groupPlaces, inPeriod, odometerGrowth, periodStatistics, periodTotal, statisticsYears, type VehicleEntry,
} from "../lib/statistics";
import { costReview, fuelSavings } from "../lib/cost";
import { fixedPerKm } from "../lib/fixed-costs";
import { lastDays, shanghaiToday } from "../lib/usage";
import { CostReview, Places } from "./CostReview";
import { FixedCosts } from "./FixedCosts";
import { FuelSavings } from "./FuelSavings";
import { ImportCard } from "./ImportCard";
import { UsageCalendar } from "./UsageCalendar";

const number = (value: number, digits = 0) => value.toLocaleString("zh-CN", { maximumFractionDigits: digits });
const times = (value: number) => `${number(value)} 次`;
const money = (value: number) => `¥${number(value)}`;
const km = (value: number) => `${number(value)} km`;

const dayName = (day: string) => `${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;

const RECENT = { "7": "近 7 天", "30": "近 30 天" };

interface Series { name: string; tone: "charge" | "swap" | "drive" | "battery"; values: number[] }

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
      <div className={"stat-columns" + (labels.length > 12 ? " dense" : "")} role="group" aria-label={title}>
        {labels.map((label, i) => {
          const parts = series.map(item => `${item.name} ${format(item.values[i])}`);
          return <div key={label} className="stat-column" tabIndex={0} role="img" aria-label={`${label}：${parts.join("，")}`}>
            <div className="stat-stack">
              {totals[i] > 0 && (labels.length <= 6 || i === peak) &&
                <b style={{ bottom: `${totals[i] / top * 100}%` }}>{number(totals[i])}</b>}
              {series.map(item => item.values[i] > 0 &&
                <i key={item.name} className={"tone-" + item.tone} style={{ height: `${item.values[i] / top * 100}%` }} />)}
            </div>
            <span className="stat-label">{labels.length <= 12 || (labels.length - 1 - i) % 5 === 0 ? label : ""}</span>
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

export function Statistics({ vehicles, reload }: { vehicles: VehicleEntry[]; reload: () => Promise<void> }) {
  const [combined, setCombined] = useState(false);
  const shown = useMemo(() => {
    const current = vehicles.filter(vehicle => vehicle.selected);
    return combined || !current.length ? vehicles : current;
  }, [vehicles, combined]);
  const stats = useMemo(() => combineStatistics(shown.map(vehicle => vehicle.statistics)), [shown]);
  const today = shanghaiToday();
  const years = useMemo(() => statisticsYears(stats, today), [stats, today]);
  const [chosen, setChosen] = useState<string | null>(null);
  const year = chosen && years.includes(chosen) ? chosen : null;
  const recent = chosen && chosen in RECENT;
  const period = useMemo(() => recent ? lastDays(Number(chosen), today) : year, [recent, chosen, year, today]);
  const { buckets, total } = useMemo(() => periodStatistics(stats, period, today), [stats, period, today]);
  const review = useMemo(() => costReview(stats, period, today), [stats, period, today]);
  const fixed = useMemo(() => fixedPerKm(shown.map(vehicle => vehicle.statistics), today), [shown, today]);
  const savings = useMemo(() => fuelSavings(shown, period, today), [shown, period, today]);
  const current = vehicles.find(vehicle => vehicle.selected);
  const places = useMemo(() => groupPlaces(stats.bills.filter(bill => inPeriod(bill.day, period))), [stats, period]);
  const scope = vehicles.length > 1 && <div className="timeline-filters-row" role="group" aria-label="统计车辆">
    {[false, true].map(all => <button key={String(all)} type="button" aria-pressed={combined === all}
      className={"timeline-preset" + (combined === all ? " active" : "")} onClick={() => setCombined(all)}>
      {all ? `全部 ${vehicles.length} 辆车` : vehicles.find(vehicle => vehicle.selected)?.name ?? "当前车辆"}</button>)}
  </div>;
  if (!stats.months.length) return <div className="statistics">{scope}
    <p className="empty-state">还没有可以统计的记录。读取车况或订单后会显示在这里。</p></div>;

  const labels = buckets.map(row => row.label);
  const cost = total.chargeCost + total.swapCost;
  const hasFixed = buckets.some(row => row.fixedCost > 0);
  const driven = odometerGrowth(shown.map(vehicle => vehicle.statistics), year ?? "");
  const since = stats.recordedSince;
  const begin = typeof period === "string" ? `${period}-01-01` : period?.first ?? "";
  const earlier = !!since && begin < since && stats.days.some(row => row.driveDistanceKm > 0 && row.day < since && inPeriod(row.day, period));
  const estimated = total.chargeEstimatedCount ?? 0;
  // 更早的行程还没读完，或者蔚来已经没有了
  const partly = estimated && stats.chargesSince && begin < stats.chargesSince && stats.days.some(row => row.driveDistanceKm > 0 && row.day < stats.chargesSince! && inPeriod(row.day, period));
  const measured = total.driveMeasuredKm ?? total.driveDistanceKm;
  const tiles = [
    { label: "换电", value: times(total.swapCount), note: total.swapCount ? `平均每次 ${money(total.swapCost / total.swapCount)}` : "暂无记录" },
    { label: "充电", value: times(total.chargeCount), note: total.chargeCount ? `约 ${number(total.chargeEnergyKwh, 1)} kWh${estimated ? `，${number(estimated)} 次为推算` : ""}` : "暂无记录" },
    { label: "补能费用", value: money(cost), note: `换电 ${money(total.swapCost)} · 充电 ${estimated ? estimated === total.chargeCount ? "没有花费记录" : `${money(total.chargeCost)}，另有 ${number(estimated)} 次没有记录` : money(total.chargeCost)}` },
    ...(total.parkingCost > 0 ? [{ label: "停车费", value: money(total.parkingCost), note: "按围栏的停车规则估算" }] : []),
    ...(recent ? [] : [{ label: "里程增长", value: driven === null ? "—" : km(driven), note: "来自里程表，从开始使用本应用算起" }]),
    total.driveUnlistedKm
      ? { label: "行驶里程", value: km(total.driveDistanceKm), note: `${total.driveCount ? `${times(total.driveCount)}行程，另有 ` : ""}${km(total.driveUnlistedKm)} 只有每天的里程` }
      : { label: "行程", value: times(total.driveCount), note: total.driveCount ? `${km(total.driveDistanceKm)} · ${number(total.driveMinutes / 60, 1)} 小时` : "暂无记录" },
    { label: "行驶电耗", value: measured >= 1 && total.driveEnergyKwh > 0 ? `${number(total.driveEnergyKwh / measured * 100, 1)} kWh` : "—",
      note: earlier && measured >= 1 ? `每百公里，按有耗电记录的 ${km(measured)} 算` : "每百公里，按电量变化估算" },
    ...(total.usedKm && total.usedKwh ? [{ label: "综合电耗", value: `${number(total.usedKwh / total.usedKm * 100, 1)} kWh`, note: "每百公里，含停车耗电，由蔚来统计" }] : []),
  ];
  return <div className="statistics">
    {scope}
    <div className="timeline-filters-row" role="group" aria-label="统计时间">
      {[null, ...Object.keys(RECENT), ...years].map(value => {
        const active = value === (recent ? chosen : year);
        return <button key={value ?? "all"} type="button" aria-pressed={active} className={"timeline-preset" + (active ? " active" : "")}
          onClick={() => setChosen(value)}>{value === null ? "全部" : RECENT[value as keyof typeof RECENT] ?? `${value} 年`}</button>;
      })}
    </div>
    {recent && stats.months.some(row => row.parkingCost > 0) && <p className="stat-note">停车费只按月统计，没有算进{RECENT[chosen as keyof typeof RECENT]}。</p>}
    <div className="stat-notes">
      <ImportCard brief />
      {earlier && <p className="stat-note">{dayName(since)}以前的行程来自蔚来的记录。{estimated ? "" : "那时的充电没有记录，补能次数和花费只含换电。"}</p>}
      {estimated > 0 && <p className="stat-note">有 {number(estimated)} 次充电是按前后两段行程的电量推算的：中间没开车的几次算作一次，没有地点和花费。{partly ? `${dayName(stats.chargesSince!)}以前的充电不全。` : ""}</p>}
    </div>
    <dl className="stat-tiles">
      {tiles.map(tile => <div key={tile.label}><dt>{tile.label}</dt><dd>{tile.value}</dd><dd className="stat-note">{tile.note}</dd></div>)}
    </dl>
    <div className="stat-charts">
      <CostReview review={review} fixed={fixed} entered={!!stats.fixedCosts?.costs.length} cars={shown.length} />
      {current?.statistics.fixedCosts && <FixedCosts key={current.name} saved={current.statistics.fixedCosts} car={current.name} onSaved={reload} />}
      {current?.statistics.fixedCosts && current.statistics.fuelPrice && <FuelSavings key={"fuel " + current.name} vehicle={current}
        saved={current.statistics.fixedCosts} prices={current.statistics.fuelPrice} savings={savings} cars={shown.length} today={today} onSaved={reload} />}
      <ColumnChart title="补能次数" labels={labels} format={times} series={[
        { name: "换电", tone: "swap", values: buckets.map(row => row.swapCount) },
        { name: "充电", tone: "charge", values: buckets.map(row => row.chargeCount) },
      ]} />
      <ColumnChart title={hasFixed ? "固定支出与补能（元）" : "补能费用（元）"} labels={labels} format={money} series={[
        ...(hasFixed ? [{ name: "固定支出", tone: "battery" as const, values: buckets.map(row => row.fixedCost) }] : []),
        { name: "换电", tone: "swap", values: buckets.map(row => row.swapCost) },
        { name: "充电", tone: "charge", values: buckets.map(row => row.chargeCost) },
      ]} />
      {total.driveDistanceKm > 0 && <ColumnChart title="行驶里程（km）" labels={labels} format={km} series={[
        { name: "里程", tone: "drive", values: buckets.map(row => row.driveDistanceKm) },
      ]} />}
      {places.length > 0 && <Places places={places} />}
    </div>
    {shown.length > 1 && <section className="stat-chart stat-vehicles">
      <h2>按车辆</h2>
      <div><table>
        <thead><tr>{["车辆", "换电", "充电", "补能费用", "行程里程", ...(recent ? [] : ["里程增长"])].map(name => <th key={name} scope="col">{name}</th>)}</tr></thead>
        <tbody>{shown.map(({ name, statistics }) => {
          const row = periodTotal(statistics, period ?? "");
          const growth = odometerGrowth([statistics], year ?? "");
          return <tr key={name}><th scope="row">{name}</th><td>{number(row.swapCount)}</td><td>{number(row.chargeCount)}</td>
            <td>{money(row.swapCost + row.chargeCost)}</td><td>{km(row.driveDistanceKm)}</td>{!recent && <td>{growth === null ? "—" : km(growth)}</td>}</tr>;
        })}</tbody>
      </table></div>
    </section>}
    <UsageCalendar stats={stats} year={year ?? years[0]} />
    <details className="stat-table">
      <summary>查看数据表</summary>
      <div><table>
        <thead><tr>{[recent ? "日期" : year ? "月份" : "年份", "换电", "换电费用", "充电", "充电费用", ...(recent ? [] : ["停车费"]), ...(hasFixed ? ["固定支出"] : []), "行程", "行程里程"].map(name => <th key={name} scope="col">{name}</th>)}</tr></thead>
        <tbody>{buckets.map(row => <tr key={row.label}>
          <th scope="row">{row.label}</th><td>{number(row.swapCount)}</td><td>{money(row.swapCost)}</td><td>{number(row.chargeCount)}</td>
          <td>{money(row.chargeCost)}</td>{!recent && <td>{money(row.parkingCost)}</td>}{hasFixed && <td>{money(row.fixedCost)}</td>}<td>{row.driveUnlistedKm && !row.driveCount ? "—" : number(row.driveCount)}</td><td>{km(row.driveDistanceKm)}</td>
        </tr>)}</tbody>
      </table></div>
    </details>
  </div>;
}
