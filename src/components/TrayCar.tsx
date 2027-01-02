import { t } from "../../apps/web/i18n.js";
import type { ReactNode } from "react";
import { CarPicture } from "./CarPicture";
import { km, tileLine, type TrayCar, type TrayCarView } from "../lib/tray-panel";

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

export const tones = (view: TrayCarView) => (view.low ? " low" : "") + (view.locked === false && view.tone === "warn" ? " unlocked" : "");

interface CarButtonProps extends TrayCar {
  title?: string;
  disabled?: boolean;
  onSelect: () => void;
}

function CarButton({ car, label, view, title = car.name, disabled, onSelect, wide, children }: CarButtonProps & { wide?: boolean; children: ReactNode }) {
  const lock = view.locked == null ? "" : view.locked ? t`已上锁` : t`未上锁`;
  return <button type="button" className={"tray-car" + (wide ? " wide" : "") + tones(view)} title={title} disabled={disabled} onClick={onSelect}
    aria-label={[label, view.soc == null ? "" : t`电量 ${Math.round(view.soc)}%`, t`续航 ${km(view.range)}`, lock, tileLine(view)].filter(Boolean).join(t`，`)}>{children}</button>;
}

/** 一辆车一列：菜单栏面板的「全部」和桌面小组件都用它 */
export function CarTile(props: CarButtonProps) {
  const { car, label, view } = props;
  return <CarButton {...props}>
    <span className="tray-car-top"><b>{label}</b>{view.locked != null && <Lock locked={view.locked} />}</span>
    <span className="tray-car-pic"><CarPicture car={car} small decorative /></span>
    <span className="tray-car-num"><Reading view={view} /><span>{km(view.range)}</span></span>
    <Charge view={view} />
    <Line view={view} text={tileLine(view)} />
  </CarButton>;
}

/** 中号桌面小组件：数字在左，车图在右，和系统小组件的中号（apps/mac-widget/Widget.swift 的 Wide）一样 */
export function CarWide(props: CarButtonProps) {
  const { car, label, view } = props;
  return <CarButton {...props} wide>
    <span className="tray-car-main">
      <span className="tray-car-num"><b>{label}</b><Reading view={view} /><span>{km(view.range)}</span></span>
      <span className="tray-car-pic"><CarPicture car={car} decorative /></span>
    </span>
    <Charge view={view} />
    <span className="tray-car-foot"><Line view={view} text={tileLine(view)} />{view.locked != null && <Lock locked={view.locked} />}</span>
  </CarButton>;
}
