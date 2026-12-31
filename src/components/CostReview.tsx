import { useState } from "react";
import type { CostReview as Review } from "../lib/cost";
import { KIND_NAMES, type FixedPerKm } from "../lib/fixed-costs";
import type { EnergyBill, Place } from "../lib/statistics";

const TOP_PLACES = 8;
const money = (value: number) => `¥${value.toLocaleString("zh-CN", { maximumFractionDigits: 0 })}`;
const billCost = (bill: EnergyBill) => bill.cost === null ? "费用未记录" : `${bill.estimated ? "约 " : ""}¥${bill.cost.toLocaleString("zh-CN")}`;
const placeCost = (place: Place) => place.missing === place.bills.length ? "费用未记录" : money(place.cost) + (place.missing ? " 起" : "");
const dayName = (day: string) => `${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;

/** `fixed` 按提车以来计算，不随所选时间变化；`entered` 表示填写过固定支出 */
export function CostReview({ review, fixed, entered, cars }: { review: Review; fixed: FixedPerKm | null; entered: boolean; cars: number }) {
  const { total, parts, missing, estimated, missingService, perMonth, perHundredKm, drivenFrom, highest, change } = review;
  const has = (...tones: string[]) => parts.some(part => tones.includes(part.tone));
  return <section className="stat-chart cost-review">
    <h2>成本回顾</h2>
    <p className="cost-total"><strong>{total === null ? "—" : money(total)}</strong>
      <span className="stat-note">实录支出{has("battery", "insurance", "other") ? "，固定支出按天分摊到今天" : ""}{has("parking") ? "，停车费按围栏规则估算" : ""}</span></p>
    {parts.length > 1 && <div className="cost-bar" aria-hidden="true">
      {parts.map(part => <i key={part.tone} className={"tone-" + part.tone} style={{ flexGrow: part.cost }} />)}
    </div>}
    {parts.length > 1 && <ul className="stat-legend">
      {parts.map(part => <li key={part.tone}><i className={"tone-" + part.tone} />{part.name} {money(part.cost)}（{Math.round(part.cost / total! * 100)}%）</li>)}
    </ul>}
    <dl>
      {change && <div><dt>补能费用比{change.since}</dt>
        <dd>{Math.round(change.difference) === 0 ? "持平" : `${change.difference > 0 ? "多" : "少"} ${money(Math.abs(change.difference))}（${Math.abs(Math.round(change.percent))}%）`}</dd></div>}
      {perMonth !== null && <div><dt>平均每月</dt><dd>{money(perMonth)}</dd></div>}
      {fixed && <div><dt>每公里固定支出</dt><dd>¥{fixed.perKm.toFixed(2)}<small>提车以来，{cars > 1 ? (fixed.cars < cars ? `只含填写过的 ${fixed.cars} 辆，` : `${cars} 辆车`) : ""}总里程 {fixed.km.toLocaleString("zh-CN")} km</small></dd></div>}
      {perHundredKm !== null && drivenFrom ? <div><dt>每公里补能花费</dt><dd>¥{(perHundredKm / 100).toFixed(2)}<small>每百公里 ¥{perHundredKm.toFixed(1)}，从 {dayName(drivenFrom)}的行程算起</small></dd></div>
        : fixed && <div><dt>每公里补能花费</dt><dd>—<small>行程记满 500 km、补能都有费用后显示</small></dd></div>}
      {highest && <div><dt>最贵的一次补能</dt><dd>{billCost(highest)}<small>{dayName(highest.day)}{highest.place ? ` · ${highest.place}` : ""}</small></dd></div>}
    </dl>
    {entered && !fixed && <p className="stat-note">填写提车日期，并且总里程超过 500 km 后，会显示每公里固定支出。</p>}
    {fixed?.late.map((row, i) => <p key={i} className="stat-note">{KIND_NAMES[row.kind]}从 {dayName(row.from)}才开始有记录，提车到那天之间的没有算进每公里固定支出。</p>)}
    {estimated > 0 && <p className="stat-note">其中有些充电是按以前的行程推算的，花费按围栏现在的电价估算。当时电价不同的，在围栏的「分时电价」里加一版旧电价就会重算。</p>}
    {missing > 0 && <p className="stat-note">有些补能没有费用记录，未计入。给地理围栏设置电价后可以自动算出。</p>}
    {missingService > 0 && <p className="stat-note">另有 {missingService} 次维保没有费用，未计入。可以在「补能 → 服务订单」里填写。</p>}
  </section>;
}

export function Places({ places }: { places: Place[] }) {
  const [byCost, setByCost] = useState(false);
  const [all, setAll] = useState(false);
  const value = (place: Place) => byCost ? place.cost : place.count;
  const sorted = [...places].sort((a, b) => value(b) - value(a) || b.cost - a.cost);
  const shown = all ? sorted : sorted.slice(0, TOP_PLACES);
  const most = value(sorted[0]) || 1;
  return <section className="stat-chart">
    <header className="places-head">
      <h2>补能地点</h2>
      <div className="timeline-filters-row" role="group" aria-label="地点排序">
        {[false, true].map(cost => <button key={String(cost)} type="button" aria-pressed={byCost === cost}
          className={"timeline-preset" + (byCost === cost ? " active" : "")} onClick={() => setByCost(cost)}>{cost ? "按花费" : "按次数"}</button>)}
      </div>
    </header>
    <ol className="stat-stations">
      {shown.map(place => <li key={place.name}>
        <details>
          <summary><span>{place.name}</span><small>{place.count > 0 && `${place.count} 次 · `}{placeCost(place)}</small>
            <i style={{ width: `${value(place) / most * 100}%` }} /></summary>
          <ul tabIndex={0} aria-label={`${place.name}的记录`}>{[...place.bills].reverse().map((bill, i) => <li key={i}>
            <span>{dayName(bill.day)}{bill.estimated ? " 充电（推算）" : bill.kind === "charge" ? " 充电" : " 换电"}</span><small>{billCost(bill)}</small></li>)}</ul>
        </details>
      </li>)}
    </ol>
    {places.length > TOP_PLACES && <button type="button" className="timeline-preset" aria-expanded={all} onClick={() => setAll(!all)}>
      {all ? "收起" : `显示全部 ${places.length} 个地点`}</button>}
  </section>;
}
