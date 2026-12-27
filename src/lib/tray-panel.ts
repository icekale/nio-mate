import { chargeEnd } from "../../apps/web/modules/core.js";
import { vehicleStateLabel, type VehicleResponse } from "./vehicle";
import { vehicleIssues } from "./vehicle-issues";

export interface TrayDashboardCar {
  id: string;
  name: string;
  model?: string;
  image?: string;
}

/** 一辆车最近一次的读数；车况只含电量、行驶状态和门窗，不含位置 */
export interface TrayCarReading {
  id: string;
  at: number | null;
  ok: boolean | null;
  error: string | null;
  status: Partial<VehicleResponse["data"]["status"]> | null;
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
  };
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
  checkin: {
    checkedIn: boolean;
    continuousDays: number;
    credit: number | null;
    claimable: number;
    boxes: number;
    welfareAt: number | null;
    welfareError: string | null;
  };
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
  if (diff < 60_000) return "刚刚";
  if (diff < 3600_000) return `${Math.floor(diff / 60_000)} 分钟前`;
  if (diff < 86400_000) return `${Math.floor(diff / 3600_000)} 小时前`;
  return new Date(ts).toLocaleDateString("zh-CN", { month: "numeric", day: "numeric" });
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

/** 面板里一辆车显示什么：先说读取失败和没锁没关，再说行驶、换电、充电 */
export function trayCarView(reading: TrayCarReading | undefined): TrayCarView {
  const status = reading?.status;
  const battery = status?.soc_status;
  const state = status?.exterior_status?.vehicle_state;
  const lock = status?.door_status?.vehicle_lock_status;
  const soc = battery?.soc ?? null;
  const charging = battery?.charge_state === 1;
  const issues = vehicleIssues(status ? { data: { status } } as VehicleResponse : null);
  const unlocked = issues.includes("未锁车");
  const open = issues.find(issue => issue.endsWith("没关")) ?? "";
  const full = chargeEnd(charging, battery?.estimate_charge_time, battery?.sample_time).split("，")[0];
  const view = {
    soc, charging, range: battery?.remaining_range ?? null, actual: battery?.remaining_actual_range ?? null,
    power: charging && battery?.charging_power ? `${(battery.charging_power / 1000).toFixed(1)} kW` : "",
    line: "", state: state == null ? "等待读取" : vehicleStateLabel(state, battery?.charge_state), locked: lock == null ? null : lock === 1,
    low: soc != null && soc <= 20 && !charging, tone: "" as TrayCarView["tone"], note: "",
  };
  if (reading?.ok === false) return { ...view, line: "上次读取失败", tone: "warn", note: reading.error ?? "" };
  if (unlocked || open) return { ...view, line: unlocked ? "未锁车" : "有门窗没关", tone: "warn", note: open };
  if (state === 1) return { ...view, line: "行驶中" };
  if (state === 4) return { ...view, line: "换电中" };
  if (charging) return { ...view, line: full ? full + " 充满" : "充电中", tone: "charge" };
  return view;
}
