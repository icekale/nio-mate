import { useCallback, useEffect, useRef, useState } from "react";
import { ErrorBoundary } from "./components/ErrorBoundary";
import type { AccountStatus, NioCar } from "./lib/nio-account";
import { fetchVehicleData, loadFetchMeta, type FetchMeta } from "./lib/storage";
import { chargeStateLabel, fmtTime, vehicleStateLabel, type VehicleResponse } from "./lib/vehicle";
import { ModulePage, modulePages, type ModulePageId } from "./components/ModulePage";
import { refreshActions, refreshTarget, sections, Workspace } from "./Workspace";
import "./workspace.css";
import "./desktop.css";

const pictures = import.meta.glob<string>("../apps/web/cars/*.webp", { eager: true, query: "?url", import: "default" });
const bridge = window.nioAccount!;
const pages = { home: "车辆概览", ...sections, ...modulePages };
type Page = keyof typeof pages;
const primary: Page[] = ["home", "details", "trips", "drives", "timeline", "places", "journeys", "stats", "battery", "achievements", "trends", "orders", "geofences", "checkin", "tasks"];
const isModule = (page: Page): page is ModulePageId => Object.hasOwn(modulePages, page);
const glyphs = {
  sidebar: "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2ZM9 4v16M5.7 8h.6m-.6 3h.6",
  home: "M3 9h7V3H3zM14 3h7v10h-7zM3 13h7v8H3zM14 17h7v4h-7z",
  details: "M3 11h18v7H3zM4 11l2-6h12l2 6M5 18v2m14-2v2M6 14h2m8 0h2M2 9h2m16 0h2",
  trips: "m3 5 6-2 6 2 6-2v16l-6 2-6-2-6 2zM9 3v16M15 5v16",
  drives: "M6 21a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5ZM18 8a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5ZM8.5 18.5H16a3 3 0 0 0 0-6.5H8a3 3 0 0 1 0-6.5h7.5",
  geofences: "M12 21s6.5-5.7 6.5-11a6.5 6.5 0 0 0-13 0c0 5.3 6.5 11 6.5 11ZM14.5 10a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0Z",
  timeline: "M5 6h14M5 12h14M5 18h14M3 6h.01M3 12h.01M3 18h.01",
  stats: "M4 20V10h4v10zM10 20V4h4v16zM16 20v-7h4v7zM2 20h20",
  journeys: "M4 9h16v10H4zM9 9V6.5A1.5 1.5 0 0 1 10.5 5h3A1.5 1.5 0 0 1 15 6.5V9M8 9v10m8-10v10",
  achievements: "M7 4h10v5a5 5 0 0 1-10 0zM7 6H4v1.5A3.5 3.5 0 0 0 7.5 11M17 6h3v1.5a3.5 3.5 0 0 1-3.5 3.5M12 14v4m-4 2h8",
  places: "M3 6l6-2.5 6 2.5 6-2.5V18l-6 2.5L9 18l-6 2.5zM12 14.5s3-2.6 3-5a3 3 0 0 0-6 0c0 2.4 3 5 3 5Z",
  battery: "M3 7h15v10H3zM21 10.5v3M12 9l-3 3.5h3L9 16",
  trends: "M3 3v17h18M6 15l4-6 4 3 6-8",
  orders: "M5 3h14v18l-3.5-2-3.5 2-3.5-2L5 21zM9 8h6m-6 5h6",
  checkin: "M4 5h16v16H4zM8 3v4m8-4v4M4 10h16m-11 5 2 2 4-4",
  tasks: "M5 4h14v16H5zM8 9h8m-8 4h8m-8 4h5",
  sync: "M4 7h10m5 0h1M4 17h1m5 0h10M19 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0ZM10 17a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0Z",
  account: "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM15 10a3 3 0 1 1-6 0 3 3 0 0 1 6 0ZM6 18c2-5 10-5 12 0",
  refresh: "M20 10a8 8 0 1 0-1 7M20 4v6h-6",
  check: "m5 12 4.5 4.5L19 7",
  next: "m9 6 6 6-6 6",
};
function SymbolIcon({ name }: { name: keyof typeof glyphs }) {
  return <svg className="symbol" viewBox="0 0 24 24" aria-hidden="true"><path d={glyphs[name]} /></svg>;
}

function carImage(car?: NioCar, small = false) {
  const model = car?.model || car?.name.toUpperCase().replace(/\s/g, "").replace("TOURING", "T").match(/E[SCT]\dT?/)?.[0];
  return pictures["../apps/web/cars/" + model + (small ? "-small" : "") + ".webp"];
}

function VehicleOverview({ car, data, account, navigate }: {
  car?: NioCar;
  data: VehicleResponse | null;
  account: AccountStatus;
  navigate: (page: Page) => void;
}) {
  const image = carImage(car);
  const status = data?.data?.status;
  const battery = status?.soc_status;
  const doors = status?.door_status;
  const climate = status?.hvac_status;
  const exterior = status?.exterior_status;
  const value = (number: number | undefined, unit: string) => typeof number === "number" && Number.isFinite(number) ? number.toLocaleString("zh-CN") + unit : "—";
  const closed = (flag?: number) => flag === 1 ? "已关闭" : flag === 0 ? "已开启" : "—";
  const lock = doors?.vehicle_lock_status;
  const prompt = !account.loggedIn ? "登录蔚来账号" : account.cars.length ? "请从边栏选择车辆" : "重新读取车辆";
  if (!car && !status) return <div className="welcome">
    <img src={pictures["../apps/web/cars/ES6.webp"]} alt="蔚来 ES6 示意图" />
    <h2>{prompt}</h2>
    <p>{account.vehicleError || (account.loggedIn ? "可在蔚来账号中管理车辆和查看登录状态。" : "使用蔚来官方登录窗口连接车辆，在本机查看车况和行程。")}</p>
    <button className="mac-primary" onClick={() => navigate("account")}>打开蔚来账号</button>
  </div>;
  const groups = [
    { name: "电池与续航", rows: [
      ["充电状态", battery?.charge_state == null ? "—" : chargeStateLabel(battery.charge_state)],
      ["标准续航", value(battery?.remaining_range, " km")],
      ["实际续航", value(battery?.remaining_actual_range, " km")],
      ["总里程", value(exterior?.mileage, " km")],
    ] },
    { name: "车身与座舱", rows: [
      ["尾门", closed(doors?.tailgate_ajar_status)], ["前舱盖", closed(doors?.engine_hood_ajar_status)],
      ["车内温度", value(climate?.temperature, " °C")], ["车外温度", value(climate?.outside_temperature, " °C")],
    ] },
  ];
  return <div className="overview">
    <section className="vehicle-scene">
      <div className="vehicle-copy">
        <h2>{car?.name || "我的车辆"}</h2>
        <p>{[exterior?.vehicle_state == null ? "" : vehicleStateLabel(exterior.vehicle_state),
          lock === 1 ? "已锁车" : lock === 0 ? "未锁车" : ""].filter(Boolean).join(" · ")}</p>
        {battery ? <>
          <div className="charge"><strong>{battery.soc ?? "—"}<small>%</small></strong>
            <span>{value(battery.remaining_range ?? battery.remaining_actual_range, " km")}</span></div>
          <progress max="100" value={battery.soc} aria-label="车辆电量" />
        </> : <p>等待车辆采样</p>}
      </div>
      {image && <img key={image} src={image} fetchPriority="high" draggable={false} alt={(car?.model || car?.name) + " 车型示意图"} />}
    </section>
    <div className="vehicle-groups">
      {groups.map(group => <section key={group.name}>
        <h3>{group.name}</h3>
        <dl>{group.rows.map(([key, reading]) => <div key={key}><dt>{key}</dt><dd>{reading}</dd></div>)}</dl>
      </section>)}
    </div>
    <button className="more-details" onClick={() => navigate("details")}>查看全部车况<SymbolIcon name="next" /></button>
  </div>;
}

export default function Desktop() {
  const [page, setPage] = useState<Page>(new URLSearchParams(location.search).has("setup") ? "account" : "home");
  const [showLog, setShowLog] = useState(false);
  const [collapsed, setCollapsed] = useState(false);
  const [account, setAccount] = useState<AccountStatus>();
  const [data, setData] = useState<VehicleResponse | null>(null);
  const [meta, setMeta] = useState<FetchMeta | null>(null);
  const [revision, setRevision] = useState(0);
  const [busy, setBusy] = useState(false);
  const [pendingCar, setPendingCar] = useState<string | null>(null);
  const [error, setError] = useState("");
  const request = useRef(0);
  useEffect(() => { if (page !== "sync") setShowLog(false); }, [page]);
  const activeCar = account?.cars.find(car => car.id === account.vehicleId);
  const shownCarId = pendingCar ?? account?.vehicleId;
  const target = isModule(page) ? null : refreshTarget(page);
  const refreshAction = target && refreshActions[target];
  const canRefresh = !busy && (target !== "vehicle" || !!activeCar || !!data);
  // Swap the account and its sample together so a vehicle switch never shows an empty page.
  const load = useCallback(async (selection?: AccountStatus) => {
    const id = ++request.current;
    try {
      const [next, sample, stamp] = await Promise.all([selection ?? bridge.status(), fetchVehicleData(), loadFetchMeta()]);
      if (id !== request.current) return;
      setAccount(next);
      const carId = sample?.data?.status?.vehicle_id;
      const match = !next.loggedIn || (next.vehicleId && (!carId || carId === next.vehicleId));
      setData(match ? sample : null);
      setMeta(stamp);
      setRevision(value => value + 1);
    } catch (err) {
      if (id === request.current) setError(err instanceof Error ? err.message : "无法读取车辆");
    }
  }, []);
  const refresh = useCallback(async () => {
    if (!refreshAction || !canRefresh) return;
    setBusy(true);
    setError("");
    try { await refreshAction.run(); }
    catch (err) { setError(err instanceof Error ? err.message : "同步失败"); }
    finally { await load(); setBusy(false); }
  }, [load, refreshAction, canRefresh]);
  useEffect(() => {
    void load();
    return bridge.onDataUpdated(load);
  }, [load]);
  useEffect(() => {
    return bridge.onCommand((command, selection) => {
      if (command === "sidebar") setCollapsed(hidden => !hidden);
      if (command === "refresh") void refresh();
      if (Object.hasOwn(pages, command)) setPage(command as Page);
      if (command === "selection" && selection) {
        setError("");
        setPendingCar(null);
        if (!selection.loggedIn) {
          setData(null);
          setMeta(null);
          setAccount(selection);
          setPage("account");
        } else {
          setPage(current => current === "account" && selection.vehicleId ? "home" : current);
          void load(selection);
        }
      }
    });
  }, [load, refresh]);
  const select = async (car: NioCar) => {
    if (car.id === account?.vehicleId || busy) return;
    setPendingCar(car.id);
    setBusy(true);
    setError("");
    try { await bridge.select(car.id); }
    catch { setPendingCar(null); setError("车辆切换失败，请在蔚来账号中重新读取车辆。"); }
    finally { setBusy(false); }
  };
  const navItem = (id: Page) => <button key={id} className="side-item" aria-current={page === id ? "page" : undefined}
    onClick={() => setPage(id)}><SymbolIcon name={id} />{pages[id]}</button>;
  const warning = error || (target === "vehicle" && account?.vehicleId && meta?.error && meta.error + (data ? "，当前显示上次采样。" : ""));
  return <div className={"mac-window" + (collapsed ? " narrow" : "")}>
    {!collapsed && <aside className="sidebar">
      <div className="title-drag" />
      <nav aria-label="我的车辆">
        <h2>我的车辆</h2>
        {account?.cars.map((car, index) => <button key={car.id} className="side-item car-choice" disabled={busy}
          title={car.name} aria-pressed={car.id === shownCarId} onClick={() => void select(car)}>
          {carImage(car, true) ? <img src={carImage(car, true)} draggable={false} alt="" /> : <SymbolIcon name="details" />}
          <span>{car.name}{account.cars.filter(other => other.name === car.name).length > 1 ? " · " + (index + 1) : ""}</span>
          {car.id === shownCarId && <SymbolIcon name="check" />}
        </button>)}
        {!account?.cars.length && <button className="side-item" onClick={() => setPage("account")}><SymbolIcon name="details" />连接车辆</button>}
      </nav>
      <nav aria-label="看板"><h2>看板</h2>{primary.map(navItem)}</nav>
      <nav className="side-bottom" aria-label="应用">{navItem("account")}{navItem("sync")}</nav>
    </aside>}
    <main className="mac-main">
      <header className="mac-toolbar" role="group" aria-label="工具栏">
        <button onClick={() => setCollapsed(!collapsed)} title="切换边栏 (⌥⌘S)" aria-label="切换边栏" aria-expanded={!collapsed}><SymbolIcon name="sidebar" /></button>
        <h1>{pages[page]}</h1>
        <span role="status">{busy ? "正在更新…" : page !== "home" ? activeCar?.name : meta?.ok && data ? "上次同步 " + fmtTime(meta.at) : ""}</span>
        {refreshAction && <button onClick={() => void refresh()} title={refreshAction.label + " (⌘R)"}
          aria-label={refreshAction.label} disabled={!canRefresh}><SymbolIcon name="refresh" /></button>}
      </header>
      <div className="mac-content" key={page + (account?.loggedIn ? "" : "-out")}>
        {warning && <p className="problem" role="alert">{warning}</p>}
        <ErrorBoundary>{account && (page === "home"
          ? <VehicleOverview account={account} car={activeCar} data={data} navigate={setPage} />
          : isModule(page) ? <ModulePage page={page} vehicleId={account.vehicleId} revision={revision} onAccount={() => setPage("account")} />
          : <Workspace section={page} revision={revision} syncPanel={showLog ? "log" : null}
              navigate={(next, panel) => { setShowLog(panel === "log"); setPage(next); }} />)}</ErrorBoundary>
      </div>
    </main>
  </div>;
}
