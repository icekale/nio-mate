import { locale, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useMemo, useState } from "react";
import L from "leaflet";
import "leaflet/dist/leaflet.css";
import { CircleMarker, MapContainer, Polyline, TileLayer, Tooltip } from "react-leaflet";
import { getJson } from "../lib/battery";
import { MAP_TILES, mapPoint } from "../lib/map-tiles";
import { mapOf, type TrackMap } from "../lib/tracks";
import { lastDays, shanghaiToday } from "../lib/usage";
import { fmtTime } from "../lib/vehicle";
import { DailyPathMap } from "./DailyPathMap";
import { LoadNote, useLoaded } from "./SimpleCharts";

const RANGES = { recent: t`近 30 天`, year: t`今年`, all: t`全部` };
type Range = keyof typeof RANGES;
// 底图始终是浅色，颜色不随深色模式变化；与统计页的充电、换电同色
const KINDS = { charge: { label: t`充电`, color: "#00a3a3" }, swap: { label: t`换电`, color: "#b45309" } };
const TRACK = "#2563eb";
const km = (value: number) => value.toLocaleString(locale, { maximumFractionDigits: value < 100 ? 1 : 0 });

export function TracksMap({ stamp, current }: { stamp: unknown; current?: { lat: number; lng: number; ts: number } | null }) {
  const { data, error } = useLoaded(() => getJson<TrackMap>("/api/tracks", "map"), stamp);
  const [range, setRange] = useState<Range>("all");
  const today = shanghaiToday();
  const shown = useMemo(() => data && mapOf(data, range === "all" ? null : range === "year" ? today.slice(0, 4) : lastDays(30, today)), [data, range, today]);
  const lines = useMemo(() => (shown?.tracks ?? []).map(track => ({ ...track, points: track.points.map(([lat, lng]) => mapPoint(lat, lng)) })), [shown]);
  const spots = useMemo(() => (shown?.spots ?? []).map(spot => ({ ...spot, center: mapPoint(spot.lat, spot.lng) })), [shown]);
  if (!data || !shown) return <LoadNote error={error} />;

  const all = [...lines.flatMap(track => track.points), ...spots.map(spot => spot.center)];
  const count = (kind: keyof typeof KINDS) => spots.filter(spot => spot.kind === kind).length;
  return <><div className="statistics tracks">{error && <LoadNote error={error} kept />}<section className="stat-chart">
    <header className="places-head">
      <h2>{t`轨迹与补能地点`}</h2>
      <div className="timeline-filters-row" role="group" aria-label={t`地图时间`}>
        {(Object.keys(RANGES) as Range[]).map(key => <button key={key} type="button" aria-pressed={range === key}
          className={"timeline-preset" + (range === key ? " active" : "")} onClick={() => setRange(key)}>{RANGES[key]}</button>)}
      </div>
    </header>
    {all.length > 0 ? <>
      <ul className="stat-legend">
        <li>{say`${<i style={{ background: TRACK }} />}行程 ${lines.length} 次，共 ${km(lines.reduce((sum, track) => sum + track.distanceKm, 0))} km`}</li>
        {(Object.keys(KINDS) as Array<keyof typeof KINDS>).map(kind => count(kind) > 0 &&
          <li key={kind}>{say`${<i style={{ background: KINDS[kind].color }} />}${KINDS[kind].label}地点 ${count(kind)} 个`}</li>)}
      </ul>
      <MapContainer key={range} bounds={L.latLngBounds(all).pad(0.1)} className="map places-map" scrollWheelZoom maxZoom={17} preferCanvas>
        <TileLayer {...MAP_TILES} />
        {lines.map(track => <Polyline key={track.startAt} positions={track.points} pathOptions={{ color: TRACK, weight: 4, opacity: 0.55 }}>
          <Tooltip sticky>{fmtTime(track.startAt)} · {km(track.distanceKm)} km</Tooltip></Polyline>)}
        {spots.map(spot => <CircleMarker key={`${spot.kind}-${spot.lat}-${spot.lng}`} center={spot.center} radius={Math.min(14, 7 + spot.count)}
          pathOptions={{ color: "#fff", weight: 2, fillColor: KINDS[spot.kind].color, fillOpacity: 0.9 }}>
          <Tooltip>{t`${spot.place ? `${spot.place} · ` : ""}${KINDS[spot.kind].label} ${spot.count} 次 · 最近 ${fmtTime(spot.lastAt)}`}</Tooltip></CircleMarker>)}
      </MapContainer>
    </> : <p className="empty-state">{t`这段时间没有带位置的行程或补能记录。`}</p>}
    {shown.unplaced > 0 && <p className="stat-note">{t`另有 ${shown.unplaced} 次补能没有位置记录，标不出来。蔚来的换电订单里只有站名，没有坐标。`}</p>}
  </section></div><DailyPathMap tracks={data.tracks} stamp={stamp} current={current} /></>;
}
