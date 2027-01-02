import { t } from "../../apps/web/i18n.js";
import { Fragment, useCallback, useEffect, useMemo, useState } from "react";
import L from "leaflet";
import "leaflet/dist/leaflet.css";
import { Circle, CircleMarker, MapContainer, TileLayer, Tooltip, useMap, useMapEvents, ZoomControl } from "react-leaflet";
import { labelSides, zoomFor, type Geofence, type Side } from "../lib/geofences";
import { MAP_TILES, mapPoint } from "../lib/map-tiles";

// 底图始终是浅色，颜色不随深色模式变化；和「地点与足迹」选中的地点同色
const FENCE = "#00676e";
const DOT = L.Browser.mobile ? 8 : 7;
const OFFSET: Record<Side, [number, number]> = { right: [4, 0], left: [-4, 0], top: [0, -4], bottom: [0, 4] };
const LONGEST = 176;

const pointOf = ({ lat, lng }: Geofence) => mapPoint(lat, lng);
let pen: CanvasRenderingContext2D | null = null;
function widthOf(name: string): number {
  pen ??= document.createElement("canvas").getContext("2d");
  if (!pen) return LONGEST;
  pen.font = `500 13px ${getComputedStyle(document.body).fontFamily}`;
  return Math.min(LONGEST, pen.measureText(name).width + 18);
}
const boundsOf = (fences: Geofence[]) => fences.slice(1).reduce((all, fence) => all.extend(L.latLng(pointOf(fence)).toBounds(fence.radiusM * 2)),
  L.latLng(pointOf(fences[0])).toBounds(fences[0].radiusM * 2));
const FIT = { paddingTopLeft: [40, 56] as [number, number], paddingBottomRight: [60, 36] as [number, number], maxZoom: 15 };

/** 每次要移动就给一个新的：看清一个围栏，或放得下几个 */
export type FenceAim = { fence: Geofence } | { fences: Geofence[] };

function Move({ aim, onEmpty }: { aim: FenceAim | null; onEmpty: () => void }) {
  const map = useMap();
  useMapEvents({ click: onEmpty });
  useEffect(() => {
    if (!aim) return;
    const animate = !matchMedia("(prefers-reduced-motion: reduce)").matches;
    if ("fence" in aim) map.setView(pointOf(aim.fence), zoomFor(aim.fence.radiusM, aim.fence.lat, map.getSize().y * 0.7), { animate });
    else map.fitBounds(boundsOf(aim.fences), { ...FIT, animate });
  }, [map, aim]);
  return null;
}

function Spots({ fences, picked, onPick }: { fences: Geofence[]; picked: string | null; onPick: (id: string) => void }) {
  const map = useMap();
  /** 选中的先写名称，其余按列表的顺序 */
  const order = useMemo(() => [...fences].sort((a, b) => Number(b.id === picked) - Number(a.id === picked)), [fences, picked]);
  const [sides, setSides] = useState<Map<string, Side | null>>(new Map());
  const write = useCallback(() => {
    const spots = order.map(fence => ({ ...map.latLngToContainerPoint(pointOf(fence)), width: widthOf(fence.name) }));
    const found = labelSides(spots.map(({ x, y, width }) => ({ x, y, width })), map.getSize());
    setSides(new Map(order.map((fence, i) => [fence.id, found[i]])));
  }, [map, order]);
  useMapEvents({ moveend: write, resize: write });
  useEffect(write, [write]);
  return <>{order.map(fence => {
    const chosen = fence.id === picked, side = sides.get(fence.id) ?? null, center = pointOf(fence);
    const click = { click: () => onPick(fence.id) };
    return <Fragment key={fence.id}>
      <Circle center={center} radius={fence.radiusM} bubblingMouseEvents={false} eventHandlers={click} pathOptions={{ color: FENCE, weight: chosen ? 2.5 : 1.5, fillColor: FENCE, fillOpacity: chosen ? 0.22 : 0.14 }} />
      <CircleMarker center={center} radius={DOT} bubblingMouseEvents={false} eventHandlers={click} pathOptions={{ color: "#fff", weight: chosen ? 3 : 2, fillColor: FENCE, fillOpacity: 1 }}>
        {/* 写不下的，指到圆点时才显示 */}
        <Tooltip key={side ?? "hover"} className="fence-name" permanent={side !== null} direction={side ?? "top"} offset={OFFSET[side ?? "top"]}>{fence.name}</Tooltip></CircleMarker>
    </Fragment>;
  })}</>;
}

export function GeofenceMap({ fences, start, aim, picked, onPick, onEmpty }: {
  fences: Geofence[]; /** 一开始要放得下的 */ start: Geofence[]; aim: FenceAim | null; picked: string | null; onPick: (id: string) => void; onEmpty: () => void;
}) {
  return <MapContainer bounds={boundsOf(start)} boundsOptions={FIT} className="map places-map" scrollWheelZoom maxZoom={17} zoomControl={false}>
    <TileLayer {...MAP_TILES} />
    <ZoomControl position="bottomleft" zoomInTitle={t`放大`} zoomOutTitle={t`缩小`} />
    <Move aim={aim} onEmpty={onEmpty} />
    <Spots fences={fences} picked={picked} onPick={onPick} />
  </MapContainer>;
}
