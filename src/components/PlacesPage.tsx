import { useEffect, useMemo, useState } from "react";
import L from "leaflet";
import "leaflet/dist/leaflet.css";
import { CircleMarker, MapContainer, Polyline, TileLayer, Tooltip } from "react-leaflet";
import { getJson } from "../lib/battery";
import { wgs84ToGcj02 } from "../lib/gcj02";
import { getCachedGeocode, lookUpAddress } from "../lib/geocode-cache";
import { MAP_TILES, mapPoint } from "../lib/map-tiles";
import { durationText, idlePerDay, orderStops, visitedCities, type Place, type PlaceHistory } from "../lib/places";
import { fetchChangeData } from "../lib/storage";
import { shanghaiToday } from "../lib/usage";
import { fmtTime } from "../lib/vehicle";
import { ParkingSpotCard } from "./ParkingSpotCard";
import { HourChart, useLoaded } from "./SimpleCharts";

const SHOWN = 12;
/** 去得多的地点先标在图上，几年下来有上千个 */
const ON_MAP = 500;
const SORTS = {
  visits: { label: "按次数", value: (place: Place) => place.visits },
  minutes: { label: "按停留", value: (place: Place) => place.minutes },
  recent: { label: "按最近", value: (place: Place) => place.lastAt },
  loss: { label: "按掉电", value: (place: Place) => idlePerDay(place) ?? -1 },
};
type Sort = keyof typeof SORTS;
/** 地址查询接口使用 GCJ-02 坐标 */
const gcj = (place: Place) => wgs84ToGcj02(place.lng, place.lat);

async function load() {
  const [history, orders] = await Promise.all([
    getJson<PlaceHistory>("/api/places", "history"), fetchChangeData(),
  ]);
  return { history, orders: orders?.resultData?.data ?? [] };
}

function PlacesMap({ history, names }: { history: PlaceHistory; names: string[] }) {
  const points = history.places.slice(0, ON_MAP).map(place => mapPoint(place.lat, place.lng));
  const most = history.places[0].visits;
  return <MapContainer bounds={L.latLngBounds(points).pad(0.15)} className="map places-map" scrollWheelZoom maxZoom={16}>
    <TileLayer {...MAP_TILES} />
    {history.routes.filter(route => route.from !== route.to && points[route.from] && points[route.to]).slice(0, 200).map(route => <Polyline key={`${route.from}-${route.to}`}
      positions={[points[route.from], points[route.to]]} pathOptions={{ color: "#0891b2", weight: Math.min(6, 1 + route.count / 3), opacity: 0.45 }} />)}
    {history.places.slice(0, ON_MAP).map((place, i) => <CircleMarker key={i} center={points[i]} radius={6 + 10 * Math.sqrt(place.visits / most)}
      pathOptions={{ color: "#fff", weight: 1.5, fillColor: "#00a3a3", fillOpacity: 0.8 }}>
      <Tooltip>{names[i]} · {place.visits} 次</Tooltip></CircleMarker>)}
  </MapContainer>;
}

export function PlacesPage({ stamp }: { stamp: unknown }) {
  const { data, error } = useLoaded(load, stamp);
  const [sort, setSort] = useState<Sort>("visits");
  const [all, setAll] = useState(false);
  const [found, setFound] = useState<Record<number, string>>({});
  const [searching, setSearching] = useState(false);
  const [problem, setProblem] = useState("");
  const places = data?.history.places;
  useEffect(() => {
    if (!places) return;
    setFound(Object.fromEntries(places.flatMap((place, i) => {
      const point = gcj(place);
      const known = place.address ?? getCachedGeocode(point.lat, point.lng);
      return known ? [[i, known]] : [];
    })));
  }, [places]);
  const names = useMemo(() => (places ?? []).map((place, i) => place.name ?? found[i] ?? `${place.lat.toFixed(4)}, ${place.lng.toFixed(4)}`), [places, found]);
  const cities = useMemo(() => visitedCities([...orderStops(data?.orders ?? []),
    ...Object.entries(found).flatMap(([i, address]) => { const place = places?.[Number(i)]; return place ? [{ address, firstAt: place.firstAt, lastAt: place.lastAt }] : []; })]), [data, places, found]);

  if (error) return <p className="problem" role="alert">{error}</p>;
  if (!data || !places) return <p className="muted" role="status">正在读取…</p>;
  const { history } = data;
  const unnamed = places.map((place, i) => ({ place, i })).filter(({ place, i }) => !place.name && !found[i]);
  const waiting = history.unmapped ?? 0;
  const search = async () => {
    setSearching(true);
    setProblem("");
    try {
      for (const { place, i } of unnamed.slice(0, 30)) {
        const point = gcj(place);
        const label = await lookUpAddress(point.lat, point.lng);
        setFound(prev => ({ ...prev, [i]: label }));
        // 高德限制每秒的查询次数；OpenStreetMap 由后台控制为每秒一次
        await new Promise(resolve => setTimeout(resolve, 400));
      }
    } catch (err) {
      setProblem(err instanceof Error ? err.message : "地名查询失败，请稍后重试");
    }
    setSearching(false);
  };
  const order = places.map((_, i) => i).sort((a, b) => SORTS[sort].value(places[b]) - SORTS[sort].value(places[a]));
  const cityCount = cities.reduce((sum, row) => sum + row.cities.length, 0);

  return <div className="statistics">
    <ParkingSpotCard stamp={stamp} />
    <section className="stat-chart">
      <h2>我的足迹</h2>
      <p className="stat-note">{[places.length ? `停留过 ${places.length} 个地点` : "", cityCount ? `到过 ${cities.length} 个省级地区的 ${cityCount} 个城市` : ""].filter(Boolean).join("，") || "还没有记录"}</p>
      {cities.length > 0 && <ul className="city-list">{cities.map(row => <li key={row.province}><b>{row.province}</b>{row.cities.map(city => city.name).join("、")}</li>)}</ul>}
      {cities.length > 0 && <p className="stat-note">城市来自服务订单里的地址，以及知道地名的停留地点。</p>}
      {cities.length > 0 && <details className="city-dates">
        <summary>哪天到过这些城市</summary>
        <table>
          <thead><tr>{["城市", "第一次", "最近一次"].map(name => <th key={name} scope="col">{name}</th>)}</tr></thead>
          <tbody>{cities.flatMap(row => row.cities).sort((a, b) => b.firstAt - a.firstAt).map(city => <tr key={city.name}>
            <th scope="row">{city.name}</th>{[city.firstAt, city.lastAt].map((at, i) => <td key={i}>{shanghaiToday(at).replaceAll("-", "/")}</td>)}</tr>)}</tbody>
        </table>
        <p className="stat-note">{waiting > 0 ? "以前的行程还没读完，日期可能会变早。" : "最早到有记录的行程和订单为止。"}</p>
      </details>}
      {waiting > 0 && <p className="stat-note" role="status">正在从蔚来读取以前的路线，还有 {waiting.toLocaleString("zh-CN")} 段行程，地点会继续增加。</p>}
      {places.length > 0 && <PlacesMap history={history} names={names} />}
    </section>
    {places.length > 0 ? <div className="stat-charts">
      <section className="stat-chart">
        <header className="places-head">
          <h2>常去地点</h2>
          <div className="timeline-filters-row" role="group" aria-label="地点排序">
            {(Object.keys(SORTS) as Sort[]).map(key => <button key={key} type="button" aria-pressed={sort === key}
              className={"timeline-preset" + (sort === key ? " active" : "")} onClick={() => setSort(key)}>{SORTS[key].label}</button>)}
          </div>
        </header>
        {unnamed.length > 0 && <p className="stat-note"><button type="button" className="timeline-preset" disabled={searching} onClick={() => void search()}>
          {searching ? "正在查询…" : `查询 ${Math.min(30, unnamed.length)} 个地点的地名`}</button> 会把这些坐标发送给 OpenStreetMap；填写了高德 Key 时发送给高德。</p>}
        {problem && <p className="problem" role="alert">{problem}</p>}
        {Object.keys(found).length > 0 && <p className="stat-note">地名数据：© <a href="https://www.openstreetmap.org/copyright" target="_blank" rel="noreferrer">OpenStreetMap 贡献者</a>，或高德地图</p>}
        <ol className="stat-stations">
          {(all ? order : order.slice(0, SHOWN)).map(i => {
            const place = places[i];
            const loss = idlePerDay(place);
            return <li key={i}><details>
              <summary><span>{names[i]}</span><small>{sort !== "loss" ? `${place.visits} 次` : loss === null ? "停不满 12 小时，算不准" : `每天掉 ${loss.toFixed(1)}%`} · {durationText(place.minutes)}</small></summary>
              <dl className="place-facts">
                <div><dt>平均停留</dt><dd>{durationText(place.minutes / place.visits)}</dd></div>
                <div><dt>停放掉电</dt><dd>{loss === null ? "—" : `每天约 ${loss.toFixed(1)}%`}</dd></div>
                <div><dt>第一次</dt><dd>{fmtTime(place.firstAt)}</dd></div>
                <div><dt>最近</dt><dd>{fmtTime(place.lastAt)}</dd></div>
              </dl>
              <p className="stat-note">到达时间</p><HourChart hours={place.arrivals} label="到达时间" />
              {!place.name && <p className="stat-note">在「地理围栏」中为它新建围栏，可以命名、计费和提醒。坐标 {place.lat.toFixed(5)}, {place.lng.toFixed(5)}</p>}
            </details></li>;
          })}
        </ol>
        {places.length > SHOWN && <button type="button" className="timeline-preset" aria-expanded={all} onClick={() => setAll(!all)}>{all ? "收起" : `显示全部 ${places.length} 个地点`}</button>}
      </section>
      <section className="stat-chart">
        <h2>常走路线</h2>
        {history.routes.length ? <ol className="route-list">{history.routes.slice(0, 10).map(route => <li key={`${route.from}-${route.to}`}>
          <span>{names[route.from]} → {names[route.to]}</span>
          <small>{route.count} 次 · 平均 {route.averageKm.toFixed(1)} km · {route.averageMinutes} 分钟</small></li>)}</ol>
          : <p className="empty-state">还没有行程记录。</p>}
      </section>
    </div> : <p className="empty-state">记录到停车后，常去地点会显示在这里。</p>}
  </div>;
}
