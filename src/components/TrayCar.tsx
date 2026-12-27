import { CarPicture } from "./CarPicture";
import type { TrayCar, TrayCarView } from "../lib/tray-panel";

export function Lock({ locked }: { locked: boolean }) {
  return <svg className="tray-lock" viewBox="0 0 16 16" aria-hidden="true">
    <rect x="3.2" y="7" width="9.6" height="6.6" rx="1.8" />
    <path d={locked ? "M5.4 7V5.1a2.6 2.6 0 0 1 5.2 0V7" : "M5.4 7V4.6a2.6 2.6 0 0 1 5-1"} />
  </svg>;
}

export function Reading({ view }: { view: TrayCarView }) {
  return <strong>{view.soc == null ? "—" : Math.round(view.soc)}<small>%</small></strong>;
}

export function Charge({ view }: { view: TrayCarView }) {
  return <span className="tray-bar"><i style={{ width: `${Math.max(0, Math.min(100, view.soc ?? 0))}%` }} /></span>;
}

export function Line({ view, text }: { view: TrayCarView; text: string }) {
  return <span className={"tray-line " + view.tone}>
    {view.tone === "charge" && <svg viewBox="0 0 10 14" aria-hidden="true"><path d="M6.2 0 .8 8h3.4L3.4 14 9.2 5.6H5.6z" /></svg>}{text}
  </span>;
}

export const km = (value: number | null) => value == null ? "— km" : `${Math.round(value)} km`;
export const tones = (view: TrayCarView) => (view.low ? " low" : "") + (view.locked === false && view.tone === "warn" ? " unlocked" : "");

/** 一辆车一列：菜单栏面板的「全部」和桌面小组件都用它 */
export function CarTile({ car, label, view, title = car.name, disabled, onSelect }: TrayCar & {
  title?: string;
  disabled?: boolean;
  onSelect: () => void;
}) {
  const line = view.line || (view.actual == null ? view.state : `实际 ${km(view.actual)}`);
  const lock = view.locked == null ? "" : view.locked ? "已上锁" : "未上锁";
  return <button type="button" className={"tray-car" + tones(view)} title={title} disabled={disabled} onClick={onSelect}
    aria-label={[label, view.soc == null ? "" : `电量 ${Math.round(view.soc)}%`, `续航 ${km(view.range)}`, lock, line].filter(Boolean).join("，")}>
    <span className="tray-car-top"><b>{label}</b>{view.locked != null && <Lock locked={view.locked} />}</span>
    <span className="tray-car-pic"><CarPicture car={car} small decorative /></span>
    <span className="tray-car-num"><Reading view={view} /><span>{km(view.range)}</span></span>
    <Charge view={view} />
    <Line view={view} text={line} />
  </button>;
}
