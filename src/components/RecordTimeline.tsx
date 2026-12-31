import { useMemo, useState } from "react";
import { clock } from "../../apps/web/access.js";
import { fmtClock, localDayKey, startOfLocalDay } from "../lib/date-utils";
import { fmtTime } from "../lib/vehicle";
import {
  filterTimeline,
  fmtDurationFromMin,
  fmtMoney,
  fmtNumber,
  fmtSocChange,
  groupTimelineByDay,
  isEstimated,
  kindLabel,
  parkedLoss,
  parkedLossPerDay,
  type TimelineFilter,
  type TimelineItem,
  type TimelineKind,
} from "../lib/timeline";

interface Props {
  items: TimelineItem[];
}

/** 几年的记录有上万条，一次只画这么多天 */
const DAYS_SHOWN = 30;
/** 以前的行程缺一些读数 */
const unknown = (value: string) => /^[—→/\s]+$/.test(value);

const KIND_FILTERS: Array<{ id: TimelineFilter; label: string }> = [
  { id: "all", label: "全部" },
  { id: "drive", label: "驾驶" },
  { id: "charge", label: "充电" },
  { id: "swap", label: "换电" },
  { id: "parked", label: "停车" },
];

const KIND_BADGE: Record<TimelineKind, string> = {
  drive: "驶",
  charge: "充",
  swap: "换",
  parked: "停",
};

function dayKeyDaysAgo(days: number): string {
  return localDayKey(startOfLocalDay(clock()) - days * 24 * 60 * 60 * 1000);
}

function detailRows(item: TimelineItem): Array<[string, string]> {
  const rows: Array<[string, string]> = [];
  rows.push(["开始", new Date(item.startAt).toLocaleString("zh-CN")]);
  rows.push(["结束", item.endAt ? new Date(item.endAt).toLocaleString("zh-CN") : item.kind === "parked" ? "进行中" : "未知"]);
  rows.push(["时长", fmtDurationFromMin(item.durationMin)]);
  if (item.kind === "drive" && item.drive) {
    const drive = item.drive;
    rows.push(["里程", fmtNumber(drive.distanceKm, 2, " km")]);
    rows.push(["电量变化", fmtSocChange(drive.startSoc, drive.endSoc)]);
    rows.push(["续航变化", `${fmtNumber(drive.startRangeKm, 0, " km")} → ${fmtNumber(drive.endRangeKm, 0, " km")}`]);
    rows.push(["平均 / 最高速度", `${fmtNumber(drive.avgSpeedKmh, 1, " km/h")} / ${fmtNumber(drive.maxSpeedKmh, 1, " km/h")}`]);
    if (drive.energyKwh != null && drive.distanceKm > 0) {
      rows.push(["能耗", `${fmtNumber(drive.energyKwh, 2, " kWh")}（${fmtNumber((drive.energyKwh / drive.distanceKm) * 100, 1, " kWh/100km")}）`]);
    } else {
      rows.push(["能耗", "—"]);
    }
    rows.push(["车外 / 车内温度", `${fmtNumber(drive.outsideTempAvg, 1, "°")} / ${fmtNumber(drive.insideTempAvg, 1, "°")}`]);
    rows.push(["起点坐标", drive.startLat != null && drive.startLng != null ? `${drive.startLat.toFixed(5)}, ${drive.startLng.toFixed(5)}` : "—"]);
    rows.push(["终点坐标", drive.endLat != null && drive.endLng != null ? `${drive.endLat.toFixed(5)}, ${drive.endLng.toFixed(5)}` : "—"]);
  }
  if (item.parked) {
    const parked = item.parked;
    const loss = parkedLoss(parked);
    const daily = parkedLossPerDay(parked);
    if (parked.place) rows.push(["地点", parked.place]);
    rows.push(["电量变化", fmtSocChange(parked.startSoc, parked.endSoc)]);
    rows.push(["停放掉电", parked.moved ? "期间有未记录的行驶，无法计算" : fmtNumber(loss, 1, "%")]);
    if (daily !== null) rows.push(["平均每天掉电", fmtNumber(daily, 1, "%")]);
    rows.push(["续航变化", `${fmtNumber(parked.startRangeKm, 0, " km")} → ${fmtNumber(parked.endRangeKm, 0, " km")}`]);
    if (parked.guarded !== null) rows.push(["守卫模式", parked.guarded ? "期间开启过" : "未开启"]);
  }
  if (item.session && isEstimated(item.session)) {
    const session = item.session;
    return [["上一段行程结束", new Date(item.startAt).toLocaleString("zh-CN")], ["下一段行程开始", item.endAt ? new Date(item.endAt).toLocaleString("zh-CN") : "未知"],
      ["电量", fmtNumber(session.energyKwh, 1, " kWh")], ["电量变化", fmtSocChange(session.startSoc, session.endSoc)],
      ["地点", session.geofenceName || session.address || "—"], ["费用", fmtMoney(session.cost, session.currency || "CNY")],
      ...(session.notes ? [["备注", session.notes] as [string, string]] : []),
      ["数据来源", "蔚来的行程记录。中间没开车的几次充电算作一次，费用按围栏电价估算"]];
  }
  if (item.session) {
    const session = item.session;
    rows.push(["电量", fmtNumber(session.energyKwh, 2, " kWh")]);
    rows.push(["SOC / 续航", `${fmtSocChange(session.startSoc, session.endSoc)} · ${fmtNumber(session.startRangeKm, 0, " km")} → ${fmtNumber(session.endRangeKm, 0, " km")}`]);
    rows.push(["最大功率", session.maxPowerW != null ? fmtNumber(session.maxPowerW / 1000, 1, " kW") : "—"]);
    rows.push(["费用", fmtMoney(session.cost, session.currency || "CNY")]);
    if (session.geofenceName) rows.push(["地理围栏", session.geofenceName]);
    if (session.stationName) rows.push(["站点", session.stationName]);
    if (session.address) rows.push(["地址", session.address]);
    if (session.orderNo) rows.push(["订单号", session.orderNo]);
    rows.push(["数据来源", session.source || "—"]);
    if (session.notes) rows.push(["备注", session.notes]);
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
    if (item.energyKwh != null) metrics.push(fmtNumber(item.energyKwh, 1, " kWh"));
    if (item.startSoc != null || item.endSoc != null) metrics.push(`SOC ${fmtSocChange(item.startSoc, item.endSoc)}`);
    if (item.maxPowerW != null) metrics.push(fmtNumber(item.maxPowerW / 1000, 1, " kW"));
    if (item.cost != null) metrics.push(fmtMoney(item.cost, item.currency));
    return { subtitle: item.subtitle || fmtDurationFromMin(item.durationMin), metrics };
  }
  const loss = item.parked && parkedLoss(item.parked);
  return {
    subtitle: item.subtitle || (item.endAt ? "车辆停放" : "车辆停放中"),
    metrics: [fmtDurationFromMin(item.durationMin), ...(loss ? [`掉电 ${loss.toFixed(1)}%`] : [])],
  };
}

export function RecordTimeline({ items }: Props) {
  const [kind, setKind] = useState<TimelineFilter>("all");
  const [fromDay, setFromDay] = useState("");
  const [toDay, setToDay] = useState("");
  const [expanded, setExpanded] = useState<string | null>(null);
  const [days, setDays] = useState(DAYS_SHOWN);
  const counts = useMemo(() => {
    const result: Record<TimelineFilter, number> = { all: items.length, drive: 0, charge: 0, swap: 0, parked: 0 };
    for (const item of items) result[item.kind]++;
    return result;
  }, [items]);
  const filtered = useMemo(() => filterTimeline(items, kind, fromDay, toDay), [items, kind, fromDay, toDay]);
  const groups = useMemo(() => groupTimelineByDay(filtered), [filtered]);

  const applyPreset = (days: number) => {
    if (days <= 0) {
      setFromDay("");
      setToDay("");
      return;
    }
    setFromDay(dayKeyDaysAgo(days - 1));
    setToDay(localDayKey());
  };
  const presetActive = (days: number) => {
    if (days <= 0) return !fromDay && !toDay;
    return fromDay === dayKeyDaysAgo(days - 1) && toDay === localDayKey();
  };

  return <div className="record-timeline">
    <section className="timeline-filters" aria-label="筛选记录">
      <div className="timeline-chips" role="group" aria-label="记录类型">
        {KIND_FILTERS.map((filter) => (
          <button
            key={filter.id}
            type="button"
            className={`order-type-chip ${kind === filter.id ? "order-type-chip-active" : ""}`}
            aria-pressed={kind === filter.id}
            onClick={() => { setKind(filter.id); setExpanded(null); }}
          >
            {filter.label} {counts[filter.id]}
          </button>
        ))}
      </div>
      <div className="timeline-filters-row">
        <div className="timeline-chips" role="group" aria-label="日期范围">
          {[["全部", 0], ["今天", 1], ["7 天", 7], ["30 天", 30]].map(([label, days]) => (
            <button
              key={String(label)}
              type="button"
              className={`timeline-preset ${presetActive(Number(days)) ? "active" : ""}`}
              onClick={() => applyPreset(Number(days))}
            >
              {label}
            </button>
          ))}
        </div>
        <label className="timeline-date-field">
          <span>从</span>
          <input type="date" value={fromDay} max={toDay || undefined} onChange={(event) => setFromDay(event.target.value)} />
        </label>
        <label className="timeline-date-field">
          <span>到</span>
          <input type="date" value={toDay} min={fromDay || undefined} onChange={(event) => setToDay(event.target.value)} />
        </label>
      </div>
    </section>

    {items.length === 0 && <p className="empty-state">还没有记录。车辆行驶、充电或换电后，这里会按时间显示。</p>}
    {items.length > 0 && filtered.length === 0 && <p className="empty-state">没有符合当前筛选条件的记录。</p>}
    {groups.slice(0, days).map((group) => (
      <section key={group.day} className="timeline-day" aria-label={group.label}>
        <header className="timeline-day-head">
          <h2>{group.label}</h2>
          <span>{group.items.length} 项</span>
        </header>
        <ul className="timeline-list">
          {group.items.map((item) => {
            const open = expanded === item.key;
            const summary = itemSummary(item);
            return <li key={item.key} className={`timeline-item timeline-${item.kind} ${open ? "open" : ""}`}>
              <button
                type="button"
                className="timeline-row"
                aria-expanded={open}
                onClick={() => setExpanded(open ? null : item.key)}
              >
                <span className="timeline-badge" aria-hidden="true">{KIND_BADGE[item.kind]}</span>
                <span className="timeline-row-main">
                  <span className="timeline-row-top">
                    <strong>{kindLabel(item.kind)}</strong>
                    <span className="timeline-time">
                      {fmtClock(item.startAt)}
                      {item.endAt ? `–${localDayKey(item.endAt) === group.day ? fmtClock(item.endAt) : fmtTime(item.endAt)}` : item.kind === "parked" ? " · 进行中" : ""}
                    </span>
                  </span>
                  {summary.subtitle && <span className="timeline-row-sub">{summary.subtitle}</span>}
                  {summary.metrics.length > 0 && <span className="timeline-metrics">
                    {summary.metrics.map((metric) => <span key={metric}>{metric}</span>)}
                  </span>}
                </span>
                <span className="timeline-chevron" aria-hidden="true" />
              </button>
              {open && <div className="timeline-detail">
                <dl>
                  {detailRows(item).filter(([, value]) => !item.drive?.fromNio && !item.id.startsWith("nio-") || !unknown(value)).map(([label, value]) => (
                    <div key={label} className="timeline-detail-row">
                      <dt>{label}</dt>
                      <dd>{value}</dd>
                    </div>
                  ))}
                </dl>
              </div>}
            </li>;
          })}
        </ul>
      </section>
    ))}
    {groups.length > days && <button type="button" className="timeline-preset timeline-more" onClick={() => setDays(days + DAYS_SHOWN)}>
      显示更早的，还有 {groups.length - days} 天</button>}
  </div>;
}
