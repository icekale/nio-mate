import { useEffect, useMemo, useState } from "react";
import { clock, lookingBack } from "../../apps/web/access.js";
import { localDayKey } from "../lib/date-utils";
import { shiftDay, spanBuckets, type Span } from "../lib/statistics";
import { fmtDurationFromMin, kindLabel, type TimelineData, type TimelineFilter, type TimelineKind } from "../lib/timeline";
import { dayRows, driveTags, itemsByDay, itemsWithin, totalsOf, unlistedWithin, type Totals } from "../lib/timeline-days";
import { lastDays } from "../lib/usage";
import { ColumnChart, type Series } from "./ColumnChart";
import { ImportCard } from "./ImportCard";
import { TimelineDay } from "./TimelineDay";

/** 几年的记录有上千天，一次只画这么多行 */
const ROWS_SHOWN = 31;
const KINDS: TimelineKind[] = ["drive", "charge", "swap", "parked"];
const RANGES: Array<[string, string]> = [["1", "今天"], ["7", "近 7 天"], ["30", "近 30 天"], ["", "全部"], ["custom", "自选日期"]];
const UNITS = { day: "每天", month: "每月", year: "每年" };

const number = (value: number, digits = 0) => value.toLocaleString("zh-CN", { maximumFractionDigits: digits });
const times = (value: number) => `${number(value)} 次`;
const dayName = (day: string) => `${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;

/** 柱状图跟着选中的类型换内容 */
const CHARTS: Record<TimelineFilter, { title: string; name: string; tone: Series["tone"]; value: (total: Totals) => number; format: (value: number) => string }> = {
  all: { title: "行驶里程（km）", name: "里程", tone: "drive", value: total => total.km, format: value => `${number(value)} km` },
  drive: { title: "行驶里程（km）", name: "里程", tone: "drive", value: total => total.km, format: value => `${number(value)} km` },
  charge: { title: "充电次数", name: "充电", tone: "charge", value: total => total.charges, format: times },
  swap: { title: "换电次数", name: "换电", tone: "swap", value: total => total.swaps, format: times },
  parked: { title: "停放掉电合计（%）", name: "掉电", tone: "parking", value: total => total.loss, format: value => `${number(value, 1)}%` },
};

const refillText = (total: Totals) => [total.swaps && `换电 ${times(total.swaps)}`, total.charges && `充电 ${times(total.charges)}`, total.estimatedKwh && `推算充了约 ${number(total.estimatedKwh)} kWh`].filter(Boolean).join(" · ");

/** 早于第一段行程的日子只有里程 */
const unlistedText = (total: Totals) => !total.unlistedKm ? "" : total.drives ? `另有 ${number(total.unlistedKm)} km 只有每天的里程` : "只有每天的里程";

export function RecordTimeline({ items, unlistedKm }: TimelineData) {
  // 看老伙伴时停在它最后一条记录那天
  const today = localDayKey(clock());
  const past = lookingBack();
  const [kind, setKind] = useState<TimelineFilter>("all");
  const [picked, setPicked] = useState<string | null>(null);
  const [dates, setDates] = useState<Span>(() => lastDays(30, today));
  // 正在输入的日期可能还不完整，这时仍按上一次完整的算
  const [custom, setCustom] = useState(dates);
  /** 是否列出每条记录；单独收起或展开的几天记在 toggled */
  const [listed, setListed] = useState(true);
  const [toggled, setToggled] = useState<Map<string, boolean>>(new Map());
  const [chosen, setChosen] = useState<string | null>(null);
  const [shown, setShown] = useState(ROWS_SHOWN);
  const [target, setTarget] = useState<string | null>(null);

  const oldest = [...unlistedKm.keys(), items.length ? localDayKey(items[items.length - 1].startAt) : today].reduce((a, b) => a < b ? a : b);
  // 最近 30 天没有记录时直接看全部
  const range = picked ?? (items.length && localDayKey(items[0].startAt) >= lastDays(30, today).first ? "30" : "");
  const span = useMemo<Span>(() => range === "custom" ? custom : range ? lastDays(Number(range), today) : { first: oldest, last: today }, [range, custom, today, oldest]);
  const days = useMemo(() => itemsByDay(items), [items]);
  const within = useMemo(() => itemsWithin(days, span), [days, span]);
  const counts = useMemo(() => {
    const result: Record<TimelineFilter, number> = { all: within.length, drive: 0, charge: 0, swap: 0, parked: 0 };
    for (const item of within) result[item.kind]++;
    return result;
  }, [within]);
  const rows = useMemo(() => dayRows(items, span).filter(row => kind === "all"
    || !row.stay && row.stretches.some(({ item, start }) => item.kind === kind && start >= row.from)), [items, span, kind]);
  const { by, spans } = useMemo(() => spanBuckets(span), [span]);
  const buckets = useMemo(() => spans.map(bucket => totalsOf(itemsWithin(days, bucket), unlistedWithin(unlistedKm, bucket))), [days, unlistedKm, spans]);
  const tags = useMemo(() => driveTags(within), [within]);
  const total = useMemo(() => totalsOf(within, unlistedWithin(unlistedKm, span)), [within, unlistedKm, span]);
  // 前面同样长的一段，那时已经有记录才比
  const before = useMemo(() => {
    const count = Number(range);
    if (!(count > 1) || oldest > shiftDay(span.first, -count)) return null;
    const past = { first: shiftDay(span.first, -count), last: shiftDay(span.first, -1) };
    return totalsOf(itemsWithin(days, past), unlistedWithin(unlistedKm, past));
  }, [days, unlistedKm, range, span, oldest]);
  const firstDrive = useMemo(() => items.filter(item => item.kind === "drive").pop(), [items]);

  useEffect(() => {
    if (!target) return;
    document.getElementById(`day-${target}`)?.scrollIntoView({ block: "start", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
    setTarget(null);
  }, [target]);

  const view = (next: string) => { setPicked(next); setShown(ROWS_SHOWN); setToggled(new Map()); setChosen(null); };
  const setDate = (side: keyof Span, value: string) => {
    const next = { ...dates, [side]: value };
    setDates(next);
    if (next.first && next.first <= next.last && next.last <= today) setCustom(next);
  };
  const isOpen = (day: string) => toggled.get(day) ?? listed;
  const pick = (index: number) => {
    const bucket = spans[index];
    if (by !== "day") {
      const next = { first: bucket.first, last: bucket.last };
      setDates(next);
      setCustom(next);
      view("custom");
      return;
    }
    const at = rows.findIndex(row => row.first <= bucket.first && row.last >= bucket.first);
    if (at < 0) return;
    setShown(Math.max(shown, at + 1));
    setToggled(new Map(toggled).set(rows[at].first, true));
    setTarget(rows[at].first);
  };

  if (!items.length && !unlistedKm.size) return <p className="empty-state">还没有记录。车辆行驶、充电或换电后，这里会按时间显示。</p>;
  const chart = CHARTS[kind];
  const values = buckets.map(chart.value);
  const visible = rows.slice(0, shown);
  const refills = total.swaps + total.charges;
  const refilled = refills > 0 || total.estimatedKwh > 0;
  const change = (now: number, then: number | undefined, text: (value: number) => string) => {
    if (then === undefined) return "";
    const by = Math.round(now) - Math.round(then);
    return `，${by ? `比前 ${range} 天${by > 0 ? "多" : "少"} ${text(Math.abs(by))}` : `和前 ${range} 天一样`}`;
  };
  const tiles = [
    { label: "行驶", value: `${number(total.km)} km`, note: (total.unlistedKm ? [total.drives && `${times(total.drives)}行程`, unlistedText(total)].filter(Boolean).join("，") : total.drives ? times(total.drives) : "没有行程") + change(total.km, before?.km, value => `${number(value)} km`) },
    { label: "开车时间", value: total.unlistedKm && !total.drives ? "—" : total.driveMinutes < 600 ? fmtDurationFromMin(Math.round(total.driveMinutes)) : `${number(total.driveMinutes / 60)} 小时`, note: total.drives ? `平均每次 ${fmtDurationFromMin(Math.round(total.driveMinutes / total.drives))}${total.unlistedKm ? "，只算有单次行程的" : ""}` : total.unlistedKm ? "只有每天的里程，不知道时间" : "没有行程" },
    { label: "补能", value: times(refills), note: refillText(total) || "没有补能" },
    { label: "补能花费", value: refilled && total.unpriced > 0 && !total.cost ? "—" : `¥${number(total.cost)}`,
      note: total.unpriced ? "有些补能没有花费记录" : (refilled && total.estimatedKwh ? "含推算的充电" : refills ? `平均每次 ¥${number(total.cost / refills)}` : "没有补能") + (before?.unpriced || total.unpriced ? "" : change(total.cost, before?.cost, value => `¥${number(value)}`)) },
  ];
  return <div className="statistics record-timeline">
    <div className="timeline-filters-row" role="group" aria-label="日期范围">
      {RANGES.map(([value, label]) => <button key={value} type="button" aria-pressed={range === value}
        className={"timeline-preset" + (range === value ? " active" : "")} onClick={() => view(value)}>{!past ? label : value === "1" ? "最后一天" : label.replace("近", "最后")}</button>)}
      {range === "custom" && <>
        <label className="timeline-date-field"><span>从</span>
          <input type="date" value={dates.first} max={dates.last || today} onChange={event => setDate("first", event.target.value)} /></label>
        <label className="timeline-date-field"><span>到</span>
          <input type="date" value={dates.last} min={dates.first || undefined} max={today} onChange={event => setDate("last", event.target.value)} /></label>
      </>}
    </div>
    <div className="stat-notes">
      <ImportCard brief />
      {total.unlistedKm > 0 && <p className="stat-note">{firstDrive && `${dayName(localDayKey(firstDrive.startAt))}以前只有每天的里程。`}蔚来只提供约三年内的单次行程，更早的没有时间、路线和电量，也不知道充过几次电。</p>}
    </div>
    <dl className="stat-tiles">{tiles.map(tile => <div key={tile.label}><dt>{tile.label}</dt><dd>{tile.value}</dd><dd className="stat-note">{tile.note}</dd></div>)}</dl>
    <div className="timeline-chips" role="group" aria-label="记录类型">
      {(["all", ...KINDS] as TimelineFilter[]).map(value => <button key={value} type="button" aria-pressed={kind === value}
        className={"timeline-preset" + (kind === value ? " active" : "")} onClick={() => { setKind(value); view(range); }}>
        {value !== "all" && <i className={`tl-key tl-${value}`} aria-hidden="true" />}{value === "all" ? "全部" : kindLabel(value)} {counts[value]}</button>)}
    </div>
    {spans.length > 1 && values.some(value => value > 0) && <ColumnChart title={`${UNITS[by]}${chart.title}`} labels={spans.map(row => row.label)} ticks={spans.map(row => row.tick)}
      series={[{ name: chart.name, tone: chart.tone, values }]} format={chart.format} detail={i => [(kind === "all" || kind === "drive") && unlistedText(buckets[i]), refillText(buckets[i])].filter(Boolean).join(" · ")}
      onPick={rows.length || by !== "day" ? pick : undefined}>
      {(rows.length > 0 || by !== "day") && <p className="stat-note">{by === "day" ? `点一根柱子，跳到那一天${total.unlistedKm ? "；只有里程的日子不在下面列出" : ""}` : by === "month" ? "点一根柱子，看那个月的每一天" : "点一根柱子，看那一年的每个月"}</p>}
    </ColumnChart>}
    {!rows.length && <p className="empty-state">{total.unlistedKm > 0 && (kind === "all" || kind === "drive") ? "这段时间只有每天的里程，没有单次行程。" : `这段时间没有${kind === "all" ? "" : kindLabel(kind)}记录。`}</p>}
    {visible.length > 0 && <div className="tl-legend"><h2>每天的记录</h2>
      <ul className="stat-legend">{KINDS.map(value => <li key={value}><i className={`tl-key tl-${value}${value === "parked" ? " line" : ""}`} />{kindLabel(value)}</li>)}</ul>
      <button type="button" className="timeline-preset" aria-pressed={!listed} onClick={() => { setListed(!listed); setToggled(new Map()); setChosen(null); }}>{listed ? "只看每天的汇总" : "列出每条记录"}</button></div>}
    {visible.map(row => <TimelineDay key={row.last} row={row} kind={kind} today={today} tags={tags} unlistedKm={unlistedKm.get(row.first)} open={isOpen(row.first)} chosen={chosen}
      onToggle={() => setToggled(new Map(toggled).set(row.first, !isOpen(row.first)))} onChoose={setChosen} />)}
    {rows.length > shown && <button type="button" className="timeline-preset timeline-more" onClick={() => setShown(shown + ROWS_SHOWN)}>显示更早的</button>}
  </div>;
}
