import { t } from "../../apps/web/i18n.js";
import { Fragment, useEffect, useMemo, useState, type CSSProperties } from "react";
import L from "leaflet";
import "leaflet/dist/leaflet.css";
import { CircleMarker, MapContainer, Marker, Polyline, TileLayer, Tooltip, useMap } from "react-leaflet";
import { dailyPaths, fetchDayDrives, LISTED_DAYS, type DayTrip } from "../lib/daily-paths";
import { dayLabel, fmtClock, localDayKey } from "../lib/date-utils";
import { MAP_TILES, mapPoint } from "../lib/map-tiles";
import { driveRoute } from "../lib/timeline";
import type { Track } from "../lib/tracks";
import { arrowsAlong, type Point } from "../lib/route-arrows";
import { isValidGps } from "../lib/vehicle";
import { LoadNote, useLoaded } from "./SimpleCharts";

// 底图始终是浅色，颜色不随深色模式变化
const TRIP_COLORS = ["#2563eb", "#dc2626", "#16a34a", "#9333ea", "#ea580c", "#0891b2"];
const START = "#16a34a", END = "#dc2626", HERE = "#7c3aed";
const colorOf = (order: number) => TRIP_COLORS[order % TRIP_COLORS.length];
const lengthText = (km: number) => km < 0.1 ? `${Math.round(km * 1000)} m` : `${km.toFixed(km < 10 ? 2 : 1)} km`;
const dot = (color: string, more = {}) => ({ color, fillColor: color, fillOpacity: 0.9, weight: 2, ...more });

/** `line` 是地图上的坐标 */
type Drawn = DayTrip & { line: Point[] };
type Here = { lat: number; lng: number; ts: number };

const arrowIcon = (turn: number, color: string) => L.divIcon({
  className: "path-arrow-icon", iconSize: [20, 20], iconAnchor: [10, 10],
  html: `<svg class="path-arrow-svg" viewBox="0 0 20 20" width="20" height="20" style="transform:rotate(${turn}deg)" aria-hidden="true"><path d="M10 2.5 16.5 17 10 13.8 3.5 17z" fill="${color}" stroke="#fff" stroke-width="1.5" stroke-linejoin="round"/></svg>`,
});

/** 画面对准这些点。地图刚放进页面时可能还没有大小，有了再对 */
function Focus({ on }: { on: Point[] }) {
  const map = useMap();
  // 每分钟会重新读一次。路线没有变就不动地图，用户可能正在拖着看
  const where = [on.length, on[0], on[on.length - 1]].join();
  useEffect(() => {
    const look = () => {
      map.invalidateSize({ animate: false });
      if (!map.getSize().x) return false;
      // 换日子会换一张地图，动画没放完就拆掉会报错
      map.fitBounds(L.latLngBounds(on), { padding: [28, 28], maxZoom: on.length > 1 ? 16 : 15, animate: false });
      return true;
    };
    if (look()) return;
    const sized = new ResizeObserver(() => { if (look()) sized.disconnect(); });
    sized.observe(map.getContainer());
    return () => sized.disconnect();
  }, [map, where]);
  return null;
}

/** 选中的一段：画得粗一些，加上箭头和起点、终点 */
function Shown({ trip: { index, drive, line }, color }: { trip: Drawn; color: string }) {
  const arrows = useMemo(() => arrowsAlong(line).map(({ at, turn }) => ({ at, icon: arrowIcon(turn, color) })), [line, color]);
  const end = (at: Point, tone: string, label: string, time: number) => <CircleMarker center={at} radius={7} pathOptions={dot(tone)}>
    <Tooltip direction="top" offset={[0, -4]}>{t`第 ${index} 段 · ${label} · ${fmtClock(time)}`}</Tooltip>
  </CircleMarker>;
  return <>
    {arrows.map(({ at, icon }, i) => <Marker key={i} position={at} icon={icon} interactive={false} />)}
    {end(line[0], START, t`起点`, drive.startAt)}
    {end(line[line.length - 1], END, t`终点`, drive.endAt)}
  </>;
}

function DayMap({ trips, shown, here }: { trips: Drawn[]; shown: Drawn; here: Point | null }) {
  const whole = useMemo(() => trips.flatMap(trip => trip.line), [trips]);
  return <div className="map-wrap path-map-wrap">
    <MapContainer center={whole[0]} zoom={14} scrollWheelZoom className="map path-map">
      <TileLayer {...MAP_TILES} />
      <Focus on={shown.line.length ? shown.line : whole} />
      {trips.map((trip, i) => trip.line.length > 1 && <Fragment key={trip.index}>
        <Polyline positions={trip.line} pathOptions={{ color: colorOf(i), ...(trip === shown ? { weight: 6, opacity: 0.95 } : { weight: 3, opacity: 0.28 }) }} />
        {trip === shown && <Shown trip={trip} color={colorOf(i)} />}
      </Fragment>)}
      {here && <CircleMarker center={here} radius={9} pathOptions={dot(HERE, { fillOpacity: 0.35, weight: 3 })}><Tooltip direction="top">{t`当前位置`}</Tooltip></CircleMarker>}
    </MapContainer>
  </div>;
}

/** 一天的几段行程和它们的路线 */
function Day({ trips, here }: { trips: Drawn[]; here: Point | null }) {
  const [picked, setPicked] = useState(1);
  /** 鼠标移到哪一段上，先看看它 */
  const [hovered, setHovered] = useState<number | null>(null);
  const trip = trips.find(({ index }) => index === picked) ?? trips[0];
  const shown = trips.find(({ index }) => index === hovered) ?? trip;
  const { index, drive } = trip, route = driveRoute(drive);
  return <>
    <div className="path-trip-tabs" role="tablist" aria-label={t`选择行程段`}>
      {trips.map((each, i) => <button key={each.index} type="button" role="tab" aria-selected={each === trip} style={{ "--trip-color": colorOf(i) } as CSSProperties}
        className={`path-trip-tab${each === trip ? " active" : ""}${each === shown ? " highlighted" : ""}`}
        onClick={() => setPicked(each.index)} onMouseEnter={() => setHovered(each.index)} onMouseLeave={() => setHovered(null)}>
        <span className="path-trip-tab-dot" aria-hidden="true" />
        <span className="path-trip-tab-title">{t`第${each.index}段`}</span>
        <span className="path-trip-tab-meta">{lengthText(each.drive.distanceKm)}</span>
      </button>)}
    </div>
    <p className="path-trip-detail-inline muted">{t`第 ${index} 段 · ${fmtClock(drive.startAt)} → ${fmtClock(drive.endAt)} · ${lengthText(drive.distanceKm)}`}
      {route && ` · ${route}`}{trip.line.length < 2 && t` · 这一段还没有路线`}</p>
    {trips.some(({ line }) => line.length > 0) && <DayMap trips={trips} shown={shown} here={here} />}
  </>;
}

/** 每日行驶路径：选一天，再选一段，在地图上看怎么开的 */
export function DailyPathMap({ tracks, stamp, current }: {
  /** 每次行程的路线，和上面的「轨迹与补能地点」是同一份 */
  tracks: Track[];
  stamp: unknown;
  current?: Here | null;
}) {
  const { data: drives, error } = useLoaded(fetchDayDrives, stamp);
  const [open, setOpen] = useState(true);
  /** 选过的那天；没选过，或者它已经不在列表里时，是最近的一天 */
  const [picked, setPicked] = useState("");
  const paths = useMemo(() => dailyPaths(drives ?? [], tracks).map(path => ({
    ...path, trips: path.trips.map((trip): Drawn => ({ ...trip, line: trip.points.map(([lat, lng]) => mapPoint(lat, lng)) })),
  })), [drives, tracks]);
  const path = paths.find(({ day }) => day === picked) ?? paths[0];
  const total = ({ trips, distanceKm }: typeof path) => t`${trips.length} 段 · ${lengthText(distanceKm)}`;
  const here = path && current && isValidGps(current.lat, current.lng) && localDayKey(current.ts) === path.day ? mapPoint(current.lat, current.lng) : null;

  return <details className="trend-drawer path-drawer" open={open} onToggle={event => setOpen(event.currentTarget.open)}>
    <summary><span>{t`每日行驶路径`}</span>
      <span className="drawer-summary-meta">{path ? t`${dayLabel(path.day)} · ${path.trips.length} 段 · ${lengthText(path.distanceKm)}` : drives && t`最近没有行驶`}</span></summary>
    {/* 收起时把地图拿掉：藏着的地图没有大小，再打开时会画错 */}
    {open && <>
      {(error || !drives) && <LoadNote error={error} kept={drives !== null} />}
      {drives && !path && <p className="muted path-empty">{t`还没有行程。开车后，当天的路径会画在这里。`}</p>}
      {path && <>
        <p className="muted path-empty">{t`列出最近 ${LISTED_DAYS} 个有行程的日子，更早的在「行程记录」里看。`}</p>
        <div className="path-day-tabs" role="tablist" aria-label={t`选择日期`}>
          {paths.map(each => <button key={each.day} type="button" role="tab" aria-selected={each === path} className={"path-day-tab" + (each === path ? " active" : "")} onClick={() => setPicked(each.day)}>
            <span className="path-day-tab-label">{dayLabel(each.day)}</span><span className="path-day-tab-meta">{total(each)}</span>
          </button>)}
        </div>
        <Day key={path.day} trips={path.trips} here={here} />
      </>}
    </>}
  </details>;
}
