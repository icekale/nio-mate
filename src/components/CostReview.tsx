import { locale, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useState } from "react";
import type { CostReview as Review } from "../lib/cost";
import { KIND_NAMES, type FixedPerKm } from "../lib/fixed-costs";
import type { EnergyBill, Place } from "../lib/statistics";

const TOP_PLACES = 8;
const money = (value: number) => `¥${value.toLocaleString(locale, { maximumFractionDigits: 0 })}`;
const billCost = (bill: EnergyBill) => bill.cost === null ? t`费用未记录` : `${bill.estimated ? t`约 ` : ""}¥${bill.cost.toLocaleString(locale)}`;
const placeCost = (place: Place) => place.missing === place.bills.length ? t`费用未记录` : money(place.cost) + (place.missing ? t` 起` : "");
const dayName = (day: string) => t`${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;

/** `fixed` 按提车以来计算，不随所选时间变化；`entered` 表示填写过固定支出 */
export function CostReview({ review, fixed, entered, cars }: { review: Review; fixed: FixedPerKm | null; entered: boolean; cars: number }) {
  const { total, parts, missing, estimated, missingService, perMonth, perHundredKm, drivenFrom, highest, change } = review;
  const has = (...tones: string[]) => parts.some(part => tones.includes(part.tone));
  return <section className="stat-chart cost-review">
    <h2>{t`成本回顾`}</h2>
    <p className="cost-total"><strong>{total === null ? "—" : money(total)}</strong>
      <span className="stat-note">{t`实录支出${has("battery", "insurance", "other") ? t`，固定支出按天分摊到今天` : ""}${has("parking") ? t`，停车费按围栏规则估算` : ""}`}</span></p>
    {parts.length > 1 && <div className="cost-bar" aria-hidden="true">
      {parts.map(part => <i key={part.tone} className={"tone-" + part.tone} style={{ flexGrow: part.cost }} />)}
    </div>}
    {parts.length > 1 && <ul className="stat-legend">
      {parts.map(part => <li key={part.tone}>{say`${<i className={"tone-" + part.tone} />}${part.name} ${money(part.cost)}（${Math.round(part.cost / total! * 100)}%）`}</li>)}
    </ul>}
    <dl>
      {change && <div><dt>{t`补能费用比${change.since}`}</dt>
        <dd>{Math.round(change.difference) === 0 ? t`持平` : t`${change.difference > 0 ? t`多` : t`少`} ${money(Math.abs(change.difference))}（${Math.abs(Math.round(change.percent))}%）`}</dd></div>}
      {perMonth !== null && <div><dt>{t`平均每月`}</dt><dd>{money(perMonth)}</dd></div>}
      {fixed && <div><dt>{t`每公里固定支出`}</dt><dd>¥{fixed.perKm.toFixed(2)}<small>{t`提车以来，${cars > 1 ? (fixed.cars < cars ? t`只含填写过的 ${fixed.cars} 辆，` : t`${cars} 辆车‖接总里程`) : ""}总里程 ${fixed.km.toLocaleString(locale)} km`}</small></dd></div>}
      {perHundredKm !== null && drivenFrom ? <div><dt>{t`每公里补能花费`}</dt><dd>¥{(perHundredKm / 100).toFixed(2)}<small>{t`每百公里 ¥${perHundredKm.toFixed(1)}，从 ${dayName(drivenFrom)}的行程算起`}</small></dd></div>
        : fixed && <div><dt>{t`每公里补能花费`}</dt><dd>—<small>{t`行程记满 500 km、补能都有费用后显示`}</small></dd></div>}
      {highest && <div><dt>{t`最贵的一次补能`}</dt><dd>{billCost(highest)}<small>{dayName(highest.day)}{highest.place ? ` · ${highest.place}` : ""}</small></dd></div>}
    </dl>
    {entered && !fixed && <p className="stat-note">{t`填写提车日期，并且总里程超过 500 km 后，会显示每公里固定支出。`}</p>}
    {fixed?.late.map((row, i) => <p key={i} className="stat-note">{t`${KIND_NAMES[row.kind]}从 ${dayName(row.from)}才开始有记录，提车到那天之间的没有算进每公里固定支出。`}</p>)}
    {estimated > 0 && <p className="stat-note">{t`其中有些充电是按以前的行程推算的，花费按围栏现在的电价估算。当时电价不同的，在围栏的「分时电价」里加一版旧电价就会重算。`}</p>}
    {missing > 0 && <p className="stat-note">{t`有些补能没有费用记录，未计入。给地理围栏设置电价后可以自动算出。`}</p>}
    {missingService > 0 && <p className="stat-note">{t`另有 ${missingService} 次维保没有费用，未计入。可以在「补能 → 服务订单」里填写。`}</p>}
  </section>;
}

export function Places({ places }: { places: Place[] }) {
  const [byCost, setByCost] = useState(false);
  const [all, setAll] = useState(false);
  const value = (place: Place) => byCost ? place.cost : place.count;
  const share = (place: Place, kind: EnergyBill["kind"]) => place.bills.reduce((sum, bill) => sum + (bill.kind === kind ? byCost ? bill.cost ?? 0 : bill.estimated ? 0 : 1 : 0), 0);
  const kinds = (["swap", "charge"] as const).filter(kind => places.some(place => share(place, kind) > 0));
  const sorted = [...places].sort((a, b) => value(b) - value(a) || b.cost - a.cost);
  const shown = all ? sorted : sorted.slice(0, TOP_PLACES);
  const most = value(sorted[0]) || 1;
  return <section className="stat-chart">
    <header className="places-head">
      <h2>{t`补能地点`}</h2>
      <div className="timeline-filters-row" role="group" aria-label={t`地点排序`}>
        {[false, true].map(cost => <button key={String(cost)} type="button" aria-pressed={byCost === cost}
          className={"timeline-preset" + (byCost === cost ? " active" : "")} onClick={() => setByCost(cost)}>{cost ? t`按花费` : t`按次数`}</button>)}
      </div>
    </header>
    {kinds.length > 1 && <ul className="stat-legend places-legend">{kinds.map(kind => <li key={kind}><i className={"tone-" + kind} />{kind === "swap" ? t`换电` : t`充电`}</li>)}</ul>}
    <ol className="stat-stations">
      {shown.map(place => <li key={place.name}>
        <details>
          <summary><span>{place.name}</span><small>{place.count > 0 && t`${place.count} 次 · `}{placeCost(place)}</small>
            <i style={{ width: `${value(place) / most * 100}%` }}>{(["swap", "charge"] as const).map(kind => share(place, kind) > 0 && <b key={kind} className={"tone-" + kind} style={{ flexGrow: share(place, kind) }} />)}</i></summary>
          <ul tabIndex={0} aria-label={t`${place.name}的记录`}>{[...place.bills].reverse().map((bill, i) => <li key={i}>
            <span>{dayName(bill.day)}{bill.estimated ? t` 充电（推算）` : bill.kind === "charge" ? t` 充电` : t` 换电`}</span><small>{billCost(bill)}</small></li>)}</ul>
        </details>
      </li>)}
    </ol>
    {places.length > TOP_PLACES && <button type="button" className="timeline-preset" aria-expanded={all} onClick={() => setAll(!all)}>
      {all ? t`收起` : t`显示全部 ${places.length} 个地点`}</button>}
  </section>;
}
