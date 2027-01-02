import { fromServer, locale, t } from "../apps/web/i18n.js";
import { say } from "./lib/say";
import { useCallback, useEffect, useRef, useState } from "react";
import { BrandPicture, CarPicture } from "./components/CarPicture";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { ImportCard } from "./components/ImportCard";
import type { AccountStatus, NioCar } from "./lib/nio-account";
import { loadAppUpdate } from "./lib/app-update";
import type { Companion } from "./lib/companions";
import { lookAtCompanion, showCar, showEveryCar, shownCompanion } from "./lib/local-api";
import { nameVehicles } from "./lib/statistics";
import { fetchVehicleData, loadChangeFetchMeta, loadFetchMeta, type FetchMeta } from "./lib/storage";
import { vehicleIssues } from "./lib/vehicle-issues";
import { fmtTime, type VehicleResponse } from "./lib/vehicle";
import { ModulePage } from "./components/ModulePage";
import { loadRecent, RecentRows } from "./components/RecentRows";
import { ServerConnection } from "./components/ServerConnection";
import { useLoaded } from "./components/SimpleCharts";
import type { SettingsPart } from "./lib/settings-page";
import { refreshActions, refreshTarget, Workspace } from "./Workspace";
import { carFacts, freeSwaps, parkedAt, stateLine } from "../apps/web/car-status.js";
import { socText } from "../apps/web/modules/core.js";
import { rangeView, shownCompanions, switchRange } from "../apps/web/garage.js";
import { keepLevel, lookBack, may, reaches } from "../apps/web/access.js";
import { taskAccounts } from "../apps/web/accounts.js";
import { keepEvery, wantsEvery } from "../apps/web/every-car.js";
import { brandOf, everyCarPages, feedbackPage, feedbackUrl, labelOf, modulePages, navGroupsFor, pageAllowed, pageLabels, type ModulePageId, type NavGroup, type PageId as Page } from "../apps/web/nav.js";
import { followBrand } from "../apps/web/skin.js";
import "./workspace.css";
import "./desktop.css";

const bridge = window.nioAccount!;
const keyOf = (account?: AccountStatus) => account?.cars.find(car => car.id === account.vehicleId)?.key ?? "";
const isModule = (page: Page): page is ModulePageId => modulePages.includes(page as ModulePageId);
const glyphs = {
  sidebar: "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2ZM9 4v16M5.7 8h.6m-.6 3h.6",
  overview: "M3 9h7V3H3zM14 3h7v10h-7zM3 13h7v8H3zM14 17h7v4h-7z",
  details: "M3 11h18v7H3zM4 11l2-6h12l2 6M5 18v2m14-2v2M6 14h2m8 0h2M2 9h2m16 0h2",
  trips: "m3 5 6-2 6 2 6-2v16l-6 2-6-2-6 2zM9 3v16M15 5v16",
  stats: "M4 20V10h4v10zM10 20V4h4v16zM16 20v-7h4v7zM2 20h20",
  energy: "M3 7h15v10H3zM21 10.5v3M12 9l-3 3.5h3L9 16",
  rewards: "M4 11h16v10H4zM3 7h18v4H3zM12 7v14M12 7c-5 0-5.5-4-3-4 2 0 3 2 3 4Zm0 0c5 0 5.5-4 3-4-2 0-3 2-3 4Z",
  settings: "M4 7h10m5 0h1M4 17h1m5 0h10M19 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0ZM10 17a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0Z",
  update: "M12 3v12m-5-5 5 5 5-5M4 20h16",
  refresh: "M20 10a8 8 0 1 0-1 7M20 4v6h-6",
  check: "m5 12 4.5 4.5L19 7",
  next: "m9 6 6 6-6 6",
};
function SymbolIcon({ name }: { name: keyof typeof glyphs }) {
  return <svg className="symbol" viewBox="0 0 24 24" aria-hidden="true"><path d={glyphs[name]} /></svg>;
}

function VehicleOverview({ car, data, account, revision, open, onOpen, onScrolled, navigate }: {
  car?: NioCar;
  data: VehicleResponse | null;
  account: AccountStatus;
  revision: number;
  /** 「全部车况」展开着没有；`scroll` 为刚从菜单打开，要滚到那里 */
  open: false | "open" | "scroll";
  onOpen: (open: boolean) => void;
  onScrolled: () => void;
  navigate: (page: Page, part?: SettingsPart) => void;
}) {
  const { data: recent } = useLoaded(loadRecent, revision);
  const [, redraw] = useState(0);
  const more = useRef<HTMLElement>(null);
  useEffect(() => {
    const box = more.current;
    if (open !== "scroll" || !box) return;
    // 内容读到、高度撑开以后才滚得到
    const watch = new ResizeObserver(() => {
      if (!box.querySelector(".workspace > :not([role=status])")) return;
      box.scrollIntoView();
      onScrolled();
    });
    watch.observe(box);
    return () => watch.disconnect();
  }, [open, onScrolled, data]);
  const status = data?.data?.status;
  const battery = status?.soc_status;
  const prompt = !account.loggedIn ? t`登录账号` : account.cars.length ? t`请从边栏选择车辆` : t`重新读取车辆`;
  if (!car && !status) return <div className="welcome">
    <BrandPicture brand={account.accounts?.length ? brandOf(account.brand) : undefined} />
    <h2>{prompt}</h2>
    <p>{fromServer(account.vehicleError) || (account.loggedIn ? t`可在「我的账号」中管理车辆和查看登录状态。` : fromServer(account.message) || t`登录后连接车辆，在本机查看车况和行程。`)}</p>
    <button className="mac-primary" onClick={() => navigate("account")}>{!account.loggedIn && account.message ? t`重新登录` : t`打开我的账号`}</button>
  </div>;
  // 不再读取的车读数是旧的，不再据此提醒
  const low = !car?.paused && vehicleIssues(data).includes(t`电量偏低`);
  const place = may("all") ? parkedAt(data, recent?.dispatch?.cars.find(({ id }) => id === car?.id)) : null;
  const swaps = freeSwaps(recent?.perk, car?.paused);
  const range = rangeView({ range: battery?.remaining_range ?? null, actualRange: battery?.remaining_actual_range ?? null });
  return <div className="overview">
    <section className="vehicle-scene">
      <div className="vehicle-copy">
        <h2>{car?.name || t`我的车辆`}</h2>
        <p>{stateLine(data)}</p>
        {place && <p><a href={place.href} target="_blank" rel="noreferrer">{place.text}</a></p>}
        {car?.paused && !car.expired && <button className="issues paused" onClick={() => navigate("sync")}>
          <strong>{t`已暂停记录`}</strong>
          <span>{t`${battery?.sample_time ? t`显示的是 ${fmtTime(battery.sample_time)} 的车况，` : ""}在同步设置里恢复`}</span>
        </button>}
        {battery ? <>
          <div className="charge"><strong className={low ? "low" : undefined}>{socText(battery.soc)}<small>%</small></strong>
            {range.shown && <button disabled={!range.other} title={range.other && t`切换到 ${range.other[0]}`} onClick={() => { switchRange(); redraw(n => n + 1); }}>
              {range.shown[1].toLocaleString(locale)} km<small>{range.shown[0]}</small></button>}</div>
          <progress max="100" value={battery.soc} aria-label={t`车辆电量`} />
          {low && <p className="low">{t`电量偏低`}</p>}
        </> : <p>{t`等待车辆采样`}</p>}
      </div>
      <CarPicture car={car} />
    </section>
    {status && <dl className="vehicle-facts">{carFacts(data, car?.paused).map(({ label, value, warn }) =>
      <div key={label} className={warn ? "warn" : undefined}><dt>{label}</dt><dd>{value}</dd></div>)}</dl>}
    {status && swaps && <button className={"free-swaps" + (swaps.warn ? " warn" : "")} onClick={() => navigate("swaps")}>
      <span>{swaps.label}</span><strong>{swaps.value}</strong><SymbolIcon name="next" /></button>}
    {account.loggedIn && may("all") && <ImportCard key={account.vehicleId} />}
    <RecentRows cars={account.cars} data={recent} navigate={navigate} />
    {status && <section ref={more} className="more-status">
      <button aria-expanded={!!open} onClick={() => onOpen(!open)}><span><strong>{t`全部车况`}</strong><small>{t`电池、车身、轮胎、座舱、软件和全部读数`}</small></span><SymbolIcon name="next" /></button>
      {open && <Workspace section="details" revision={revision} navigate={navigate} />}
    </section>}
  </div>;
}

export default function Desktop() {
  const [page, setPage] = useState<Page>(new URLSearchParams(location.search).has("setup") ? "account" : "home");
  /** 「同步与设置」打开着哪一项，换车后仍是它 */
  const [panel, setPanel] = useState<SettingsPart | null>(null);
  const [collapsed, setCollapsed] = useState(false);
  const [account, setAccount] = useState<AccountStatus>();
  const [data, setData] = useState<VehicleResponse | null>(null);
  const [meta, setMeta] = useState<FetchMeta | null>(null);
  const [orderMeta, setOrderMeta] = useState<FetchMeta | null>(null);
  const [revision, setRevision] = useState(0);
  const [busy, setBusy] = useState(false);
  const [pendingCar, setPendingCar] = useState<string | null>(null);
  /** 选了「所有车」；只看单台的页面仍显示上次选的那辆 */
  const [every, setEvery] = useState(wantsEvery);
  /** 概览页「全部车况」展开着没有，换车、换页后仍是这样 */
  const [status, setStatus] = useState<false | "open" | "scroll">(false);
  const scrolled = useCallback(() => setStatus("open"), []);
  /** 正在看的老伙伴；只在这个窗口里切换，菜单栏和自动读取仍是现在的车 */
  const [companionKey, setCompanionKey] = useState("");
  /** 用户点的没有成功，一直写着，再点时才清掉 */
  const [failed, setFailed] = useState("");
  /** 内容没有读到；下次读到就没有了 */
  const [unread, setUnread] = useState("");
  const error = failed || unread;
  const [newVersion, setNewVersion] = useState("");
  const [feedback, setFeedback] = useState(feedbackPage);
  const request = useRef(0);
  /** 页面上的内容是哪辆车的。和页面一起换，之后的请求都写明是它 */
  const shown = useRef("");
  shown.current = keyOf(account);
  showCar(shown.current);
  useEffect(() => { setFailed(""); if (page !== "sync") setPanel(null); }, [page]);
  // 离开「应用更新」时也重读一次，那里可能刚查到新版本
  useEffect(() => { loadAppUpdate().then(update => { setNewVersion(update.latest?.version ?? ""); setFeedback(feedbackUrl(update.app, update.current)); }, () => {}); }, [page, revision]);
  const activeCar = account?.cars.find(car => car.id === account.vehicleId);
  const shownCarId = pendingCar ?? account?.vehicleId;
  const target = isModule(page) ? null : refreshTarget(page);
  const refreshAction = target && refreshActions[target];
  const canRefresh = !busy && !activeCar?.expired && (target !== "vehicle" || !!activeCar || !!data);
  const look = useCallback((car?: Companion) => {
    lookAtCompanion(car?.key ?? "");
    lookBack(car?.lastAt ?? 0);
    setCompanionKey(car?.key ?? "");
  }, []);
  /** 上次没有读到 */
  const missed = useRef(false);
  // Swap the account and its sample together so a vehicle switch never shows an empty page.
  const load = useCallback(async (selection?: AccountStatus) => {
    /** 换了车，它的数据还没有读到：上一辆的不能留着 */
    const forget = () => { setData(null); setMeta(null); setOrderMeta(null); };
    const id = ++request.current;
    let next = selection;
    try {
      next ??= await bridge.status();
      if (id !== request.current) return;
      if (shownCompanion()) {
        if (next.companions?.some(car => car.key === shownCompanion() && !car.hidden)) {
          keepLevel(next.access?.level);
          if (keyOf(next) !== shown.current) forget();
          setAccount(next);
          setUnread("");
          if (missed.current) setRevision(value => value + 1);
          missed.current = false;
          return;
        }
        // 隐藏了，或又回到账号里
        look();
      }
      const car = keyOf(next);
      const [sample, stamp, orders] = await Promise.all([fetchVehicleData(car), loadFetchMeta(car), loadChangeFetchMeta(car)]);
      if (id !== request.current) return;
      keepLevel(next.access?.level);
      setAccount(next);
      const carId = sample?.data?.status?.vehicle_id;
      const match = !next.loggedIn || (next.vehicleId && (!carId || carId === next.vehicleId));
      setData(match ? sample : null);
      setMeta(stamp);
      setOrderMeta(orders);
      setRevision(value => value + 1);
      setUnread("");
      missed.current = false;
    } catch (err) {
      if (id !== request.current) return;
      // 车已经换了，只是它的数据没有读到
      if (next && keyOf(next) !== shown.current) {
        keepLevel(next.access?.level);
        setAccount(next);
        forget();
      }
      setUnread(fromServer(String(err instanceof Error ? err.message : err || t`无法读取车辆`)));
      // 连内容也读不到时，只写这一句，恢复后它自己会消失
      setFailed("");
      missed.current = true;
    }
  }, [look]);
  const leaveCompanion = useCallback(() => {
    if (!shownCompanion()) return;
    look();
    void load();
  }, [look, load]);
  const refresh = useCallback(async () => {
    if (!refreshAction || !canRefresh) return;
    setBusy(true);
    setFailed("");
    try { await refreshAction.run(); }
    catch (err) { setFailed(err instanceof Error ? err.message : t`同步失败`); }
    finally { await load(); setBusy(false); }
  }, [load, refreshAction, canRefresh]);
  useEffect(() => {
    void load();
    const reload = () => void load();
    window.addEventListener("nio-cars", reload);
    const stop = bridge.onDataUpdated(load);
    return () => { stop(); window.removeEventListener("nio-cars", reload); };
  }, [load]);
  useEffect(() => {
    return bridge.onCommand((command, selection) => {
      if (command === "sidebar") setCollapsed(hidden => !hidden);
      if (command === "refresh") void refresh();
      // 以前的「车辆详情」，现在是概览页里的一段
      if (command === "details") {
        leaveCompanion();
        setStatus("scroll");
        setPage("home");
      }
      if (Object.hasOwn(pageLabels, command)) {
        if (!pageAllowed(command as Page, { companion: true })) leaveCompanion();
        setPage(command as Page);
      }
      if (command === "selection" && selection) {
        setFailed("");
        setPendingCar(null);
        look();
        if (!selection.loggedIn && !selection.unbound) {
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
  }, [load, refresh, look, leaveCompanion]);
  const chooseEvery = (value: boolean) => { keepEvery(value); setEvery(value); };
  const select = async (car: NioCar) => {
    if (busy) return;
    if (joined) chooseEvery(false);
    if (car.id === account?.vehicleId) return leaveCompanion();
    look();
    setPendingCar(car.id);
    setBusy(true);
    setFailed("");
    try { await load(await bridge.select(car.id)); }
    catch { setFailed(t`车辆切换失败，请在「我的账号」里点「检查登录和车辆」。`); }
    finally { setPendingCar(null); setBusy(false); }
  };
  const brand = brandOf(account?.companions?.find(car => car.key === companionKey)?.brand ?? account?.brand);
  const known = Boolean(account?.loggedIn || account?.cars.length);
  useEffect(() => { if (known) followBrand(brand); }, [known, brand]);
  const level = account?.access?.level ?? "admin";
  const visitor = !reaches(level, "admin");
  // 签到、福利和库存属于蔚来账号，看乐道的车时也保留
  const rewards = account?.nio ?? brand === "nio";
  const companions = nameVehicles((account?.companions ?? []).filter(car => !car.hidden));
  const companion = companions.find(car => car.key === companionKey);
  const listed = shownCompanions(account?.cars ?? [], companions, companionKey);
  const seen = companion ? { companion: true } : { rewards, tasks: rewards || taskAccounts(account?.accounts ?? []).length > 0, level, desktop: true };
  const joins = everyCarPages.has(page);
  const joined = every && joins && !companion && (account?.cars.length ?? 0) > 1;
  showEveryCar(joined);
  const groups = navGroupsFor(seen);
  const group = groups.find(item => item.pages.includes(page)) ?? groups[0];
  const tabs = group.pages;
  const visiblePage = pageAllowed(page, seen) ? page : companion ? "companion" : "home";
  // 哪一组有问题，边栏上就在哪一组后面标出来
  const marks: Record<string, string> = {
    overview: activeCar?.paused || companion ? "" : vehicleIssues(data).join(t`，`),
    energy: account?.loggedIn && orderMeta?.ok === false ? t`订单同步失败` : "",
    settings: account && !account.loggedIn && !account.unbound ? fromServer(account.message) || t`需要登录` : "",
  };
  // 换一辆车看时页面从头来，不然上一辆的内容还在。这几页不是哪辆车的
  const about = ["account", "app", "dispatch"].includes(page) ? "" : account?.vehicleId;
  const navItem = (item: NavGroup) => <button key={item.id} className="side-item" aria-current={item === group ? "true" : undefined}
    onClick={() => setPage(item.pages[0])}><SymbolIcon name={item.id} />{item.label}
    {marks[item.id] && <i className="mark" role="img" aria-label={marks[item.id]} title={marks[item.id]} />}</button>;
  // 没有车时首页自己写了原因
  const expired = account && !account.loggedIn && page !== "account" && (page !== "home" || account.cars.length) ? fromServer(account.message) : "";
  const stale = target === "vehicle" && account?.vehicleId && meta?.error ? meta.error : "";
  const warning = error || expired || (stale && stale + (data ? t`，当前显示上次采样。` : ""));
  // 提示旁边的按钮直接打开能处理它的页面
  const remedy = error || visitor ? null : expired ? t`重新登录` : /登录|会话失效|sign(ed)?[- ]in|session/i.test(stale) ? t`检查登录` : t`查看运行日志`;
  return <div className={"mac-window" + (collapsed ? " narrow" : "")}>
    {!collapsed && <aside className="sidebar">
      <div className="title-drag" />
      <nav aria-label={t`我的车辆`}>
        <h2>{t`我的车辆`}</h2>
        {(account?.cars.length ?? 0) > 1 && <button className="side-item car-choice every" disabled={busy || !joins} title={joins ? undefined : t`这一页只看单台车`}
          aria-pressed={joined} onClick={() => { setFailed(""); chooseEvery(true); leaveCompanion(); }}>
          <SymbolIcon name="overview" /><span>{t`所有车`}</span>
          {joined && <SymbolIcon name="check" />}
        </button>}
        {account?.cars.map((car, index) => <button key={car.id} className="side-item car-choice" disabled={busy}
          title={car.name} aria-pressed={!companion && !joined && car.id === shownCarId} onClick={() => void select(car)}>
          <CarPicture car={car} small decorative fallback={<SymbolIcon name="details" />} />
          <span>{car.name}{account.cars.filter(other => other.name === car.name).length > 1 ? " · " + (index + 1) : ""}{car.paused && <small>{car.expired ? t`已停止更新` : t`已暂停`}</small>}</span>
          {!companion && !joined && car.id === shownCarId && <SymbolIcon name="check" />}
        </button>)}
        {listed.length > 0 && <h2 className="companions">{t`老伙伴`}</h2>}
        {listed.map(car => <button key={car.key} className="side-item car-choice" disabled={busy} title={car.name} aria-pressed={car === companion}
          onClick={() => { setFailed(""); look(car); }}>
          <CarPicture car={{ name: car.name, model: car.model ?? undefined, image: car.image ?? undefined }} small decorative fallback={<SymbolIcon name="details" />} />
          <span>{car.name}</span>
          {car === companion && <SymbolIcon name="check" />}
        </button>)}
        {!account?.cars.length && !visitor && <button className="side-item" onClick={() => setPage("account")}>{say`${<SymbolIcon name="details" />}连接车辆`}</button>}
      </nav>
      <nav aria-label={t`看板`}><h2>{t`看板`}</h2>{groups.filter(item => item.id !== "settings").map(navItem)}</nav>
      <nav className="side-bottom" aria-label={t`应用`}>
        {newVersion && page !== "app" && <button className="side-item" onClick={() => { leaveCompanion(); setPage("app"); }}>{say`${<SymbolIcon name="update" />}有新版本 v${newVersion}`}</button>}
        {groups.filter(item => item.id === "settings").map(navItem)}</nav>
    </aside>}
    <main className="mac-main">
      <header className="mac-toolbar" role="group" aria-label={t`工具栏`}>
        <button onClick={() => setCollapsed(!collapsed)} title={t`切换边栏 (⌥⌘S)`} aria-label={t`切换边栏`} aria-expanded={!collapsed}><SymbolIcon name="sidebar" /></button>
        <h1>{group.label}</h1>
        <nav className="mac-tabs" aria-label={t`${group.label}的页面`}>
          {tabs.map(id => <button key={id} aria-current={visiblePage === id ? "page" : undefined} onClick={() => setPage(id)}>{labelOf(id, level)}</button>)}
          {group.id === "settings" && <>
            <a href={t`https://niomate.net/guide.html`} target="_blank" rel="noreferrer">{t`使用指南`}</a>
            <a href={feedback} target="_blank" rel="noreferrer">{t`反馈问题`}</a>
          </>}
        </nav>
        <span role="status">{busy ? t`正在更新…` : companion ? companion.name : joined ? t`所有车` : page !== "home" ? activeCar?.name : meta?.ok && data ? t`上次同步 ${fmtTime(meta.at)}` : ""}</span>
        {refreshAction && <button onClick={() => void refresh()} title={refreshAction.label + " (⌘R)"}
          aria-label={refreshAction.label} disabled={!canRefresh}><SymbolIcon name="refresh" /></button>}
      </header>
      <div className="mac-content" key={[page, companionKey, about, joined, account?.loggedIn].join()}>
        {warning && <div className={"problem" + (account?.unbound && warning === expired ? " quiet" : "")} role="alert"><p>{warning}</p>
          {remedy && <button onClick={() => { const log = remedy === t`查看运行日志`; setPanel(log ? "log" : null); setPage(log ? "sync" : "account"); }}>{remedy}</button>}</div>}
        <ErrorBoundary>{account && (visiblePage === "home"
          ? visitor && !account.cars.length ? <p className="empty-state">{t`暂时没有你可以看的车，请联系管理员。`}</p>
          : <VehicleOverview account={account} car={activeCar} data={data} revision={revision} open={status} onOpen={value => setStatus(value && "open")} onScrolled={scrolled}
              navigate={(next, panel) => { setPanel(panel ?? null); setPage(next); }} />
          : isModule(visiblePage) ? <ModulePage page={visiblePage} vehicle={shown.current} companion={companion} revision={revision} signedIn={account.loggedIn} onAccount={() => setPage("account")} />
          : <Workspace section={visiblePage} revision={revision} settingsPart={panel} onSettingsPart={setPanel}
              navigate={(next, panel) => { setPanel(panel ?? null); setPage(next); }}
              onLook={car => { setFailed(""); look(car); setPage("companion"); }} />)}
          {/* 服务器连不上时读不到账号，这时也要能断开 */}
          {!account && <div className="workspace"><ServerConnection /></div>}</ErrorBoundary>
      </div>
    </main>
  </div>;
}
