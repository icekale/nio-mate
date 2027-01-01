import { t } from "../../apps/web/i18n.js";
import { useEffect, useMemo } from "react";
import L from "leaflet";
import "leaflet/dist/leaflet.css";
import { CircleMarker, MapContainer, Pane, Polyline, TileLayer, Tooltip, useMap, useMapEvents, ZoomControl } from "react-leaflet";
import { MAP_TILES } from "../lib/map-tiles";
import { STATION_KINDS, type MapPoint, type MapStation, type RoutePlan } from "../lib/station-map";

// 底图始终是浅色，颜色不随深色模式变化
const CLOSED = "#9ca3af";
const CAR = "#e11d48";
const ROUTE = "#2563eb";
/** 手指点不准小圆点 */
const DOT = L.Browser.mobile ? 9 : 7;

/** 让地图移到看得见这些位置的地方；每次要移动就给一个新的 */
export interface StationAim { points: MapPoint[]; zoom?: number }
/** `corner` 为中心到角落的距离，单位公里 */
export interface MapView { center: MapPoint; corner: number }

function Move({ aim, onView, onEmpty }: { aim: StationAim | null; onView: (view: MapView) => void; onEmpty: () => void }) {
  const tell = () => {
    const center = map.getCenter();
    onView({ center: { lat: center.lat, lng: center.lng }, corner: center.distanceTo(map.getBounds().getNorthEast()) / 1000 });
  };
  const map = useMapEvents({ moveend: tell, resize: tell, click: onEmpty });
  useEffect(() => {
    if (!aim?.points.length) return;
    const animate = !matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (aim.points.length === 1) map.setView(aim.points[0], aim.zoom ?? Math.max(13, map.getZoom()), { animate });
    else map.fitBounds(L.latLngBounds(aim.points), { padding: [48, 48], maxZoom: 15, animate });
  }, [map, aim]);
  return null;
}

/** 换路线时重画，不留上一条的线 */
function Way({ plan }: { plan: RoutePlan }) {
  const map = useMap();
  // 几千个点按当前屏幕抽稀，由 Leaflet 处理；换一条时整条重画
  useEffect(() => { map.closePopup(); }, [map, plan]);
  return <>
    <Polyline positions={plan.line} pathOptions={{ color: "#fff", weight: 9, opacity: 0.9 }} interactive={false} />
    <Polyline positions={plan.line} pathOptions={{ color: ROUTE, weight: 5, opacity: 0.85 }} interactive={false} />
  </>;
}

export function StationsMap({ start, car, stations, picked, plan, stop, aim, onStation, onStop, onView, onEmpty }: {
  start: { center: MapPoint; zoom: number }; car: MapPoint | null; stations: MapStation[]; picked: MapStation | null;
  plan: RoutePlan | null; stop: number; aim: StationAim | null;
  onStation: (station: MapStation) => void; onStop: (index: number) => void; onView: (view: MapView) => void; onEmpty: () => void;
}) {
  // 去得多的种类后画，压在其他品牌上面
  const ordered = useMemo(() => [...stations].sort((a, b) => Number(b.kind === "other") - Number(a.kind === "other") || b.km - a.km), [stations]);
  return <MapContainer center={start.center} zoom={start.zoom} className="map places-map" scrollWheelZoom maxZoom={18} zoomControl={false}>
    <TileLayer {...MAP_TILES} />
    <ZoomControl position="bottomleft" zoomInTitle={t`放大`} zoomOutTitle={t`缩小`} />
    <Move aim={aim} onView={onView} onEmpty={onEmpty} />
    {plan && <Way key={plan.line.length + (plan.label ?? "")} plan={plan} />}
    <Pane name="stations" style={{ zIndex: 450 }}>
      {!plan && ordered.map(station => {
        const chosen = station.id === picked?.id;
        const radius = (station.kind === "other" ? DOT - 2 : DOT) + (chosen ? 3 : 0);
        return <CircleMarker key={station.id} center={station} radius={radius} bubblingMouseEvents={false} eventHandlers={{ click: () => onStation(station) }}
          pathOptions={{ color: "#fff", weight: chosen ? 3 : 1.5, fillColor: station.closed ? CLOSED : STATION_KINDS[station.kind].color, fillOpacity: 0.9 }}>
          <Tooltip key={String(chosen)} pane="tooltipPane" permanent={chosen} direction="top" offset={[0, -radius]}>{station.name}{station.closed ? ` · ${station.closed}` : ""}</Tooltip></CircleMarker>;
      })}
      {plan?.stops.map((item, i) => {
        const chosen = i === stop, color = item.kind === null ? ROUTE : STATION_KINDS[item.kind === "swap" ? "swap" : "nio"].color;
        return <CircleMarker key={i} center={item} radius={DOT + (chosen ? 4 : 2)} bubblingMouseEvents={false} eventHandlers={{ click: () => onStop(i) }}
          pathOptions={{ color: "#fff", weight: 2.5, fillColor: color, fillOpacity: 1 }}>
          <Tooltip key={String(chosen)} pane="tooltipPane" permanent={chosen} direction="top" offset={[0, -DOT]}>{item.name}</Tooltip></CircleMarker>;
      })}
      {car && <CircleMarker center={car} radius={DOT} interactive={false} pathOptions={{ color: "#fff", weight: 3, fillColor: CAR, fillOpacity: 1 }} />}
    </Pane>
  </MapContainer>;
}
