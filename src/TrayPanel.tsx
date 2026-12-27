import { useCallback, useEffect, useRef, useState } from "react";
import { trayCarView, trayRelativeTime, type TrayCarView, type TrayDashboard, type TrayDashboardCar } from "./lib/tray-panel";
import type { TrayActionResult } from "./lib/tray-bridge";
import { CarPicture } from "./components/CarPicture";
import "./tray.css";

const bridge = window.nioTray!;

function Icon({ d, spin }: { d: string; spin?: boolean }) {
  return <svg viewBox="0 0 24 24" aria-hidden="true" className={spin ? "spin" : undefined}><path d={d} /></svg>;
}
const REFRESH = "M20 10a8 8 0 1 0-1 7M20 4v6h-6";
const QUIT = "M12 3v9M6.5 6.8a7.5 7.5 0 1 0 11 0";

function Lock({ locked }: { locked: boolean }) {
  return <svg className="tray-lock" viewBox="0 0 16 16" aria-hidden="true">
    <rect x="3.2" y="7" width="9.6" height="6.6" rx="1.8" />
    <path d={locked ? "M5.4 7V5.1a2.6 2.6 0 0 1 5.2 0V7" : "M5.4 7V4.6a2.6 2.6 0 0 1 5-1"} />
  </svg>;
}

function Reading({ view }: { view: TrayCarView }) {
  return <strong>{view.soc == null ? "—" : Math.round(view.soc)}<small>%</small></strong>;
}

function Charge({ view }: { view: TrayCarView }) {
  return <span className="tray-bar"><i style={{ width: `${Math.max(0, Math.min(100, view.soc ?? 0))}%` }} /></span>;
}

function Line({ view, text }: { view: TrayCarView; text: string }) {
  return <span className={"tray-line " + view.tone}>
    {view.tone === "charge" && <svg viewBox="0 0 10 14" aria-hidden="true"><path d="M6.2 0 .8 8h3.4L3.4 14 9.2 5.6H5.6z" /></svg>}{text}
  </span>;
}

const km = (value: number | null) => value == null ? "— km" : `${Math.round(value)} km`;
const tones = (view: TrayCarView) => (view.low ? " low" : "") + (view.locked === false && view.tone === "warn" ? " unlocked" : "");

/** 单辆：数字和车图并排 */
function CarHero({ car, label, view }: { car: TrayDashboardCar; label: string; view: TrayCarView }) {
  // 没锁车由右边的锁说明，没关的门窗在下面写全，这里不再重复
  const plain = !view.line || view.line === "未锁车" || view.line === "有门窗没关";
  return <section className={"tray-hero" + tones(view)} aria-label={label}>
    <div className="tray-hero-main">
      <div className="tray-hero-num"><Reading view={view} /><b>{km(view.range)}</b><span>实际 {km(view.actual)}</span></div>
      <CarPicture car={car} />
    </div>
    <Charge view={view} />
    <div className="tray-hero-foot">
      {plain ? <span className="tray-line">{view.state}</span>
        : <Line view={view} text={[view.line, view.power].filter(Boolean).join("，")} />}
      {view.locked != null && <span className="tray-hero-lock"><Lock locked={view.locked} />{view.locked ? "已上锁" : "未上锁"}</span>}
    </div>
  </section>;
}

/** 全部：每辆车一列，点一辆就只看这一辆 */
function CarTile({ car, label, view, disabled, onSelect }: {
  car: TrayDashboardCar;
  label: string;
  view: TrayCarView;
  disabled: boolean;
  onSelect: () => void;
}) {
  const line = view.line || (view.actual == null ? view.state : `实际 ${km(view.actual)}`);
  const lock = view.locked == null ? "" : view.locked ? "已上锁" : "未上锁";
  return <button type="button" className={"tray-car" + tones(view)} title={car.name} disabled={disabled} onClick={onSelect}
    aria-label={[label, view.soc == null ? "" : `电量 ${Math.round(view.soc)}%`, `续航 ${km(view.range)}`, lock, line].filter(Boolean).join("，")}>
    <span className="tray-car-top"><b>{label}</b>{view.locked != null && <Lock locked={view.locked} />}</span>
    <span className="tray-car-pic"><CarPicture car={car} small decorative /></span>
    <span className="tray-car-num"><Reading view={view} /><span>{km(view.range)}</span></span>
    <Charge view={view} />
    <Line view={view} text={line} />
  </button>;
}

const ALL_KEY = "nio-tray-all-cars";
function savedAll(): boolean {
  try { return localStorage.getItem(ALL_KEY) === "1"; } catch { return false; }
}

export function TrayPanel() {
  const [board, setBoard] = useState<TrayDashboard | null>(null);
  /** 读不到数据的原因：没有登录，或服务暂时没有响应 */
  const [problem, setProblem] = useState<"login" | "offline" | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [all, setAll] = useState(savedAll);
  /** 正在切换过去的车，先显示它已有的读数 */
  const [switching, setSwitching] = useState<string | null>(null);
  const [toast, setToast] = useState<{ tone: "ok" | "err"; text: string } | null>(null);
  const [now, setNow] = useState(Date.now());
  const toastTimer = useRef<number | undefined>(undefined);
  const panel = useRef<HTMLDivElement>(null);

  const load = useCallback(async () => {
    try {
      const res = await fetch(`/api/tray?_=${Date.now()}`);
      if (res.status === 401) { setBoard(null); setProblem("login"); return; }
      if (!res.ok) { setProblem("offline"); return; }
      const data = (await res.json()) as TrayDashboard;
      if (data.ok) { setBoard(data); setProblem(null); }
    } catch { setProblem("offline"); }
  }, []);

  const flash = useCallback((tone: "ok" | "err", text: string) => {
    setToast({ tone, text });
    window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), 2600);
  }, []);

  useEffect(() => {
    void load();
    const off = bridge.onRefresh(() => void load());
    const timer = window.setInterval(() => { setNow(Date.now()); void load(); }, 30_000);
    return () => { off(); window.clearInterval(timer); window.clearTimeout(toastTimer.current); };
  }, [load]);

  // 面板一打开，系统就会让第一个按钮获得焦点；用 Tab 键操作时才画焦点框
  useEffect(() => {
    const root = document.documentElement;
    const onKey = (event: KeyboardEvent) => { if (event.key === "Tab") root.classList.add("tray-keys"); };
    const onBlur = () => root.classList.remove("tray-keys");
    window.addEventListener("keydown", onKey);
    window.addEventListener("blur", onBlur);
    return () => { window.removeEventListener("keydown", onKey); window.removeEventListener("blur", onBlur); };
  }, []);

  // 面板高度随内容自适应
  useEffect(() => {
    const el = panel.current;
    if (!el) return;
    const observer = new ResizeObserver(() => bridge.resize(el.offsetHeight));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const run = async (action: string, fn: () => Promise<TrayActionResult>, okText: string) => {
    if (busy) return;
    setBusy(action);
    try {
      const result = await fn();
      if (!result.ok) { flash("err", result.error ?? "操作失败"); return; }
      flash("ok", okText);
      await load();
    } catch (err) {
      flash("err", err instanceof Error ? err.message : "操作失败");
    } finally {
      setBusy(null);
    }
  };

  const showAll = (value: boolean) => {
    setAll(value);
    try { localStorage.setItem(ALL_KEY, value ? "1" : "0"); } catch { /* 只是下次打开时不保持 */ }
  };

  const cars = board?.account.cars ?? [];
  const label = (car: TrayDashboardCar) => car.model && cars.filter(other => other.model === car.model).length === 1 ? car.model : car.name;
  const readings = new Map(board?.cars?.map(reading => [reading.id, reading]));
  const views = new Map(cars.map(car => [car.id, trayCarView(readings.get(car.id))]));
  const selected = cars.find(car => car.id === (switching ?? board?.account.vehicleId));
  const single = all && cars.length > 1 ? undefined : selected ?? (cars.length === 1 ? cars[0] : undefined);
  const notes = (single ? [single] : cars).map(car => [car, views.get(car.id)!.note] as const).filter(([, note]) => note);
  const choose = async (car: TrayDashboardCar) => {
    showAll(false);
    if (car === selected) return;
    setSwitching(car.id);
    await run("car", () => bridge.selectCar(car.id), `已切换到 ${label(car)}`);
    setSwitching(null);
  };
  const rewards = board ? board.checkin.claimable + board.checkin.boxes : 0;
  const quit = <button className="tray-icon-btn" title="退出 NIO Mate" aria-label="退出 NIO Mate" onClick={() => bridge.quit()}><Icon d={QUIT} /></button>;

  if (!board) return <div className="tray-panel" ref={panel} aria-busy={!problem}>
    {problem ? <div className="tray-empty">
      <h1>{problem === "login" ? "需要登录蔚来账号" : "暂时读不到数据"}</h1>
      <p>{problem === "login" ? "还没有登录，或登录已经失效。" : "稍后会自动重试。"}</p>
      <button className="tray-open" onClick={() => bridge.open(problem === "login" ? "account" : undefined)}>{problem === "login" ? "去登录" : "打开看板"}</button>
    </div> : <div className="tray-skeleton" />}
    <footer className="tray-foot"><span />{quit}</footer>
  </div>;

  const { checkin } = board;
  return <div className="tray-panel" ref={panel}>
    {cars.length > 1 && <div className="tray-tabs" role="group" aria-label="显示哪辆车">
      {cars.map(car => {
        const view = views.get(car.id)!;
        const due = single && car !== single ? view.tone === "warn" ? view.line : view.low ? "电量偏低" : "" : "";
        return <button key={car.id} type="button" aria-pressed={car === single} disabled={busy !== null} title={due ? `${car.name}：${due}` : car.name}
          aria-label={due ? `${label(car)}，${due}` : undefined} onClick={() => void choose(car)}><span>{label(car)}</span>{due && <i />}</button>;
      })}
      <button type="button" aria-pressed={!single} onClick={() => showAll(true)}>全部</button>
    </div>}
    {single ? <CarHero car={single} label={label(single)} view={views.get(single.id)!} />
      : <section className="tray-cars" aria-label="车辆" data-count={Math.min(cars.length, 3)}>
        {cars.map(car => <CarTile key={car.id} car={car} label={label(car)} view={views.get(car.id)!} disabled={busy !== null} onSelect={() => void choose(car)} />)}
      </section>}
    {!selected && cars.length > 1 && <p className="tray-note">还没有选择车辆，点一辆设为当前车辆。</p>}
    {notes.map(([car, note]) => <p className="tray-note" key={car.id}>{!single && <b>{label(car)}</b>}{note}</p>)}

    <section className="tray-rows">
      <div><h2>签到</h2>
        <span>{checkin.checkedIn ? "今日已签" : "今日未签"}{checkin.continuousDays > 0 && <em>连续 {checkin.continuousDays} 天</em>}</span>
        {checkin.checkedIn ? checkin.credit != null && <span className="tray-end">{checkin.credit.toLocaleString("zh-CN")} 积分</span>
          : <button className="tray-link" disabled={busy !== null} onClick={() => void run("checkin", () => bridge.checkin(), "签到状态已更新")}>{busy === "checkin" ? "签到中…" : "立即签到"}</button>}
      </div>
      <div><h2>福利</h2>
        <span className={rewards ? "tray-due" : undefined}>{rewards
          ? [checkin.claimable && `${checkin.claimable} 份奖励待领`, checkin.boxes && `${checkin.boxes} 个盲盒`].filter(Boolean).join("，") : "暂无待领"}
          <em title={checkin.welfareError ?? undefined}>{checkin.welfareError ? "上次检查失败" : trayRelativeTime(checkin.welfareAt, now)}</em></span>
        <button className="tray-link" disabled={busy !== null} onClick={() => void run("welfare", () => bridge.welfare(), "福利任务已重新检查")}>{busy === "welfare" ? "检查中…" : "检查"}</button>
      </div>
    </section>

    <footer className="tray-foot">
      {selected && <button className="tray-icon-btn" disabled={busy !== null} title={`刷新 ${label(selected)}`} aria-label={`刷新 ${label(selected)}`}
        onClick={() => void run("refresh", () => bridge.refresh(), `已开始刷新 ${label(selected)}`)}><Icon d={REFRESH} spin={busy === "refresh"} /></button>}
      <span className={toast?.tone} role="status">{toast?.text ?? (problem ? "暂时读不到新数据" : selected ? `${label(selected)} ${trayRelativeTime(readings.get(selected.id)?.at, now)}读取` : "")}</span>
      <button className="tray-open" onClick={() => bridge.open()}>打开看板</button>
      {quit}
    </footer>
  </div>;
}
