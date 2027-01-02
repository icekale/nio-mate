import { locale, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useEffect, useMemo, useRef, useState } from "react";
import { getJson } from "../lib/battery";
import { fmtSwapDate } from "../lib/change";
import { wgs84ToGcj02 } from "../lib/gcj02";
import { getCachedGeocode, lookUpAddress } from "../lib/geocode-cache";
import {
  durationText, idlePerDay, listPlaces, listRoutes, mainRoutes, orderStops, PLACE_SORTS, placeKey, routeWays, shortAddress, usualPlaces, visitedCities,
  type Place, type PlaceHistory, type PlaceSort,
} from "../lib/places";
import { fetchOrderCars, ordersOfCar } from "../lib/order-cars";
import { fetchChangeData } from "../lib/storage";
import type { TrackMap } from "../lib/tracks";
import { shanghaiToday } from "../lib/usage";
import { GeofenceEditor } from "./GeofenceEditor";
import { ParkingSpotCard } from "./ParkingSpotCard";
import { PlacesMap, type Aim, type Lit } from "./PlacesMap";
import { HourChart, LoadNote, useLoaded } from "./SimpleCharts";

/** 选中一个地点时最多画几条路线，家里通往几十个地方 */
const ROUTES_OF_PLACE = 12;
const ROUTES_ON_MAP = 100;
type Tab = "places" | "routes";
/** 选中的一个地点，或一条路线的起点和终点 */
type Picked = string[];
/** 地址查询接口使用 GCJ-02 坐标 */
const gcj = (place: Place) => wgs84ToGcj02(place.lng, place.lat);
const pointOf = (place: Place): [number, number] => [place.lat, place.lng];
const NO_WAYS = new Map<number, Array<[number, number]>>();
const dayText = (at: number) => shanghaiToday(at).replaceAll("-", "/");

async function load() {
  // 订单只用来补上到过的城市，读不到时其他内容照常显示。每份是整个账号的，别的车去过的不算
  const visits = Promise.all([fetchChangeData(), fetchOrderCars()]).then(([orders, cars]) => ordersOfCar(orders?.resultData?.data ?? [], cars), () => []);
  const [history, orders] = await Promise.all([getJson<PlaceHistory>("/api/places", "history"), visits]);
  return { history, orders };
}

function PlaceFacts({ place, address, title, onFence }: { place: Place; address: string | undefined; title: string; onFence: () => void }) {
  const loss = idlePerDay(place);
  return <div className="place-more">
    {address && address !== title && <p className="stat-note">{address}</p>}
    <dl className="place-facts">
      <div><dt>{t`平均停留`}</dt><dd>{durationText(place.minutes / place.visits)}</dd></div>
      <div><dt>{t`停放掉电`}</dt><dd>{loss === null ? t`停不满 12 小时，算不准` : t`每天约 ${loss.toFixed(1)}%`}</dd></div>
      <div><dt>{t`第一次`}</dt><dd>{fmtSwapDate(place.firstAt)}</dd></div>
      <div><dt>{t`最近`}</dt><dd>{fmtSwapDate(place.lastAt)}</dd></div>
    </dl>
    <p className="stat-note">{t`到达时间`}</p><HourChart hours={place.arrivals} label={t`到达时间`} />
    {!place.name && <div className="place-fence needs-operate"><button type="button" className="btn" onClick={onFence}>{t`设为围栏`}</button>
      <small>{t`可以起名字、算充电和停车花费，到达和离开时提醒。`}</small></div>}
  </div>;
}

/** 地图和列表：在哪一边点，另一边跟着变 */
function Explorer({ history, found, stamp, onChanged }: { history: PlaceHistory; found: Record<number, string>; stamp: unknown; /** 加了围栏，要重新读 */ onChanged: () => void }) {
  const { places, routes } = history;
  const [tab, setTab] = useState<Tab>("places");
  const [sort, setSort] = useState<PlaceSort>("visits");
  const [query, setQuery] = useState("");
  const [once, setOnce] = useState(false);
  const [picked, setPicked] = useState<Picked>([]);
  const usual = useMemo(() => usualPlaces(places), [places]);
  const [view, setView] = useState<"usual" | "all" | null>("usual");
  const [aim, setAim] = useState<Aim | null>(null);
  /** 正在设为围栏的地点 */
  const [fencing, setFencing] = useState<{ name: string; lat: number; lng: number } | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const main = useMemo(() => mainRoutes(routes), [routes]);
  // 几年的轨迹有两兆多，多了行程才重新读，不跟着每分钟的刷新
  const tracks = useLoaded(() => getJson<TrackMap>("/api/tracks", "map"), routes.reduce((sum, item) => sum + item.count, 0));
  const ways = useMemo(() => tracks.data && routeWays(places, routes, tracks.data.tracks), [places, routes, tracks.data]);
  const names = useMemo(() => places.map((place, i) => place.name ?? (found[i] ? shortAddress(found[i]) : `${place.lat.toFixed(4)}, ${place.lng.toFixed(4)}`)), [places, found]);
  const texts = useMemo(() => names.map((name, i) => `${name} ${found[i] ?? ""}`), [names, found]);
  const shown = useMemo(() => tab === "places" ? listPlaces(places, texts, sort, query) : listRoutes(routes, texts, query), [tab, places, routes, texts, sort, query]);

  // 每分钟会重新读取，位置可能变化，所以记住的是坐标
  const chosen = picked.map(key => places.findIndex(place => placeKey(place) === key));
  const route = chosen.length === 2 ? routes.findIndex(({ from, to }) => from === chosen[0] && to === chosen[1]) : -1;
  const place = chosen.length === 1 ? chosen[0] : -1;
  const lit = useMemo((): Lit | null => {
    if (route >= 0) return { places: new Set([routes[route].from, routes[route].to]), routes: new Set([route]) };
    if (place >= 0) {
      const touches = (i: number) => routes[i].from !== routes[i].to && (routes[i].from === place || routes[i].to === place);
      const often = main.filter(touches).slice(0, ROUTES_OF_PLACE);
      const own = often.length ? often : routes.map((_, i) => i).filter(touches).slice(0, ROUTES_OF_PLACE);
      return { places: new Set([place, ...own.flatMap(i => [routes[i].from, routes[i].to])]), routes: new Set(own) };
    }
    if (!query.trim()) return null;
    return tab === "places" ? { places: new Set(shown.often), routes: new Set() }
      : { places: new Set(shown.often.flatMap(i => [routes[i].from, routes[i].to])), routes: new Set(shown.often) };
  }, [place, route, routes, main, query, tab, shown]);

  // 选中后地图和这一项都要看得见：列表滚到这一项，手机上再让地图回到屏幕顶端
  useEffect(() => {
    const row = box.current?.querySelector<HTMLElement>(".place-list > .picked"), list = row?.parentElement;
    if (!row || !list) return;
    if (row.offsetTop < list.scrollTop || row.offsetTop + row.offsetHeight > list.scrollTop + list.clientHeight) list.scrollTop = row.offsetTop;
    const map = box.current!.firstElementChild!, stacked = list.getBoundingClientRect().top > map.getBoundingClientRect().bottom;
    map.scrollIntoView({ block: stacked ? "start" : "nearest", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
  }, [picked]);
  const pick = (next: Picked, from: "list" | "map") => {
    const same = next.join() === picked.join();
    setPicked(same ? [] : next);
    if (same) return;
    if (from === "list") {
      setView(null);
      const ends = next.map(key => places.findIndex(item => placeKey(item) === key));
      const way = next.length === 2 ? ways?.get(routes.findIndex(item => item.from === ends[0] && item.to === ends[1])) : undefined;
      setAim({ points: [...ends.map(i => pointOf(places[i])), ...way ?? []] });
      return;
    }
    // 地图上点到的可能不在列表里：换到对应的一栏，去掉搜索，展开收起的部分
    const rare = next.length === 1 ? places.find(item => placeKey(item) === next[0])?.visits === 1
      : routes.some(item => item.count === 1 && placeKey(places[item.from]) === next[0] && placeKey(places[item.to]) === next[1]);
    setTab(next.length === 1 ? "places" : "routes");
    setQuery("");
    if (rare) setOnce(true);
  };
  const routeKeys = (i: number) => [placeKey(places[routes[i].from]), placeKey(places[routes[i].to])];
  const look = (to: "usual" | "all") => { setView(to); setPicked([]); setAim({ points: (to === "usual" ? usual : places).map(pointOf) }); };
  // 轨迹读到以前不画线，免得先出现直线再变
  const drawn = ways ? (lit ? [...lit.routes] : main).slice(0, ROUTES_ON_MAP) : [];
  const rowNote = (item: Place) => {
    const loss = idlePerDay(item);
    return [t`${item.visits} 次‖到访`, t`共 ${durationText(item.minutes)}`,
      sort === "loss" ? loss === null ? t`掉电算不准` : t`每天掉 ${loss.toFixed(1)}%` : t`最近 ${dayText(item.lastAt)}`].join(" · ");
  };
  const rows = once ? [...shown.often, ...shown.once] : shown.often;
  const word = tab === "places" ? t`个只去过一次的地点` : t`条只走过一次的路线`;

  return <div className="places-explorer" ref={box}>
    <div className="places-map-box">
      <PlacesMap places={places} routes={routes} ways={ways ?? NO_WAYS} drawn={drawn} names={names} start={usual} aim={aim} lit={lit} picked={chosen.filter(i => i >= 0)}
        onPlace={i => pick([placeKey(places[i])], "map")} onRoute={i => pick(routeKeys(i), "map")} onDrag={() => setView(null)} onEmpty={() => setPicked([])} />
      {usual.length < places.length && <div className="places-view" role="group" aria-label={t`地图范围`}>
        {(["usual", "all"] as const).map(key => <button key={key} type="button" aria-pressed={view === key} onClick={() => look(key)}>{key === "usual" ? t`常去` : t`全部`}</button>)}
      </div>}
    </div>
    <div className="places-below">
      {tracks.error ? <p className="stat-note" role="status">{t`读不到行程的轨迹，地图上暂时没有路线。`}</p>
        : drawn.some(i => !ways?.has(i)) && <p className="stat-note">{t`虚线：没有这条路线的轨迹，只连起点和终点。`}</p>}
      <ParkingSpotCard stamp={stamp} />
    </div>
    <div className="places-panel">
      <div className="timeline-filters-row" role="group" aria-label={t`列表内容`}>
        {([["places", t`常去地点`], ["routes", t`常走路线`]] as const).map(([key, label]) => <button key={key} type="button" aria-pressed={tab === key}
          className={"timeline-preset" + (tab === key ? " active" : "")} onClick={() => { setTab(key); setPicked([]); setOnce(false); }}>{label}</button>)}
      </div>
      <div className="places-find">
        <input type="search" value={query} placeholder={t`搜索地名`} aria-label={t`搜索地名`} onChange={event => { setQuery(event.target.value); setPicked([]); }} />
        {tab === "places" && <select value={sort} aria-label={t`地点排序`} onChange={event => setSort(event.target.value as PlaceSort)}>
          {(Object.keys(PLACE_SORTS) as PlaceSort[]).map(key => <option key={key} value={key}>{PLACE_SORTS[key].label}</option>)}
        </select>}
      </div>
      <ol className="place-list">
        {tab === "places" ? rows.map(i => <li key={placeKey(places[i])} className={i === place ? "picked" : undefined}>
          <button type="button" aria-expanded={i === place} onClick={() => pick([placeKey(places[i])], "list")}><span>{names[i]}</span><small>{rowNote(places[i])}</small></button>
          {i === place && <PlaceFacts place={places[i]} address={found[i]} title={names[i]}
            onFence={() => setFencing({ name: found[i] ? names[i].slice(0, 80) : "", lat: places[i].lat, lng: places[i].lng })} />}
        </li>) : rows.map(i => <li key={routeKeys(i).join()} className={i === route ? "picked" : undefined}>
          <button type="button" aria-pressed={i === route} onClick={() => pick(routeKeys(i), "list")}><span>{names[routes[i].from]} → {names[routes[i].to]}</span>
            <small>{t`${routes[i].count} 次 · 平均 ${routes[i].averageKm.toFixed(1)} km · ${routes[i].averageMinutes} 分钟`}</small></button>
        </li>)}
        {rows.length === 0 && <li className="stat-note">{query.trim() ? t`没有找到，换个地名试试。` : t`还没有行程记录。`}</li>}
        {shown.once.length > 0 && <li><button type="button" className="place-once" aria-expanded={once} onClick={() => setOnce(!once)}>
          {once ? t`收起 ${shown.once.length} ${word}` : t`还有 ${shown.once.length} ${word}`}</button></li>}
      </ol>
    </div>
    {/* 围栏的中心可能移过，选中的地点跟着它 */}
    {fencing && <GeofenceEditor fence={fencing} onSaved={({ lat, lng }) => { setPicked([`${lat},${lng}`]); onChanged(); }} onClose={() => setFencing(null)} />}
  </div>;
}

export function PlacesPage({ stamp }: { stamp: unknown }) {
  const [version, setVersion] = useState(0);
  const { data, error } = useLoaded(load, stamp, version);
  const [found, setFound] = useState<Record<number, string>>({});
  /** 这次打开页面后查过的；地图上没有地名的也算，不再重复查 */
  const [asked, setAsked] = useState<ReadonlySet<string>>(new Set());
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
  const cities = useMemo(() => visitedCities([...orderStops(data?.orders ?? []),
    ...Object.entries(found).flatMap(([i, address]) => { const place = places?.[Number(i)]; return place ? [{ address, firstAt: place.firstAt, lastAt: place.lastAt }] : []; })]), [data, places, found]);

  if (!data || !places) return <LoadNote error={error} />;
  const { history } = data;
  // 以前查到的只存在这个浏览器里，再查一次就和记录存在一起，年度回顾和旅途也能用
  const unnamed = places.map((place, i) => ({ place, i })).filter(({ place }) => !place.name && !place.address && !asked.has(placeKey(place)));
  const waiting = history.unmapped ?? 0;
  const search = async () => {
    setSearching(true);
    setProblem("");
    try {
      for (const { place, i } of unnamed.slice(0, 30)) {
        const point = gcj(place);
        const label = await lookUpAddress(point.lat, point.lng);
        if (label) setFound(prev => ({ ...prev, [i]: label }));
        setAsked(prev => new Set(prev).add(placeKey(place)));
        // 高德限制每秒的查询次数；OpenStreetMap 由后台控制为每秒一次
        await new Promise(resolve => setTimeout(resolve, 400));
      }
    } catch (err) {
      setProblem(err instanceof Error ? err.message : t`地名查询失败，请稍后重试`);
    }
    setSearching(false);
  };
  const cityCount = cities.reduce((sum, row) => sum + row.cities.length, 0);

  return <div className="statistics places">
    {error && <LoadNote error={error} kept />}
    <section className="stat-chart">
      <header className="places-title"><h2>{t`我的足迹`}</h2>{places.length > 0 && <span className="stat-note">{t`停留过 ${places.length} 个地点`}</span>}</header>
      {places.length > 0 ? <Explorer history={history} found={found} stamp={stamp} onChanged={() => setVersion(value => value + 1)} />
        : <><ParkingSpotCard stamp={stamp} /><p className="empty-state">{t`记录到停车后，常去地点会显示在这里。`}</p></>}
      {waiting > 0 && <p className="stat-note" role="status">{t`正在从蔚来读取以前的路线，还有 ${waiting.toLocaleString(locale)} 段行程，地点会继续增加。`}</p>}
      {unnamed.length > 0 && <p className="stat-note">{say`${<button type="button" className="timeline-preset" disabled={searching} onClick={() => void search()}>
        {searching ? t`正在查询…` : t`查询 ${Math.min(30, unnamed.length)} 个地点的地名`}</button>} 会把这些坐标发送给 OpenStreetMap；填写了高德 Key 时发送给高德。在蔚来 APP 里合并过的行程，蔚来没有写明中途停在哪里的，要查过才知道是哪个城市。`}</p>}
      {problem && <p className="problem" role="alert">{problem}</p>}
      {Object.keys(found).length > 0 && <p className="stat-note">{say`地名数据：© ${<a href="https://www.openstreetmap.org/copyright" target="_blank" rel="noreferrer">{t`OpenStreetMap 贡献者`}</a>}，或高德地图`}</p>}
    </section>
    {cities.length > 0 && <section className="stat-chart">
      <header className="places-title"><h2>{t`到过的城市`}</h2><span className="stat-note">{t`${cities.length} 个省级地区的 ${cityCount} 个城市`}</span></header>
      {/* 直辖市的省和市同名，只写一次 */}
      <ul className="city-list">{cities.map(row => <li key={row.province}><b>{row.province}</b>{row.cities.filter(city => city.name !== row.province).map(city => city.name).join(t`、`)}</li>)}</ul>
      <p className="stat-note">{t`城市来自服务订单里的地址，以及知道地名的停留地点。`}</p>
      <details className="city-dates">
        <summary>{t`哪天到过这些城市`}</summary>
        <table>
          <thead><tr>{[t`城市`, t`第一次`, t`最近一次`].map(name => <th key={name} scope="col">{name}</th>)}</tr></thead>
          <tbody>{cities.flatMap(row => row.cities).sort((a, b) => b.firstAt - a.firstAt).map(city => <tr key={city.name}>
            <th scope="row">{city.name}</th>{[city.firstAt, city.lastAt].map((at, i) => <td key={i}>{dayText(at)}</td>)}</tr>)}</tbody>
        </table>
        <p className="stat-note">{waiting > 0 ? t`以前的行程还没读完，日期可能会变早。` : t`最早到有记录的行程和订单为止。`}</p>
      </details>
    </section>}
  </div>;
}
