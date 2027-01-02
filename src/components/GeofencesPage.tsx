import { locale, t } from "../../apps/web/i18n.js";
import { useEffect, useMemo, useRef, useState } from "react";
import { clock } from "../../apps/web/access.js";
import { labelOf } from "../../apps/web/nav.js";
import { ask } from "../lib/ask";
import { getJson } from "../lib/battery";
import { knowsPrice, nearFences, parkingMonths, priceText, yuan, type Geofence, type ParkingRow, type ParkingSummary } from "../lib/geofences";
import { localFetch, workspaceKey } from "../lib/local-api";
import { fmtDurationFromMin } from "../lib/timeline";
import { GeofenceEditor } from "./GeofenceEditor";
import { GeofenceMap, type FenceAim } from "./GeofenceMap";
import { LoadNote, useLoaded } from "./SimpleCharts";

async function load() {
  const fences = await getJson<Geofence[]>("/api/geofences", "geofences");
  // 停车要把全部车况读一遍，没有停车规则就不问
  const parking = fences.some(fence => fence.parking) ? await getJson<ParkingSummary>("/api/parking", "parking") : null;
  return { fences, parking };
}

const hour = { hour: "2-digit", minute: "2-digit", hourCycle: "h23" } as const;
const dayOf = (at: number) => new Date(at).toLocaleDateString(locale, { month: "numeric", day: "numeric" });
const timeOf = (at: number) => `${dayOf(at)} ${new Date(at).toLocaleTimeString(locale, hour)}`;

function ParkingLine({ row }: { row: ParkingRow }) {
  const facts = "stays" in row ? { when: t`月租，停了 ${row.stays} 次`, long: t`共 ${fmtDurationFromMin(Math.round(row.minutes))}` } : {
    when: row.stay.endAt === null ? t`${timeOf(row.stay.startAt)} 起，停放中`
      : `${timeOf(row.stay.startAt)}–${dayOf(row.stay.endAt) === dayOf(row.stay.startAt) ? new Date(row.stay.endAt).toLocaleTimeString(locale, hour) : timeOf(row.stay.endAt)}`,
    long: (row.stay.approximate ? t`约 ` : "") + fmtDurationFromMin(row.minutes),
  };
  return <li><b>{row.name}</b><span className="when">{facts.when}</span><span className="long">{facts.long}</span><span className="cost">{row.cost > 0 ? yuan(row.cost) : t`免费`}</span></li>;
}

function Parking({ parking, fences }: { parking: ParkingSummary; fences: Geofence[] }) {
  const months = useMemo(() => parkingMonths(parking, fences, clock()), [parking, fences]);
  /** 点开或收起过的月份；没有点过时只打开最近一个月 */
  const [toggled, setToggled] = useState<ReadonlyMap<string, boolean>>(new Map());
  return <section className="stat-chart">
    <h2>{t`停车费用`}</h2>
    <p className="stat-note">{t`按两段行驶之间的停留估算，修改规则后全部重算。标注“约”的，是没有采到前后行驶，实际可能更长。`}</p>
    {!months.length && <p className="empty-state">{t`还没有落在这些围栏内的停车`}</p>}
    <ul className="fence-months">{months.map(({ month, cost, rows }, i) => {
      const open = toggled.get(month) ?? i === 0;
      return <li key={month}>
        <button type="button" aria-expanded={open} onClick={() => setToggled(new Map(toggled).set(month, !open))}><span>{t`${month.slice(0, 4)} 年 ${Number(month.slice(5))} 月`}</span><span>{yuan(cost)}</span></button>
        {open && <ul>{rows.map((row, at) => <ParkingLine key={at} row={row} />)}</ul>}
      </li>;
    })}</ul>
  </section>;
}

export function GeofencesPage({ stamp }: { stamp: unknown }) {
  const [version, setVersion] = useState(0);
  const { data, error } = useLoaded(load, stamp, version);
  const [picked, setPicked] = useState<string | null>(null);
  const [range, setRange] = useState<"near" | "all">("near");
  const [aim, setAim] = useState<FenceAim | null>(null);
  const [editing, setEditing] = useState<Partial<Geofence> | null>(null);
  const [problem, setProblem] = useState("");
  const box = useRef<HTMLDivElement>(null);
  const fences = data?.fences;
  const near = useMemo(() => nearFences(fences ?? []), [fences]);
  const reload = () => setVersion(value => value + 1);

  // 选中后地图和这一项都要看得见：列表滚到这一项，手机上再让地图回到屏幕顶端
  useEffect(() => {
    const row = picked && box.current?.querySelector<HTMLElement>(".place-list > .picked"), list = row ? row.parentElement : null;
    if (!row || !list) return;
    if (row.offsetTop < list.scrollTop || row.offsetTop + row.offsetHeight > list.scrollTop + list.clientHeight) list.scrollTop = row.offsetTop;
    const map = box.current!.firstElementChild!, stacked = list.getBoundingClientRect().top > map.getBoundingClientRect().bottom;
    map.scrollIntoView({ block: stacked ? "start" : "nearest", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
  }, [picked]);

  const look = (to: "near" | "all") => { setRange(to); setPicked(null); if (fences?.length) setAim({ fences: to === "near" ? near : fences }); };
  const pick = (id: string) => {
    const fence = fences?.find(item => item.id === id);
    if (!fence || id === picked) return look(range);
    setPicked(id);
    setAim({ fence });
  };
  const remove = async (fence: Geofence) => {
    if (!await ask(t`删除围栏“${fence.name}”？在那里的补能和停车会重新计算费用，记录不会删除。`, t`删除`)) return;
    setProblem("");
    try {
      const res = await localFetch(`/api/geofences/${encodeURIComponent(fence.id)}`, { method: "DELETE" });
      if (!res.ok) throw new Error(((await res.json().catch(() => ({}))) as { error?: string }).error ?? t`删除失败`);
      if (workspaceKey) parent.postMessage("refresh-state", location.origin);
      setPicked(null);
      reload();
    } catch (err) { setProblem(err instanceof Error ? err.message : t`删除失败`); }
  };
  const add = <button type="button" className="btn primary needs-operate" onClick={() => setEditing({})}>{t`新建围栏`}</button>;

  return <>
    {/* Mac 应用的标题和刷新在工具栏里 */}
    <header className="section-actions fence-head">
      <div>{workspaceKey && <h1>{labelOf("geofences")}</h1>}<p>{t`给常去的地方起名字，算清在那里充电、换电和停车花了多少。`}</p></div>
      {workspaceKey && <button type="button" className="btn refresh-list" onClick={reload}>{t`刷新`}</button>}{add}
    </header>
    {problem && <p className="problem" role="alert">{problem}</p>}
    {!data || !fences ? <LoadNote error={error} /> : <div className="statistics places fences">
      {error && <LoadNote error={error} kept />}
      {fences.length ? <section className="stat-chart"><div className="places-explorer" ref={box}>
        <div className="places-map-box">
          <GeofenceMap key={fences[0].vehicleId} fences={fences} start={near} aim={aim} picked={picked} onPick={pick} onEmpty={() => { if (picked) setPicked(null); }} />
          {near.length < fences.length && <div className="places-view" role="group" aria-label={t`地图范围`}>
            {(["near", "all"] as const).map(key => <button key={key} type="button" aria-pressed={!picked && range === key} onClick={() => look(key)}>{key === "near" ? t`附近` : t`全部`}</button>)}</div>}
        </div>
        <div className="places-panel"><ol className="place-list">{fences.map(fence => <li key={fence.id} className={fence.id === picked ? "picked" : undefined}>
          <button type="button" aria-expanded={fence.id === picked} onClick={() => pick(fence.id)}>
            <span>{fence.name}{fence.notify && <em>{t`到达和离开时提醒`}</em>}</span><small>{priceText(fence)}</small></button>
          {fence.id === picked && <div className="place-more">
            <p className="stat-note">{t`半径 ${fence.radiusM.toLocaleString(locale)} 米`}</p>
            {fence.notes && <p className="fence-notes">{fence.notes}</p>}
            {!knowsPrice(fence) && <p className="stat-note">{t`没有填电价，在这里充电的花费按不知道算，不计入合计。`}</p>}
            <div className="journey-actions needs-operate">
              <button type="button" className="btn" onClick={() => setEditing(fence)}>{t`编辑`}</button>
              <button type="button" className="btn ghost" onClick={() => void remove(fence)}>{t`删除`}</button></div>
          </div>}</li>)}</ol></div>
      </div></section> : <section className="stat-chart"><p className="empty-state">{t`还没有围栏。给家、公司或常去的充电站建一个，填上电价，在那里充电就会自动算出花费。`}</p></section>}
      {data.parking && <Parking parking={data.parking} fences={fences} />}
    </div>}
    {editing && <GeofenceEditor fence={editing} onSaved={fence => { setPicked(fence.id); setAim({ fence }); reload(); }} onClose={() => setEditing(null)} />}
  </>;
}
