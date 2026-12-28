import { useCallback, useEffect, useRef, useState } from "react";
import { fetchModelCode } from "./lib/car-plan";
import { hydrateCardLayout } from "./lib/card-layout";
import { mapCoordsFromGcj02 } from "./lib/gcj02";
import { knownPlaceName } from "./lib/geocode-cache";
import { workspaceKey } from "./lib/local-api";
import {
  fetchChangeData, fetchCheckinData, fetchDailyData, fetchDailyHistory, fetchJourneyData,
  fetchJourneyHistory, fetchPowerData, fetchServerHistory, fetchVehicleData,
  loadChangeFetchMeta, loadCheckinFetchMeta, loadFetchMeta, triggerServerFetch,
  triggerServerFetchChange, triggerServerFetchCheckin, triggerServerFetchVehicle,
} from "./lib/storage";
import { fetchStockWatch, saveStockWatchAuth, saveStockWatchPollSec, triggerStockWatchCheck } from "./lib/stock-watch";
import { fetchCheckinHistory } from "./lib/checkin-history";
import { applyUiLook, readUiLook } from "./lib/ui-look";
import { extractVehicleStatus, isValidGps } from "./lib/vehicle";
import type { SyncPanelId, SyncTarget } from "./components/SyncControlBar";
import { RecordTimeline } from "./components/RecordTimeline";
import { part } from "./lib/part";
import { fetchMaintenance, fetchStatistics } from "./lib/statistics";
import { fetchRecentDrives, fetchTimelineData } from "./lib/timeline";
import { recordedTrips } from "./lib/trip";
import { pageLabels, type Section } from "../apps/web/nav.js";

const Settings = part(() => import("./components/ApiSettings").then(m => m.ApiSettings));
const Cards = part(() => import("./components/DashboardCards").then(m => m.DashboardCards));
const DispatchView = part(() => import("./components/DispatchPage").then(m => m.DispatchPage));
const Hero = part(() => import("./components/VehicleHero").then(m => m.VehicleHero));
const Trips = part(() => import("./components/DailyPathMap").then(m => m.DailyPathMap));
const Tracks = part(() => import("./components/TracksMap").then(m => m.TracksMap));
const Orders = part(() => import("./components/SwapHistory").then(m => m.SwapHistory));
const Swaps = part(() => import("./components/SwapArchivePage").then(m => m.SwapArchivePage));
const Maintenance = part(() => import("./components/MaintenanceRecords").then(m => m.MaintenanceRecords));
const Statistics = part(() => import("./components/Statistics").then(m => m.Statistics));
const Trends = part(() => import("./components/TrendCharts").then(m => m.TrendCharts));
const Temperatures = part(() => import("./components/TemperatureHistory").then(m => m.TemperatureHistory));
const Battery = part(() => import("./components/BatteryPage").then(m => m.BatteryPage));
const Places = part(() => import("./components/PlacesPage").then(m => m.PlacesPage));
const Journeys = part(() => import("./components/JourneysPage").then(m => m.JourneysPage));
const Achievements = part(() => import("./components/AchievementsPage").then(m => m.AchievementsPage));
const AppUpdate = part(() => import("./components/AppUpdatePage").then(m => m.AppUpdatePage));
const Tasks = part(() => import("./components/TaskPanel").then(m => m.TaskPanel));

/** 每个页面用到的部件，和数据同时下载 */
const parts: Record<Section, { ready: () => Promise<void> }[]> = {
  dispatch: [DispatchView], details: [Hero, Cards], trips: [Tracks, Trips], timeline: [], places: [Places], journeys: [Journeys],
  orders: [Orders, Maintenance], swaps: [Swaps], battery: [Battery], stats: [Statistics], trends: [Trends, Temperatures],
  achievements: [Achievements], checkin: [Settings], tasks: [Tasks], stock: [Settings], sync: [Settings], account: [Settings],
  app: [AppUpdate],
};

export const refreshActions = {
  vehicle: { label: "刷新车况", run: triggerServerFetchVehicle },
  change: { label: "刷新订单", run: triggerServerFetchChange },
  all: { label: "同步车况与订单", run: triggerServerFetch },
};

export function refreshTarget(section: Section | "home"): SyncTarget | null {
  if (["dispatch", "account", "checkin", "tasks", "stock", "app"].includes(section)) return null;
  if (section === "orders" || section === "swaps") return "change";
  if (section === "sync") return "all";
  return "vehicle";
}

async function readSection(section: Section) {
  const details = section === "details";
  const trips = section === "trips";
  const trends = section === "trends";
  const sync = section === "sync";
  const timeline = section === "timeline";
  const checkin = section === "checkin" || section === "account" || sync;
  const [vehicle, meta, history, journey, journeys, daily, days, power, orders, orderMeta, points, pointsMeta, stock, checkinHistory, timelineItems, stats, model, drives, maintenance] = await Promise.all([
    details || trips ? fetchVehicleData() : null,
    details || sync ? loadFetchMeta() : null,
    trips || trends ? fetchServerHistory() : null,
    details ? fetchJourneyData() : null,
    trips ? fetchJourneyHistory() : [],
    details ? fetchDailyData() : null,
    trends ? fetchDailyHistory() : {},
    details || trends ? fetchPowerData() : null,
    section === "orders" ? fetchChangeData() : null,
    section === "orders" || sync ? loadChangeFetchMeta() : null,
    details || checkin ? fetchCheckinData() : null,
    checkin ? loadCheckinFetchMeta() : null,
    details || section === "stock" ? fetchStockWatch() : null,
    section === "checkin" ? fetchCheckinHistory() : [],
    timeline ? fetchTimelineData() : Promise.resolve([]),
    section === "stats" ? fetchStatistics() : null,
    details ? fetchModelCode() : undefined,
    details ? fetchRecentDrives(50) : [],
    section === "orders" ? fetchMaintenance() : [],
  ]);
  const recorded = recordedTrips(drives, vehicle?.data?.status?.exterior_status?.mileage);
  return { vehicle, meta, history, journeys, days,
    // 填写了接口时以蔚来的数据为准，读取失败也显示原因
    journey: journey?.journey || journey?.error ? journey : recorded.journey,
    daily: daily ?? recorded.daily,
    power, orders, orderMeta, points, pointsMeta, stock, checkinHistory, timelineItems, stats, model, maintenance };
}

type Props = {
  section: Section;
  navigate: (section: Section, panel?: SyncPanelId) => void;
  syncPanel?: SyncPanelId;
  revision?: number;
};

export function Workspace({ section, navigate, revision, syncPanel }: Props) {
  const [data, setData] = useState<Awaited<ReturnType<typeof readSection>>>();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState<SyncTarget | null>(null);
  const [checking, setChecking] = useState(false);
  const [address, setAddress] = useState<string | null>(null);
  const [look, setLook] = useState(readUiLook);
  const panel: SyncPanelId = section === "sync" ? syncPanel ?? "vehicle" : null;
  const request = useRef(0);
  const load = useCallback(async () => {
    const id = ++request.current;
    try {
      const [next] = await Promise.all([readSection(section), ...parts[section].map(item => item.ready())]);
      if (request.current === id) setData(next);
    } catch (err) {
      if (request.current === id) setError(err instanceof Error ? err.message : "本地数据读取失败");
    }
  }, [section]);

  useEffect(() => {
    if (["details", "orders", "sync"].includes(section)) void hydrateCardLayout();
    if (section === "details") applyUiLook(look);
  }, [section, look]);
  useEffect(() => {
    const change = () => setLook(readUiLook());
    window.addEventListener("nio-ui-look", change);
    return () => window.removeEventListener("nio-ui-look", change);
  }, []);
  useEffect(() => {
    void load();
    const update = () => { if (!document.hidden) void load(); };
    const timer = workspaceKey ? window.setInterval(update, 60_000) : undefined;
    document.addEventListener("visibilitychange", update);
    return () => {
      request.current++;
      clearInterval(timer);
      document.removeEventListener("visibilitychange", update);
    };
  }, [load, revision]);

  const status = data?.vehicle && extractVehicleStatus(data.vehicle);
  const position = status?.position_status;
  const lat = position?.latitude;
  const lng = position?.longitude;
  useEffect(() => {
    if (section !== "details" || lat == null || lng == null || !isValidGps(lat, lng)) return;
    let current = true;
    void knownPlaceName(lat, lng).then(label => { if (current) setAddress(label); });
    return () => { current = false; };
  }, [lat, lng, section, data]);

  const refresh = async (target: SyncTarget) => {
    setBusy(target);
    setError("");
    try {
      await refreshActions[target].run();
    } catch (err) {
      setError(err instanceof Error ? err.message : "同步失败，请查看运行日志");
    } finally {
      await load();
      if (workspaceKey) parent.postMessage("refresh-state", location.origin);
      setBusy(null);
    }
  };
  const stockCheck = async (id?: string) => {
    setChecking(true);
    try {
      const stock = await triggerStockWatchCheck(id);
      if (stock) setData(prev => prev && { ...prev, stock });
      else setError("库存检查失败，请在福利的「库存提醒」中查看授权。");
    } finally { setChecking(false); }
  };
  const isOrders = section === "orders";
  const target = refreshTarget(section);
  const initialPanel = section === "account" || section === "checkin" || section === "stock" ? section : panel;
  const current = position && isValidGps(position.latitude, position.longitude)
    ? { ...mapCoordsFromGcj02(position.latitude, position.longitude), ts: position.sample_time || status?.soc_status.sample_time || Date.now() } : null;

  return <div className={"workspace page-" + section}>
    {workspaceKey && <header className="section-actions">
      <h1>{pageLabels[section]}</h1>
      {target && <button className="btn refresh" disabled={!!busy} onClick={() => void refresh(target)}>
        {busy ? "同步中…" : refreshActions[target].label}
      </button>}
    </header>}
    {error && <p className="problem" role="alert">{error}</p>}
    {!data && !error && <p className="muted" role="status">正在读取…</p>}
    {section === "details" && data && (status && data.vehicle ? <>
      {workspaceKey && data.meta?.ok === false && <p className="problem">{data.meta.error}，当前显示上次采样。</p>}
      {look !== "classic" && <Hero status={status} rawStatus={data.vehicle.data.status} model={data.model} variant={look} power={data.power} busy={busy} onAction={action => {
        if (action === "change" || action === "vehicle") void refresh(action);
        else if (action === "token") navigate("account");
        else if (action === "log") navigate("sync", "log");
        else navigate("sync");
      }} />}
      <Cards data={data.vehicle} address={address} checkin={data.points} journey={data.journey} daily={data.daily}
        stockWatch={data.stock} stockWatchLoading={checking} onRefreshStockWatch={stockCheck} power={data.power} look={look} />
    </> : <p className="empty-state">{data.meta?.error || "还没有这辆车的采样，请刷新车况。"}</p>)}
    {section === "dispatch" && data && <DispatchView stamp={data} />}
    {section === "trips" && data && <Tracks stamp={data} />}
    {section === "trips" && data && <Trips history={data.history ?? []} journeys={data.journeys} current={current} />}
    {section === "timeline" && data && <RecordTimeline items={data.timelineItems} />}
    {section === "stats" && data?.stats && <Statistics vehicles={data.stats} reload={load} />}
    {section === "journeys" && data && <Journeys stamp={data} />}
    {section === "achievements" && data && <Achievements stamp={data} />}
    {section === "places" && data && <Places stamp={data} />}
    {section === "swaps" && data && <Swaps stamp={data} />}
    {section === "battery" && data && <Battery stamp={data} />}
    {section === "trends" && data && <Trends history={data.history ?? []} dailyHistory={data.days} power={data.power} />}
    {section === "trends" && data && <Temperatures stamp={data} />}
    {section === "app" && data && <AppUpdate />}
    {section === "tasks" && data && <Tasks onOpenLog={() => navigate("sync", "log")} />}
    {isOrders && data && <>
      {!error && data.orderMeta?.error && <p className="problem">{data.orderMeta.error}</p>}
      {data.maintenance.length > 0 && <Maintenance initial={data.maintenance} />}
      {data.orders ? <Orders data={data.orders} /> : <p className="empty-state">{workspaceKey ? "点击“刷新订单”" : "点击工具栏的刷新按钮或按 ⌘R"}读取当前账号的服务记录。</p>}
    </>}
    {data && initialPanel && <>
      <Settings standalone={section !== "sync"} initialPanel={initialPanel} onOpenCheckin={() => navigate("checkin")}
        vehicleMeta={data.meta} changeMeta={data.orderMeta} checkinMeta={data.pointsMeta}
        lastSyncVehicle={data.meta?.at ?? null} lastSyncChange={data.orderMeta?.at ?? null} lastSyncCheckin={data.pointsMeta?.at}
        checkinData={data.points} checkinHistory={data.checkinHistory} errorVehicle={null} errorChange={null} stockWatch={data.stock}
        onTriggerCheckin={async () => { try { await triggerServerFetchCheckin(); } finally { await load(); } }}
        onQuickAuthDone={load}
        onStockWatchPollSecChange={async sec => {
          const stock = await saveStockWatchPollSec(sec);
          if (stock) setData(prev => prev && { ...prev, stock });
        }}
        onSaveStockWatchAuth={async auth => {
          const stock = await saveStockWatchAuth(auth);
          if (stock) setData(prev => prev && { ...prev, stock });
          return !!stock;
        }} />
    </>}
  </div>;
}
