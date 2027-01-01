import { locale, t } from "../../apps/web/i18n.js";
import { useState } from "react";
import { beside, COMPARED, monthName, ordersText, reason, totals, type Compared, type MonthCheck } from "../lib/reconcile";
import type { VehicleEntry } from "../lib/statistics";

const FIRST = 5;
const number = (value: number) => value.toLocaleString(locale, { maximumFractionDigits: 0 });

function Cell({ check, of }: { check: MonthCheck; of: Compared }) {
  const pair = check[of];
  const nio = pair ? pair.nio : of === "charge" ? check.charged : null;
  return <td data-off={check.differences.some(found => found.of === of) || undefined}>{pair ? number(pair.here) : "—"}
    {nio !== null && <small>{t`蔚来 ${number(nio)}`}</small>}</td>;
}

function CarChecks({ car, named }: { car: VehicleEntry; named: boolean }) {
  const [all, setAll] = useState(false);
  const checks = car.statistics.checks ?? [];
  const orders = car.statistics.orderCheck;
  const newest = [...checks].reverse();
  const off = newest.filter(check => check.differences.length);
  const found = off.flatMap(check => check.differences.map(difference => ({ ...difference, month: check.month, pair: check[difference.of]! })));
  return <div>
    {named && <h3>{car.name}</h3>}
    <dl className="stat-tiles plain">
      {totals(checks).map(sum => <div key={sum.of}><dt>{t`${COMPARED[sum.of].name} · ${monthName(sum.since)}起`}</dt>
        <dd>{COMPARED[sum.of].text(sum.here)}</dd><dd className="stat-note">{beside(sum)}</dd></div>)}
    </dl>
    <p>{off.length ? t`${checks.length} 个月里 ${checks.length - off.length} 个月对得上，${off.length} 个月相差较多：` : t`${checks.length} 个月都对得上。`}</p>
    {found.length > 0 && <ul>
      {(all ? found : found.slice(0, FIRST)).map(row => <li key={row.month + row.of}><b>{monthName(row.month)}</b>
        <span>{t`${COMPARED[row.of].name}：这里 ${COMPARED[row.of].text(row.pair.here)}，蔚来 ${COMPARED[row.of].text(row.pair.nio)}`}<small>{reason(row)}</small></span></li>)}
    </ul>}
    {found.length > FIRST && <button type="button" className="timeline-preset" aria-expanded={all} onClick={() => setAll(!all)}>
      {all ? t`收起` : t`显示全部 ${found.length} 处`}</button>}
    {found.some(row => !row.why.length) && <p className="stat-note">{t`查不出原因的，可以在「设置 → 反馈问题」告诉我们。`}</p>}
    {orders && <p>{ordersText(orders)}</p>}
    <details className="month-checks">
      <summary>{t`查看每个月`}</summary>
      <div><table>
        <thead><tr><th scope="col">{t`月份`}</th>{Object.values(COMPARED).map(({ name }, i) => <th key={name} scope="col">{name}<small>{["km", t`次‖单位`, "kWh"][i]}</small></th>)}</tr></thead>
        <tbody>{newest.map(check => <tr key={check.month}><th scope="row">{check.month.replace("-", "/")}</th>
          {(Object.keys(COMPARED) as Compared[]).map(of => <Cell key={of} check={check} of={of} />)}</tr>)}</tbody>
      </table></div>
      <p className="stat-note">{t`蔚来每天的里程是整公里，这里的充电有些按前后的电量推算，所以里程相差 5 km 或 0.5% 以内、充电相差 10 kWh 或 15% 以内都算对得上。写“—”的没有可比的：更早的里程本来就取自蔚来的月报，更早的充电这里不知道。`}</p>
    </details>
  </div>;
}

/** 每辆车过完的月份，和蔚来的月报、换电订单比。旧版服务器没有，第一次导入完才有 */
export function Reconcile({ cars }: { cars: VehicleEntry[] }) {
  const checked = cars.filter(car => car.statistics.checks?.length);
  if (!checked.length) return null;
  return <section className="stat-chart reconcile">
    <h2>{t`和蔚来核对`}</h2>
    <p className="stat-note">{t`每个过完的月份都和蔚来的月报比，换电花费和订单比。`}</p>
    {checked.map(car => <CarChecks key={car.key ?? car.name} car={car} named={cars.length > 1} />)}
  </section>;
}
