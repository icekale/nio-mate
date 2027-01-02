import { locale, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useEffect, useMemo, useRef, useState } from "react";
import L from "leaflet";
import "leaflet/dist/leaflet.css";
import { CircleMarker, MapContainer, Popup, TileLayer, useMapEvents } from "react-leaflet";
import { clock, lookingBack } from "../../apps/web/access.js";
import { energySourceLabel } from "../../apps/web/modules/core.js";
import { getJson } from "../lib/battery";
import { gcj02ToWgs84 } from "../lib/gcj02";
import { localFetch } from "../lib/local-api";
import { MAP_TILES, mapPoint } from "../lib/map-tiles";
import { batteryStays, costOf, gapText, isLocated, longTrips, swapBill, swapBills, swapCosts, usualGap, type BatteryStay, type LocatedStation, type Swap, type SwapArchive, type SwapStation } from "../lib/swap-archive";
import { askStation, stationKey, takeStation } from "../lib/station-map";
import { shanghaiToday } from "../lib/usage";
import { LoadNote, useLoaded } from "./SimpleCharts";
import { StationNow } from "./StationNow";
import { SwapCosts } from "./SwapCosts";
import { SwapPerk } from "./SwapPerk";

const SHOWN = 12;
const SWAP = "#b45309";
const CHINA: [number, number] = [35, 105];
const money = (value: number) => `¥${value.toLocaleString(locale, { maximumFractionDigits: 0 })}`;
const number = (value: number, digits = 1) => value.toLocaleString(locale, { maximumFractionDigits: digits });
const price = (value: number) => `¥${value.toFixed(2)}`;
const dayName = (at: number) => {
  const [year, month, day] = shanghaiToday(at).split("-").map(Number);
  return t`${year} 年 ${month} 月 ${day} 日`;
};

/** 一次换电补了多少电、每度多少钱 */
function SwapFacts({ swap, chargePrice }: { swap: Swap; chargePrice?: number | null }) {
  const bill = swapBill(swap, chargePrice);
  if (!bill) return null;
  const facts: string[] = [];
  if (swap.reading) {
    const { before, after } = swap.reading;
    facts.push(`${number(before.soc)}% → ${number(after.soc)}%`);
  }
  const change = bill.kwh === 0 ? t`电量没变` : t`${bill.kwh < 0 ? t`少了` : t`补了`} ${number(Math.abs(bill.kwh), 2)} 度`;
  const source = energySourceLabel(swap);
  facts.push(source ? t`${change}（${source}）` : change);
  if (bill.perKwh != null && bill.perKwh > 0) facts.push(t`每度 ${price(bill.perKwh)}`);
  if (bill.extra != null) facts.push(t`比充电${bill.extra < 0 ? t`少` : t`多`}花 ${money(Math.abs(bill.extra))}`);
  return <p className="stat-note">{facts.join(" · ")}</p>;
}

/** 这次换上的电池用到下一次换电，跑了多远、几度电 */
function BatteryFacts({ stay }: { stay: BatteryStay }) {
  return <p className="stat-note">{[stay.to === null && !lookingBack() ? t`换上的电池在用 ${gapText(clock() - stay.from)}` : t`换上的电池用了 ${gapText((stay.to ?? clock()) - stay.from)}`,
    stay.km === null ? "" : t`跑了 ${number(stay.km, 0)} km`, stay.consumption === null ? "" : t`每百公里 ${number(stay.consumption)} 度`,
    stay.capacityKwh === null ? "" : t`容量约 ${number(stay.capacityKwh)} 度`].filter(Boolean).join(" · ")}</p>;
}

function StationsMap({ stations }: { stations: LocatedStation[] }) {
  const centers = stations.map(station => mapPoint(station.lat, station.lng));
  const most = stations[0].count;
  return <MapContainer key={stations.length} bounds={L.latLngBounds(centers).pad(0.1)} className="map places-map" scrollWheelZoom maxZoom={15}>
    <TileLayer {...MAP_TILES} />
    {stations.map((station, i) => <CircleMarker key={station.name} center={centers[i]} radius={6 + 10 * Math.sqrt(station.count / most)}
      pathOptions={{ color: "#fff", weight: 1.5, fillColor: SWAP, fillOpacity: 0.8 }}>
      <Popup>{say`${<b>{station.name}</b>}${<br />}${station.count} 次 · ${money(station.cost)}${<br />}第一次 ${dayName(station.firstAt)}`}</Popup></CircleMarker>)}
  </MapContainer>;
}

/** 正中的圆点就是选中的位置，与地理围栏的选点一致；方向键由 Leaflet 处理 */
function CenterPicker({ onMove }: { onMove: (center: L.LatLng) => void }) {
  const map = useMapEvents({ moveend: () => onMove(map.getCenter()), click: event => map.panTo(event.latlng) });
  useEffect(() => { map.getContainer().focus(); }, [map]);
  return null;
}

function PlaceStation({ station, near, busy, problem, onSave, onCancel }: {
  station: SwapStation; near: LocatedStation | undefined; busy: boolean; problem: string;
  onSave: (point: { lat: number; lng: number }) => void; onCancel: () => void;
}) {
  const start = isLocated(station) ? station : near;
  const center = start ? mapPoint(start.lat, start.lng) : CHINA;
  const [picked, setPicked] = useState<L.LatLng | null>(null);
  return <>
    <p className="stat-note">{t`拖动地图或点选位置，让圆点落在“${station.name}”上。`}</p>
    <div className="station-picker">
      <MapContainer center={center} zoom={isLocated(station) ? 15 : start ? 12 : 4} className="map places-map" scrollWheelZoom maxZoom={18}>
        <TileLayer {...MAP_TILES} />
        <CenterPicker onMove={setPicked} />
      </MapContainer>
      <i aria-hidden="true" />
    </div>
    {problem && <p className="problem" role="alert">{problem}</p>}
    <div className="journey-actions">
      <button type="button" className="btn" disabled={busy || !picked} onClick={() => picked && onSave(gcj02ToWgs84(picked.lng, picked.lat))}>{busy ? t`保存中…` : t`保存位置`}</button>
      <button type="button" className="btn ghost" disabled={busy} onClick={onCancel}>{t`取消`}</button>
    </div>
  </>;
}

export function SwapArchivePage({ stamp, onMap }: { stamp: unknown; /** 打开加电地图 */ onMap: () => void }) {
  const [version, setVersion] = useState(0);
  const { data, error } = useLoaded(() => getJson<SwapArchive>("/api/swap-archive", "archive"), stamp, version);
  const [allStations, setAllStations] = useState(false);
  const [allSwaps, setAllSwaps] = useState(false);
  const [opened, setOpened] = useState<string[]>([]);
  const [placing, setPlacing] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const log = useMemo(() => (data?.swaps ?? []).map((swap, i, swaps) => ({ ...swap, gap: i > 0 ? swap.startAt - swaps[i - 1].startAt : null })).reverse(), [data]);
  const trips = useMemo(() => longTrips(data?.swaps ?? []).reverse(), [data]);
  const batteries = useMemo(() => new Map(data && batteryStays(data).filter(stay => stay.capacityKwh !== null || stay.consumption !== null).map(stay => [stay.from, stay])), [data]);
  // 从加电地图点过来的那座站：展开，滚到看得见的地方
  const [asked] = useState(takeStation);
  const wanted = asked && data?.stations.find(station => stationKey(station.name) === stationKey(asked.name))?.name;
  const page = useRef<HTMLDivElement>(null);
  useEffect(() => { if (wanted) page.current?.querySelector(".stat-stations details[open]")?.scrollIntoView({ block: "center" }); }, [wanted]);

  if (!data) return <LoadNote error={error} />;
  const { swaps, stations, chargePrice } = data;
  const perk = data.perk && <SwapPerk perk={data.perk} swaps={swaps} />;
  if (!swaps.length) return <div className="statistics swap-archive">
    {error && <LoadNote error={error} kept />}
    <p className="empty-state">{lookingBack() ? t`没有它的换电记录。` : t`这辆车还没有换电记录。刷新订单后，已完成的换电会显示在这里。`}</p>{perk}</div>;

  const located = stations.filter(isLocated);
  const missing = stations.filter(station => !isLocated(station));
  const waiting = missing.filter(station => !station.searched).length;
  const target = stations.find(station => station.name === placing);
  const gap = usualGap(swaps);
  const bills = swapBills(swaps, chargePrice);
  const costs = swapCosts(swaps);

  const place = async (station: string, point: { lat: number; lng: number } | null) => {
    setBusy(true);
    setProblem("");
    try {
      const res = await localFetch("/api/swap-archive", { method: "PUT", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ station, lat: point?.lat ?? null, lng: point?.lng ?? null }) });
      if (!res.ok) throw new Error(((await res.json().catch(() => ({}))) as { error?: string }).error ?? t`保存失败`);
      setPlacing(null);
      setVersion(value => value + 1);
    } catch (err) {
      setProblem(err instanceof Error ? err.message : t`保存失败`);
    } finally { setBusy(false); }
  };
  const choose = (station: SwapStation) => { setProblem(""); setPlacing(station.name); };

  return <div className="statistics swap-archive" ref={page}>
    {error && <LoadNote error={error} kept />}
    <dl className="stat-tiles">
      <div><dt>{t`换电`}</dt><dd>{t`${swaps.length} 次`}</dd><dd className="stat-note">{t`${dayName(swaps[0].startAt)}起`}</dd></div>
      <div><dt>{t`去过的站`}</dt><dd>{t`${stations.length} 座`}</dd></div>
      {!costs.saved && <div><dt>{t`总花费`}</dt><dd>{money(costs.paid)}</dd>
        <dd className="stat-note">{[costs.free > 0 ? t`${costs.free} 次免费，订单里没有原价` : "", costs.unknown > 0 ? t`另有 ${costs.unknown} 次没有费用记录` : ""].filter(Boolean).join(t`，`)}</dd></div>}
      <div><dt>{t`通常间隔`}</dt><dd>{gap === null ? "—" : gapText(gap)}</dd><dd className="stat-note">{t`不含长途途中的换电`}</dd></div>
      {bills && <div><dt>{t`平均每度`}</dt><dd>{price(bills.perKwh)}</dd>
        <dd className="stat-note">{bills.extra === null ? t`${bills.count} 次共 ${number(bills.kwh, 0)} 度` : t`${bills.count} 次，比充电${bills.extra < 0 ? t`少` : t`多`}花 ${money(Math.abs(bills.extra))}`}</dd></div>}
    </dl>

    {perk}

    <SwapCosts costs={costs} stamp={data} />

    <section className="stat-chart">
      <h2>{target ? t`标出换电站的位置` : t`换电足迹`}</h2>
      {target ? <PlaceStation key={target.name} station={target} near={located[0]} busy={busy} problem={problem}
        onSave={point => void place(target.name, point)} onCancel={() => { setPlacing(null); setProblem(""); }} /> : <>
        <p className="stat-note">{t`点越大去得越多，点开可以看次数和花费。`}</p>
        {located.length > 0 && <StationsMap stations={located} />}
        {waiting > 0 && <p className="stat-note">{t`${waiting} 座站还没有查询位置。后台每 10 分钟左右查询一次；在「地图 API」关闭了自动查询时不会查询。`}</p>}
        {missing.length > 0 && <div className="station-missing needs-operate"><span className="stat-note">{t`没有位置的站，可以自己标：`}</span>
          {missing.map(station => <button key={station.name} type="button" className="timeline-preset" onClick={() => choose(station)}>{station.name}</button>)}</div>}
        {located.some(station => station.source === "nio") && <p className="stat-note">{t`站点位置来自蔚来充电地图，误差约 100 米。`}</p>}
        {problem && <p className="problem" role="alert">{problem}</p>}
      </>}
    </section>

    <div className="stat-charts">
      <section className="stat-chart">
        <h2>{t`去过的站`}</h2>
        {!lookingBack() && <p className="stat-note">{t`点开可以看这座站现在有几块可用电池、多少车在排队。`}</p>}
        <ol className="stat-stations">
          {stations.filter((station, i) => allStations || i < SHOWN || station.name === wanted).map(station => <li key={station.name}><details open={station.name === wanted} onToggle={event => {
            const { open } = event.currentTarget;
            setOpened(names => [...names.filter(name => name !== station.name), ...(open ? [station.name] : [])]);
          }}>
            <summary><span>{station.name}</span><small>{t`${station.count} 次 · ${money(station.cost)}`}</small><i style={{ width: `${station.count / stations[0].count * 100}%` }} /></summary>
            {opened.includes(station.name) && !lookingBack() && <StationNow station={station.name} />}
            <dl className="place-facts">
              <div><dt>{t`第一次`}</dt><dd>{dayName(station.firstAt)}</dd></div>
              <div><dt>{t`最近`}</dt><dd>{dayName(station.lastAt)}</dd></div>
            </dl>
            <div className="journey-actions">
              {isLocated(station) && !lookingBack() && <button type="button" className="timeline-preset" onClick={() => {
                const [lat, lng] = mapPoint(station.lat, station.lng);
                askStation({ name: station.name, at: { lat, lng } });
                onMap();
              }}>{t`在加电地图上看`}</button>}
              <button type="button" className="timeline-preset needs-operate" onClick={() => choose(station)}>{isLocated(station) ? t`修改位置` : t`标出位置`}</button>
              {station.source === "manual" && <button type="button" className="timeline-preset needs-operate" disabled={busy} onClick={() => void place(station.name, null)}>{t`改回自动查询`}</button>}
            </div>
          </details></li>)}
        </ol>
        {stations.length > SHOWN && <button type="button" className="timeline-preset" aria-expanded={allStations} onClick={() => setAllStations(!allStations)}>
          {allStations ? t`收起` : t`显示全部 ${stations.length} 座`}</button>}
      </section>
      {trips.length > 0 && <section className="stat-chart">
        <h2>{t`长途换电`}</h2>
        <p className="stat-note">{t`相邻两次不到 24 小时、连续 3 次以上算一趟。`}</p>
        <ol className="route-list">{trips.map(trip => <li key={trip[0].startAt}>
          <b>{t`${dayName(trip[0].startAt)}起，${gapText(trip[trip.length - 1].startAt - trip[0].startAt)}换电 ${trip.length} 次`}</b>
          <small>{money(costOf(trip))} · {trip.map(swap => swap.station ?? t`未知站点`).join(" → ")}</small></li>)}</ol>
      </section>}
    </div>

    <section className="stat-chart">
      <h2>{t`换电时间线`}</h2>
      <ol className="swap-log">
        {(allSwaps ? log : log.slice(0, SHOWN)).map(swap => {
          const stay = batteries.get(swap.startAt);
          return <li key={swap.startAt}>
            <time dateTime={new Date(swap.startAt).toISOString()}>{dayName(swap.startAt)}</time>
            <span>{swap.station ?? t`未知站点`}</span>
            <b>{swap.cost === null ? "—" : swap.cost === 0 ? t`免费` : money(swap.cost)}</b>
            <small>{swap.gap === null ? t`第一次换电` : t`距上次 ${gapText(swap.gap)}`}</small>
            {!!swap.saved && <p className="stat-note">{t`用了${swap.coveredBy ?? t`车主权益`}，省了 ${money(swap.saved)}`}</p>}
            <SwapFacts swap={swap} chargePrice={chargePrice} />
            {stay && <BatteryFacts stay={stay} />}
          </li>;
        })}
      </ol>
      {log.length > SHOWN && <button type="button" className="timeline-preset" aria-expanded={allSwaps} onClick={() => setAllSwaps(!allSwaps)}>
        {allSwaps ? t`收起` : t`显示全部 ${log.length} 次`}</button>}
      {bills && <p className="stat-note">{t`新增电量优先取换电订单，缺失时依次用行程记录和车况估算。均价只计电量增加且费用已知的换电，免费按 ¥0 计。${chargePrice == null ? "" : t`充电按你设的电价每度 ${price(chargePrice)}，没有算充电损耗。`}`}</p>}
      {batteries.size > 0 && <p className="stat-note">{t`换上的电池算到下一次换电。容量按换上时的电量和度数推算；电耗来自蔚来的每日统计，含停车耗电；用了不到两天的，看开到下一座换电站的那段行程。`}</p>}
    </section>
  </div>;
}
