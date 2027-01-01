import { locale, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { localFetch } from "../lib/local-api";
import { countedVehicles, nameVehicles } from "../lib/statistics";
import { swapCosts, type SwapCost } from "../lib/swap-archive";
import { useLoaded } from "./SimpleCharts";

type Costs = ReturnType<typeof swapCosts>;

/** 几个数要能加起来，所以写到分 */
const money = (value: number) => `¥${value.toLocaleString(locale, { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;
/** 还有自费的不写成 100% */
const share = (part: number, whole: number) => `${part < whole ? Math.min(99, Math.round(part / whole * 100)) : 100}%`;

/** 换过电的车各自的账；旧版服务器只返回当前车辆，这时没有 */
async function fetchCars(): Promise<Array<{ name: string; costs: Costs }>> {
  const res = await localFetch("/api/swap-archive?vehicles=all");
  if (!res.ok) throw new Error(t`无法读取其他车辆 (${res.status})`);
  const body = (await res.json()) as { vehicles?: Array<{ name: string | null; selected?: boolean; leftOut?: boolean; swaps: SwapCost[] }> };
  return countedVehicles(nameVehicles(body.vehicles ?? [])).filter(car => car.swaps.length > 0).map(car => ({ name: car.name, costs: swapCosts(car.swaps) }));
}

/** 换电原价多少，权益和优惠券省了多少，自己付了多少 */
export function SwapCosts({ costs, stamp }: { costs: Costs; stamp: unknown }) {
  const { data, error } = useLoaded(fetchCars, stamp);
  const cars = data && data.length > 1 && data.some(car => car.costs.saved > 0) ? data : [];
  const sum = (pick: (costs: Costs) => number) => cars.reduce((total, car) => total + pick(car.costs), 0);
  if (!costs.saved && !cars.length) return null;
  const parts = [
    { tone: "charge", name: t`车主权益`, value: costs.benefit }, { tone: "battery", name: t`优惠券和补贴`, value: costs.coupon }, { tone: "swap", name: t`自费`, value: costs.paid },
  ].filter(part => part.value > 0);
  return <section className="stat-chart swap-costs">
    <h2>{t`换电省了多少`}</h2>
    {costs.saved > 0 && <>
      <dl className="stat-tiles plain">
        <div><dt>{t`原价合计`}</dt><dd>{money(costs.full)}</dd><dd className="stat-note">{say`${costs.count - costs.unknown} 次换电${costs.unknown > 0 && t`，另有 ${costs.unknown} 次没有费用记录`}`}</dd></div>
        <div><dt>{t`省下`}</dt><dd>{money(costs.saved)}</dd><dd className="stat-note">{say`占原价 ${share(costs.saved, costs.full)}${costs.free > 0 && t`，${costs.free} 次免费`}`}</dd></div>
        <div><dt>{t`自费`}</dt><dd>{money(costs.paid)}</dd></div>
      </dl>
      <div className="cost-bar" aria-hidden="true">{parts.map(part => <i key={part.tone} className={"tone-" + part.tone} style={{ flexGrow: part.value }} />)}</div>
      <ul className="stat-legend">{parts.map(part => <li key={part.tone}><i className={"tone-" + part.tone} />{part.name} {money(part.value)}</li>)}</ul>
      {costs.unpriced > 0 && <p className="stat-note">{t`有 ${costs.unpriced} 次免费的订单里没有原价，没有算进省下的钱。`}</p>}
    </>}
    {cars.length > 0 && <div className="swap-cars"><table>
      <thead><tr><th scope="col">{t`全部车辆`}</th><th scope="col">{t`原价`}</th><th scope="col">{t`省下`}</th><th scope="col">{t`自费`}</th></tr></thead>
      <tbody>{cars.map(car => <tr key={car.name}><th scope="row">{car.name}<small>{t`${car.costs.count} 次`}</small></th>
        <td>{money(car.costs.full)}</td><td>{money(car.costs.saved)}</td><td>{money(car.costs.paid)}</td></tr>)}</tbody>
      <tfoot><tr><th scope="row">{say`合计${<small>{t`${sum(car => car.count)} 次`}</small>}`}</th>
        <td>{money(sum(car => car.full))}</td><td>{money(sum(car => car.saved))}</td><td>{money(sum(car => car.paid))}</td></tr></tfoot>
    </table></div>}
    {error && <p className="stat-note">{error}</p>}
  </section>;
}
