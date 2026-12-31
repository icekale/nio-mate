import { useEffect, useRef, useState, type MouseEvent } from "react";
import { clock, lookingBack } from "../../apps/web/access.js";
import { fmtClock, localDayKey } from "../lib/date-utils";
import { shiftDay } from "../lib/statistics";
import {
  driveRoute, fmtDurationFromMin, fmtMoney, fmtNumber, fmtSocChange, isEstimated, kindLabel, minutesBetween, parkedLoss, parkedLossPerDay,
  type TimelineFilter, type TimelineItem, type TimelineKind,
} from "../lib/timeline";
import { dayCurve, dayPlaces, per100, placeOf, socTicks, standing, totalsOf, type DayRow } from "../lib/timeline-days";
import { fmtTime } from "../lib/vehicle";
import { HistoryChart } from "./HistoryChart";

const HOURS = [0, 6, 12, 18, 24];
const SOURCES: Record<string, string> = { positions: "本应用记录的车况", swap_order: "换电订单", merged: "车况和换电订单" };
const ICONS: Record<TimelineKind, string> = {
  drive: "m12 4 7 16-7-4-7 4 7-16Z",
  charge: "M13 3 6 13h5l-1 8 7-10h-5l1-8Z",
  swap: "M4 9h13l-3.5-3.5M20 15H7l3.5 3.5",
  parked: "M9 19V5h4.5a4 4 0 0 1 0 8H9",
};

export const weekday = (day: string) => {
  const [y, m, d] = day.split("-").map(Number);
  return new Date(y, m - 1, d).toLocaleDateString("zh-CN", { weekday: "short" });
};

/** 有些记录缺一些读数，缺的不列 */
const unknown = (value: string) => /^[—→/\s]+$/.test(value);
const km = (value: number) => value.toLocaleString("zh-CN", { maximumFractionDigits: value < 100 ? 1 : 0 });

export function KindIcon({ kind }: { kind: TimelineKind }) {
  return <svg viewBox="0 0 24 24" aria-hidden="true"><path d={ICONS[kind]} /></svg>;
}

function timeText({ startAt, endAt, kind }: TimelineItem): string {
  const start = fmtClock(startAt);
  if (!endAt) return kind === "parked" ? `${start} 起` : start;
  const [from, to] = [localDayKey(startAt), localDayKey(endAt)];
  return `${start}–${from === to ? "" : to === shiftDay(from, 1) ? "次日 " : ""}${from === to || to === shiftDay(from, 1) ? fmtClock(endAt) : fmtTime(endAt)}`;
}

/** 在哪里补能 */
function refillText(item: TimelineItem): string {
  const { session } = item;
  if (!session) return "";
  const estimated = isEstimated(session);
  const place = estimated ? session.stationName || session.geofenceName || session.address : item.subtitle;
  return `${place ? `在${place}` : ""}${estimated ? "充过电（推算）" : kindLabel(item.kind)}`;
}

/** 一条记录的标题、说明和主要数值 */
function summary(item: TimelineItem): { title: string; note: string; value: string } {
  const join = (...parts: Array<string | false | null | undefined>) => parts.filter(Boolean).join(" · ");
  if (item.drive) {
    const used = per100(item);
    return { title: driveRoute(item.drive) ?? "驾驶", value: item.drive.distanceKm > 0 ? `${km(item.drive.distanceKm)} km` : "",
      note: join("驾驶", fmtDurationFromMin(item.durationMin), used !== null && `${used.toFixed(1)} kWh/100km`) };
  }
  if (item.session) {
    const { session } = item;
    const estimated = isEstimated(session);
    const energy = item.energyKwh !== null && fmtNumber(item.energyKwh, 1, " kWh");
    return { title: refillText(item), value: item.cost !== null ? fmtMoney(item.cost, item.currency) : energy || "",
      note: join(!estimated && item.durationMin !== null && fmtDurationFromMin(item.durationMin),
        item.cost !== null && energy && `充入 ${energy}`, item.maxPowerW !== null && `最高 ${fmtNumber(item.maxPowerW / 1000, 1, " kW")}`) };
  }
  const loss = item.parked && parkedLoss(item.parked);
  return { title: item.subtitle ? `停在${item.subtitle}` : "停车", value: loss ? `掉电 ${loss.toFixed(1)}%` : "",
    note: item.endAt ? fmtDurationFromMin(item.durationMin) : `到现在 ${fmtDurationFromMin(minutesBetween(item.startAt, clock()))}` };
}

function detailRows(item: TimelineItem): Array<[string, string]> {
  const time = (at: number | null) => at ? new Date(at).toLocaleString("zh-CN") : "未知";
  const { drive, parked, session } = item;
  const known = (rows: Array<[string, string]>) => rows.filter(([, value]) => !unknown(value));
  if (session && isEstimated(session)) return known([
    ["上一段行程结束", time(item.startAt)], ["下一段行程开始", time(item.endAt)],
    ["电量", fmtNumber(session.energyKwh, 1, " kWh")], ["电量变化", fmtSocChange(session.startSoc, session.endSoc)],
    ["地点", session.geofenceName || session.address || "—"], ["费用", fmtMoney(session.cost, session.currency || "CNY")],
    ...(session.notes ? [["备注", session.notes] as [string, string]] : []),
    ["数据来源", "蔚来的行程记录。中间没开车的几次充电算作一次，费用按围栏电价估算"],
  ]);
  const rows: Array<[string, string]> = [
    ["开始", time(item.startAt)], ["结束", item.endAt || item.kind !== "parked" ? time(item.endAt) : "进行中"], ["时长", fmtDurationFromMin(item.durationMin)],
    ["电量变化", fmtSocChange(item.startSoc, item.endSoc)],
    ["续航变化", `${fmtNumber(item.startRangeKm, 0, " km")} → ${fmtNumber(item.endRangeKm, 0, " km")}`],
  ];
  if (drive) {
    const used = per100(item);
    const spot = (lat: number | null, lng: number | null) => lat != null && lng != null ? `${lat.toFixed(5)}, ${lng.toFixed(5)}` : "—";
    rows.push(["里程", fmtNumber(drive.distanceKm, 2, " km")],
      ["平均 / 最高速度", `${fmtNumber(drive.avgSpeedKmh, 1, " km/h")} / ${fmtNumber(drive.maxSpeedKmh, 1, " km/h")}`],
      ["用电", used === null ? "—" : `${fmtNumber(drive.energyKwh, 2, " kWh")}（每百公里 ${used.toFixed(1)} kWh）`],
      ["车外 / 车内温度", `${fmtNumber(drive.outsideTempAvg, 1, "°")} / ${fmtNumber(drive.insideTempAvg, 1, "°")}`],
      ["起点坐标", spot(drive.startLat, drive.startLng)], ["终点坐标", spot(drive.endLat, drive.endLng)]);
  }
  if (parked) {
    const daily = parkedLossPerDay(parked);
    if (parked.place) rows.push(["地点", parked.place]);
    rows.push(["停放掉电", parked.moved ? "期间有未记录的行驶，无法计算" : fmtNumber(parkedLoss(parked), 1, "%")]);
    if (daily !== null) rows.push(["平均每天掉电", fmtNumber(daily, 1, "%")]);
    if (parked.guarded !== null) rows.push(["守卫模式", parked.guarded ? "期间开启过" : "未开启"]);
  }
  if (session) {
    rows.push(["充入电量", fmtNumber(session.energyKwh, 2, " kWh")], ["最大功率", session.maxPowerW != null ? fmtNumber(session.maxPowerW / 1000, 1, " kW") : "—"],
      ["费用", fmtMoney(session.cost, session.currency || "CNY")]);
    for (const [label, value] of [["地理围栏", session.geofenceName], ["站点", session.stationName], ["地址", session.address === session.stationName ? null : session.address], ["订单号", session.orderNo],
      ["数据来源", SOURCES[session.source] ?? session.source], ["备注", session.notes]] as const) if (value) rows.push([label, value]);
  }
  return known(rows);
}

/** 电量条：深色是这一次用掉或充入的部分 */
function Battery({ item }: { item: TimelineItem }) {
  const { startSoc, endSoc } = item;
  if (startSoc === null || endSoc === null) return <span className="tl-battery" />;
  const [low, high] = [Math.min(startSoc, endSoc), Math.max(startSoc, endSoc)];
  return <span className="tl-battery"><i aria-hidden="true"><b style={{ width: `${low}%` }} /><b className="moved" style={{ width: `${high - low}%` }} /></i>
    <small>电量 {fmtSocChange(startSoc, endSoc)}</small></span>;
}

function Blocks({ row, kind, pointed }: { row: DayRow; kind: TimelineFilter; pointed: string | null }) {
  return <>{row.stretches.map(stretch => {
    const { item } = stretch;
    const { left, width } = placeOf(stretch, row);
    const faded = pointed ? pointed !== item.key : kind !== "all" && item.kind !== kind;
    return <i key={item.key} className={`tl-block tl-${item.kind}${standing(item) ? " standing" : ""}${faded ? " faded" : ""}`} style={{ left: `${left}%`, width: `${width}%` }} />;
  })}</>;
}

export function HourAxis() {
  return <span className="tl-axis" aria-hidden="true">{HOURS.map(hour => <span key={hour} style={{ left: `${hour / 24 * 100}%` }}>{hour}</span>)}</span>;
}

/** 24 小时的一条，指到哪里就说明那时在做什么 */
function Strip({ row, kind, pointed, onPoint, onPick }: {
  row: DayRow; kind: TimelineFilter; pointed: string | null; onPoint: (item: TimelineItem | null) => void;
  /** 点到开车或补能时，返回 true 表示已经处理 */
  onPick: (item: TimelineItem) => boolean;
}) {
  const [tip, setTip] = useState<{ item: TimelineItem; left: number } | null>(null);
  const show = (next: typeof tip) => { setTip(next); onPoint(next && !standing(next.item) ? next.item : null); };
  const find = (event: MouseEvent<HTMLSpanElement>) => {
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
  const follow = (event: MouseEvent<HTMLSpanElement>) => show(find(event));
  const text = tip && summary(tip.item);
  return <span className="tl-strip" onPointerMove={follow} onPointerDown={follow} onPointerLeave={() => show(null)}
    onClick={event => { const hit = find(event); if (hit && !standing(hit.item) && onPick(hit.item)) event.stopPropagation(); }}>
    <Blocks row={row} kind={kind} pointed={pointed} />
    {tip && text && <span className={"tl-tip" + (tip.left > 55 ? " left" : "")} style={{ left: `${tip.left}%` }}>
      <strong>{text.title}</strong><span>{timeText(tip.item)}</span><span>{[text.note, text.value].filter(Boolean).join(" · ")}</span></span>}
  </span>;
}

function Curve({ row, kind, pointed }: { row: DayRow; kind: TimelineFilter; pointed: string | null }) {
  const points = dayCurve(row);
  if (points.length < 2) return null;
  const names = { start: "开始", end: "结束", cut: "" };
  return <div className="tl-curve"><h3>当天的电量</h3><div className="tl-bands" aria-hidden="true"><Blocks row={row} kind={kind} pointed={pointed} /></div>
    <HistoryChart title="当天的电量" from={row.from} to={row.to} silence={row.to - row.from} unit="%" ticks={socTicks(points)}
      marks={HOURS.map(hour => ({ at: row.from + hour / 24 * (row.to - row.from), label: `${hour}:00` }))} series={[{ key: "soc", name: "电量", color: "var(--text-2)" }]} detail={point => `${fmtNumber(point.soc, 1)}%`}
      points={points.map(({ at, item, edge, soc }) => ({ at, soc, label: `${at === row.to ? "24:00" : fmtClock(at)} ${edge === "cut" ? kindLabel(item.kind) + "中，估算" : kindLabel(item.kind) + names[edge]}` }))} />
  </div>;
}

function Event({ item, tag, open, onToggle, onPoint }: { item: TimelineItem; tag?: string; open: boolean; onToggle: () => void; onPoint: (item: TimelineItem | null) => void }) {
  const ref = useRef<HTMLLIElement>(null);
  // 从色条上点开的可能在屏幕外
  useEffect(() => { if (open) ref.current?.scrollIntoView({ block: "nearest" }); }, [open]);
  const { title, note, value } = summary(item);
  return <li ref={ref} className={`tl-event tl-${item.kind}${open ? " open" : ""}`} onPointerEnter={() => onPoint(item)} onPointerLeave={() => onPoint(null)}>
    <button type="button" aria-expanded={open} onClick={onToggle}>
      <time>{timeText(item)}</time>
      <span className="tl-node"><KindIcon kind={item.kind} /></span>
      <span className="tl-what"><strong>{title}{tag && <em>{tag}</em>}</strong><small>{note}</small></span>
      <Battery item={item} />
      <b className="tl-value">{value}</b>
      <span className="timeline-chevron" aria-hidden="true" />
    </button>
    {open && <div className="timeline-detail"><dl>{detailRows(item).map(([label, text]) =>
      <div key={label} className="timeline-detail-row"><dt>{label}</dt><dd>{text}</dd></div>)}</dl></div>}
  </li>;
}

const shortDay = (day: string) => `${Number(day.slice(5, 7))}/${Number(day.slice(8))}`;

export function TimelineDay({ row, kind, most, today, tags, open, chosen, onToggle, onChoose }: {
  row: DayRow; kind: TimelineFilter;
  /** 里程最多的一天，里程条按它画 */
  most: number;
  today: string; tags: Map<string, string>; open: boolean; chosen: string | null; onToggle: () => void; onChoose: (key: string | null) => void;
}) {
  const [pointed, setPointed] = useState<TimelineItem | null>(null);
  if (row.stay) {
    const { item, start, end } = row.stay;
    const days = Math.round((Date.parse(row.last) - Date.parse(row.first)) / 86_400_000) + 1;
    const loss = item.parked && parkedLoss(item.parked);
    return <li id={`day-${row.first}`} className="tl-day tl-idle">
      <span className="tl-date"><b>{days > 1 ? `${shortDay(row.first)}–${row.first.slice(0, 7) === row.last.slice(0, 7) ? Number(row.last.slice(8)) : shortDay(row.last)}` : Number(row.first.slice(8))}</b>
        <small>{days > 1 ? `${days} 天` : row.last === today && !lookingBack() ? "今天" : weekday(row.first)}</small></span>
      <span className="tl-rest"><span>{item.parked && item.subtitle ? `停在${item.subtitle}，` : ""}{item.parked?.moved ? "期间有没记录到的行驶" : row.first === today && !lookingBack() ? "今天还没有开车" : "没有开车"}</span></span>
      <span className="tl-sum"><small>这次共停 {fmtDurationFromMin(minutesBetween(start, end))}{loss ? `，掉电 ${loss.toFixed(1)}%` : ""}{item.session ? "，期间充过电（推算）" : ""}</small></span>
    </li>;
  }
  const started = row.stretches.filter(({ start }) => start >= row.from).map(({ item }) => item);
  const all = started.length ? started : row.stretches.map(({ item }) => item);
  const events = kind === "all" ? all : all.filter(item => item.kind === kind);
  const total = totalsOf(started);
  const drives = started.filter(item => item.kind === "drive");
  const measured = drives.filter(item => per100(item) !== null);
  const used = measured.reduce((sum, item) => sum + item.energyKwh!, 0) / measured.reduce((sum, item) => sum + item.distanceKm!, 0) * 100;
  const refills = [total.swaps && `换电 ${total.swaps} 次`, total.charges && `充电 ${total.charges} 次`].filter(Boolean).join("，");
  const name = lookingBack() ? weekday(row.first) : row.first === today ? "今天" : row.first === shiftDay(today, -1) ? "昨天" : weekday(row.first);
  const places = dayPlaces(started);
  const parkedAt = started.find(item => item.parked && item.subtitle)?.subtitle;
  const headline = places.length ? places.join(" → ") : drives.length ? `开车 ${drives.length} 次` : parkedAt ? `停在${parkedAt}，没有开车` : "没有开车";
  const last = drives[drives.length - 1];
  const story = [
    drives.length > 0 && `${fmtClock(drives[0].startAt)} 出发，${last.endAt ? `${localDayKey(last.endAt) === row.first ? "" : "次日 "}${fmtClock(last.endAt)} 停好` : ""}`,
    drives.length > 0 && `开车 ${drives.length} 次共 ${fmtDurationFromMin(Math.round(total.driveMinutes))}`,
    ...started.filter(item => item.session).slice(0, 3).map(item => isEstimated(item.session!) ? refillText(item) : `${fmtClock(item.startAt)} ${refillText(item)}`),
  ].filter(Boolean).join(" · ");
  const marks = [...new Set(drives.flatMap(item => tags.get(item.key) ?? []))];
  const refillWord = total.swaps && total.charges ? "补能" : total.swaps ? "换电" : total.charges ? "充电" : "";
  const facts: Array<[string, string]> = [
    ...(total.drives ? [["行驶", `${total.drives} 次，${fmtDurationFromMin(total.driveMinutes)}`] as [string, string]] : []),
    ...(measured.length ? [["每百公里", `${used.toFixed(1)} kWh`] as [string, string]] : []),
    ...(total.loss ? [["停放掉电", `${total.loss.toFixed(1)}%`] as [string, string]] : []),
    ...(refills ? [["补能", refills] as [string, string]] : []),
  ];
  return <li id={`day-${row.first}`} className={"tl-day" + (open ? " open" : "")}>
    <button type="button" className="tl-head" aria-expanded={open}
      aria-label={`${Number(row.first.slice(5, 7))} 月 ${Number(row.first.slice(8))} 日${name}，${total.drives ? `行驶 ${km(total.km)} km` : "没有行程"}${refills ? `，${refills}` : ""}`}
      onClick={onToggle}>
      <span className={"tl-date" + (/[六日]/.test(weekday(row.first)) ? " weekend" : "")}><b>{Number(row.first.slice(8))}</b><small>{name}</small></span>
      <span className="tl-say"><strong>{headline}{marks.map(mark => <em key={mark}>{mark}</em>)}</strong>{story && <small>{story}</small>}</span>
      <Strip row={row} kind={kind} pointed={pointed?.key ?? null} onPoint={setPointed} onPick={item => {
        if (!events.includes(item) || open && chosen === item.key) return false;
        onChoose(item.key);
        if (!open) onToggle();
        return true;
      }} />
      <span className="tl-sum">
        <span className="tl-km">{total.km > 0 ? <><b>{km(total.km)}</b> km</> : <small>没有行程</small>}<i aria-hidden="true"><b style={{ width: `${most ? total.km / most * 100 : 0}%` }} /></i></span>
        <span className={"tl-refill " + (total.swaps ? "tl-swap" : "tl-charge")}>{refillWord && <><b>{refillWord}</b> {total.cost > 0 ? fmtMoney(total.cost, "CNY") : ""}</>}</span>
      </span>
      <span className="timeline-chevron" aria-hidden="true" />
    </button>
    {open && <div className="tl-body">
      <Curve row={row} kind={kind} pointed={pointed?.key ?? null} />
      {facts.length > 0 && <dl className="tl-facts">{facts.map(([label, text]) => <div key={label}><dt>{label}</dt><dd>{text}</dd></div>)}</dl>}
      <ol className="tl-events">{events.map(item => <Event key={item.key} item={item} tag={tags.get(item.key)} open={chosen === item.key}
        onToggle={() => onChoose(chosen === item.key ? null : item.key)} onPoint={setPointed} />)}</ol>
    </div>}
  </li>;
}
