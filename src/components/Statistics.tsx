import { locale, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useMemo, useState } from "react";
import {
  chargeText, combineStatistics, countedVehicles, driveSummary, drivingHabits, groupPlaces, inPeriod, monthlyParking, odometerGrowth, periodStatistics, periodTotal, recordedCharges, statisticsYears, unpricedCharges, type Span, type VehicleEntry,
} from "../lib/statistics";
import { lookingBack } from "../../apps/web/access.js";
import { costReview, fuelSavings } from "../lib/cost";
import { fixedPerKm, type FixedCosts as FixedCostList } from "../lib/fixed-costs";
import { lastDays, shanghaiToday } from "../lib/usage";
import { AssistedDriving } from "./AssistedDriving";
import { ColumnChart } from "./ColumnChart";
import { CostReview, Places } from "./CostReview";
import { UnlistedCars } from "./UnlistedCars";
import { FixedCosts } from "./FixedCosts";
import { FuelSavings } from "./FuelSavings";
import { ImportCard } from "./ImportCard";
import { Reconcile } from "./Reconcile";
import { Bars } from "./SimpleCharts";
import { UsageCalendar } from "./UsageCalendar";

const number = (value: number, digits = 0) => value.toLocaleString(locale, { maximumFractionDigits: digits });
const times = (value: number) => t`${number(value)} 次`;
const money = (value: number) => `¥${number(value)}`;
const km = (value: number) => `${number(value)} km`;

const dayName = (day: string) => t`${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;

const RECENT = { "7": t`近 7 天`, "30": t`近 30 天` };
const CUSTOM = "custom";
/** 蔚来 2018 年开始交付 */
const EARLIEST = "2018-01-01";
const BUCKETS = { day: t`日期`, month: t`月份`, year: t`年份` };

export function Statistics({ vehicles, began, reload }: { vehicles: VehicleEntry[]; /** 什么时候开始读的 */ began: number; reload: () => Promise<void> }) {
  const [combined, setCombined] = useState(false);
  const counted = useMemo(() => countedVehicles(vehicles), [vehicles]);
  const shown = useMemo(() => {
    const current = vehicles.filter(vehicle => vehicle.selected);
    return combined || !current.length ? counted : current;
  }, [vehicles, counted, combined]);
  const stats = useMemo(() => combineStatistics(shown.map(vehicle => vehicle.statistics)), [shown]);
  const today = shanghaiToday();
  const years = useMemo(() => statisticsYears(stats, today), [stats, today]);
  const [chosen, setChosen] = useState<string | null>(null);
  const year = chosen && years.includes(chosen) ? chosen : null;
  const [dates, setDates] = useState<Span>(() => lastDays(90, today));
  // 正在输入的日期可能还不完整，这时仍按上一次完整的算
  const [custom, setCustom] = useState(dates);
  const setDate = (side: keyof Span, value: string) => {
    const next = { ...dates, [side]: value };
    setDates(next);
    if (next.first >= EARLIEST && next.first <= next.last && next.last <= today) setCustom(next);
  };
  const span = useMemo(() => chosen === CUSTOM ? custom : chosen && chosen in RECENT ? lastDays(Number(chosen), today) : null, [chosen, custom, today]);
  const period = span ?? year;
  const { buckets, by, total } = useMemo(() => periodStatistics(stats, period, today), [stats, period, today]);
  const review = useMemo(() => costReview(stats, period, today), [stats, period, today]);
  const fixed = useMemo(() => fixedPerKm(shown.map(vehicle => vehicle.statistics), today), [shown, today]);
  const savings = useMemo(() => fuelSavings(shown, period, today), [shown, period, today]);
  const drives = useMemo(() => driveSummary(shown.map(vehicle => vehicle.statistics), period, today), [shown, period, today]);
  const habits = drivingHabits(total);
  const habitRows = by === "day" ? [] : buckets.flatMap(row => { const found = drivingHabits(row); return found ? [{ label: row.label, count: found.accelerations }] : []; });
  const current = vehicles.find(vehicle => vehicle.selected);
  /** 刚保存的固定支出和油耗；保存以后才开始的读取里才有。没有读到时，下一次修改要接着它，不然会把它删掉 */
  const [saved, setSaved] = useState<{ at: number; costs: FixedCostList } | null>(null);
  const costs = saved && began < saved.at ? saved.costs : current?.statistics.fixedCosts;
  const keep = (next: FixedCostList) => {
    const bills = costs?.costs.filter(cost => cost.bill) ?? [];
    setSaved({ at: performance.now(), costs: { ...next, costs: [...next.costs.filter(cost => !cost.bill), ...bills] } });
    return reload();
  };
  const places = useMemo(() => groupPlaces(stats.bills.filter(bill => inPeriod(bill.day, period))).filter(place => place.count || place.cost), [stats, period]);
  // 看老伙伴时「今天」停在它最后一天，不和现在的车合计
  const unlisted = lookingBack() ? [] : vehicles.filter(vehicle => vehicle.listed === false && !vehicle.selected);
  const extra = unlisted.filter(vehicle => !vehicle.leftOut).length;
  const scope = !lookingBack() && <>{counted.length > 1 && <div className="timeline-filters-row" role="group" aria-label={t`统计车辆`}>
    {[false, true].map(all => <button key={String(all)} type="button" aria-pressed={combined === all}
      className={"timeline-preset" + (combined === all ? " active" : "")} onClick={() => setCombined(all)}>
      {all ? t`全部 ${counted.length} 辆车${extra ? t`（含 ${extra} 辆不在账号里的）` : ""}` : vehicles.find(vehicle => vehicle.selected)?.name ?? t`当前车辆`}</button>)}
  </div>}
    {(combined || counted.length < 2) && <UnlistedCars cars={unlisted} onSaved={reload} />}</>;
  if (!stats.months.length) return <div className="statistics">{scope}
    <p className="empty-state">{t`还没有可以统计的记录。读取车况或订单后会显示在这里。`}</p></div>;

  const labels = buckets.map(row => row.label);
  const ticks = buckets.map(row => row.tick);
  const cost = total.chargeCost + total.swapCost;
  const hasFixed = buckets.some(row => row.fixedCost > 0);
  const driven = odometerGrowth(shown.map(vehicle => vehicle.statistics), year ?? "");
  const since = stats.recordedSince;
  const begin = typeof period === "string" ? `${period}-01-01` : period?.first ?? "";
  const earlier = !!since && begin < since && stats.days.some(row => row.driveDistanceKm > 0 && row.day < since && inPeriod(row.day, period));
  const estimated = total.chargeEstimatedCount ?? 0;
  const recorded = recordedCharges(total);
  const unpriced = unpricedCharges(stats, period);
  // 更早的行程还没读完，或者蔚来已经没有了
  const partly = estimated && stats.chargesSince && begin < stats.chargesSince && stats.days.some(row => row.driveDistanceKm > 0 && row.day < stats.chargesSince! && inPeriod(row.day, period));
  const measured = total.driveMeasuredKm ?? total.driveDistanceKm;
  const tiles = [
    { label: t`换电`, value: times(total.swapCount), note: total.swapCount ? t`平均每次 ${money(total.swapCost / total.swapCount)}` : t`暂无记录` },
    estimated ? { label: t`充电`, value: `${number(total.chargeEnergyKwh)} kWh`, note: recorded ? t`记录到 ${times(recorded)}，其余按行程的电量推算` : t`按行程的电量推算，不算次数` }
      : { label: t`充电`, value: times(total.chargeCount), note: total.chargeCount ? t`约 ${number(total.chargeEnergyKwh, 1)} kWh` : t`暂无记录` },
    { label: t`补能费用`, value: money(cost), note: t`换电 ${money(total.swapCost)} · 充电 ${unpriced ? unpriced === total.chargeCount ? t`没有花费记录` : t`${money(total.chargeCost)}，有些没有记录` : money(total.chargeCost)}` },
    ...(total.swapSaved ? [{ label: t`换电省下`, value: money(total.swapSaved), note: t`权益、优惠券和补贴抵掉的` }] : []),
    ...(total.parkingCost > 0 ? [{ label: t`停车费`, value: money(total.parkingCost), note: t`按围栏的停车规则估算` }] : []),
    ...(span ? [] : [{ label: t`里程增长`, value: driven === null ? "—" : km(driven), note: t`来自里程表，从开始使用本应用算起` }]),
    total.driveUnlistedKm
      ? { label: t`行驶里程`, value: km(total.driveDistanceKm), note: t`${total.driveCount ? t`${times(total.driveCount)}行程，另有 ` : ""}${km(total.driveUnlistedKm)} 只有每天的里程` }
      : { label: t`行程`, value: times(total.driveCount), note: total.driveCount ? t`${km(total.driveDistanceKm)} · ${number(total.driveMinutes / 60, 1)} 小时` : t`暂无记录` },
    { label: t`行驶电耗`, value: measured >= 1 && total.driveEnergyKwh > 0 ? `${number(total.driveEnergyKwh / measured * 100, 1)} kWh` : "—",
      note: earlier && measured >= 1 ? t`每百公里，按有耗电记录的 ${km(measured)} 算` : t`每百公里，按电量变化估算` },
    ...(total.usedKm && total.usedKwh ? [{ label: t`综合电耗`, value: `${number(total.usedKwh / total.usedKm * 100, 1)} kWh`, note: t`每百公里，含停车耗电，按每次行程前后的电量算` }] : []),
  ];
  return <div className="statistics">
    {scope}
    <div className="timeline-filters-row" role="group" aria-label={t`统计时间`}>
      {[null, ...Object.keys(RECENT), CUSTOM, ...years].map(value => {
        const active = value === (span ? chosen : year);
        return <button key={value ?? "all"} type="button" aria-pressed={active} className={"timeline-preset" + (active ? " active" : "")}
          onClick={() => setChosen(value)}>{value === null ? t`全部` : value === CUSTOM ? t`自选日期` : RECENT[value as keyof typeof RECENT] ?? t`${value} 年`}</button>;
      })}
    </div>
    {chosen === CUSTOM && <div className="timeline-filters-row" role="group" aria-label={t`自选日期`}>
      <label className="timeline-date-field"><span>{t`从`}</span>
        <input type="date" value={dates.first} min={EARLIEST} max={dates.last || today} onChange={event => setDate("first", event.target.value)} /></label>
      <label className="timeline-date-field"><span>{t`到`}</span>
        <input type="date" value={dates.last} min={dates.first || EARLIEST} max={today} onChange={event => setDate("last", event.target.value)} /></label>
    </div>}
    {span && monthlyParking(stats, span) && <p className="stat-note">{t`按月统计的停车费分不到每一天，没有算进去。`}</p>}
    <div className="stat-notes">
      <ImportCard brief />
      {earlier && <p className="stat-note">{t`${dayName(since)}以前的行程来自蔚来的记录。${estimated ? "" : t`那时的充电没有记录，补能次数和花费只含换电。`}`}</p>}
      {estimated > 0 && <p className="stat-note">{t`本应用没有记录到的充电，按前后两段行程的电量推算：只算度数和花费，不算次数，花费按那里的围栏电价估算。${partly ? t`${dayName(stats.chargesSince!)}以前的充电不全。` : ""}`}</p>}
    </div>
    <dl className="stat-tiles">
      {tiles.map(tile => <div key={tile.label}><dt>{tile.label}</dt><dd>{tile.value}</dd><dd className="stat-note">{tile.note}</dd></div>)}
    </dl>
    <div className="stat-charts">
      <CostReview review={review} fixed={fixed} entered={!!stats.fixedCosts?.costs.length} cars={shown.length} />
      {current && costs && <FixedCosts key={current.name} saved={costs} car={current.name} onSaved={keep} />}
      {current?.statistics.fuelPrice && costs && <FuelSavings key={"fuel " + current.name} vehicle={current}
        saved={costs} prices={current.statistics.fuelPrice} savings={savings} today={today} onSaved={keep} />}
      <ColumnChart title={t`补能次数`} labels={labels} ticks={ticks} format={times} series={[
        { name: t`换电`, tone: "swap", values: buckets.map(row => row.swapCount) },
        { name: t`充电`, tone: "charge", values: buckets.map(recordedCharges) },
      ]}>{estimated > 0 && <p className="stat-note">{t`不含按行程推算的充电。`}</p>}</ColumnChart>
      <ColumnChart title={hasFixed ? t`固定支出与补能（元）` : t`补能费用（元）`} labels={labels} ticks={ticks} format={money} series={[
        ...(hasFixed ? [{ name: t`固定支出`, tone: "battery" as const, values: buckets.map(row => row.fixedCost) }] : []),
        { name: t`换电`, tone: "swap", values: buckets.map(row => row.swapCost) },
        { name: t`充电`, tone: "charge", values: buckets.map(row => row.chargeCost) },
      ]} />
      {total.driveDistanceKm > 0 && <ColumnChart title={t`行驶里程（km）`} labels={labels} ticks={ticks} format={km} series={[
        { name: t`里程`, tone: "drive", values: buckets.map(row => row.driveDistanceKm) },
      ]} />}
      {drives && <section className="stat-chart">
        <h2>{t`驾驶概况`}</h2>
        <dl className="stat-tiles plain">
          <div><dt>{t`一次通常开`}</dt><dd>{number(drives.typicalKm, 1)} km</dd><dd className="stat-note">{t`所有行程的中位数，一半比它短`}</dd></div>
          <div><dt>{t`最远一次`}</dt><dd>{km(drives.longestKm)}</dd></div>
          <div><dt>{t`平均每天`}</dt><dd>{number(drives.perDayKm, 1)} km</dd><dd className="stat-note">{t`${shown.length > 1 ? t`几辆车合计，` : ""}没开车的日子也算`}</dd></div>
          {drives.perYearKm !== null && <div><dt>{t`折算一年`}</dt><dd>{km(drives.perYearKm)}</dd><dd className="stat-note">{t`按平均每天的里程`}</dd></div>}
        </dl>
      </section>}
      {habits && <section className="stat-chart">
        <h2>{t`驾驶习惯`}</h2>
        <dl className="stat-tiles plain">
          {([[t`急加速`, habits.accelerations], [t`急减速`, habits.brakings], [t`急转弯`, habits.turns]] as const).map(([name, count]) =>
            <div key={name}><dt>{name}</dt><dd>{t`${number(count, 1)} 次`}</dd><dd className="stat-note">{t`每百公里`}</dd></div>)}
        </dl>
        {habitRows.length > 1 && <><h3>{t`每百公里急加速几次`}</h3>
          <Bars rows={habitRows.map(row => ({ label: row.label, value: t`${number(row.count, 1)} 次`, share: row.count / Math.max(...habitRows.map(other => other.count), 0.1) }))} /></>}
        <p className="stat-note">{say`次数由蔚来统计。${habitRows.length > 1 && t`不到 100 km 的${BUCKETS[by]}不列。`}`}</p>
      </section>}
      <AssistedDriving cars={shown.map(vehicle => vehicle.statistics)} period={period} keys={buckets.map(row => row.period)} labels={labels} ticks={ticks} />
      {places.length > 0 && <Places places={places} />}
    </div>
    {shown.length > 1 && <section className="stat-chart stat-vehicles">
      <h2>{t`按车辆`}</h2>
      <div><table>
        <thead><tr>{[t`车辆`, t`换电`, t`充电`, t`补能费用`, t`行程里程`, ...(span ? [] : [t`里程增长`])].map(name => <th key={name} scope="col">{name}</th>)}</tr></thead>
        <tbody>{shown.map(({ name, statistics }) => {
          const row = periodTotal(statistics, period ?? "");
          const growth = odometerGrowth([statistics], year ?? "");
          return <tr key={name}><th scope="row">{name}</th><td>{number(row.swapCount)}</td><td>{chargeText(row) || t`0 次`}</td>
            <td>{money(row.swapCost + row.chargeCost)}</td><td>{km(row.driveDistanceKm)}</td>{!span && <td>{growth === null ? "—" : km(growth)}</td>}</tr>;
        })}</tbody>
      </table></div>
    </section>}
    <Reconcile cars={shown} />
    <UsageCalendar stats={stats} year={year ?? years.find(value => span?.last.startsWith(value)) ?? years[0]} />
    <details className="stat-table">
      <summary>{t`查看数据表`}</summary>
      <div><table>
        <thead><tr>{[BUCKETS[by], t`换电`, t`换电费用`, t`充电`, t`充电费用`, t`停车费`, ...(hasFixed ? [t`固定支出`] : []), t`行程`, t`行程里程`].map(name => <th key={name} scope="col">{name}</th>)}</tr></thead>
        <tbody>{buckets.map(row => <tr key={row.label}>
          <th scope="row">{row.label}</th><td>{number(row.swapCount)}</td><td>{money(row.swapCost)}</td><td>{chargeText(row) || t`0 次`}</td>
          <td>{money(row.chargeCost)}</td><td>{money(row.parkingCost)}</td>{hasFixed && <td>{money(row.fixedCost)}</td>}<td>{row.driveUnlistedKm && !row.driveCount ? "—" : number(row.driveCount)}</td><td>{km(row.driveDistanceKm)}</td>
        </tr>)}</tbody>
      </table></div>
    </details>
  </div>;
}
