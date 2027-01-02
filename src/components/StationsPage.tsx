import { fromServer, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import type { Brand } from "../../apps/web/nav.js";
import { socText } from "../../apps/web/modules/core.js";
import { getJson } from "../lib/battery";
import { fetchModelCode } from "../lib/car-model";
import { localFetch } from "../lib/local-api";
import {
  askStation, batteryKwh, kmText, minutesText, movedAway, OTHERS_KM, packOf, PACKS, planConsumption, searchKm, shownStations, STATION_KINDS, stationKey, swapBeside, takeStation, usualConsumption, visitCounts,
  type CarBattery, type FoundPlace, type MapPoint, type MapStation, type RoutePlan, type StationDetail, type StationKind,
} from "../lib/station-map";
import { fetchVehicleData } from "../lib/storage";
import type { SwapArchive } from "../lib/swap-archive";
import { fetchRecentDrives } from "../lib/timeline";
import { shanghaiToday } from "../lib/usage";
import { extractVehicleStatus, isValidGps, mapsUrl } from "../lib/vehicle";
import { LoadNote, useLoaded } from "./SimpleCharts";
import { StationNow } from "./StationNow";
import { StationsMap, type MapView, type StationAim } from "./StationsMap";

const CHINA = { center: { lat: 35, lng: 105 }, zoom: 4 };
const NEAR_ZOOM = 13;
const FIRST_KM = 8;
const ROWS = 40;
const KINDS = Object.keys(STATION_KINDS) as StationKind[];
type Tab = "near" | "plan";
type Named = MapPoint & { name: string };
/** 填在表单里的电耗和标称度数 */
interface Energy { per100: string; kwh: string }
const message = (err: unknown) => err instanceof Error ? err.message : t`读取失败`;
const at = ({ lat, lng }: MapPoint) => `${lat.toFixed(5)},${lng.toFixed(5)}`;

async function load() {
  const [vehicle, archive, drives, battery, model] = await Promise.all([
    fetchVehicleData().catch(() => null),
    getJson<SwapArchive>("/api/swap-archive", "archive").catch(() => null),
    fetchRecentDrives(100),
    localFetch("/api/car-settings").then(res => res.json() as Promise<CarBattery>).catch((): CarBattery => ({})),
    fetchModelCode(),
  ]);
  const status = extractVehicleStatus(vehicle);
  const position = status?.position_status;
  const car: Named | null = position && isValidGps(position.latitude, position.longitude) ? { lat: position.latitude, lng: position.longitude, name: t`车现在的位置` } : null;
  return { car, soc: status?.soc_status?.soc ?? null, visits: visitCounts(archive?.stations ?? []), per100: usualConsumption(drives), kwh: batteryKwh(battery, shanghaiToday()), model };
}
type Base = Awaited<ReturnType<typeof load>>;

/** 输入地名，点“查找”后再选一个；不会边输入边发送 */
function PlaceSearch({ label, placeholder, chosen, onPick }: { label: string; placeholder: string; chosen?: Named | null; onPick: (place: FoundPlace) => void }) {
  const [text, setText] = useState("");
  const [found, setFound] = useState<FoundPlace[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const search = async (event: FormEvent) => {
    event.preventDefault();
    if (!text.trim()) return;
    setBusy(true);
    setProblem("");
    try { setFound(await getJson<FoundPlace[]>(`/api/station-map/search?q=${encodeURIComponent(text.trim())}`, "places")); }
    catch (err) { setFound(null); setProblem(message(err)); }
    setBusy(false);
  };
  return <form className="place-search" onSubmit={event => void search(event)}>
    <div className="places-find">
      <input type="search" value={text} maxLength={60} aria-label={label} placeholder={chosen?.name ?? placeholder} onChange={event => { setText(event.target.value); setFound(null); }} />
      <button className="btn" disabled={busy || !text.trim()}>{busy ? t`查找中…` : t`查找`}</button>
    </div>
    {problem && <p className="stat-note" role="alert">{problem}</p>}
    {found && (found.length ? <ul className="place-found">{found.map((place, i) => <li key={i}><button type="button" onClick={() => { onPick(place); setText(""); setFound(null); }}>
      <span>{place.name}</span>{place.address && <small>{place.address}</small>}</button></li>)}</ul>
      : <p className="stat-note" role="status">{t`没有找到，换个说法试试。`}</p>)}
  </form>;
}

/** 点开的一座站：地址；换电站再读现在的电池 */
function StationFacts({ id, swap, point, tags = [], hours, beside, onArchive }: { id: string; swap: boolean; point: MapPoint; tags?: string[]; hours?: string | null; /** 旁边的换电站 */ beside?: { name: string; open: () => void } | null; /** 去过的站，看在这里换电的记录 */ onArchive?: () => void }) {
  const { data, error } = useLoaded(() => getJson<StationDetail>(`/api/station-map/detail?kind=${swap ? "swap" : "charge"}&id=${encodeURIComponent(id)}`, "detail"), id);
  return <div className="place-more">
    {(tags.length > 0 || hours) && <p className="stat-note">{[...tags.map(fromServer), hours && t`营业 ${hours}`].filter(Boolean).join(" · ")}</p>}
    {error ? <p className="stat-note" role="alert">{error}</p> : <p className="stat-note">{data ? data.address ?? t`没有地址` : t`正在读取…`}</p>}
    {swap && data?.number && <StationNow number={data.number} />}
    {beside && <p className="station-beside"><span>{t`旁边有换电站`}</span><button type="button" className="timeline-preset" onClick={beside.open}>{beside.name}</button></p>}
    <p className="journey-actions">{onArchive && <button type="button" className="btn" onClick={onArchive}>{t`看换电记录`}</button>}
      <a className="btn" href={mapsUrl(point.lat, point.lng)} target="_blank" rel="noreferrer">{t`在高德地图打开`}</a></p>
  </div>;
}

function PlanForm({ base, from, moved, to, energy: { per100, kwh }, busy, onFrom, onTo, onEnergy, onPlan }: {
  base: Base; from: Named | null; /** 起点不是车的位置 */ moved: boolean; to: Named | null; busy: boolean; onFrom: (place: Named | null) => void; onTo: (place: Named) => void;
  energy: Energy; onEnergy: (energy: Energy) => void; onPlan: () => void;
}) {
  return <div className="plan-form">
    <div><b>{t`起点`}</b><span>{from?.name ?? t`还没选`}</span>{base.car && moved && <button type="button" className="timeline-preset" onClick={() => onFrom(null)}>{t`用车的位置`}</button>}</div>
    <PlaceSearch label={t`起点`} placeholder={t`换一个起点`} onPick={onFrom} />
    <div><b>{t`终点`}</b><span>{to?.name ?? t`还没选`}</span></div>
    <PlaceSearch label={t`终点`} placeholder={t`要去哪里`} onPick={onTo} />
    <form onSubmit={event => { event.preventDefault(); onPlan(); }}>
      <label>{say`每百公里几度${<input type="number" inputMode="decimal" required min={5} max={60} step="0.1" value={per100} onChange={event => onEnergy({ per100: event.target.value, kwh })} />}`}</label>
      <label>{say`哪种电池${<select required value={kwh} onChange={event => onEnergy({ per100, kwh: event.target.value })}>
        <option value="" disabled>{t`选一种`}</option>{PACKS.map(pack => <option key={pack} value={pack}>{t`${pack} 度`}</option>)}</select>}`}</label>
      <button className="btn primary" disabled={busy || !from || !to}>{busy ? t`规划中…` : t`规划路线`}</button>
    </form>
    <p className="stat-note">{say`${base.per100 !== null && t`电耗是你最近行程的平均值，可以改。`}${base.kwh !== null && packOf(base.kwh)?.toString() === kwh && t`这块电池实际能用约 ${base.kwh} 度，已经算进去。`}蔚来按出发时 80% 的电量估算${base.soc !== null && Math.abs(base.soc - 80) >= 3 && t`，车现在是 ${socText(base.soc)}%`}。`}</p>
  </div>;
}

function Explorer({ base, brand, onArchive }: { base: Base; brand: Brand; onArchive: () => void }) {
  /** 从换电档案点过来的，打开时先看那座站 */
  const [asked] = useState(takeStation);
  const first = asked?.at ?? base.car;
  const [tab, setTab] = useState<Tab>("near");
  const [kinds, setKinds] = useState<ReadonlySet<StationKind>>(new Set<StationKind>(["swap", "nio"]));
  const [openOnly, setOpenOnly] = useState(false);
  const [found, setFound] = useState<{ stations: MapStation[]; at: MapPoint & { km: number }; others: boolean } | null>(null);
  const [picked, setPicked] = useState<MapStation | null>(null);
  /** 不是在列表里点的：手机上把它排到最前面，不用离开地图往下找 */
  const [onMap, setOnMap] = useState(false);
  const [more, setMore] = useState(false);
  const [view, setView] = useState<MapView | null>(null);
  const [aim, setAim] = useState<StationAim | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  /** null 为从车的位置出发，车况更新后跟着变 */
  const [origin, setOrigin] = useState<Named | null>(null);
  const from = origin ?? base.car;
  const [to, setTo] = useState<Named | null>(null);
  const [energy, setEnergy] = useState<Energy>(() => ({ per100: base.per100?.toString() ?? "", kwh: packOf(base.kwh)?.toString() ?? "" }));
  const [plans, setPlans] = useState<RoutePlan[]>([]);
  const [chosen, setChosen] = useState(0);
  const [stop, setStop] = useState(-1);
  const [start] = useState(() => first ? { center: first, zoom: NEAR_ZOOM } : CHINA);
  const box = useRef<HTMLDivElement>(null);
  const request = useRef(0);

  const search = useCallback(async (center: MapPoint, km: number, others: boolean, wanted?: string) => {
    const id = ++request.current;
    setBusy(true);
    setProblem("");
    try {
      const stations = await getJson<MapStation[]>(`/api/station-map?at=${at(center)}&km=${km}${others ? "&others=1" : ""}`, "stations");
      if (request.current !== id) return;
      setFound({ stations, at: { lat: center.lat, lng: center.lng, km }, others });
      const match = wanted ? stations.find(station => station.kind === "swap" && stationKey(station.name) === stationKey(wanted)) : null;
      setPicked(match ?? null);
      if (wanted && !match) setProblem(t`地图上没有找到「${wanted}」，可能已经停运或改了名字。`);
      setOnMap(true);
      setMore(false);
    } catch (err) { if (request.current === id) setProblem(message(err)); }
    if (request.current === id) setBusy(false);
  }, []);
  useEffect(() => { if (first) void search(first, FIRST_KM, false, asked?.name); /* 只在打开时查一次 */ }, []);

  const others = kinds.has("other");
  const shown = useMemo(() => shownStations(found?.stations ?? [], kinds, openOnly), [found, kinds, openOnly]);
  const rows = more ? shown : shown.filter((station, i) => i < ROWS || station.id === picked?.id);
  const plan = tab === "plan" ? plans[chosen] ?? null : null;
  const again = tab === "near" && !!view && !busy && (!found || movedAway(found.at, view.center, view.corner, others));

  // 点开的一行要完整看得见；地址和电池读到以后会变高，再滚一次
  const focus = tab === "near" ? picked?.id ?? "" : stop < 0 ? "" : `${chosen}-${stop}`;
  useEffect(() => {
    const row = box.current?.querySelector(".place-list > .picked");
    if (!row) return;
    const seen = new ResizeObserver(() => row.scrollIntoView({ block: "nearest" }));
    seen.observe(row);
    return () => seen.disconnect();
  }, [focus]);

  const toggle = (kind: StationKind) => {
    const next = new Set(kinds);
    if (!next.delete(kind)) next.add(kind);
    setKinds(next);
    // 其他品牌只在小范围内有，第一次勾选时另查一次
    if (kind === "other" && next.has("other") && found && !found.others) void search(view?.center ?? found.at, searchKm(view?.corner ?? OTHERS_KM, true), true);
  };
  const here = () => {
    if (!view) return;
    const km = searchKm(view.corner, others);
    // 看得太远时，把地图拉近到查得到的范围
    if (view.corner > km * 2) setAim({ points: [view.center], zoom: others ? NEAR_ZOOM : 10 });
    void search(view.center, km, others);
  };
  const goTo = (place: FoundPlace) => {
    setAim({ points: [place], zoom: NEAR_ZOOM });
    void search(place, others ? OTHERS_KM : FIRST_KM, others);
  };
  const pick = (station: MapStation, list: boolean) => {
    const same = station.id === picked?.id;
    setPicked(same ? null : station);
    setOnMap(!list);
    if (!same && list) setAim({ points: [station] });
  };
  /** 从充电站转到旁边的换电站；它被筛掉时先放开筛选 */
  const goBeside = (swap: MapStation) => {
    if (!kinds.has("swap")) toggle("swap");
    if (swap.closed) setOpenOnly(false);
    setPicked(swap);
    setOnMap(true);
    setAim({ points: [swap] });
  };
  const show = (index: number, list = plans) => { setChosen(index); setStop(-1); setAim({ points: list[index].line.map(([lat, lng]) => ({ lat, lng })) }); };
  const makePlan = async () => {
    if (!from || !to) return;
    const { per100, kwh } = energy;
    const id = ++request.current;
    setBusy(true);
    setProblem("");
    const query = new URLSearchParams({ from: at(from), to: at(to), fromName: from.name, toName: to.name, per100: String(planConsumption(Number(per100), Number(kwh), base.kwh)), kwh, ...(base.model ? { model: base.model } : {}) });
    try {
      const next = await getJson<RoutePlan[]>(`/api/route-plan?${query}`, "plans");
      if (request.current !== id) return;
      setPlans(next);
      show(0, next);
    } catch (err) { if (request.current === id) { setPlans([]); setProblem(message(err)); } }
    if (request.current === id) setBusy(false);
  };
  const pickStop = (index: number, list: boolean) => {
    setStop(index === stop ? -1 : index);
    if (list && plan && index !== stop) setAim({ points: [plan.stops[index]], zoom: NEAR_ZOOM });
  };

  return <div className="places-explorer stations" ref={box}>
    <div className="places-map-box">
      <StationsMap start={start} car={base.car} stations={tab === "near" ? shown : []} picked={picked} plan={plan} stop={stop} aim={aim}
        onStation={station => pick(station, false)} onStop={index => pickStop(index, false)} onView={setView} onEmpty={() => { setPicked(null); setStop(-1); }} />
      {again && <button type="button" className="map-again" onClick={here}>{t`在这里查找`}</button>}
    </div>
    <div className="places-below">
      <ul className="stat-legend">
        {/* 附近的站，颜色标在筛选按钮上 */}
        {tab === "plan" && KINDS.slice(0, 2).map(kind => <li key={kind}><i style={{ background: STATION_KINDS[kind].color }} />{kind === "nio" ? t`充电站` : STATION_KINDS[kind].label}</li>)}
        {tab === "near" && <li>{say`${<i style={{ background: "#9ca3af" }} />}现在不能用`}</li>}
        {base.car && <li>{say`${<i style={{ background: "#e11d48" }} />}车的位置`}</li>}
      </ul>
    </div>
    <div className="places-panel">
      <div className="timeline-filters-row" role="group" aria-label={t`看什么`}>
        {([["near", t`附近的站`], ["plan", t`长途规划`]] as const).map(([key, label]) => <button key={key} type="button" aria-pressed={tab === key}
          className={"timeline-preset" + (tab === key ? " active" : "")} onClick={() => { setTab(key); setProblem(""); }}>{label}</button>)}
      </div>
      {tab === "near" ? <>
        <PlaceSearch label={t`看哪里的站`} placeholder={t`看别处的站，输入地名`} onPick={goTo} />
        <div className="timeline-filters-row" role="group" aria-label={t`站点种类`}>
          {KINDS.map(kind => <button key={kind} type="button" aria-pressed={kinds.has(kind)} className={"timeline-preset" + (kinds.has(kind) ? " active" : "")} onClick={() => toggle(kind)}><i aria-hidden="true" style={{ background: STATION_KINDS[kind].color }} />{STATION_KINDS[kind].label}</button>)}
          <button type="button" aria-pressed={openOnly} className={"timeline-preset" + (openOnly ? " active" : "")} onClick={() => setOpenOnly(!openOnly)}>{t`只看能用的`}</button>
        </div>
        {problem && <p className="problem" role="alert">{problem}</p>}
        <p className="stat-note" role="status">{busy ? t`正在查找…` : found ? t`${found.at.km} 公里内 ${shown.length} 座，按直线距离排列${others ? t`。其他品牌只查 ${OTHERS_KM} 公里内` : ""}` : t`没有车的位置。搜索一个地名，或移动地图后点「在这里查找」。`}</p>
        <ol className="place-list">
          {rows.map(station => {
            const open = station.id === picked?.id, visits = station.kind === "swap" ? base.visits.get(stationKey(station.name)) : undefined;
            const swap = open && found ? swapBeside(station, found.stations) : null;
            return <li key={station.id} className={open ? onMap ? "picked from-map" : "picked" : undefined}>
              <button type="button" aria-expanded={open} onClick={() => pick(station, true)}><span>{station.name}</span>
                <small>{[STATION_KINDS[station.kind].label, kmText(station.km), visits && t`去过 ${visits} 次`].filter(Boolean).join(" · ")}{station.closed && <b className="station-closed">{fromServer(station.closed)}</b>}</small></button>
              {open && <StationFacts id={station.id} swap={station.kind === "swap"} point={station} tags={station.tags} hours={station.hours} onArchive={visits ? () => { askStation({ name: station.name }); onArchive(); } : undefined}
                beside={swap && { name: swap.name.replace(/\s*蔚来换电站$/, "") + (swap.closed ? t`（${fromServer(swap.closed)}）` : ""), open: () => goBeside(swap) }} />}
            </li>;
          })}
          {found && !shown.length && <li className="stat-note">{t`这个范围内没有，缩小地图后再查找一次。`}</li>}
          {!more && shown.length > rows.length && <li><button type="button" className="place-once" onClick={() => setMore(true)}>{t`还有 ${shown.length - rows.length} 座`}</button></li>}
        </ol>
      </> : <div className="plan-panel">
        <PlanForm base={base} from={from} moved={origin !== null} to={to} busy={busy} onFrom={place => { setOrigin(place); setPlans([]); }} onTo={place => { setTo(place); setPlans([]); }} energy={energy} onEnergy={setEnergy} onPlan={() => void makePlan()} />
        {problem && <p className="problem" role="alert">{problem}</p>}
        {plans.length > 1 && <div className="timeline-filters-row" role="group" aria-label={t`选哪条路线`}>
          {plans.map((item, i) => <button key={i} type="button" aria-pressed={i === chosen} className={"timeline-preset" + (i === chosen ? " active" : "")} onClick={() => show(i)}>{item.label ?? t`路线 ${i + 1}`}</button>)}
        </div>}
        {plan && <>
          <dl className="place-facts">
            <div><dt>{t`里程`}</dt><dd>{plan.km === null ? "—" : kmText(plan.km)}</dd></div>
            <div><dt>{t`全程`}</dt><dd>{plan.minutes === null ? "—" : minutesText(plan.minutes)}</dd></div>
            <div><dt>{t`补能`}</dt><dd>{plan.refills ? t`${plan.refills} 次${plan.refillMinutes ? t`，${minutesText(plan.refillMinutes)}` : ""}` : t`不用`}</dd></div>
            <div><dt>{t`过路费`}</dt><dd>{plan.toll ?? "—"}</dd></div>
          </dl>
          {plan.risk && <p className="problem">{t`蔚来提示这条路线有风险，电量可能不够。`}</p>}
          <ol className="place-list">{plan.stops.map((item, i) => <li key={i} className={i === stop ? "picked" : undefined}>
            <button type="button" aria-expanded={item.id ? i === stop : undefined} onClick={() => pickStop(i, true)}><span>{item.kind === "swap" ? t`换电 · ` : item.kind ? t`充电 · ` : ""}{item.name}</span>
              <small>{[item.note, item.next && t`之后${item.next}`].filter(Boolean).join(" · ")}</small></button>
            {i === stop && item.id && <StationFacts id={item.id} swap={item.kind === "swap"} point={item} />}
          </li>)}</ol>
        </>}
      </div>}
    </div>
    <p className="stat-note stations-source">{say`${brand !== "nio" && t`站点来自蔚来，不一定都适合这辆车，点开换电站看有没有合适的电池，以品牌 APP 为准。`}数据来自蔚来充电地图，打开这一页、点查找或规划路线时才读。会发送地图中心的位置（精确到约 100 米）、输入的地名，以及路线的起点、终点、车型、电耗和电池度数，不带账号和车辆编号；看换电站现在的电池时才带登录。`}</p>
  </div>;
}

export function StationsPage({ brand, stamp, onArchive }: { brand: Brand; stamp: unknown; /** 打开换电档案 */ onArchive: () => void }) {
  const { data, error } = useLoaded(load, stamp);
  if (!data) return <LoadNote error={error} />;
  return <div className="statistics places">{error && <LoadNote error={error} kept />}<section className="stat-chart"><Explorer base={data} brand={brand} onArchive={onArchive} /></section></div>;
}
