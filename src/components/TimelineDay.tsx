import { english, locale, t } from "../../apps/web/i18n.js";
import { useEffect, useRef, useState, type MouseEvent } from "react";
import { lookingBack } from "../../apps/web/access.js";
import { energySourceLabel } from "../../apps/web/modules/core.js";
import { dayLabel, fmtClock, localDayKey } from "../lib/date-utils";
import {
  fmtDurationFromMin, fmtMoney, fmtNumber, fmtSocChange, isEstimated, kindLabel, minutesBetween, parkedLoss, parkedLossPerDay,
  type TimelineFilter, type TimelineItem, type TimelineKind,
} from "../lib/timeline";
import { dayCurve, dayPlaces, placeOf, socTicks, standing, totalsOf, type DayRow } from "../lib/timeline-days";
import { fmtTime } from "../lib/vehicle";
import { HistoryChart } from "./HistoryChart";

const HOURS = [0, 6, 12, 18, 24];
const SOURCES: Record<string, string> = { positions: t`本应用记录的车况`, swap_order: t`换电订单`, charge_order: t`充电订单`, merged: t`车况和换电订单` };
const KIND_BADGE: Record<TimelineKind, string> = { drive: t`驶`, charge: t`充`, swap: t`换`, parked: t`停` };

/** 以前的行程缺一些读数 */
const unknown = (value: string) => /^[—→/\s]+$/.test(value);
const km = (value: number) => value.toLocaleString(locale, { maximumFractionDigits: value < 100 ? 1 : 0 });

function timeText({ startAt, endAt, kind }: TimelineItem): string {
  if (!endAt) return fmtClock(startAt) + (kind === "parked" ? t` · 进行中` : "");
  return `${fmtClock(startAt)}–${localDayKey(endAt) === localDayKey(startAt) ? fmtClock(endAt) : fmtTime(endAt)}`;
}

/** 在哪里补能 */
function refillText(item: TimelineItem): string {
  const { session } = item;
  if (!session) return "";
  const estimated = isEstimated(session);
  const place = estimated ? session.stationName || session.geofenceName || session.address : item.subtitle;
  return `${place ? t`在${place}${!english && /[\w)]$/.test(place) ? " " : ""}` : ""}${estimated ? t`充过电（推算）` : kindLabel(item.kind)}`;
}

function detailRows(item: TimelineItem): Array<[string, string]> {
  const rows: Array<[string, string]> = [];
  rows.push([t`开始`, new Date(item.startAt).toLocaleString(locale)]);
  rows.push([t`结束`, item.endAt ? new Date(item.endAt).toLocaleString(locale) : item.kind === "parked" ? t`进行中` : t`未知`]);
  rows.push([t`时长`, fmtDurationFromMin(item.durationMin)]);
  if (item.kind === "drive" && item.drive) {
    const drive = item.drive;
    rows.push([t`里程`, fmtNumber(drive.distanceKm, 2, " km")]);
    rows.push([t`电量变化`, fmtSocChange(drive.startSoc, drive.endSoc)]);
    rows.push([t`续航变化`, `${fmtNumber(drive.startRangeKm, 0, " km")} → ${fmtNumber(drive.endRangeKm, 0, " km")}`]);
    rows.push([t`平均 / 最高速度`, `${fmtNumber(drive.avgSpeedKmh, 1, " km/h")} / ${fmtNumber(drive.maxSpeedKmh, 1, " km/h")}`]);
    if (drive.energyKwh != null && drive.distanceKm > 0) {
      rows.push([t`能耗`, t`${fmtNumber(drive.energyKwh, 2, " kWh")}（${fmtNumber((drive.energyKwh / drive.distanceKm) * 100, 1, " kWh/100km")}）`]);
    } else {
      rows.push([t`能耗`, "—"]);
    }
    rows.push([t`车外 / 车内温度`, `${fmtNumber(drive.outsideTempAvg, 1, "°")} / ${fmtNumber(drive.insideTempAvg, 1, "°")}`]);
    rows.push([t`起点坐标`, drive.startLat != null && drive.startLng != null ? `${drive.startLat.toFixed(5)}, ${drive.startLng.toFixed(5)}` : "—"]);
    rows.push([t`终点坐标`, drive.endLat != null && drive.endLng != null ? `${drive.endLat.toFixed(5)}, ${drive.endLng.toFixed(5)}` : "—"]);
    if (drive.tripId) rows.push([t`数据来源`, drive.legsFrom === "originals" ? t`蔚来 APP 里合并过的行程，这一段的能耗按轨迹估算` : t`蔚来 APP 里合并过的行程，这一段的里程和能耗按轨迹估算`]);
  }
  if (item.parked) {
    const parked = item.parked;
    const loss = parkedLoss(parked);
    const daily = parkedLossPerDay(parked);
    if (parked.place) rows.push([t`地点`, parked.place]);
    rows.push([t`电量变化`, fmtSocChange(parked.startSoc, parked.endSoc)]);
    rows.push([t`停放掉电`, parked.moved ? t`期间有未记录的行驶，无法计算` : fmtNumber(loss, 1, "%")]);
    if (daily !== null) rows.push([t`平均每天掉电`, fmtNumber(daily, 1, "%")]);
    rows.push([t`续航变化`, `${fmtNumber(parked.startRangeKm, 0, " km")} → ${fmtNumber(parked.endRangeKm, 0, " km")}`]);
    if (parked.guarded !== null) rows.push([t`守卫模式`, parked.guarded ? t`期间开启过` : t`未开启`]);
  }
  if (item.session && isEstimated(item.session)) {
    const session = item.session;
    return [[t`上一段行程结束`, new Date(item.startAt).toLocaleString(locale)], [t`下一段行程开始`, item.endAt ? new Date(item.endAt).toLocaleString(locale) : t`未知`],
      [t`电量‖度数`, fmtNumber(session.energyKwh, 1, " kWh")], [t`电量变化`, fmtSocChange(session.startSoc, session.endSoc)],
      [t`地点`, session.geofenceName || session.address || "—"], [t`费用`, fmtMoney(session.cost, session.currency || "CNY")],
      ...(session.notes ? [[t`备注`, session.notes] as [string, string]] : []),
      [t`数据来源`, t`蔚来的行程记录。中间没开车的几次充电算作一次，费用按围栏电价估算`]];
  }
  if (item.session) {
    const session = item.session;
    rows.push([t`电量‖度数`, session.energyKwh == null ? t`未知` : fmtNumber(session.energyKwh, 2, " kWh")]);
    const basis = item.kind === "swap" && energySourceLabel(session);
    if (basis) rows.push([t`电量依据`, basis]);
    rows.push([t`SOC / 续航`, `${fmtSocChange(session.startSoc, session.endSoc)} · ${fmtNumber(session.startRangeKm, 0, " km")} → ${fmtNumber(session.endRangeKm, 0, " km")}`]);
    rows.push([t`最大功率`, session.maxPowerW != null ? fmtNumber(session.maxPowerW / 1000, 1, " kW") : "—"]);
    rows.push([t`费用`, fmtMoney(session.cost, session.currency || "CNY")]);
    if (session.geofenceName) rows.push([t`地理围栏`, session.geofenceName]);
    if (session.stationName) rows.push([t`站点`, session.stationName]);
    if (session.address) rows.push([t`地址`, session.address]);
    if (session.orderNo) rows.push([t`订单号`, session.orderNo]);
    rows.push([t`数据来源`, SOURCES[session.source] ?? (session.source || "—")]);
    if (session.notes) rows.push([t`备注`, session.notes]);
  }
  return rows;
}

function itemSummary(item: TimelineItem): { subtitle: string; metrics: string[] } {
  if (item.kind === "drive" && item.drive) {
    const drive = item.drive;
    const metrics: string[] = [];
    if (drive.distanceKm > 0) metrics.push(`${fmtNumber(drive.distanceKm, 1, " km")}`);
    if (drive.startSoc != null || drive.endSoc != null) metrics.push(`SOC ${fmtSocChange(drive.startSoc, drive.endSoc)}`);
    if (drive.energyKwh != null && drive.distanceKm > 0) metrics.push(`${fmtNumber((drive.energyKwh / drive.distanceKm) * 100, 1, " kWh/100km")}`);
    const duration = fmtDurationFromMin(item.durationMin);
    return { subtitle: item.subtitle ? `${item.subtitle} · ${duration}` : duration, metrics };
  }
  if (item.session) {
    const metrics: string[] = [];
    if (item.energyKwh != null) {
      const basis = item.kind === "swap" && energySourceLabel(item.session);
      metrics.push(fmtNumber(item.energyKwh, 1, " kWh") + (basis ? t`（${basis}）` : ""));
    } else if (item.kind === "swap") metrics.push(t`电量未知`);
    if (item.startSoc != null || item.endSoc != null) metrics.push(`SOC ${fmtSocChange(item.startSoc, item.endSoc)}`);
    if (item.maxPowerW != null) metrics.push(fmtNumber(item.maxPowerW / 1000, 1, " kW"));
    if (item.cost != null) metrics.push(fmtMoney(item.cost, item.currency));
    return { subtitle: item.subtitle || fmtDurationFromMin(item.durationMin), metrics };
  }
  const loss = item.parked && parkedLoss(item.parked);
  return {
    subtitle: item.subtitle || (item.endAt ? t`车辆停放` : t`车辆停放中`),
    metrics: [fmtDurationFromMin(item.durationMin), ...(loss ? [t`掉电 ${loss.toFixed(1)}%`] : [])],
  };
}

function Blocks({ row, kind, pointed }: { row: DayRow; kind: TimelineFilter; pointed: string | null }) {
  return <>{row.stretches.map(stretch => {
    const { item } = stretch;
    const { left, width } = placeOf(stretch, row);
    const faded = pointed ? pointed !== item.key : kind !== "all" && item.kind !== kind;
    return <i key={item.key} className={`tl-block tl-${item.kind}${standing(item) ? " standing" : ""}${faded ? " faded" : ""}`} style={{ left: `${left}%`, width: `${width}%` }} />;
  })}</>;
}

/** 24 小时的一条，指到哪里就说明那时在做什么 */
function Strip({ row, kind, pointed, onPoint, onPick }: {
  row: DayRow; kind: TimelineFilter; pointed: string | null; onPoint: (item: TimelineItem | null) => void;
  /** 点到哪一条记录 */
  onPick: (item: TimelineItem) => void;
}) {
  const [tip, setTip] = useState<{ item: TimelineItem; left: number } | null>(null);
  const show = (next: typeof tip) => { setTip(next); onPoint(next?.item ?? null); };
  const find = (event: MouseEvent<HTMLDivElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    const at = (event.clientX - box.left) / box.width * 100;
    // 换电只有几个像素宽，旁边一点也算指到了
    const slack = 8 / box.width * 100;
    const near = row.stretches.flatMap(stretch => {
      const { left, width } = placeOf(stretch, row);
      const away = Math.max(left - at, at - left - width, 0);
      return away <= slack ? [{ item: stretch.item, away: away + (standing(stretch.item) ? slack * 2 : 0) }] : [];
    }).sort((a, b) => a.away - b.away)[0];
    return near ? { item: near.item, left: at } : null;
  };
  const follow = (event: MouseEvent<HTMLDivElement>) => show(find(event));
  const text = tip && itemSummary(tip.item);
  return <div className="tl-strip" onPointerMove={follow} onPointerDown={follow} onPointerLeave={() => show(null)}
    onClick={event => { const hit = find(event); if (hit) onPick(hit.item); }}>
    <Blocks row={row} kind={kind} pointed={pointed} />
    {tip && text && <span className={"tl-tip" + (tip.left > 55 ? " left" : "")} style={{ left: `${tip.left}%` }}>
      <strong>{kindLabel(tip.item.kind)} {timeText(tip.item)}</strong><span>{text.subtitle}</span><span>{text.metrics.join(" · ")}</span></span>}
  </div>;
}

function Curve({ row, kind, pointed }: { row: DayRow; kind: TimelineFilter; pointed: string | null }) {
  const points = dayCurve(row);
  if (points.length < 2) return null;
  const names = { start: t`开始‖曲线`, end: t`结束‖曲线`, cut: "" };
  return <div className="tl-curve"><div className="tl-bands" aria-hidden="true"><Blocks row={row} kind={kind} pointed={pointed} /></div>
    <HistoryChart title={t`当天的电量`} from={row.from} to={row.to} silence={row.to - row.from} unit="%" ticks={socTicks(points)}
      marks={HOURS.map(hour => ({ at: row.from + hour / 24 * (row.to - row.from), label: `${hour}:00` }))} series={[{ key: "soc", name: t`电量`, color: "var(--text-2)" }]} detail={point => `${fmtNumber(point.soc, 1)}%`}
      points={points.map(({ at, item, edge, soc }) => ({ at, soc, label: `${at === row.to ? "24:00" : fmtClock(at)} ${edge === "cut" ? t`${kindLabel(item.kind)}中，估算` : kindLabel(item.kind) + names[edge]}` }))} />
  </div>;
}

/** 一条记录，点开看全部读数 */
function Card({ item, tag, open, onToggle, onPoint }: { item: TimelineItem; tag?: string; open: boolean; onToggle: () => void; onPoint: (item: TimelineItem | null) => void }) {
  const ref = useRef<HTMLLIElement>(null);
  // 从横条上点开的可能在屏幕外
  useEffect(() => { if (open) ref.current?.scrollIntoView({ block: "nearest" }); }, [open]);
  const { subtitle, metrics } = itemSummary(item);
  return <li ref={ref} className={`timeline-item timeline-${item.kind} ${open ? "open" : ""}`} onPointerEnter={() => onPoint(item)} onPointerLeave={() => onPoint(null)}>
    <button type="button" className="timeline-row" aria-expanded={open} onClick={onToggle}>
      <span className="timeline-badge" aria-hidden="true">{KIND_BADGE[item.kind]}</span>
      <span className="timeline-row-main">
        <span className="timeline-row-top"><strong>{kindLabel(item.kind)}</strong><span className="timeline-time">{timeText(item)}</span>{tag && <em className="tl-tag">{tag}</em>}</span>
        {subtitle && <span className="timeline-row-sub">{subtitle}</span>}
        {metrics.length > 0 && <span className="timeline-metrics">{metrics.map(metric => <span key={metric}>{metric}</span>)}</span>}
      </span>
      <span className="timeline-chevron" aria-hidden="true" />
    </button>
    {open && <div className="timeline-detail"><dl>
      {detailRows(item).filter(([, value]) => !item.drive?.fromNio && !item.id.startsWith("nio-") || !unknown(value)).map(([label, value]) =>
        <div key={label} className="timeline-detail-row"><dt>{label}</dt><dd>{value}</dd></div>)}
    </dl></div>}
  </li>;
}

export function TimelineDay({ row, above, kind, today, tags, unlistedKm = 0, open, chosen, onToggle, onChoose }: {
  row: DayRow;
  /** 上面一行的日期；同一年的不再写年份 */
  above?: string;
  kind: TimelineFilter; today: string; tags: Map<string, string>;
  /** 这一天只有里程、没有单次行程时，开了多少公里 */
  unlistedKm?: number;
  /** 是否列出当天的记录 */
  open: boolean; chosen: string | null; onToggle: () => void; onChoose: (key: string | null) => void;
}) {
  const [pointed, setPointed] = useState<TimelineItem | null>(null);
  const [curve, setCurve] = useState(false);
  const date = dayLabel(row.first, above ? Number(above.slice(0, 4)) : undefined);
  if (row.stay) {
    const { item, start, end } = row.stay;
    const days = Math.round((Date.parse(row.last) - Date.parse(row.first)) / 86_400_000) + 1;
    const loss = item.parked && parkedLoss(item.parked);
    const idle = item.parked?.moved ? t`期间有没记录到的行驶` : row.first === today && !lookingBack() ? t`今天还没有开车` : t`没有开车`;
    return <section id={`day-${row.first}`} className="tl-idle" aria-label={dayLabel(row.first)}>
      <h2>{date}{days > 1 && t` – ${dayLabel(row.last, Number(row.first.slice(0, 4)))}，${days} 天`}</h2>
      <p>{t`${item.parked && item.subtitle ? t`停在${item.subtitle}，` : ""}${idle}。这次共停 ${fmtDurationFromMin(minutesBetween(start, end))}${loss ? t`，掉电 ${loss.toFixed(1)}%` : ""}${item.session ? t`，期间充过电（推算）` : ""}`}</p>
    </section>;
  }
  const started = row.stretches.filter(({ start }) => start >= row.from).map(({ item }) => item);
  const all = started.length ? started : row.stretches.map(({ item }) => item);
  // 卡片从新到旧
  const cards = all.filter(item => kind === "all" || item.kind === kind).reverse();
  const total = totalsOf(started);
  const drives = started.filter(item => item.kind === "drive");
  const places = dayPlaces(started);
  const parkedAt = started.find(item => item.parked && item.subtitle)?.subtitle;
  const headline = places.length ? places.join(" → ") : drives.length ? "" : unlistedKm > 0 ? t`开了 ${km(unlistedKm)} km，没有单次行程` : parkedAt ? t`停在${parkedAt}，没有开车` : t`没有开车`;
  const last = drives[drives.length - 1];
  const story = [
    drives.length > 0 && t`${fmtClock(drives[0].startAt)} 出发，${last.endAt ? t`${localDayKey(last.endAt) === row.first ? "" : t`次日 `}${fmtClock(last.endAt)} 停好` : ""}`,
    drives.length > 0 && t`开车 ${drives.length} 次共 ${fmtDurationFromMin(Math.round(total.driveMinutes))}`,
    ...started.filter(item => item.session).slice(0, 3).map(item => isEstimated(item.session!) ? refillText(item) : `${fmtClock(item.startAt)} ${refillText(item)}`),
  ].filter(Boolean).join(" · ");
  const marks = open ? [] : [...new Set(drives.flatMap(item => tags.get(item.key) ?? []))];
  const charged = total.charges > 0 || total.estimatedKwh > 0;
  const refill = total.swaps && charged ? t`补能` : total.swaps ? t`换电` : charged ? t`充电` : "";
  const sums = [total.km > 0 && `${km(total.km)} km`, refill && total.cost > 0 && `${refill} ${fmtMoney(total.cost, "CNY")}`, t`${cards.length} 项‖时间线`].filter(Boolean).join(" · ");
  return <section id={`day-${row.first}`} className={"tl-day" + (open ? " open" : "")} aria-label={dayLabel(row.first)}>
    <header>
      <button type="button" className="tl-title" aria-expanded={open} onClick={onToggle}>
        <b>{date}</b>
        <strong>{headline}{marks.map(mark => <em key={mark} className="tl-tag">{mark}</em>)}</strong>
        <span>{sums}</span><span className="timeline-chevron" aria-hidden="true" />
      </button>
      {story && <p><span>{story}</span>{dayCurve(row).length > 1 && <button type="button" className="tl-link" aria-expanded={curve} onClick={() => setCurve(!curve)}>{curve ? t`收起电量曲线` : t`看电量曲线`}</button>}</p>}
      <Strip row={row} kind={kind} pointed={pointed?.key ?? null} onPoint={setPointed} onPick={item => {
        if (!cards.includes(item)) return;
        if (!open) onToggle();
        onChoose(item.key);
      }} />
      {curve ? <Curve row={row} kind={kind} pointed={pointed?.key ?? null} />
        : <span className="tl-axis" aria-hidden="true">{HOURS.map(hour => <span key={hour} style={{ left: `${hour / 24 * 100}%` }}>{t`${hour} 点`}</span>)}</span>}
    </header>
    {open && <ul className="timeline-list">{cards.map(item => <Card key={item.key} item={item} tag={tags.get(item.key)} open={chosen === item.key}
      onToggle={() => onChoose(chosen === item.key ? null : item.key)} onPoint={setPointed} />)}</ul>}
  </section>;
}
