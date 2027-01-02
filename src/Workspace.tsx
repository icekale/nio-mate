import { t } from "../apps/web/i18n.js";
import { say } from "./lib/say";
import { useCallback, useEffect, useRef, useState } from "react";
import { fetchCurrentCar, modelCode } from "./lib/car-model";
import type { Companion } from "./lib/companions";
import { hydrateCardLayout } from "./lib/card-layout";
import { detailGroups } from "./lib/details";
import { mapCoordsFromGcj02 } from "./lib/gcj02";
import { knownPlaceName } from "./lib/geocode-cache";
import { askRewardsOf, fetchBrand, fetchRewardAccounts, keepRewardsAccount, readRewardsAccount, workspaceKey } from "./lib/local-api";
import {
  fetchCheckinData, fetchDailyData, fetchJourneyData,
  fetchJourneyHistory, fetchPowerData, fetchServerHistory, fetchVehicleData,
  loadChangeFetchMeta, loadCheckinFetchMeta, loadFetchMeta, triggerServerFetch,
  triggerServerFetchCheckin, triggerServerFetchVehicle,
} from "./lib/storage";
import { fetchStockWatch, saveStockWatchAuth, saveStockWatchPollSec, triggerStockWatchCheck } from "./lib/stock-watch";
import { fetchCheckinHistory } from "./lib/checkin-history";
import { applyUiLook, readUiLook } from "./lib/ui-look";
import { extractVehicleStatus, isValidGps } from "./lib/vehicle";
import { fetchRuntimeLog } from "./lib/fetch-log";
import type { SettingsPart } from "./lib/settings-page";
import { RecordTimeline } from "./components/RecordTimeline";
import { INCOMPLETE, part } from "./lib/part";
import { fetchCarMaintenance, fetchOrderCars, fetchOrders, refreshOrders } from "./lib/order-cars";
import { fetchStatistics } from "./lib/statistics";
import { fetchRecentDrives, fetchTimelineData } from "./lib/timeline";
import { recordedTrips } from "./lib/trip";
import { may, readLevel } from "../apps/web/access.js";
import { labelOf, pageAllowed, type Brand, type PageId, type Section } from "../apps/web/nav.js";

const Settings = part(() => import("./components/SettingsPage").then(m => m.SettingsPage));
const Checkin = part(() => import("./components/CheckinPanel").then(m => m.CheckinPanel));
const Stock = part(() => import("./components/StockWatchLoginPanel").then(m => m.StockWatchLoginPanel));
const Cards = part(() => import("./components/DashboardCards").then(m => m.DashboardCards));
const CompanionView = part(() => import("./components/CompanionPage").then(m => m.CompanionPage));
const DispatchView = part(() => import("./components/DispatchPage").then(m => m.DispatchPage));
const Actions = part(() => import("./components/VehicleHero").then(m => m.Actions));
const Details = part(() => import("./components/DetailCards").then(m => m.DetailCards));
const Trips = part(() => import("./components/DailyPathMap").then(m => m.DailyPathMap));
const Tracks = part(() => import("./components/TracksMap").then(m => m.TracksMap));
const Orders = part(() => import("./components/SwapHistory").then(m => m.SwapHistory));
const Stations = part(() => import("./components/StationsPage").then(m => m.StationsPage));
const Swaps = part(() => import("./components/SwapArchivePage").then(m => m.SwapArchivePage));
const Maintenance = part(() => import("./components/MaintenanceRecords").then(m => m.MaintenanceRecords));
const Statistics = part(() => import("./components/Statistics").then(m => m.Statistics));
const Trends = part(() => import("./components/TrendsPage").then(m => m.TrendsPage));
const Battery = part(() => import("./components/BatteryPage").then(m => m.BatteryPage));
const Places = part(() => import("./components/PlacesPage").then(m => m.PlacesPage));
const Geofences = part(() => import("./components/GeofencesPage").then(m => m.GeofencesPage));
const Journeys = part(() => import("./components/JourneysPage").then(m => m.JourneysPage));
const Camping = part(() => import("./components/CampingPage").then(m => m.CampingPage));
const Achievements = part(() => import("./components/AchievementsPage").then(m => m.AchievementsPage));
const AppUpdate = part(() => import("./components/AppUpdatePage").then(m => m.AppUpdatePage));
const Account = part(() => import("./components/AccountPage").then(m => m.AccountPage));
const Tasks = part(() => import("./components/TaskPanel").then(m => m.TaskPanel));

/** 每个页面用到的部件，和数据同时下载 */
const parts: Record<Section, { ready: () => Promise<void> }[]> = {
  companion: [CompanionView], dispatch: [DispatchView], details: [Actions, Details, Cards], trips: [Tracks, Trips], timeline: [], places: [Places], geofences: [Geofences], journeys: [Journeys], camping: [Camping],
  orders: [Orders, Maintenance], stations: [Stations], swaps: [Swaps], battery: [Battery], stats: [Statistics], trends: [Trends],
  achievements: [Achievements], checkin: [Checkin], tasks: [Tasks], stock: [Stock], sync: [Settings], account: [Account],
  app: [AppUpdate],
};

export type SyncTarget = "vehicle" | "change" | "all";

export const refreshActions = {
  vehicle: { label: t`刷新车况`, run: triggerServerFetchVehicle },
  change: { label: t`刷新订单`, run: refreshOrders },
  all: { label: t`同步车况与订单`, run: triggerServerFetch },
};

export function refreshTarget(section: Section | "home"): SyncTarget | null {
  if (["dispatch", "account", "checkin", "tasks", "stock", "app"].includes(section) || !may("operate")) return null;
  // 访客的设置页只有外观
  if (section === "sync" && !may("admin")) return null;
  if (section === "orders" || section === "swaps") return "change";
  if (section === "sync") return "all";
  return "vehicle";
}

async function readSection(section: Section) {
  const began = performance.now();
  // 签到和福利按账号分开，不止一个时先定下看哪一个
  const rewards = section === "checkin" || section === "tasks";
  const { accounts, expired } = rewards ? await fetchRewardAccounts(section) : { accounts: [], expired: "" as const };
  const saved = readRewardsAccount();
  const chosen = accounts.find(({ key }) => key === saved) ?? accounts[0];
  const rewardsBrand = chosen?.brand ?? "nio";
  // 不指明账号时，服务器按蔚来账号回答
  const account = accounts.length > 1 || rewardsBrand !== "nio" ? chosen.key : "";
  askRewardsOf(account);
  const details = section === "details";
  const trips = section === "trips";
  const sync = section === "sync";
  const checkin = section === "checkin";
  // 没有权限的内容不去问服务器
  const all = may("all");
  const cars = section === "orders" ? await fetchOrderCars() : [];
  const [vehicle, meta, history, journey, journeys, daily, power, orders, orderMeta, points, pointsMeta, stock, checkinHistory, timeline, stats, car, drives, maintenance, log] = await Promise.all([
    details || trips ? fetchVehicleData() : null,
    details || sync ? loadFetchMeta() : null,
    trips ? fetchServerHistory() : null,
    details && all ? fetchJourneyData() : null,
    trips ? fetchJourneyHistory() : [],
    details && all ? fetchDailyData() : null,
    details && all ? fetchPowerData() : null,
    section === "orders" ? fetchOrders(cars) : null,
    section === "orders" || sync ? loadChangeFetchMeta() : null,
    details || checkin ? fetchCheckinData() : null,
    checkin ? loadCheckinFetchMeta() : null,
    details || section === "stock" ? fetchStockWatch() : null,
    section === "checkin" ? fetchCheckinHistory() : [],
    section === "timeline" ? fetchTimelineData() : null,
    section === "stats" ? fetchStatistics() : null,
    details ? fetchCurrentCar() : undefined,
    details && all ? fetchRecentDrives(50) : [],
    // 只有它没有读到时，订单照常显示
    section === "orders" ? fetchCarMaintenance(cars).catch((err: Error) => err) : [],
    sync && may("admin") ? fetchRuntimeLog(true) : null,
  ]);
  const recorded = recordedTrips(drives, vehicle?.data?.status?.exterior_status?.mileage);
  return { began, cars, accounts, expired, account, rewardsBrand, vehicle, meta, history, journeys,
    // 填写了接口时以蔚来的数据为准，读取失败也显示原因
    journey: journey?.journey || journey?.error ? journey : recorded.journey,
    daily: daily ?? recorded.daily,
    log, power, orders, orderMeta, points, pointsMeta, stock, checkinHistory, timeline, stats, car,
    maintenance: maintenance instanceof Error ? null : maintenance, missing: maintenance instanceof Error ? maintenance.message : "" };
}

type Props = {
  section: Section;
  navigate: (page: PageId, part?: SettingsPart) => void;
  /** 「同步与设置」打开着哪一项 */
  settingsPart?: SettingsPart | null;
  onSettingsPart?: (part: SettingsPart | null) => void;
  revision?: number;
  /** Mac 应用打开一位老伙伴；网页版交给外壳 */
  onLook?: (car: Companion) => void;
};

export function Workspace({ section, navigate, revision, settingsPart = null, onSettingsPart, onLook }: Props) {
  const [data, setData] = useState<Awaited<ReturnType<typeof readSection>>>();
  /** 内容没有读到；下次读到就没有了 */
  const [unread, setUnread] = useState("");
  /** 用户点的刷新没有成功，一直写着，再点时才清掉 */
  const [failed, setFailed] = useState("");
  const error = failed || unread;
  const [busy, setBusy] = useState<SyncTarget | null>(null);
  const [checking, setChecking] = useState(false);
  const [named, setNamed] = useState<{ at: string; name: string }>();
  const [look, setLook] = useState(readUiLook);
  const [showAll, setShowAll] = useState(false);
  /** 服务订单里正在看维保记录 */
  const [recordsTab, setRecordsTab] = useState(false);
  const [brand, setBrand] = useState<Brand>("nio");
  useEffect(() => { void fetchBrand().then(setBrand); }, []);
  const request = useRef(0);
  const load = useCallback(async () => {
    const id = ++request.current;
    try {
      const [next] = await Promise.all([readSection(section), ...parts[section].map(item => item.ready())]);
      if (request.current !== id) return;
      setData(prev => ({ ...next, maintenance: next.maintenance ?? prev?.maintenance ?? null, stock: next.stock ?? prev?.stock ?? null }));
      setUnread("");
    } catch (err) {
      if (request.current !== id) return;
      setUnread(err instanceof Error ? err.message : t`本地数据读取失败`);
      // 连内容也读不到时，只写这一句，恢复后它自己会消失
      setFailed("");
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
  const visible = section === "details" && may("all") && lat != null && lng != null && isValidGps(lat, lng);
  const here = `${lat},${lng}`;
  // 名称和坐标一起记，换一辆车看时不会写成上一辆的地点
  const address = named?.at === here ? named.name : null;
  useEffect(() => {
    // 有名称以后，车没动就不再问：每次都要读整份停车记录
    if (!visible || address) return;
    let current = true;
    void knownPlaceName(lat, lng).then(name => { if (current && name) setNamed({ at: here, name }); });
    return () => { current = false; };
  }, [lat, lng, here, visible, address, data]);

  const refresh = async (target: SyncTarget) => {
    setBusy(target);
    setFailed("");
    try {
      await refreshActions[target].run();
    } catch (err) {
      setFailed(err instanceof Error ? err.message : t`同步失败，请查看运行日志`);
    } finally {
      await load();
      if (workspaceKey) parent.postMessage("refresh-state", location.origin);
      setBusy(null);
    }
  };
  const stockCheck = async (id?: string) => {
    setChecking(true);
    setFailed("");
    try {
      const stock = await triggerStockWatchCheck(id);
      if (stock) setData(prev => prev && { ...prev, stock });
      else setFailed(t`库存检查失败，请在福利的「库存提醒」中查看授权。`);
    } finally { setChecking(false); }
  };
  const keepStock = (stock: Awaited<ReturnType<typeof fetchStockWatch>>) => {
    if (stock) setData(prev => prev && { ...prev, stock });
    return !!stock;
  };
  const isOrders = section === "orders";
  const records = data?.maintenance?.length ? data.maintenance : null, onRecords = !!records && recordsTab;
  const target = refreshTarget(section);
  const current = position && isValidGps(position.latitude, position.longitude)
    ? { ...mapCoordsFromGcj02(position.latitude, position.longitude), ts: position.sample_time || status?.soc_status.sample_time || Date.now() } : null;

  return <div className={"workspace page-" + section}>
    {workspaceKey && section !== "details" && section !== "geofences" && <header className="section-actions">
      <h1>{labelOf(section, readLevel())}</h1>
      {target && section !== "sync" && <button className="btn refresh" disabled={!!busy} onClick={() => void refresh(target)}>
        {busy ? t`同步中…` : refreshActions[target].label}
      </button>}
    </header>}
    {error && <p className="problem" role="alert">{error}{!failed && data && unread !== INCOMPLETE && t`。下面是上次读到的内容`}{unread === INCOMPLETE && <> <button type="button" className="btn" onClick={() => parent.location.reload()}>{t`重新载入`}</button></>}</p>}
    {data?.missing && !error && <p className="problem" role="alert">{data.missing}{data.maintenance && t`，维保记录是上次读到的`}</p>}
    {!data && !error && <p className="muted" role="status">{t`正在读取…`}</p>}
    {!!data && data.accounts.length > 1 && <div className="timeline-filters-row reward-accounts" role="group" aria-label={t`看哪个账号`}>
      {data.accounts.map(({ key, title }) => <button key={key} type="button" aria-pressed={key === data.account}
        className={"timeline-preset" + (key === data.account ? " active" : "")} onClick={() => { keepRewardsAccount(key); void load(); }}>{title}</button>)}
      {section === "checkin" && may("admin") && <span className="stat-note">{t`自动签到和开盒的开关每个账号各设各的，新加的账号默认全关。`}</span>}
    </div>}
    {section === "details" && data && (status && data.vehicle ? <>
      {workspaceKey && data.meta?.ok === false && <p className="problem">{say`${data.meta.error}，当前显示上次采样。`}</p>}
      {look === "adjust" && <Actions busy={busy} onAction={action => {
        if (action === "change" || action === "vehicle") void refresh(action);
        else if (action === "token") navigate("account");
        else if (action === "log") navigate("sync", "log");
        else navigate("sync");
      }} />}
      {look === "new" && <>
        <Details navigate={navigate} tyres={status.tyre_status} allowed={page => pageAllowed(page, { level: readLevel() })} groups={detailGroups({
          data: data.vehicle, power: data.power, stock: data.stock, brand, model: modelCode(data.car),
        })} />
        <div className="all-readings">
          <p className="muted">{t`其余读数，包括充电电流电压、零件号和还不清楚含义的字段`}</p>
          <button type="button" className="detail-link" aria-expanded={showAll} onClick={() => setShowAll(!showAll)}>{showAll ? t`收起` : t`查看全部数据`}</button>
        </div>
      </>}
      {(look !== "new" || showAll) && <Cards data={data.vehicle} address={address} checkin={data.points} journey={data.journey} daily={data.daily}
        stockWatch={data.stock} stockWatchLoading={checking} onRefreshStockWatch={stockCheck} power={data.power} look={look} brand={brand} model={modelCode(data.car)} />}
    </> : <p className="empty-state">{data.meta?.error || t`还没有这辆车的采样，请刷新车况。`}</p>)}
    {section === "companion" && data && <CompanionView stamp={data} />}
    {section === "dispatch" && data && <DispatchView stamp={data} />}
    {section === "trips" && data && <Tracks stamp={data} />}
    {section === "trips" && data && <Trips history={data.history ?? []} journeys={data.journeys} current={current} />}
    {section === "timeline" && data?.timeline && <RecordTimeline {...data.timeline} />}
    {section === "stats" && data?.stats && <Statistics vehicles={data.stats} began={data.began} reload={load} onDrives={() => navigate("drives")} />}
    {section === "journeys" && data && <Journeys stamp={data} />}
    {section === "camping" && data && <Camping stamp={data} />}
    {section === "achievements" && data && <Achievements stamp={data} />}
    {section === "places" && data && <Places stamp={data} />}
    {section === "geofences" && data && <Geofences stamp={data} />}
    {section === "stations" && data && <Stations brand={brand} stamp={data} onArchive={() => navigate("swaps")} />}
    {section === "swaps" && data && <Swaps stamp={data} onMap={() => navigate("stations")} />}
    {section === "battery" && data && <Battery stamp={data} />}
    {section === "trends" && data && <Trends stamp={data} />}
    {section === "app" && data && <AppUpdate />}
    {section === "account" && data && <Account stamp={data} onLook={onLook ?? (car => parent.postMessage({ companion: car.key }, location.origin))} />}
    {section === "tasks" && data && <Tasks key={data.account} brand={data.rewardsBrand} onOpenLog={may("admin") ? () => navigate("sync", "log") : undefined}
      onOpenSwitches={may("admin") && data.rewardsBrand === "nio" ? () => navigate("checkin") : undefined} />}
    {isOrders && data && <>
      {!error && data.orderMeta?.error && <p className="problem">{data.orderMeta.error}</p>}
      {records && <div className="page-tabs" role="group" aria-label={t`服务订单`}>{([[false, t`全部订单`], [true, t`维保记录`]] as const).map(([tab, label]) =>
        <button key={label} type="button" aria-pressed={onRecords === tab} onClick={() => setRecordsTab(tab)}>{label}</button>)}</div>}
      {/* 切换时只藏起来，填了一半的费用和搜索的字都还在 */}
      {records && <div hidden={!onRecords}><Maintenance initial={records} cars={data.cars} /></div>}
      <div hidden={onRecords}>{data.orders ? <Orders data={data.orders} cars={data.cars} /> : <p className="empty-state">{t`${workspaceKey ? t`点击“刷新订单”` : t`点击工具栏的刷新按钮或按 ⌘R`}读取当前账号的服务记录。`}</p>}</div>
    </>}
    {section === "sync" && data && <Settings part={settingsPart} onPart={next => onSettingsPart?.(next)} brand={brand}
      vehicleMeta={data.meta} orderMeta={data.orderMeta} log={data.log} onImported={load}
      onSync={workspaceKey ? () => void refresh("all") : undefined} syncing={busy === "all"} />}
    {section === "checkin" && data && <Checkin key={data.account} checkinMeta={data.pointsMeta} checkinData={data.points} checkinHistory={data.checkinHistory}
      onTriggerCheckin={async () => { try { await triggerServerFetchCheckin(); } finally { await load(); } }}
      expired={data.expired} onOpenAccount={may("admin") ? () => navigate("account") : undefined} />}
    {section === "stock" && data && <Stock stockWatch={data.stock}
      onPollSecChange={async sec => keepStock(await saveStockWatchPollSec(sec))}
      onCheck={async () => keepStock(await triggerStockWatchCheck())}
      onSaveAuth={async auth => keepStock(await saveStockWatchAuth(auth))} />}
  </div>;
}
