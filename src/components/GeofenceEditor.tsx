import { t } from "../../apps/web/i18n.js";
import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import "leaflet/dist/leaflet.css";
import { MapContainer, TileLayer, useMap, useMapEvents } from "react-leaflet";
import { metersToPixels } from "../../apps/web/modules/core.js";
import { getJson } from "../lib/battery";
import { gcj02ToWgs84 } from "../lib/gcj02";
import {
  DAYS, extraText, formOf, inputOf, newestPlace, newPeriod, newTariff, parkingOf, parkingText, tariffsOf, tariffText, zoomFor,
  type FoldId, type Geofence, type GeofenceForm, type ParkingKind, type PeriodForm, type TariffDays, type TariffForm,
} from "../lib/geofences";
import { localFetch, shownCar, workspaceKey } from "../lib/local-api";
import { MAP_TILES, mapPoint } from "../lib/map-tiles";
import type { PlaceHistory } from "../lib/places";

const CHINA: [number, number] = [35, 105];
/** 地图高 220 像素，圆圈上下各留一点 */
const ROOM = 200;
const KINDS: Record<ParkingKind, string> = { none: t`不收费`, month: t`月租`, time: t`按时间` };

/** 输入框里的坐标；没填或填了一半是 null */
function pointIn({ lat, lng }: Pick<GeofenceForm, "lat" | "lng">): [number, number] | null {
  const [north, east] = [lat, lng].map(value => value.trim() ? Number(value) : NaN);
  return Math.abs(north) <= 85 && Math.abs(east) <= 180 ? [north, east] : null;
}

/** 正中的圆点就是围栏中心：拖动、点选和方向键移动地图，改输入框时地图跟着移动 */
function Center({ lat, lng, radiusM, onMove }: { lat: string; lng: string; radiusM: number; onMove: (lat: string, lng: string) => void }) {
  const map = useMap();
  const [zoom, setZoom] = useState(map.getZoom());
  /** 缩放、转屏也会报告移动，坐标只跟着手上的动作改 */
  const byHand = useRef(false);
  const choose = ({ lat, lng }: { lat: number; lng: number }) => { const point = gcj02ToWgs84(lng, lat); onMove(point.lat.toFixed(6), point.lng.toFixed(6)); };
  useMapEvents({
    dragstart: () => { byHand.current = true; },
    click: event => choose(event.latlng),
    keydown: event => { if (event.originalEvent.key.startsWith("Arrow")) byHand.current = true; },
    zoomend: () => setZoom(map.getZoom()),
    moveend: () => {
      if (!byHand.current) return;
      byHand.current = false;
      choose(map.getCenter());
    },
  });
  useEffect(() => {
    const point = pointIn({ lat, lng });
    if (!point) return;
    const target = mapPoint(...point);
    if (map.getCenter().distanceTo(target) > 1) map.setView(target, map.getZoom() < 10 ? zoomFor(radiusM || 200, point[0], ROOM) : map.getZoom(), { animate: false });
  }, [map, lat, lng]);
  useEffect(() => { map.getContainer().setAttribute("aria-label", t`在地图上选择围栏中心，可以拖动，或按方向键移动`); }, [map]);
  const point = pointIn({ lat, lng });
  const across = point && radiusM > 0 ? 2 * metersToPixels(radiusM, point[0], zoom) : 0;
  useEffect(() => { if (point && across > ROOM) map.setZoom(zoomFor(radiusM, point[0], ROOM), { animate: false }); }, [map, radiusM]);
  return <i className="fence-ring" aria-hidden="true" style={{ width: across, height: across }} />;
}

function Field({ label, hint, wide, children }: { label: string; hint?: string; wide?: boolean; children: ReactNode }) {
  return <label className={wide ? "wide" : undefined}><span>{label}</span>{children}{hint && <small>{hint}</small>}</label>;
}

function Tariffs({ tariffs, onChange }: { tariffs: TariffForm[]; onChange: (next: TariffForm[]) => void }) {
  const change = (index: number, next: Partial<TariffForm>) => onChange(tariffs.map((tariff, i) => i === index ? { ...tariff, ...next } : tariff));
  return <>
    <p className="stat-note">{tariffs.length ? t`工作日和周末按当天日期判断，不含法定节假日。全天填 00:00 至 00:00；时段重叠时以排在前面的为准。` : t`晚上便宜、白天贵的，在这里分开填，设置后代替上面的电费。`}</p>
    {tariffs.map((tariff, index) => {
      const period = (at: number, next: Partial<PeriodForm>) => change(index, { periods: tariff.periods.map((item, i) => i === at ? { ...item, ...next } : item) });
      return <fieldset key={index} className="fence-tariff" aria-label={t`第 ${index + 1} 版电价`}>
        <div className="fence-grid">
          <Field label={t`从哪天开始`} hint={t`不填表示一直有效`}><input type="date" value={tariff.from} onChange={event => change(index, { from: event.target.value })} /></Field>
          <Field label={t`其他时间（元/度）`}><input inputMode="decimal" value={tariff.costPerKwh} onChange={event => change(index, { costPerKwh: event.target.value })} /></Field>
        </div>
        {tariff.periods.map((item, at) => <div key={at} className="fence-period">
          <select aria-label={t`适用日期`} value={item.days} onChange={event => period(at, { days: event.target.value as TariffDays })}>
            {(Object.keys(DAYS) as TariffDays[]).map(days => <option key={days} value={days}>{DAYS[days]}</option>)}</select>
          <input type="time" aria-label={t`开始时间`} value={item.start} onChange={event => period(at, { start: event.target.value })} />
          <input type="time" aria-label={t`结束时间`} value={item.end} onChange={event => period(at, { end: event.target.value })} />
          <input inputMode="decimal" aria-label={t`时段电费（元/度）`} placeholder={t`元/度`} value={item.costPerKwh} onChange={event => period(at, { costPerKwh: event.target.value })} />
          <button type="button" className="btn ghost" aria-label={t`删除时段`} onClick={() => change(index, { periods: tariff.periods.filter((_, i) => i !== at) })}>{t`删除`}</button>
        </div>)}
        <div className="journey-actions">
          <button type="button" className="btn" onClick={() => change(index, { periods: [...tariff.periods, newPeriod()] })}>{t`添加时段`}</button>
          <button type="button" className="btn ghost" onClick={() => onChange(tariffs.filter((_, i) => i !== index))}>{t`删除这版电价`}</button>
        </div>
      </fieldset>;
    })}
    <button type="button" className="btn" onClick={() => onChange([...tariffs, newTariff()])}>{tariffs.length ? t`电价调整了，加一版` : t`添加分时电价`}</button>
  </>;
}

/** 新建（没有 `id`）或编辑一个围栏；保存后交回存下的 */
export function GeofenceEditor({ fence, onSaved, onClose }: { fence: Partial<Geofence>; onSaved: (fence: Geofence) => void; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  /** 打开弹窗时看的车；Mac 应用可以从菜单栏换车 */
  const [car] = useState(shownCar);
  const [form, setForm] = useState(() => formOf(fence));
  const [opened, setOpened] = useState<ReadonlySet<FoldId>>(new Set());
  const [ready, setReady] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<{ error: string; fold?: FoldId } | null>(null);
  // 弹窗显示以后地图才知道自己多大
  useEffect(() => { dialog.current?.showModal(); setReady(true); }, []);
  useEffect(() => {
    if (fence.lat !== undefined) return;
    // 读不到时从全国地图开始
    getJson<PlaceHistory>("/api/places", "history").then(({ places }) => {
      const place = newestPlace(places);
      if (place) setForm(prev => prev.lat || prev.lng ? prev : { ...prev, lat: place.lat.toFixed(6), lng: place.lng.toFixed(6) });
    }, () => {});
  }, [fence]);
  useEffect(() => { if (problem?.fold) dialog.current?.querySelector(`[data-fold=${problem.fold}]`)?.scrollIntoView({ block: "nearest" }); }, [problem]);

  const set = (next: Partial<GeofenceForm>) => setForm(prev => ({ ...prev, ...next }));
  const input = (key: "name" | "radiusM" | "costPerKwh" | "costPerMinute" | "sessionFee" | "lat" | "lng", number = true) => <input inputMode={number ? "decimal" : undefined} value={form[key]}
    maxLength={key === "name" ? 80 : undefined} onChange={event => set({ [key]: event.target.value })} />;
  const parking = (key: "freeMinutes" | "stepMinutes" | "stepPrice" | "entryFee" | "dailyCap" | "monthlyFee") => <input inputMode="decimal" value={form.parking[key]}
    onChange={event => set({ parking: { ...form.parking, [key]: event.target.value } })} />;
  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    const result = inputOf(form);
    if ("error" in result) {
      setProblem(result);
      if (result.fold) setOpened(new Set([...opened, result.fold]));
      return;
    }
    setBusy(true);
    setProblem(null);
    try {
      const res = await localFetch(fence.id ? `/api/geofences/${encodeURIComponent(fence.id)}` : "/api/geofences",
        { method: fence.id ? "PUT" : "POST", headers: { "Content-Type": "application/json", ...(car && { "X-Vehicle": car }) }, body: JSON.stringify(result.input) });
      const body = await res.json().catch(() => ({})) as { error?: string; geofence?: Geofence };
      if (!res.ok || !body.geofence) throw new Error(body.error ?? t`保存失败`);
      if (workspaceKey) parent.postMessage("refresh-state", location.origin);
      onSaved(body.geofence);
      dialog.current?.close();
    } catch (err) {
      setProblem({ error: err instanceof Error ? err.message : t`保存失败` });
      setBusy(false);
    }
  };
  const fold = (id: FoldId, title: string, now: string, inside: ReactNode) => <details data-fold={id} open={opened.has(id)} onToggle={event => {
    const open = event.currentTarget.open;
    setOpened(prev => prev.has(id) === open ? prev : new Set(open ? [...prev, id] : [...prev].filter(other => other !== id)));
  }}><summary><b>{title}</b><span className={now ? "set" : undefined}>{now || t`没有设置`}</span></summary><div>{inside}</div></details>;

  // 收起的那一行写现在填的；没填完时不写错的
  const tariffs = tariffsOf(form.tariffs), rule = parkingOf(form.parking);
  const priced = "tariffs" in tariffs ? tariffText(tariffs.tariffs) : t`没有填完`;
  const parked = "parking" in rule ? parkingText(rule.parking) : t`没有填完`;
  const always = form.tariffs.some(tariff => !tariff.from);
  const since = form.tariffs.map(tariff => tariff.from).sort()[0];
  const spot = pointIn(form), start = fence.lat === undefined || fence.lng === undefined ? null : mapPoint(fence.lat, fence.lng);
  const title = fence.id ? t`编辑围栏` : t`新建围栏`;

  return <dialog ref={dialog} className="fence-dialog" aria-label={title} onClose={onClose} onCancel={event => { if (busy) event.preventDefault(); }}>
    <form onSubmit={save} noValidate>
      <header><h2>{title}</h2><button type="button" className="btn ghost" disabled={busy} onClick={() => dialog.current?.close()}>{t`关闭`}</button></header>
      <div className="fence-form">
        <div className="fence-pick">
          {ready && <MapContainer center={start ?? CHINA} zoom={start ? zoomFor(fence.radiusM ?? 200, fence.lat!, ROOM) : 4} className="map places-map"
            scrollWheelZoom="center" doubleClickZoom={false} touchZoom="center" inertia={false} maxZoom={18}>
            <TileLayer {...MAP_TILES} />
            <Center lat={form.lat} lng={form.lng} radiusM={Number(form.radiusM) || 0} onMove={(lat, lng) => set({ lat, lng })} />
          </MapContainer>}
          <i aria-hidden="true" />
        </div>
        <p className="stat-note">{t`拖动或点选地图，让圆点落在围栏中心；圆圈是围栏范围。`}</p>
        <div className="fence-grid">
          <Field label={t`名称`} wide>{input("name", false)}</Field>
          <Field label={t`半径（米）`}>{input("radiusM")}</Field>
          {form.free ? null : always ? <div><span>{t`电费`}</span><p>{t`按下面的分时电价算`}</p></div>
            : <Field label={t`电费（元/度）`} hint={since ? t`${since} 以前用它` : t`不填时花费按不知道算，不计入合计`}>{input("costPerKwh")}</Field>}
        </div>
        <label className="setting-row"><span>{t`充电免费`}<small>{t`在这里充电不要钱，花费记成 ¥0`}</small></span>
          <input type="checkbox" role="switch" checked={form.free} onChange={event => set({ free: event.target.checked })} /></label>
        <label className="setting-row"><span>{t`到达和离开时提醒我`}<small>{t`Mac 应用发系统通知，填写了推送地址时也推送到手机`}</small></span>
          <input type="checkbox" role="switch" checked={form.notify} onChange={event => set({ notify: event.target.checked })} /></label>
        {!form.free && fold("tariffs", t`分时电价`, form.tariffs.length ? priced : "", <Tariffs tariffs={form.tariffs} onChange={next => set({ tariffs: next })} />)}
        {!form.free && fold("extra", t`其他补能费用`, extraText({ costPerMinute: Number(form.costPerMinute) || 0, sessionFee: Number(form.sessionFee) || 0 }), <div className="fence-grid">
          <Field label={t`服务费（元/分钟）`} hint={t`按补能时长计费`}>{input("costPerMinute")}</Field>
          <Field label={t`单次服务费（元）`} hint={t`每次补能固定收取`}>{input("sessionFee")}</Field></div>)}
        {fold("parking", t`停车费`, parked, <>
          <div className="fence-kinds" role="group" aria-label={t`停车怎么收费`}>{(Object.keys(KINDS) as ParkingKind[]).map(kind => <button key={kind} type="button" aria-pressed={form.parking.kind === kind}
            onClick={() => set({ parking: { ...form.parking, kind } })}>{KINDS[kind]}</button>)}</div>
          {form.parking.kind === "month" && <div className="fence-grid"><Field label={t`每月（元）`} hint={t`当月停过就记一次`}>{parking("monthlyFee")}</Field></div>}
          {form.parking.kind === "time" && <div className="fence-grid">
            <Field label={t`每多少分钟计一次`} hint={t`不足一个单位按一个单位算`}>{parking("stepMinutes")}</Field>
            <Field label={t`每次计多少元`}>{parking("stepPrice")}</Field>
            <Field label={t`免费分钟数`} hint={t`超过后才开始计费`}>{parking("freeMinutes")}</Field>
            <Field label={t`24 小时封顶（元）`} hint={t`不含入场费，不填表示不封顶`}>{parking("dailyCap")}</Field>
            <Field label={t`入场费（元）`} hint={t`超过免费时长后每次收一次`}>{parking("entryFee")}</Field></div>}</>)}
        {fold("notes", t`备注`, form.notes.trim() && t`有备注`, <textarea rows={3} maxLength={500} aria-label={t`备注`} placeholder={t`可选备注，最多 500 字`} value={form.notes} onChange={event => set({ notes: event.target.value })} />)}
        {fold("position", t`坐标`, spot ? spot.map(value => value.toFixed(5)).join(", ") : "", <><div className="fence-grid">
          <Field label={t`纬度（WGS-84）`}>{input("lat")}</Field><Field label={t`经度（WGS-84）`}>{input("lng")}</Field></div>
          <p className="stat-note">{t`拖动地图会自动填写。`}</p></>)}
      </div>
      <footer>
        {problem && <p className="problem" role="alert">{problem.error}</p>}
        <button type="button" className="btn" disabled={busy} onClick={() => dialog.current?.close()}>{t`取消`}</button>
        <button type="submit" className="btn primary" disabled={busy}>{busy ? t`保存中…` : fence.id ? t`保存修改` : t`创建围栏`}</button>
      </footer>
    </form>
  </dialog>;
}
