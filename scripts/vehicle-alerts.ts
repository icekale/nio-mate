import fs from "node:fs";
import path from "node:path";
import { writeJsonAtomic } from "./atomic-write.js";
import { appendFetchLog } from "./fetch-log.js";
import { getDataDir } from "./paths.js";
import { notifyInBackground } from "./notify.js";

/**
 * 车况规则提醒：低电量、忘锁车、充电完成、胎压异常。
 * 每次成功拉取车况后评估一次；同一条件持续存在时按冷却时间重复提醒，
 * 充电完成只在进入“充电完成”状态时提醒一次。
 */

export interface VehicleAlertConfig {
  lowSoc: number;
  tyreMinBar: number;
  tyreMaxBar: number;
  tyreMaxTemp: number;
  cooldownMs: number;
}

export const DEFAULT_VEHICLE_ALERT_CONFIG: VehicleAlertConfig = {
  lowSoc: 20,
  tyreMinBar: 2.2,
  tyreMaxBar: 3.4,
  tyreMaxTemp: 75,
  cooldownMs: 6 * 60 * 60 * 1000,
};

export function readVehicleAlertConfig(
  env: Record<string, string | undefined> = process.env,
): VehicleAlertConfig {
  const num = (value: string | undefined, fallback: number): number => {
    if (value === undefined || value.trim() === "") return fallback;
    const n = Number(value);
    return Number.isFinite(n) ? n : fallback;
  };
  const lowSoc = num(env.NIO_ALERT_LOW_SOC, DEFAULT_VEHICLE_ALERT_CONFIG.lowSoc);
  const cooldownMin = num(env.NIO_ALERT_COOLDOWN_MIN, DEFAULT_VEHICLE_ALERT_CONFIG.cooldownMs / 60_000);
  return {
    ...DEFAULT_VEHICLE_ALERT_CONFIG,
    lowSoc: lowSoc >= 0 ? lowSoc : DEFAULT_VEHICLE_ALERT_CONFIG.lowSoc,
    cooldownMs: cooldownMin > 0 ? cooldownMin * 60_000 : DEFAULT_VEHICLE_ALERT_CONFIG.cooldownMs,
  };
}

export interface VehicleAlert {
  key: string;
  title: string;
  body: string;
  /** 为 null 时只在条件刚出现时提醒一次 */
  cooldownMs: number | null;
}

type Block = Record<string, unknown>;

function asBlock(value: unknown): Block | null {
  return value && typeof value === "object" && !Array.isArray(value) ? (value as Block) : null;
}

function statusFromPayload(payload: unknown): Block | null {
  const root = asBlock(payload);
  const data = asBlock(root?.data);
  return asBlock(data?.status);
}

function num(block: Block | null, key: string): number | null {
  const v = block?.[key];
  return typeof v === "number" && Number.isFinite(v) ? v : null;
}

function fmtSoc(soc: number): string {
  return Number.isInteger(soc) ? String(soc) : soc.toFixed(1);
}

const DOOR_AJAR_KEYS = [
  "door_ajar_front_left_status",
  "door_ajar_front_right_status",
  "door_ajar_rear_left_status",
  "door_ajar_rear_right_status",
  "engine_hood_ajar_status",
  "tailgate_ajar_status",
  "second_charge_port_ajar_status",
] as const;

const TYRE_CORNERS = [
  { key: "front_left", label: "左前" },
  { key: "front_right", label: "右前" },
  { key: "rear_left", label: "左后" },
  { key: "rear_right", label: "右后" },
] as const;

export function collectVehicleAlerts(
  status: Block,
  config: VehicleAlertConfig = DEFAULT_VEHICLE_ALERT_CONFIG,
): VehicleAlert[] {
  const alerts: VehicleAlert[] = [];
  const socBlock = asBlock(status.soc_status);
  const exterior = asBlock(status.exterior_status);
  const door = asBlock(status.door_status);
  const tyre = asBlock(status.tyre_status);

  const soc = num(socBlock, "soc");
  const chargeState = num(socBlock, "charge_state");
  const vehicleState = num(exterior, "vehicle_state");
  const locked = num(door, "vehicle_lock_status");

  // 低电量：充电中不提醒
  if (soc !== null && config.lowSoc > 0 && soc <= config.lowSoc && chargeState !== 1) {
    const actualRange = num(socBlock, "remaining_actual_range") ?? num(socBlock, "remaining_range");
    alerts.push({
      key: "low_battery",
      title: "车辆电量偏低",
      body: `当前电量 ${fmtSoc(soc)}%${actualRange !== null ? `，实际续航 ${actualRange} km` : ""}`,
      cooldownMs: config.cooldownMs,
    });
  }

  // 忘锁车：驻车/充电中、未上锁且门盖都已关闭
  if (locked === 0 && (vehicleState === 2 || vehicleState === 3)) {
    const anyOpen = DOOR_AJAR_KEYS.some((key) => {
      const v = num(door, key);
      return v !== null && v !== 1;
    });
    if (!anyOpen) {
      alerts.push({
        key: "unlocked",
        title: "车辆未上锁",
        body: "车辆已驻车但尚未上锁，请确认后锁车",
        cooldownMs: config.cooldownMs,
      });
    }
  }

  // 充电完成：只在进入状态时提醒一次
  if (chargeState === 2) {
    alerts.push({
      key: "charge_complete",
      title: "充电完成",
      body: soc !== null ? `电量已充至 ${fmtSoc(soc)}%` : "车辆充电已完成",
      cooldownMs: null,
    });
  }

  // 胎压 / 胎温异常
  if (tyre) {
    const issues: string[] = [];
    for (const corner of TYRE_CORNERS) {
      const press = num(tyre, `${corner.key}_wheel_press_bar`);
      const temp = num(tyre, `${corner.key}_wheel_temp`);
      if (press !== null && press > 0 && (press < config.tyreMinBar || press > config.tyreMaxBar)) {
        issues.push(`${corner.label} ${press.toFixed(1)} bar`);
      }
      if (temp !== null && temp > config.tyreMaxTemp) {
        issues.push(`${corner.label} ${Math.round(temp)}°C`);
      }
    }
    if (issues.length > 0) {
      alerts.push({
        key: "tyre",
        title: "胎压异常",
        body: `${issues.join("，")}（正常 ${config.tyreMinBar}–${config.tyreMaxBar} bar，胎温 ≤ ${config.tyreMaxTemp}°C）`,
        cooldownMs: config.cooldownMs,
      });
    }
  }

  return alerts;
}

export type VehicleAlertHandler = (alerts: VehicleAlert[]) => void;

let alertHandler: VehicleAlertHandler | null = null;

export function setVehicleAlertHandler(handler: VehicleAlertHandler | null): void {
  alertHandler = handler;
}

interface AlertState {
  active: Record<string, boolean>;
  notifiedAt: Record<string, number>;
}

function emptyState(): AlertState {
  return { active: {}, notifiedAt: {} };
}

function readState(file: string): AlertState {
  try {
    const raw = JSON.parse(fs.readFileSync(file, "utf8")) as Partial<AlertState>;
    return {
      active: raw && typeof raw.active === "object" && raw.active ? { ...raw.active } : {},
      notifiedAt: raw && typeof raw.notifiedAt === "object" && raw.notifiedAt ? { ...raw.notifiedAt } : {},
    };
  } catch {
    return emptyState();
  }
}

export function dispatchVehicleAlerts(
  payload: unknown,
  options: { now?: number; dataDir?: string; config?: VehicleAlertConfig } = {},
): VehicleAlert[] {
  const now = options.now ?? Date.now();
  const config = options.config ?? readVehicleAlertConfig();
  const dataDir = options.dataDir ?? getDataDir();
  const file = path.join(dataDir, "vehicle-alerts.json");
  const prev = readState(file);

  const status = statusFromPayload(payload);
  const candidates = status ? collectVehicleAlerts(status, config) : [];
  const activeKeys = new Set(candidates.map((alert) => alert.key));

  const next: AlertState = { active: {}, notifiedAt: {} };
  for (const key of Object.keys(prev.notifiedAt)) {
    if (activeKeys.has(key)) next.notifiedAt[key] = prev.notifiedAt[key];
  }

  const due: VehicleAlert[] = [];
  for (const alert of candidates) {
    const wasActive = prev.active[alert.key] === true;
    const last = prev.notifiedAt[alert.key] ?? 0;
    const repeat = alert.cooldownMs !== null && now - last >= alert.cooldownMs;
    next.active[alert.key] = true;
    if (!wasActive || repeat) {
      due.push(alert);
      next.notifiedAt[alert.key] = now;
    }
  }

  if (JSON.stringify(next) !== JSON.stringify(prev)) {
    try {
      writeJsonAtomic(file, next);
    } catch (err) {
      console.warn("[vehicle-alerts] 写入提醒状态失败", err instanceof Error ? err.message : err);
    }
  }

  for (const alert of due) {
    try {
      notifyInBackground(alert.title, alert.body, "vehicle");
    } catch {
      /* 通知失败不影响拉取 */
    }
    try {
      appendFetchLog("vehicle", "info", `提醒 · ${alert.title}：${alert.body}`);
    } catch {
      /* 日志写入失败不影响拉取 */
    }
  }
  if (due.length > 0 && alertHandler) {
    try {
      alertHandler(due);
    } catch (err) {
      console.warn("[vehicle-alerts] 本地通知失败", err instanceof Error ? err.message : err);
    }
  }

  return due;
}
