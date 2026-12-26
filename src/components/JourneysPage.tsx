import { useMemo, useState, type FormEvent } from "react";
import L from "leaflet";
import "leaflet/dist/leaflet.css";
import { MapContainer, Polyline, TileLayer, Tooltip } from "react-leaflet";
import { getJson } from "../lib/battery";
import { fetchEnvConfig } from "../lib/env-config";
import { wgs84ToGcj02 } from "../lib/gcj02";
import { journeyDays, suggestJourneys, type Journey, type JourneyDay } from "../lib/journeys";
import { localFetch } from "../lib/local-api";
import { mapTileFromEnv, type MapTileConfig } from "../lib/map-tiles";
import { durationText } from "../lib/places";
import type { DriveRecord, EnergySessionRecord } from "../lib/timeline";
import { shanghaiToday } from "../lib/usage";
import { fmtClock } from "../lib/date-utils";
import { useLoaded } from "./SimpleCharts";

const COLORS = ["#2563eb", "#dc2626", "#16a34a", "#9333ea", "#ea580c", "#0891b2", "#b45309"];
const MAX_TRACKS = 80;
const km = (value: number) => `${value.toLocaleString("zh-CN", { maximumFractionDigits: 0 })} km`;
const dayName = (day: string) => `${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;
const period = (from: string, to: string) => `${from.slice(0, 4)} 年 ${dayName(from)}${to === from ? "" : ` – ${dayName(to)}`}`;

async function load() {
  const [journeys, drives, sessions, tiles] = await Promise.all([
    getJson<Journey[]>("/api/journeys", "journeys"), getJson<DriveRecord[]>("/api/drives?limit=100000", "drives"),
    getJson<EnergySessionRecord[]>("/api/energy-sessions?limit=500&offset=0", "sessions"),
    fetchEnvConfig().then(config => mapTileFromEnv(config.map), () => mapTileFromEnv({})),
  ]);
  return { journeys, drives, sessions, tiles };
}

function JourneyMap({ days, tiles }: { days: JourneyDay[]; tiles: MapTileConfig }) {
  const drives = days.flatMap((row, i) => row.drives.map(drive => ({ drive, day: i }))).slice(0, MAX_TRACKS);
  const key = drives.map(({ drive }) => drive.id).join();
  const { data: tracks } = useLoaded(() => Promise.all(drives.map(async ({ drive, day }) => {
    const positions = await getJson<Array<{ lat: number; lng: number }>>(`/api/drives/${encodeURIComponent(drive.id)}`, "positions");
    return { day, id: drive.id, points: positions.map(({ lat, lng }): [number, number] => {
      const point = tiles.provider === "amap" ? wgs84ToGcj02(lng, lat) : { lat, lng };
      return [point.lat, point.lng];
    }) };
  })), key);
  const all = tracks?.flatMap(track => track.points) ?? [];
  if (all.length < 2) return null;
  return <MapContainer key={key} bounds={L.latLngBounds(all).pad(0.1)} className="map places-map" scrollWheelZoom>
    <TileLayer attribution={tiles.attribution} url={tiles.url} maxZoom={tiles.maxZoom} subdomains={tiles.subdomains} />
    {tracks!.map(track => <Polyline key={track.id} positions={track.points} pathOptions={{ color: COLORS[track.day % COLORS.length], weight: 4, opacity: 0.8 }}>
      <Tooltip sticky>第 {track.day + 1} 天</Tooltip></Polyline>)}
  </MapContainer>;
}

export function JourneysPage({ stamp }: { stamp: unknown }) {
  const [version, setVersion] = useState(0);
  const { data, error } = useLoaded(load, stamp, version);
  const [selected, setSelected] = useState<string | null>(null);
  const [draft, setDraft] = useState<Journey | null>(null);
  const [problem, setProblem] = useState("");
  const [busy, setBusy] = useState(false);
  const suggestions = useMemo(() => data ? suggestJourneys(data.drives, data.journeys).slice(0, 5) : [], [data]);
  const journeys = useMemo(() => [...data?.journeys ?? []].sort((a, b) => b.from.localeCompare(a.from)), [data]);
  const current = journeys.find(journey => journey.id === selected) ?? journeys[0];
  const days = useMemo(() => data && current ? journeyDays(current, data.drives, data.sessions) : [], [data, current]);

  if (error) return <p className="problem" role="alert">{error}</p>;
  if (!data) return <p className="muted" role="status">正在读取…</p>;

  const store = async (next: Journey[], show: string | null) => {
    setBusy(true);
    setProblem("");
    try {
      const res = await localFetch("/api/journeys", { method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ journeys: next }) });
      if (!res.ok) throw new Error(((await res.json().catch(() => ({}))) as { error?: string }).error ?? "保存失败");
      setDraft(null);
      setSelected(show);
      setVersion(value => value + 1);
    } catch (err) {
      setProblem(err instanceof Error ? err.message : "保存失败");
    } finally { setBusy(false); }
  };
  const edit = (from: string, to: string) => setDraft({ id: crypto.randomUUID?.() ?? `j${Date.now()}`, name: "", from, to, note: "" });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (draft) void store([...data.journeys.filter(journey => journey.id !== draft.id), { ...draft, name: draft.name.trim() }], draft.id);
  };
  const change = (field: keyof Journey) => (event: { target: { value: string } }) => setDraft(prev => prev && { ...prev, [field]: event.target.value });
  const total = days.reduce((sum, row) => ({ km: sum.km + row.km, minutes: sum.minutes + row.minutes, cost: sum.cost + row.cost, energy: sum.energy + row.sessions.length }),
    { km: 0, minutes: 0, cost: 0, energy: 0 });

  return <div className="statistics journeys">
    {suggestions.length > 0 && !draft && <section className="stat-chart">
      <h2>发现的出行</h2>
      <ul className="journey-list">{suggestions.map(row => <li key={row.from}><span>{period(row.from, row.to)} · {km(row.km)}</span>
        <button type="button" className="btn" onClick={() => edit(row.from, row.to)}>保存为旅途</button></li>)}</ul>
    </section>}
    {draft ? <form className="stat-chart journey-form" onSubmit={submit}>
      <h2>{data.journeys.some(journey => journey.id === draft.id) ? "编辑旅途" : "新建旅途"}</h2>
      <label>名称<input type="text" required maxLength={40} value={draft.name} placeholder="如 国庆自驾" onChange={change("name")} /></label>
      <label>开始<input type="date" required value={draft.from} max={draft.to} onChange={change("from")} /></label>
      <label>结束<input type="date" required value={draft.to} min={draft.from} onChange={change("to")} /></label>
      <label className="wide">备注<textarea rows={3} maxLength={500} value={draft.note} onChange={change("note")} /></label>
      {problem && <p className="problem wide" role="alert">{problem}</p>}
      <div className="wide journey-actions"><button className="btn" disabled={busy}>保存</button>
        <button type="button" className="btn ghost" onClick={() => { setDraft(null); setProblem(""); }}>取消</button></div>
    </form> : <div className="timeline-filters-row" role="group" aria-label="旅途">
      {journeys.map(journey => <button key={journey.id} type="button" aria-pressed={journey === current}
        className={"timeline-preset" + (journey === current ? " active" : "")} onClick={() => setSelected(journey.id)}>{journey.name}</button>)}
      <button type="button" className="timeline-preset" onClick={() => edit(shanghaiToday(), shanghaiToday())}>新建旅途</button>
    </div>}
    {!draft && problem && <p className="problem" role="alert">{problem}</p>}
    {!current && !draft && <p className="empty-state">还没有旅途。可以选日期新建；离家过夜且超过 150 km 的出行会自动列在这里。</p>}
    {current && !draft && <section className="stat-chart">
      <header className="places-head"><h2>{current.name}</h2><div className="journey-actions">
        <button type="button" className="btn" onClick={() => setDraft(current)}>编辑</button>
        <button type="button" className="btn ghost" disabled={busy} onClick={() => {
          if (confirm(`删除旅途“${current.name}”？行程记录不受影响。`)) void store(data.journeys.filter(journey => journey !== current), null);
        }}>删除</button></div></header>
      <p className="stat-note">{period(current.from, current.to)}</p>
      {current.note && <p>{current.note}</p>}
      <dl className="stat-tiles plain">
        <div><dt>里程</dt><dd>{km(total.km)}</dd></div><div><dt>行驶时间</dt><dd>{durationText(total.minutes)}</dd></div>
        <div><dt>补能</dt><dd>{total.energy} 次</dd><dd className="stat-note">¥{total.cost.toFixed(0)}</dd></div>
      </dl>
      {days.length ? <><JourneyMap days={days} tiles={data.tiles} />
        <ol className="journey-days">{days.map((row, i) => <li key={row.day} style={{ borderColor: COLORS[i % COLORS.length] }}>
          <h3>第 {i + 1} 天 · {dayName(row.day)}<small>{row.drives.length ? ` ${km(row.km)} · ${durationText(row.minutes)}` : " 没有行驶"}</small></h3>
          <ul>{[...row.drives.map(drive => ({ at: drive.startAt, text: `行驶 ${km(drive.distanceKm)}，${durationText(drive.durationMin)}` })),
            ...row.sessions.map(session => ({ at: session.startAt, text: `${session.kind === "swap" ? "换电" : "充电"}${session.stationName || session.geofenceName ? ` · ${session.stationName || session.geofenceName}` : ""}${session.cost === null ? "" : `，¥${session.cost.toFixed(0)}`}` })),
          ].sort((a, b) => a.at - b.at).map((entry, n) => <li key={n}><time>{fmtClock(entry.at)}</time>{entry.text}</li>)}</ul>
        </li>)}</ol></> : <p className="empty-state">这段时间没有行程或补能记录。</p>}
    </section>}
  </div>;
}
