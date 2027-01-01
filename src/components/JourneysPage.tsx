import { locale, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useMemo, useState, type FormEvent } from "react";
import L from "leaflet";
import "leaflet/dist/leaflet.css";
import { MapContainer, Polyline, TileLayer, Tooltip } from "react-leaflet";
import { ask } from "../lib/ask";
import { getJson } from "../lib/battery";
import { arrivedAt, citiesOnTheWay, findJourneys, isAuto, journeyDays, journeyName, journeyTimes, outsideRange, type Journey, type JourneyDay } from "../lib/journeys";
import { localFetch } from "../lib/local-api";
import { MAP_TILES, mapPoint } from "../lib/map-tiles";
import { durationText, shortAddress } from "../lib/places";
import { fetchEarlierDrives, fetchEnergySessions, isEstimated, type DriveRecord } from "../lib/timeline";
import { shanghaiToday } from "../lib/usage";
import { fmtClock } from "../lib/date-utils";
import { LoadNote, useLoaded } from "./SimpleCharts";

const COLORS = ["#2563eb", "#dc2626", "#16a34a", "#9333ea", "#ea580c", "#0891b2", "#b45309"];
const MAX_TRACKS = 80;
/** 先列出最近几段旅途 */
const LISTED = 8;
const km = (value: number) => `${value.toLocaleString(locale, { maximumFractionDigits: 0 })} km`;
const dayName = (day: string) => t`${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;
const period = (from: string, to: string) => t`${from.slice(0, 4)} 年 ${dayName(from)}${to === from ? "" : ` – ${dayName(to)}`}`;

async function load() {
  const began = performance.now();
  const [journeys, drives, earlier, sessions] = await Promise.all([
    getJson<Journey[]>("/api/journeys", "journeys"), getJson<DriveRecord[]>("/api/drives?limit=100000", "drives"), fetchEarlierDrives(),
    fetchEnergySessions(),
  ]);
  return { began, journeys, drives: [...drives, ...earlier], sessions };
}

function JourneyMap({ days }: { days: JourneyDay[] }) {
  const drives = days.flatMap((row, i) => row.drives.filter(drive => !drive.fromNio || drive.endLat != null).map(drive => ({ drive, day: i }))).slice(0, MAX_TRACKS);
  const key = drives.map(({ drive }) => drive.id).join();
  const [again, setAgain] = useState(0);
  const { data: read, error } = useLoaded(async () => {
    const read = async (id: string) => {
      const res = await localFetch(`/api/drives/${encodeURIComponent(id)}`);
      if (!res.ok) throw new Error(t`读取失败 (${res.status})`);
      // `track` 是蔚来的轨迹，点更密；以前的行程和旧版服务器没有
      const { positions, track } = (await res.json()) as Record<"positions" | "track", Array<{ sampledAt: number; lat: number; lng: number }> | undefined>;
      return track?.length ? track : positions ?? [];
    };
    // 合并行程的几段在同一条轨迹里，只读一次
    const ways = new Map(drives.map(({ drive }) => drive.tripId ?? drive.id).map(id => [id, null as ReturnType<typeof read> | null]));
    for (const id of ways.keys()) ways.set(id, read(id));
    const tracks = await Promise.all(drives.map(async ({ drive, day }) => {
      const way = await ways.get(drive.tripId ?? drive.id)!;
      const own = drive.tripId ? way.filter(({ sampledAt }) => sampledAt >= drive.startAt && sampledAt <= drive.endAt) : way;
      return { day, id: drive.id, points: own.map(({ lat, lng }) => mapPoint(lat, lng)) };
    }));
    return { key, tracks };
  }, key, again);
  const tracks = read?.tracks;
  // 没有读到时不能留着上一段旅途的路线
  if (error && read?.key !== key) return <p className="problem" role="alert">{say`路线没有读到：${error} ${<button type="button" className="btn" onClick={() => setAgain(again + 1)}>{t`重试`}</button>}`}</p>;
  const all = tracks?.flatMap(track => track.points) ?? [];
  if (all.length < 2) return null;
  // 换一段旅途时，先前的轨迹还在，等新的读到了再重新定范围
  return <MapContainer key={tracks!.map(track => track.id).join()} bounds={L.latLngBounds(all).pad(0.1)} className="map places-map" scrollWheelZoom>
    <TileLayer {...MAP_TILES} />
    {tracks!.map(track => <Polyline key={track.id} positions={track.points} pathOptions={{ color: COLORS[track.day % COLORS.length], weight: 4, opacity: 0.8 }}>
      <Tooltip sticky>{t`第 ${track.day + 1} 天`}</Tooltip></Polyline>)}
  </MapContainer>;
}

export function JourneysPage({ stamp }: { stamp: unknown }) {
  const [version, setVersion] = useState(0);
  const { data: read, error } = useLoaded(load, stamp, version);
  /** 刚保存的；保存以后才开始的读取里才有它。没有读到时，下一次修改要接着它，不然会把它删掉 */
  const [saved, setSaved] = useState<{ at: number; journeys: Journey[] } | null>(null);
  const data = useMemo(() => read && saved && read.began < saved.at ? { ...read, journeys: saved.journeys } : read, [read, saved]);
  const [selected, setSelected] = useState<string | null>(null);
  const [listAll, setListAll] = useState(false);
  const [draft, setDraft] = useState<Journey | null>(null);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const journeys = useMemo(() => data ? [...data.journeys, ...findJourneys(data.drives, data.journeys)].sort((a, b) => b.from.localeCompare(a.from)) : [], [data]);
  const current = journeys.find(journey => journey.id === selected) ?? journeys[0];
  const days = useMemo(() => data && current ? journeyDays(current, data.drives, data.sessions) : [], [data, current]);

  if (!data) return <LoadNote error={error} />;

  const store = async (next: Journey[], show: string | null) => {
    setBusy(true);
    setProblem("");
    try {
      const res = await localFetch("/api/journeys", { method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ journeys: next }) });
      const body = (await res.json().catch(() => ({}))) as { error?: string; journeys?: Journey[] };
      if (!res.ok) throw new Error(body.error ?? t`保存失败`);
      setSaved({ at: performance.now(), journeys: body.journeys ?? next });
      setDraft(null);
      setSelected(show);
      setVersion(value => value + 1);
    } catch (err) {
      setProblem(err instanceof Error ? err.message : t`保存失败`);
    } finally { setBusy(false); }
  };
  const newId = () => crypto.randomUUID?.() ?? `j${Date.now()}`;
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!draft) return;
    // 自动认出的改过以后才保存，从此以保存的为准
    const id = isAuto(draft) ? newId() : draft.id;
    void store([...data.journeys.filter(journey => journey.id !== id), { ...draft, id, name: draft.name.trim() || journeyName(draft, data.drives) }], id);
  };
  const remove = async (journey: Journey) => {
    const others = data.journeys.filter(row => row !== journey);
    const found = findJourneys(data.drives, others).some(row => row.from <= journey.to && row.to >= journey.from);
    const text = found ? t`删除你给“${journey.name}”填的名称、日期和备注？删除后按行程自动填写。` : t`删除旅途“${journey.name}”？行程记录不受影响。`;
    if (await ask(text, t`删除`)) void store(others, null);
  };
  const cities = citiesOnTheWay(days);
  const change = (field: keyof Journey) => (event: { target: { value: string } }) => setDraft(prev => prev && { ...prev, [field]: event.target.value });
  const total = days.reduce((sum, row) => ({ km: sum.km + row.km, minutes: sum.minutes + row.minutes, cost: sum.cost + row.cost, energy: sum.energy + row.sessions.filter(session => !isEstimated(session)).length,
    estimated: sum.estimated + row.sessions.filter(isEstimated).reduce((kwh, session) => kwh + (session.energyKwh ?? 0), 0) }),
    { km: 0, minutes: 0, cost: 0, energy: 0, estimated: 0 });
  const times = journeyTimes(days);
  const spent = times.driving + times.refilling + times.parked;
  const shares = ([[t`行驶`, "drive", times.driving], [t`补能`, "charge", times.refilling], [t`停车`, "parking", times.parked]] as const).filter(([, , minutes]) => Math.round(minutes) > 0);

  return <div className="statistics journeys">
    {error && <LoadNote error={error} kept />}
    {draft ? <form className="stat-chart journey-form" onSubmit={submit}>
      <h2>{journeys.some(journey => journey.id === draft.id) ? t`编辑旅途` : t`添加旅途`}</h2>
      <label>{say`名称${<input type="text" maxLength={40} value={draft.name} placeholder={t`不填时用目的地命名`} onChange={change("name")} />}`}</label>
      <label>{say`开始${<input type="date" required value={draft.from} max={draft.to} onChange={change("from")} />}`}</label>
      <label>{say`结束${<input type="date" required value={draft.to} min={draft.from} onChange={change("to")} />}`}</label>
      <label className="wide">{say`备注${<textarea rows={3} maxLength={500} value={draft.note} onChange={change("note")} />}`}</label>
      {problem && <p className="problem wide" role="alert">{problem}</p>}
      <div className="wide journey-actions"><button className="btn primary" disabled={busy}>{t`保存`}</button>
        <button type="button" className="btn ghost" onClick={() => { setDraft(null); setProblem(""); }}>{t`取消`}</button></div>
    </form> : <div className="timeline-filters-row" role="group" aria-label={t`旅途`}>
      {journeys.filter((journey, i) => listAll || i < LISTED || journey === current).map(journey => <button key={journey.id} type="button" aria-pressed={journey === current}
        className={"timeline-preset" + (journey === current ? " active" : "")} onClick={() => setSelected(journey.id)}>{journey.name}<small>{journey.from.replaceAll("-0", "-").replaceAll("-", ".")}</small></button>)}
      {journeys.length > LISTED && <button type="button" className="timeline-preset" aria-expanded={listAll} onClick={() => setListAll(!listAll)}>{listAll ? t`收起` : t`全部 ${journeys.length} 段`}</button>}
      <button type="button" className="timeline-preset needs-operate" onClick={() => setDraft({ id: newId(), name: "", from: shanghaiToday(), to: shanghaiToday(), note: "" })}>{t`按日期添加`}</button>
    </div>}
    {!draft && problem && <p className="problem" role="alert">{problem}</p>}
    {!current && !draft && <p className="empty-state">{t`还没有旅途。离家过夜且超过 150 km 的出行会自动列在这里，不用填写。`}</p>}
    {current && !draft && <section className="stat-chart">
      <header className="places-head"><h2>{current.name}</h2><div className="journey-actions needs-operate">
        <button type="button" className="btn" onClick={() => setDraft(current)}>{t`编辑`}</button>
        {!isAuto(current) && <button type="button" className="btn ghost" disabled={busy} onClick={() => void remove(current)}>{t`删除`}</button>}</div></header>
      <p className="stat-note">{[period(current.from, current.to), outsideRange(days.flatMap(row => row.drives))].filter(Boolean).join(" · ")}</p>
      {cities.length > 0 && <p>{t`途经 ${cities.join(t`、`)}`}</p>}
      {current.note && <p>{current.note}</p>}
      <dl className="stat-tiles plain">
        <div><dt>{t`里程`}</dt><dd>{km(total.km)}</dd></div><div><dt>{t`行驶时间`}</dt><dd>{durationText(total.minutes)}</dd></div>
        <div><dt>{t`补能`}</dt><dd>{t`${total.energy} 次`}</dd><dd className="stat-note">¥{total.cost.toFixed(0)}{days.some(row => row.sessions.some(session => session.cost === null)) && t` 起`}{total.estimated > 0 && t`，推算充了约 ${total.estimated.toFixed(0)} kWh`}</dd></div>
        {times.per100 !== null && <div><dt>{t`行驶电耗`}</dt><dd>{times.per100.toFixed(1)} kWh</dd><dd className="stat-note">{t`每百公里`}</dd></div>}
      </dl>
      {shares.length > 1 && <div className="journey-times">
        <h3>{t`从出发到最后到达，共 ${durationText(Math.round(spent))}`}</h3>
        <div className="cost-bar" aria-hidden="true">{shares.map(([name, tone, minutes]) => <i key={name} className={"tone-" + tone} style={{ flexGrow: minutes }} />)}</div>
        <ul className="stat-legend">{shares.map(([name, tone, minutes]) =>
          <li key={name}>{say`${<i className={"tone-" + tone} />}${name} ${durationText(Math.round(minutes))}（${Math.round(minutes / spent * 100)}%）`}</li>)}</ul>
        {times.refilling > 0 && <p className="stat-note">{t`停下补能不超过 2 小时的，整段算作补能；更久的只算记录到的充电时间。`}</p>}
      </div>}
      {days.length ? <><JourneyMap days={days} />
        <ol className="journey-days">{days.map((row, i) => <li key={row.day} style={{ borderColor: COLORS[i % COLORS.length] }}>
          <h3>{say`第 ${i + 1} 天 · ${dayName(row.day)}${<small>{row.drives.length ? ` ${[km(row.km), durationText(row.minutes), outsideRange(row.drives)].filter(Boolean).join(" · ")}` : t` 没有行驶`}</small>}`}</h3>
          <ul>{[...row.drives.map(drive => ({ at: drive.startAt, text: t`行驶 ${km(drive.distanceKm)}，${durationText(drive.durationMin)}${arrivedAt(drive) ? t`，到 ${arrivedAt(drive)}` : ""}` })),
            ...row.sessions.map(session => ({ at: session.startAt, text: `${session.kind === "swap" ? t`换电` : isEstimated(session) ? t`充电（推算）` : t`充电`}${session.stationName || session.geofenceName || session.address ? ` · ${session.stationName || session.geofenceName || shortAddress(session.address!)}` : ""}${session.cost === null ? "" : t`，¥${session.cost.toFixed(0)}`}` })),
          ].sort((a, b) => a.at - b.at).map((entry, n) => <li key={n}><time>{fmtClock(entry.at)}</time>{entry.text}</li>)}</ul>
        </li>)}</ol></> : <p className="empty-state">{t`这段时间没有行程或补能记录。`}</p>}
    </section>}
  </div>;
}
