import { t } from "../apps/web/i18n.js";
import { useEffect, useState } from "react";
import { trayCars, trayRelativeTime, widgetCars } from "./lib/tray-panel";
import { useTray } from "./lib/use-tray";
import { useWidget } from "./lib/use-widget";
import { CarTile, CarWide } from "./components/TrayCar";

const bridge = window.nioTray!;

export function DesktopWidget() {
  const { board, problem, now } = useTray(bridge);
  const [shown, setShown] = useState(window.nioWidgetShows ?? "current");
  const [medium, setMedium] = useState(window.nioWidgetMedium ?? false);
  const widget = useWidget(bridge);
  useEffect(() => {
    window.nioWidgetShow = (shows, medium) => { setShown(shows ?? "current"); setMedium(medium); };
  }, []);

  const all = trayCars(board);
  const current = board?.account.vehicleId ?? null;
  const cars = widgetCars(all, shown, current);
  /** 几辆车并排只有中号 */
  const several = cars.length > 1;
  const menu = () => {
    const picked = shown === "all" || all.some(item => item.car.id === shown) ? shown : "current";
    const choices = [{ id: "current", label: t`跟随当前车辆` }, ...all.map(({ car, label }) => ({ id: car.id, label })), { id: "all", label: t`全部车辆` }];
    bridge.widgetMenu(all.length > 1 ? choices.map(choice => ({ ...choice, checked: choice.id === picked })) : [], [
      { id: "small", label: t`小‖尺寸`, checked: !several && !medium, disabled: several },
      { id: "medium", label: t`中‖尺寸`, checked: several || medium },
    ]);
  };
  const open = (id: string) => {
    bridge.open();
    if (id !== current) void bridge.selectCar(id);
  };

  const Car = medium && !several ? CarWide : CarTile;
  return <div {...widget} className={"widget" + (board && problem ? " stale" : "")} data-count={Math.min(cars.length, 3)} data-size={medium ? "medium" : "small"}
    onContextMenu={event => { event.preventDefault(); menu(); }}>
    {cars.map(item => <Car key={item.car.id} {...item} onSelect={() => open(item.car.id)}
      title={t`${item.car.name}，${problem ? t`暂时读不到新数据，` : ""}${trayRelativeTime(item.at, now)}读取`} />)}
    {!cars.length && (board || problem) && <button className="widget-empty" onClick={() => bridge.open(problem === "offline" ? undefined : "account")}>
      <b>{problem === "login" ? t`需要登录` : problem ? t`暂时读不到数据` : t`还没有车辆`}</b>
      <span>{problem === "offline" ? t`稍后会自动重试` : t`点按打开`}</span>
    </button>}
  </div>;
}
