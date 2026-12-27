import type { TrayDashboardCar, TrayCarReading } from "./tray-panel";

const HOUR = 3600_000;

export interface DispatchSettings {
  /** 家里能同时充几辆；0 表示没有家充，null 表示还没设置 */
  homeChargers: number | null;
  /** 电量低于多少该充；null 时用默认值 */
  chargeBelow: number | null;
  longParkDays: number;
  lowVoltageSoc: number;
}

export interface CarStanding {
  id: string;
  parkedSince: number | null;
  /** 没看到它停下，实际停得更久 */
  atLeast: boolean;
  place: string | null;
  idleSoc: number;
  lowVoltage: { front: number | null; rear: number | null; at: number } | null;
}

export interface Dispatch { settings: DispatchSettings; cars: CarStanding[] }

/** 能在家充的早点充；只能出门补能的等电量更低再提醒，免得白跑 */
export const dueBelow = (settings: DispatchSettings) => settings.chargeBelow ?? (settings.homeChargers === 0 ? 30 : 50);

export interface PlanRow {
  id: string;
  name: string;
  soc: number | null;
  tag: "先充" | "接着充" | "该补能" | "不急" | "充电中" | "行驶中" | "不排序";
  reason: string;
}

export function waitText(minutes: number): string {
  const [hours, rest] = [Math.floor(minutes / 60), Math.round(minutes % 60)];
  return [hours ? `${hours} 小时` : "", rest || !hours ? `${rest} 分钟` : ""].filter(Boolean).join(" ");
}

/** 该充的按电量从低到高排，正在充的排在最后并占用一个充电位 */
export function chargePlan(cars: TrayDashboardCar[], readings: TrayCarReading[], settings: DispatchSettings): PlanRow[] {
  const below = dueBelow(settings);
  const known = cars.map(car => {
    const status = readings.find(row => row.id === car.id)?.status;
    const battery = status?.soc_status;
    return { car, soc: battery?.soc ?? null, km: battery?.remaining_actual_range ?? null, charging: battery?.charge_state === 1,
      minutes: battery?.estimate_charge_time ?? 0, driving: status?.exterior_status?.vehicle_state === 1 };
  });
  const active = known.filter(row => !row.car.paused && row.soc !== null);
  const charging = active.filter(row => row.charging).sort((a, b) => a.minutes - b.minutes);
  const waiting = active.filter(row => !row.charging).sort((a, b) => a.soc! - b.soc!);
  let free = Math.max(0, (settings.homeChargers ?? 1) - charging.length);
  const plan = waiting.map((row): PlanRow => {
    const { car: { id, name }, soc } = row;
    const range = row.km === null ? "" : `实际续航 ${Math.round(row.km)} km`;
    if (row.driving) return { id, name, soc, tag: "行驶中", reason: range };
    if (soc! >= below) return { id, name, soc, tag: "不急", reason: range };
    if (settings.homeChargers === 0) return { id, name, soc, tag: "该补能", reason: range };
    if (free > 0) {
      free -= 1;
      return { id, name, soc, tag: "先充", reason: range };
    }
    return { id, name, soc, tag: "接着充", reason: [range, "等前面的车充好"].filter(Boolean).join("，") };
  });
  const order: PlanRow["tag"][] = ["先充", "该补能", "接着充", "不急", "行驶中"];
  plan.sort((a, b) => order.indexOf(a.tag) - order.indexOf(b.tag));
  return [...plan,
    ...charging.map((row): PlanRow => ({ id: row.car.id, name: row.car.name, soc: row.soc, tag: "充电中",
      reason: row.minutes > 0 ? `约 ${waitText(row.minutes)}后充满` : "还不知道多久充满" })),
    ...known.filter(row => row.car.paused || row.soc === null).map((row): PlanRow => ({ id: row.car.id, name: row.car.name, soc: null, tag: "不排序",
      reason: row.car.paused ? "已暂停自动读取，读数是旧的" : "还没有车况" }))];
}

export function standingText(car: CarStanding, now: number): string {
  if (car.parkedSince === null) return "—";
  const hours = Math.max(0, (now - car.parkedSince) / HOUR);
  const text = hours < 1 ? "不到 1 小时" : hours < 48 ? `${Math.floor(hours)} 小时` : `${Math.floor(hours / 24)} 天`;
  return car.atLeast && hours >= 1 ? `至少 ${text}` : text;
}

export const parkedLong = (car: CarStanding, settings: DispatchSettings, now: number) =>
  car.parkedSince !== null && now - car.parkedSince >= settings.longParkDays * 24 * HOUR;

export const lowVoltageLow = (car: CarStanding, settings: DispatchSettings) =>
  [car.lowVoltage?.front, car.lowVoltage?.rear].some(value => value != null && value < settings.lowVoltageSoc);
