import { fromServer, locale, t } from "../apps/web/i18n.js";
import { say } from "./lib/say";
import { may } from "../apps/web/access.js";
import { brandOf } from "../apps/web/nav.js";
import { useCallback, useEffect, useRef, useState } from "react";
import { km, systemWidgetBoard, trayCars, trayRelativeTime, type TrayCar } from "./lib/tray-panel";
import { useRadio } from "./lib/use-radio";
import { useTray } from "./lib/use-tray";
import type { TrayActionResult } from "./lib/tray-bridge";
import { CarPicture, modelPicture } from "./components/CarPicture";
import { Glyph, GLYPHS, PlayButton, radioTitle } from "./components/RadioControls";
import { CarTile, Charge, Line, Lock, Reading, tones } from "./components/TrayCar";
import "./tray.css";

const bridge = window.nioTray!;

function Icon({ d, spin }: { d: string; spin?: boolean }) {
  return <svg viewBox="0 0 24 24" aria-hidden="true" className={spin ? "spin" : undefined}><path d={d} /></svg>;
}
const REFRESH = "M20 10a8 8 0 1 0-1 7M20 4v6h-6";
const QUIT = "M12 3v9M6.5 6.8a7.5 7.5 0 1 0 11 0";

/** 单辆：数字和车图并排 */
function CarHero({ car, label, view }: TrayCar) {
  // 没锁车由右边的锁说明，没关的门窗在下面写全，这里不再重复
  const plain = !view.line || view.line === t`未锁车` || view.line === t`有门窗没关`;
  return <section className={"tray-hero" + tones(view)} aria-label={label}>
    <div className="tray-hero-main">
      <div className="tray-hero-num"><Reading view={view} /><b>{km(view.range)}</b><span>{t`实际 ${km(view.actual)}`}</span></div>
      <CarPicture car={car} />
    </div>
    <Charge view={view} />
    <div className="tray-hero-foot">
      {plain ? <span className="tray-line">{view.state}</span>
        : <Line view={view} text={[view.line, view.power].filter(Boolean).join(t`，`)} />}
      {view.locked != null && <span className="tray-hero-lock"><Lock locked={view.locked} />{view.locked ? t`已上锁` : t`未上锁`}</span>}
    </div>
  </section>;
}

export function TrayPanel() {
  const { board, problem, now, load } = useTray(bridge);
  const radio = useRadio(bridge);
  const [busy, setBusy] = useState<string | null>(null);
  const [all, setAll] = useState(window.nioTrayAll ?? false);
  /** 正在切换过去的车，先显示它已有的读数 */
  const [switching, setSwitching] = useState<string | null>(null);
  const [toast, setToast] = useState<{ tone: "ok" | "err"; text: string } | null>(null);
  const toastTimer = useRef<number | undefined>(undefined);
  const panel = useRef<HTMLDivElement>(null);

  const flash = useCallback((tone: "ok" | "err", text: string) => {
    setToast({ tone, text });
    window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(null), 2600);
  }, []);

  useEffect(() => () => window.clearTimeout(toastTimer.current), []);

  // 面板一打开，系统就会让第一个按钮获得焦点；用 Tab 键操作时才画焦点框
  useEffect(() => {
    const root = document.documentElement;
    const onKey = (event: KeyboardEvent) => { if (event.key === "Tab") root.classList.add("tray-keys"); };
    const onBlur = () => root.classList.remove("tray-keys");
    window.addEventListener("keydown", onKey);
    window.addEventListener("blur", onBlur);
    return () => { window.removeEventListener("keydown", onKey); window.removeEventListener("blur", onBlur); };
  }, []);

  // 系统小组件显示的内容由这里给出；服务暂时没有响应时保持原样
  useEffect(() => {
    if (problem === "login" || (board && !problem)) bridge.systemWidget(systemWidgetBoard(board, modelPicture));
  }, [board, problem]);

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
      if (!result.ok) { flash("err", fromServer(result.error) ?? t`操作失败`); return; }
      flash("ok", okText);
      await load();
    } catch (err) {
      flash("err", err instanceof Error ? err.message : t`操作失败`);
    } finally {
      setBusy(null);
    }
  };

  const showAll = (value: boolean) => {
    setAll(value);
    if (value !== all) bridge.showAll(value);
  };

  const cars = trayCars(board);
  const selected = cars.find(({ car }) => car.id === (switching ?? board?.account.vehicleId));
  const single = all && cars.length > 1 ? undefined : selected ?? (cars.length === 1 ? cars[0] : undefined);
  const notes = (single ? [single] : cars).filter(({ view }) => view.note);
  const choose = async (item: TrayCar) => {
    showAll(false);
    if (item === selected) return;
    setSwitching(item.car.id);
    await run("car", () => bridge.selectCar(item.car.id), t`已切换到 ${item.label}`);
    setSwitching(null);
  };
  const nio = board?.account.nio ?? brandOf(board?.account.brand) === "nio";
  // 旧版服务器只有一份，没有写是哪个账号；登录都失效后一份也没有
  const checkins = !board ? [] : board.checkins ?? [{ ...board.checkin, account: undefined, title: t`签到` }];
  const rewards = checkins.reduce((sum, own) => sum + own.claimable + own.boxes, 0);
  const quit = <button className="tray-icon-btn" title={t`退出 NIO Mate`} aria-label={t`退出 NIO Mate`} onClick={() => bridge.quit()}><Icon d={QUIT} /></button>;

  const radioRow = nio && radio.inPanel && <div className="tray-radio"><h2>{t`电台`}</h2>
    <button type="button" className="tray-radio-title" title={t`${radio.now?.current?.title || "NIO Radio"}，点按打开完整版`} onClick={() => bridge.radioOpen()}>{radioTitle(radio.now)}{radio.now?.current?.album && radio.now.state !== "failed" && <em>{radio.now.current.album}</em>}</button>
    <div className="radio-controls">
      <PlayButton now={radio.now} className="tray-icon-btn" onClick={() => radio.run({ do: "toggle" })} />
      <button type="button" className="tray-icon-btn" title={t`下一条`} aria-label={t`下一条`} onClick={() => radio.run({ do: "next" })}><Glyph d={GLYPHS.next} /></button>
    </div>
  </div>;

  if (!board) return <div className="tray-panel" ref={panel} aria-busy={!problem}>
    {problem ? <div className="tray-empty">
      <h1>{problem === "login" ? t`需要登录` : t`暂时读不到数据`}</h1>
      <p>{problem === "login" ? t`还没有登录，或登录已经失效。` : t`稍后会自动重试。`}</p>
      <button className="tray-open" onClick={() => bridge.open(problem === "login" ? "account" : undefined)}>{problem === "login" ? t`去登录` : t`打开看板`}</button>
    </div> : <div className="tray-skeleton" />}
    {radioRow && <section className="tray-rows">{radioRow}</section>}
    <footer className="tray-foot"><span />{quit}</footer>
  </div>;

  const several = checkins.length > 1;
  const failed = checkins.find(own => own.welfareError);
  const due = checkins.map(own => {
    const waiting = [own.claimable && t`${own.claimable} 份奖励`, own.boxes && t`${own.boxes} 个盲盒`].filter(Boolean).join(t`、`);
    return waiting && (several ? `${own.title} ${waiting}` : t`${waiting}待领`);
  }).filter(Boolean).join(t`，`);
  const checkAll = async () => {
    let result: TrayActionResult = { ok: true };
    for (const own of checkins) result = result.ok ? await bridge.welfare(own.account) : result;
    return result;
  };
  return <div className="tray-panel" ref={panel}>
    {cars.length > 1 && <div className="tray-tabs" role="group" aria-label={t`显示哪辆车`}>
      {cars.map(item => {
        const { car, label, view } = item;
        const due = single && item !== single ? view.tone === "warn" ? view.line : view.low ? t`电量偏低` : "" : "";
        return <button key={car.id} type="button" aria-pressed={item === single} disabled={busy !== null} title={due ? t`${car.name}：${due}` : car.name}
          aria-label={due ? t`${label}，${due}` : undefined} onClick={() => void choose(item)}><span>{label}</span>{due && <i />}</button>;
      })}
      <button type="button" aria-pressed={!single} onClick={() => showAll(true)}>{t`全部`}</button>
    </div>}
    {single ? <CarHero {...single} />
      : <section className="tray-cars" aria-label={t`车辆`} data-count={Math.min(cars.length, 3)}>
        {cars.map(item => <CarTile key={item.car.id} {...item} disabled={busy !== null} onSelect={() => void choose(item)} />)}
      </section>}
    {!selected && cars.length > 1 && <p className="tray-note">{t`还没有选择车辆，点一辆设为当前车辆。`}</p>}
    {cars.some(({ car }) => car.expired && !car.unbound) && <p className="tray-note">{say`登录已失效，已停止更新。${may("admin") && <button className="tray-link" onClick={() => bridge.open("account")}>{t`重新登录`}</button>}`}</p>}
    {notes.map(({ car, label, view }) => <p className="tray-note" key={car.id}>{!single && <b>{label}</b>}{view.note}</p>)}

    {(checkins.length > 0 && nio || radioRow) && <section className="tray-rows">
      {checkins.map(own => <div key={own.account}><h2 title={own.title}>{several ? own.title : t`签到`}</h2>
        <span>{own.checkedIn ? t`今日已签` : t`今日未签`}{own.continuousDays > 0 && <em>{t`连续 ${own.continuousDays} 天`}</em>}</span>
        {own.checkedIn ? own.credit != null && <span className="tray-end">{t`${own.credit.toLocaleString(locale)} 积分`}</span>
          : may("operate") && <button className="tray-link" disabled={busy !== null} aria-label={several ? t`${own.title}立即签到` : undefined}
            onClick={() => void run("checkin" + own.account, () => bridge.checkin(own.account), t`签到状态已更新`)}>{busy === "checkin" + own.account ? t`签到中…` : t`立即签到`}</button>}
      </div>)}
      {checkins.length > 0 && <div><h2>{t`福利`}</h2>
        <span className={rewards ? "tray-due" : undefined} title={due}>{due || t`暂无待领`}
          <em title={failed?.welfareError ?? undefined}>{failed ? t`没有全部成功` : trayRelativeTime(checkins[0].welfareAt, now)}</em></span>
        {may("operate") && <button className="tray-link" disabled={busy !== null} onClick={() => void run("welfare", checkAll, t`福利任务已重新检查`)}>{busy === "welfare" ? t`检查中…` : t`检查`}</button>}
      </div>}
      {radioRow}
    </section>}

    <footer className="tray-foot">
      {selected && !selected.car.expired && may("operate") && <button className="tray-icon-btn" disabled={busy !== null} title={t`刷新 ${selected.label}`} aria-label={t`刷新 ${selected.label}`}
        onClick={() => void run("refresh", () => bridge.refresh(), t`已开始刷新 ${selected.label}`)}><Icon d={REFRESH} spin={busy === "refresh"} /></button>}
      <span className={toast?.tone} role="status">{toast?.text ?? (problem ? t`暂时读不到新数据` : selected ? t`${selected.label} ${trayRelativeTime(selected.at, now)}读取` : "")}</span>
      <button className="tray-open" onClick={() => bridge.open()}>{t`打开看板`}</button>
      {quit}
    </footer>
  </div>;
}
