import { locale, t } from "../../apps/web/i18n.js";
import type { Level } from "../../apps/web/access.js";
import type { Brand } from "../../apps/web/nav.js";
import { chargeEndClock } from "../../apps/web/modules/core.js";
import { vehicleStateLabel, type VehicleResponse } from "./vehicle";
import { openings, vehicleIssues } from "./vehicle-issues";

export interface TrayDashboardCar {
  id: string;
  name: string;
  model?: string;
  image?: string;
  /** 不再自动读取：车主暂停了，或登录已失效 */
  paused?: boolean;
  /** 登录已失效，只能查看以前的记录 */
  expired?: boolean;
  /** 主人解除了绑定，这时 expired 也是 true */
  unbound?: boolean;
}

/** 一辆车最近一次的读数；车况只含电量、行驶状态和门窗，不含位置 */
export interface TrayCarReading {
  id: string;
  at: number | null;
  ok: boolean | null;
  error: string | null;
  status: Partial<VehicleResponse["data"]["status"]> | null;
}

export interface TrayCheckin {
  checkedIn: boolean;
  continuousDays: number;
  credit: number | null;
  claimable: number;
  boxes: number;
  welfareAt: number | null;
  welfareError: string | null;
}

export type TraySlotScheduleState = {
  nextAt: number | null;
  intervalSec: number | null;
  detail: string | null;
};

export type TrayLogEntry = {
  at: number;
  slot: "vehicle" | "change" | "checkin" | "stock_watch" | "welfare" | "system";
  level: "info" | "success" | "error";
  message: string;
};

export interface TrayDashboard {
  ok: true;
  at: number;
  account: {
    loggedIn: boolean;
    carName: string | null;
    carModel: string | null;
    cars: TrayDashboardCar[];
    vehicleId: string | null;
    brand?: Brand;
    /** 有没有蔚来账号：签到和电台跟着它 */
    nio?: boolean;
  };
  /** 连接着服务器、用访客密码登录时的权限；管理员没有这一项 */
  access?: Level;
  /** 连接的服务器版本较旧时没有 */
  cars?: TrayCarReading[];
  vehicle: {
    at: number | null;
    ok: boolean | null;
    error: string | null;
    soc: number | null;
    range: number | null;
    actualRange: number | null;
    vehicleState: number | null;
    chargeState: number | null;
    chargingPower: number | null;
    mileage: number | null;
    insideTemp: number | null;
    outsideTemp: number | null;
    locked: boolean | null;
    openDoors: number | null;
  };
  checkin: TrayCheckin;
  /** 每个蔚来账号各一份；连接的服务器版本较旧时没有 */
  checkins?: (TrayCheckin & { account: string; title: string })[];
  poll: {
    vehicleReason: "driving" | "day" | "night" | "fota";
    vehicleReasonLabel: string;
    vehicleIntervalSec: number;
    changeIntervalSec: number;
  };
  schedule: {
    vehicle: TraySlotScheduleState;
    change: TraySlotScheduleState;
    checkin: TraySlotScheduleState;
    welfare: TraySlotScheduleState;
  };
  running: {
    all: boolean;
    vehicle: boolean;
    change: boolean;
    checkin: boolean;
    welfare: boolean;
  };
  logs: TrayLogEntry[];
}

/** 相对时间：「刚刚 / 5 分钟前 / 2 小时前 / 具体日期」 */
export function trayRelativeTime(ts: number | null | undefined, now = Date.now()): string {
  if (!ts) return "—";
  const diff = Math.max(0, now - ts);
  if (diff < 60_000) return t`刚刚`;
  if (diff < 3600_000) return t`${Math.floor(diff / 60_000)} 分钟前`;
  if (diff < 86400_000) return t`${Math.floor(diff / 3600_000)} 小时前`;
  return new Date(ts).toLocaleDateString(locale, { month: "numeric", day: "numeric" });
}

export interface TrayCarView {
  soc: number | null;
  range: number | null;
  actual: number | null;
  /** 充电功率，如「7.0 kW」；没有充电时为空 */
  power: string;
  locked: boolean | null;
  low: boolean;
  charging: boolean;
  /** 需要留意或正在发生的事；平时为空 */
  line: string;
  /** 平时的车辆状态 */
  state: string;
  tone: "" | "charge" | "warn";
  /** 一行放不下、需要写全的情况 */
  note: string;
}

export interface TrayCar {
  car: TrayDashboardCar;
  /** 车型；账号下有同款车时用车名区分 */
  label: string;
  view: TrayCarView;
  /** 最近一次读取的时间 */
  at: number | null;
}

/** 账号下的每辆车和它最近的读数 */
export function trayCars(board: TrayDashboard | null): TrayCar[] {
  const cars = board?.account.cars ?? [];
  const readings = new Map(board?.cars?.map(reading => [reading.id, reading]));
  return cars.map(car => ({
    car, view: trayCarView(readings.get(car.id), car), at: readings.get(car.id)?.at ?? null,
    label: car.model && cars.filter(other => other.model === car.model).length === 1 ? car.model : car.name,
  }));
}

export const km = (value: number | null) => value == null ? "— km" : `${Math.round(value)} km`;

/** 一辆车最下面的一行：有事说事，平时说实际续航 */
export const tileLine = (view: TrayCarView) => view.line || (view.actual == null ? view.state : t`实际 ${km(view.actual)}`);

/** 系统小组件显示的内容，由 apps/mac-widget/Widget.swift 读取；改字段时两边一起改 */
export interface SystemWidgetBoard {
  current: string | null;
  /** 没有车时显示的原因 */
  note: string | null;
  cars: {
    id: string; label: string; soc: number | null; range: string; locked: boolean | null; low: boolean; line: string; tone: TrayCarView["tone"];
    /** 不再读取的车没有：它的读数本来就是旧的 */
    at: number | null;
    /** 实车图，和它读不到时用的车型示意图 */
    pictures: string[];
  }[];
}

/** 没有登录时 board 为空 */
export function systemWidgetBoard(board: TrayDashboard | null, modelPicture: (car: TrayDashboardCar) => string | undefined): SystemWidgetBoard {
  const cars = trayCars(board).map(({ car, label, view, at }) => ({
    id: car.id, label, soc: view.soc == null ? null : Math.round(view.soc), range: km(view.range),
    locked: view.locked, low: view.low, line: tileLine(view), tone: view.tone, at: car.paused ? null : at,
    pictures: [car.image, modelPicture(car)].filter(address => address != null),
  }));
  return { current: board?.account.vehicleId ?? null, note: cars.length ? null : board ? t`还没有车辆` : t`需要登录`, cars };
}

/** 桌面小组件的选择：跟随当前车辆、全部车辆，或固定某辆车的编号 */
export function widgetCars(cars: TrayCar[], shown: string, current: string | null): TrayCar[] {
  if (shown === "all") return cars;
  const one = cars.find(item => item.car.id === shown) ?? cars.find(item => item.car.id === current) ?? cars[0];
  return one ? [one] : [];
}

/** 面板里一辆车显示什么：先说读取失败和没锁没关，再说行驶、换电、充电 */
export function trayCarView(reading: TrayCarReading | undefined, { paused, expired }: Pick<TrayDashboardCar, "paused" | "expired"> = {}): TrayCarView {
  const status = reading?.status;
  const battery = status?.soc_status;
  const state = status?.exterior_status?.vehicle_state;
  const lock = status?.door_status?.vehicle_lock_status;
  const soc = battery?.soc ?? null;
  const charging = battery?.charge_state === 1;
  const data = status ? { data: { status } } as VehicleResponse : null;
  const issues = vehicleIssues(data);
  const unlocked = issues.includes(t`未锁车`);
  const { doors, windows } = openings(data);
  const list = [...doors ?? [], ...windows ?? []];
  // 行驶和换电时不算没关
  const open = (state === 2 || state === 3) && list.length ? t`${list.join(t`、`)}没关` : "";
  const full = chargeEndClock(charging, battery?.estimate_charge_time, battery?.sample_time);
  const view = {
    soc, charging, range: battery?.remaining_range ?? null, actual: battery?.remaining_actual_range ?? null,
    power: charging && battery?.charging_power ? `${(battery.charging_power / 1000).toFixed(1)} kW` : "",
    line: "", state: state == null ? t`等待读取` : vehicleStateLabel(state, battery?.charge_state, status?.fota_status?.fota_status), locked: lock == null ? null : lock === 1,
    low: soc != null && soc <= 20 && !charging, tone: "" as TrayCarView["tone"], note: "",
  };
  // 不再读取以后，读数是旧的，不据此提醒
  if (paused) return { ...view, low: false, charging: false, power: "", locked: null, line: expired ? t`已停止更新` : t`已暂停记录` };
  if (reading?.ok === false) return { ...view, line: t`上次读取失败`, tone: "warn", note: reading.error ?? "" };
  if (unlocked || open) return { ...view, line: unlocked ? t`未锁车` : t`有门窗没关`, tone: "warn", note: open };
  if (state === 1) return { ...view, line: t`行驶中` };
  if (state === 4) return { ...view, line: view.state };
  if (charging) return { ...view, line: full ? t`${full} 充满` : t`充电中`, tone: "charge" };
  return view;
}
