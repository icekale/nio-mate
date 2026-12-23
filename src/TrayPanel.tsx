import { useCallback, useEffect, useRef, useState } from "react";
import {
  trayFmtDuration,
  trayRelativeTime,
  trayUntil,
  type TrayDashboard,
} from "./lib/tray-panel";
import { chargeStateLabel, vehicleStateLabel } from "./lib/vehicle";
import { logMessageBody, type FetchLogSlot } from "./lib/fetch-log";
import "./tray.css";

const bridge = window.nioTray!;
const SLOT_LABEL: Record<string, string> = {
  vehicle: "车辆", change: "换电", checkin: "签到", stock_watch: "库存", welfare: "福利", system: "系统",
};

function fmtValue(value: number | null, unit: string, digits = 0): string {
  if (value == null) return "—";
  return `${digits ? value.toFixed(digits) : Math.round(value)}${unit}`;
}

function fmtTime(ts: number | null): string {
  if (!ts) return "—";
  return new Date(ts).toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit" });
}

function carModelOf(board: TrayDashboard): string | null {
  const model = board.account.carModel ?? board.account.carName ?? "";
  return model.match(/E[SCT]\dT?/)?.[0] ?? null;
}

const carPictures = import.meta.glob<string>("../apps/web/cars/*.webp", { eager: true, query: "?url", import: "default" });

function carImage(board: TrayDashboard): string | undefined {
  const model = carModelOf(board);
  return model ? carPictures[`../apps/web/cars/${model}.webp`] : undefined;
}

type Busy = null | "refresh" | "checkin" | "welfare" | string;

function Skeleton() {
  return <div className="tray-shell"><div className="tray-panel tray-loading" aria-busy="true">
    <div className="tray-skeleton tray-skeleton-hero" />
    <div className="tray-skeleton tray-skeleton-row" />
    <div className="tray-skeleton tray-skeleton-row" />
  </div></div>;
}

export function TrayPanel() {
  const [board, setBoard] = useState<TrayDashboard | null>(null);
  const [busy, setBusy] = useState<Busy>(null);
  const [toast, setToast] = useState<{ tone: "ok" | "err"; text: string } | null>(null);
  const [carMenu, setCarMenu] = useState(false);
  const [now, setNow] = useState(Date.now());
  const toastTimer = useRef<number | undefined>(undefined);

  const load = useCallback(async () => {
    try {
      const res = await fetch(`/api/tray?_=${Date.now()}`);
      if (!res.ok) return;
      const data = (await res.json()) as TrayDashboard;
      if (data.ok) setBoard(data);
    } catch { /* 下次刷新再试 */ }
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

  useEffect(() => {
    if (!carMenu) return;
    const close = () => setCarMenu(false);
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setCarMenu(false);
    };
    document.addEventListener("mousedown", close);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", close);
      document.removeEventListener("keydown", onKey);
    };
  }, [carMenu]);

  // 面板高度随内容自适应
  useEffect(() => {
    const el = document.querySelector(".tray-shell") ?? document.querySelector(".tray-panel");
    if (!el) return;
    const total = (el as HTMLElement).scrollHeight + 2;
    if (total > 0) bridge.resize(total);
  }, [board, toast]);

  const run = useCallback(async (action: Busy, fn: () => Promise<{ ok: boolean; error?: string }>, okText: string) => {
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
  }, [busy, flash, load]);

  if (!board) return <Skeleton />;

  const { vehicle, checkin, account, poll, schedule, running, logs } = board;
  /** 账号下有多辆车时，标题变成切换入口；只有一辆就不额外占位 */
  const multiCar = account.loggedIn && account.cars.length > 1;
  const image = carImage(board);
  const state = vehicle.vehicleState == null ? "" : vehicleStateLabel(vehicle.vehicleState);
  const charging = vehicle.chargeState != null && vehicle.chargeState === 1;
  const socTone = vehicle.soc == null ? "" : vehicle.soc <= 20 ? "low" : vehicle.soc <= 50 ? "mid" : "high";
  const nextVehicle = schedule.vehicle.nextAt;
  const nextChange = schedule.change.nextAt;

  return <div className="tray-shell"><div className="tray-panel">
    <header className="tray-head">
      <div className="tray-head-main">
        {multiCar ? (
          <div className="tray-switch">
            <button
              type="button"
              className="tray-switch-trigger"
              aria-haspopup="menu"
              aria-expanded={carMenu}
              title={`切换车辆（共 ${account.cars.length} 辆）`}
              disabled={!!busy}
              onMouseDown={event => event.stopPropagation()}
              onClick={event => {
                event.stopPropagation();
                setCarMenu(open => !open);
              }}
            >
              <h1>{account.carName ?? "我的车辆"}</h1>
              <span className="tray-switch-count">{account.cars.length}</span>
              <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 9l6 6 6-6" /></svg>
            </button>
            {carMenu && (
              <div className="tray-switch-menu" role="menu" onMouseDown={event => event.stopPropagation()}>
                {account.cars.map(car => (
                  <button
                    key={car.id}
                    type="button"
                    role="menuitemradio"
                    aria-checked={car.id === account.vehicleId}
                    className={car.id === account.vehicleId ? "active" : ""}
                    disabled={!!busy || car.id === account.vehicleId}
                    onClick={() => {
                      setCarMenu(false);
                      void run(`car:${car.id}`, () => bridge.selectCar(car.id), `已切换到 ${car.name}`);
                    }}
                  >
                    <span>{car.name}</span>
                    {car.model && <em>{car.model}</em>}
                  </button>
                ))}
              </div>
            )}
          </div>
        ) : (
          <h1>{account.carName ?? "我的车辆"}</h1>
        )}
        <p>{account.loggedIn ? [state, vehicle.locked === true ? "已上锁" : vehicle.locked === false ? "未上锁" : ""].filter(Boolean).join(" · ") || "等待车辆采样" : "尚未登录蔚来账号"}</p>
      </div>
      <div className="tray-head-actions">
        <button className="tray-icon-btn" title="打开看板" aria-label="打开看板" onClick={() => bridge.open()}>
          <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 5h16v14H4zM4 10h16M9 10v9" /></svg>
        </button>
        <button className="tray-icon-btn" title="退出" aria-label="退出" onClick={() => bridge.quit()}>
          <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3v9M6.5 6.8a7.5 7.5 0 1 0 11 0" /></svg>
        </button>
      </div>
    </header>

    <section className="tray-hero">
      {image && <img src={image} alt="" draggable={false} />}
      <div className="tray-hero-main">
        <div className="tray-soc">
          <strong className={socTone}>{vehicle.soc == null ? "—" : Math.round(vehicle.soc)}<small>%</small></strong>
          <span>{fmtValue(vehicle.range, " km")}</span>
        </div>
        <div className="tray-bar" role="progressbar" aria-valuenow={vehicle.soc ?? 0} aria-valuemin={0} aria-valuemax={100} aria-label="电量">
          <i className={socTone} style={{ width: `${Math.max(0, Math.min(100, vehicle.soc ?? 0))}%` }} />
        </div>
        <p className="tray-hero-meta">
          {charging ? chargeStateLabel(vehicle.chargeState!) : `实际 ${fmtValue(vehicle.actualRange, " km")}`}
          {vehicle.chargingPower ? ` · ${(vehicle.chargingPower / 1000).toFixed(1)} kW` : ""}
          {" · "}{trayRelativeTime(vehicle.at, now)}{vehicle.ok === false ? " · 上次拉取失败" : ""}
        </p>
      </div>
    </section>

    {vehicle.error && <div className="tray-banner err">{vehicle.error}</div>}
    {account.loggedIn && !account.vehicleId && account.cars.length > 1 && <div className="tray-banner">
      尚未选择车辆，点标题处切换。
    </div>}
    {!account.loggedIn && <div className="tray-banner">
      登录后可同步车况、签到和福利任务。
      <button className="tray-link" onClick={() => bridge.open("account")}>去登录</button>
    </div>}

    <section className="tray-quick">
      <button className="tray-action primary" disabled={busy !== null} onClick={() => bridge.open()}>
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M3 9h7V3H3zM14 3h7v10h-7zM3 13h7v8H3zM14 17h7v4h-7z" /></svg>
        <span>打开看板</span>
      </button>
      <button className="tray-action" disabled={busy !== null} onClick={() => void run("refresh", () => bridge.refresh(), "已开始刷新车辆与换电")}>
        <svg viewBox="0 0 24 24" aria-hidden="true" className={busy === "refresh" ? "spin" : ""}><path d="M20 10a8 8 0 1 0-1 7M20 4v6h-6" /></svg>
        <span>{busy === "refresh" ? "刷新中…" : "立即刷新"}</span>
      </button>
    </section>

    <section className="tray-grid">
      <div className="tray-card">
        <h2>积分签到</h2>
        <div className="tray-row">
          <span className={`tray-dot ${checkin.checkedIn ? "ok" : "warn"}`} />
          <strong>{checkin.checkedIn ? "今日已签" : "今日未签"}</strong>
          {checkin.continuousDays > 0 && <em>连续 {checkin.continuousDays} 天</em>}
        </div>
        <p className="tray-card-sub">
          {checkin.credit != null ? `积分 ${checkin.credit}` : "—"}
          {" · "}{schedule.checkin.nextAt ? `下次 ${trayUntil(schedule.checkin.nextAt, now)}` : "等待调度"}
        </p>
        {!checkin.checkedIn && account.loggedIn && <button className="tray-link" disabled={busy !== null}
          onClick={() => void run("checkin", () => bridge.checkin(), "签到状态已更新")}>立即签到</button>}
      </div>
      <div className="tray-card">
        <h2>福利任务</h2>
        <div className="tray-row">
          <span className={`tray-dot ${checkin.claimable > 0 || checkin.boxes > 0 ? "warn" : "ok"}`} />
          <strong>{checkin.claimable + checkin.boxes > 0 ? `${checkin.claimable} 份奖励待领` : "暂无待领"}</strong>
        </div>
        <p className="tray-card-sub">
          {checkin.boxes > 0 ? `${checkin.boxes} 个盲盒 · ` : ""}
          {trayRelativeTime(checkin.welfareAt, now)}
        </p>
        {account.loggedIn && <button className="tray-link" disabled={busy !== null}
          onClick={() => void run("welfare", () => bridge.welfare(), "福利任务已重新检查")}>{busy === "welfare" ? "检查中…" : "立即检查"}</button>}
        {checkin.welfareError && <p className="tray-card-err">{checkin.welfareError}</p>}
      </div>
    </section>

    <section className="tray-card tray-schedule">
      <h2>自动拉取</h2>
      <div className="tray-row between">
        <span><span className={`tray-dot ${running.vehicle ? "busy" : ""}`} />车辆 · {poll.vehicleReasonLabel}</span>
        <span className="tray-muted">每 {trayFmtDuration(poll.vehicleIntervalSec)} · {trayUntil(nextVehicle, now)}</span>
      </div>
      <div className="tray-row between">
        <span><span className={`tray-dot ${running.change ? "busy" : ""}`} />换电</span>
        <span className="tray-muted">每 {trayFmtDuration(poll.changeIntervalSec)} · {trayUntil(nextChange, now)}</span>
      </div>
      <div className="tray-row between">
        <span><span className={`tray-dot ${running.checkin || running.welfare ? "busy" : ""}`} />签到与福利</span>
        <span className="tray-muted">{schedule.welfare.nextAt ? trayUntil(schedule.welfare.nextAt, now) : "每 30 分钟"}</span>
      </div>
    </section>

    {logs.length > 0 && <section className="tray-card tray-log">
      <h2>最近同步</h2>
      {logs.slice(0, 3).map((entry, index) => <div className="tray-log-row" key={`${entry.at}-${index}`}>
        <span className={`tray-dot ${entry.level === "success" ? "ok" : entry.level === "error" ? "err" : ""}`} />
        <span className="tray-log-time">{fmtTime(entry.at)}</span>
        <span className="tray-log-msg" title={entry.message}>{SLOT_LABEL[entry.slot] ?? entry.slot} · {logMessageBody(entry.slot as FetchLogSlot, entry.message)}</span>
      </div>)}
    </section>}

    <footer className="tray-foot">
      <span>最后更新 {fmtTime(vehicle.at ?? board.at)}</span>
      {toast && <span className={`tray-toast ${toast.tone}`} role="status">{toast.text}</span>}
    </footer>
  </div></div>;
}
