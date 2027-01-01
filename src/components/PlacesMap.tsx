import { t } from "../../apps/web/i18n.js";
import { useEffect, useMemo } from "react";
import L from "leaflet";
import "leaflet/dist/leaflet.css";
import { CircleMarker, MapContainer, Pane, Polyline, TileLayer, Tooltip, useMap, useMapEvents, ZoomControl } from "react-leaflet";
import { MAP_TILES, mapPoint } from "../lib/map-tiles";
import type { Place, Route } from "../lib/places";

/** 去得多的地点先标在图上，几年下来有上千个 */
const PLACES_ON_MAP = 500;
// 底图始终是浅色，颜色不随深色模式变化；路线与行程地图同色
const PLACE = "#00a3a3";
const PICKED = "#005e69";
const ROUTE = "#2563eb";
/** 手指点不准小圆点 */
const SMALLEST = L.Browser.mobile ? 9 : 7;

type Point = [number, number];
/** 让地图移到能看见这些位置的地方；每次要移动就给一个新的 */
export interface Aim { points: Point[] }
/** `places`、`routes` 是在列表里的位置 */
export interface Lit { places: Set<number>; routes: Set<number> }

const pointOf = ({ lat, lng }: { lat: number; lng: number }) => mapPoint(lat, lng);
const onMap = (points: Point[]) => points.map(([lat, lng]) => mapPoint(lat, lng));

function Move({ aim, onDrag, onEmpty }: { aim: Aim | null; onDrag: () => void; onEmpty: () => void }) {
  const map = useMap();
  useMapEvents({ dragstart: onDrag, click: onEmpty });
  useEffect(() => {
    if (!aim) return;
    const animate = !matchMedia("(prefers-reduced-motion: reduce)").matches;
    const points = onMap(aim.points);
    if (points.length === 1) map.setView(points[0], Math.min(16, Math.max(13, map.getZoom())), { animate });
    // 上面和两边留出地名的位置
    else map.fitBounds(L.latLngBounds(points), { paddingTopLeft: [70, 64], paddingBottomRight: [70, 28], maxZoom: 15, animate });
  }, [map, aim]);
  return null;
}

/** 画出 `drawn` 这些路线，按 `ways` 里实际走过的路；没有轨迹的用虚线连起点和终点。有 `lit` 时其他地点变淡，`picked` 标出名称 */
export function PlacesMap({ places, routes, ways, drawn, names, start, aim, lit, picked, onPlace, onRoute, onDrag, onEmpty }: {
  places: Place[]; routes: Route[]; ways: Map<number, Point[]>; drawn: number[]; names: string[]; start: Place[]; aim: Aim | null; lit: Lit | null; picked: number[];
  onPlace: (index: number) => void; onRoute: (index: number) => void; onDrag: () => void; onEmpty: () => void;
}) {
  const most = places[0].visits;
  const lines = useMemo(() => new Map([...ways].map(([i, way]) => [i, onMap(way)])), [ways]);
  const alone = lit?.routes.size === 1 ? lines.get(drawn[0]) : undefined;
  return <MapContainer bounds={L.latLngBounds(start.map(pointOf)).pad(0.15)} boundsOptions={{ maxZoom: 15 }} className="map places-map" scrollWheelZoom maxZoom={17} zoomControl={false}>
    <TileLayer {...MAP_TILES} />
    <ZoomControl position="bottomleft" zoomInTitle={t`放大`} zoomOutTitle={t`缩小`} />
    <Move aim={aim} onDrag={onDrag} onEmpty={onEmpty} />
    {/* 底图上的地铁线也是彩色的，单独看一条路线时描一道白边 */}
    {alone && <Polyline key={`edge-${drawn[0]}`} positions={alone} pathOptions={{ color: "#fff", weight: 10, opacity: 0.9 }} interactive={false} />}
    {drawn.map(i => {
      const route = routes[i], line = lines.get(i);
      return <Polyline key={`${route.from}-${route.to}-${!line}`} positions={line ?? [pointOf(places[route.from]), pointOf(places[route.to])]} bubblingMouseEvents={false}
        pathOptions={{ color: ROUTE, weight: alone ? 5 : Math.min(5, 2 + route.count / 8), opacity: lit ? 0.75 : 0.4, dashArray: line ? undefined : "3 9" }} eventHandlers={{ click: () => onRoute(i) }}>
        <Tooltip sticky>{t`${names[route.from]} → ${names[route.to]} · ${route.count} 次`}</Tooltip></Polyline>;
    })}
    {/* 地点单独一层，始终在路线上面；名称不放进这一层，否则会被圆点盖住 */}
    <Pane name="places" style={{ zIndex: 450 }}>
      {places.map((place, i) => {
        const chosen = picked.includes(i);
        if (i >= PLACES_ON_MAP && !lit?.places.has(i)) return null;
        const radius = SMALLEST + 9 * Math.sqrt(place.visits / most);
        const faded = lit !== null && !lit.places.has(i);
        return <CircleMarker key={i} center={pointOf(place)} radius={radius} bubblingMouseEvents={false} eventHandlers={{ click: () => onPlace(i) }}
          pathOptions={{ color: "#fff", weight: chosen ? 3 : 1.5, opacity: faded ? 0.4 : 1, fillColor: chosen ? PICKED : PLACE, fillOpacity: faded ? 0.25 : chosen ? 1 : 0.85 }}>
          <Tooltip key={String(chosen)} pane="tooltipPane" permanent={chosen} direction="top" offset={[0, -radius]}>{names[i]}{chosen ? "" : t` · ${place.visits} 次`}</Tooltip></CircleMarker>;
      })}
    </Pane>
  </MapContainer>;
}
