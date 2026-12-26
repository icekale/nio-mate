export interface TrayDashboardCar {
  id: string;
  name: string;
  model?: string;
  image?: string;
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

/** 把秒数格式化为「30 分钟 / 1 小时 / 45 秒」 */
export function trayFmtDuration(sec: number | null | undefined): string {
  if (sec == null || !Number.isFinite(sec) || sec <= 0) return "—";
  if (sec % 3600 === 0) return `${sec / 3600} 小时`;
  if (sec % 60 === 0) return `${sec / 60} 分钟`;
  return `${Math.round(sec)} 秒`;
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

/** 距下次拉取：「3 分钟后 / 即将」 */
export function trayUntil(ts: number | null | undefined, now = Date.now()): string {
  if (!ts) return "—";
  const diff = ts - now;
  if (diff <= 5_000) return "即将";
  if (diff < 60_000) return `${Math.ceil(diff / 1000)} 秒后`;
  if (diff < 3600_000) return `${Math.ceil(diff / 60_000)} 分钟后`;
  if (diff < 86400_000) return `${Math.round(diff / 3600_000)} 小时后`;
  return `${Math.round(diff / 86400_000)} 天后`;
}
