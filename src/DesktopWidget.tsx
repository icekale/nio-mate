import { useEffect, useRef, useState, type PointerEvent } from "react";
import { trayCars, trayRelativeTime, widgetCars } from "./lib/tray-panel";
import { useTray } from "./lib/use-tray";
import { CarTile } from "./components/TrayCar";

const bridge = window.nioTray!;
const SHOWN_KEY = "nio-widget-shows";
function savedShown(): string {
  try { return localStorage.getItem(SHOWN_KEY) ?? "current"; } catch { return "current"; }
}

export function DesktopWidget() {
  const { board, problem, now } = useTray(bridge);
  const [shown, setShown] = useState(savedShown);
  const box = useRef<HTMLDivElement>(null);
  const pressed = useRef<{ x: number; y: number } | null>(null);
  const dragged = useRef(false);

  useEffect(() => {
    window.nioWidgetShow = id => {
      setShown(id);
      try { localStorage.setItem(SHOWN_KEY, id); } catch { /* 只是下次打开时不保持 */ }
    };
    const el = box.current!;
    const observer = new ResizeObserver(() => bridge.widgetSize(el.offsetWidth, el.offsetHeight));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const all = trayCars(board);
  const current = board?.account.vehicleId ?? null;
  const cars = widgetCars(all, shown, current);
  const menu = () => {
    const picked = shown === "all" || all.some(item => item.car.id === shown) ? shown : "current";
    const choices = [{ id: "current", label: "跟随当前车辆" }, ...all.map(({ car, label }) => ({ id: car.id, label })), { id: "all", label: "全部车辆" }];
    bridge.widgetMenu(all.length > 1 ? choices.map(choice => ({ ...choice, checked: choice.id === picked })) : []);
  };
  const open = (id: string) => {
    bridge.open();
    if (id !== current) void bridge.selectCar(id);
  };
  /** 按住移动才算拖动；窗口由系统移动，松手时页面仍会收到一次点击，要忽略 */
  const move = (event: PointerEvent) => {
    const from = pressed.current;
    if (!from || Math.hypot(event.screenX - from.x, event.screenY - from.y) < 4) return;
    pressed.current = null;
    dragged.current = true;
    bridge.widgetDrag();
  };

  return <div ref={box} className={"widget" + (board && problem ? " stale" : "")} data-count={Math.min(cars.length, 3)}
    onContextMenu={event => { event.preventDefault(); menu(); }}
    onPointerDown={event => { dragged.current = false; pressed.current = event.button === 0 ? { x: event.screenX, y: event.screenY } : null; }}
    onClickCapture={event => { if (dragged.current) event.stopPropagation(); }}
    onPointerMove={move} onPointerUp={() => { pressed.current = null; }}>
    {cars.map(item => <CarTile key={item.car.id} {...item} onSelect={() => open(item.car.id)}
      title={`${item.car.name}，${problem ? "暂时读不到新数据，" : ""}${trayRelativeTime(item.at, now)}读取`} />)}
    {!cars.length && (board || problem) && <button className="widget-empty" onClick={() => bridge.open(problem === "offline" ? undefined : "account")}>
      <b>{problem === "login" ? "需要登录蔚来账号" : problem ? "暂时读不到数据" : "还没有车辆"}</b>
      <span>{problem === "offline" ? "稍后会自动重试" : "点按打开"}</span>
    </button>}
  </div>;
}
