import { updateStep } from "../../apps/web/modules/core.js";
import type { VehicleResponse } from "./vehicle";

export type StatusBlock = Record<string, unknown>;

export function statusBlock(
  status: VehicleResponse["data"]["status"],
  key: string,
): StatusBlock | null {
  const v = (status as Record<string, unknown>)[key];
  return v && typeof v === "object" && !Array.isArray(v) ? (v as StatusBlock) : null;
}

export function num(block: StatusBlock | null, key: string, fallback = 0): number {
  const v = block?.[key];
  return typeof v === "number" && Number.isFinite(v) ? v : fallback;
}

export function boolish(block: StatusBlock | null, key: string): boolean {
  const v = block?.[key];
  return v === true || v === 1;
}

export function str(block: StatusBlock | null, key: string, fallback = "—"): string {
  const v = block?.[key];
  if (v == null || v === "") return fallback;
  if (typeof v === "boolean") return v ? "是" : "否";
  if (typeof v === "number") return String(v);
  return String(v);
}

export function onOff(v: number | boolean | undefined, activeAt = 1): string {
  if (typeof v === "boolean") return v ? "开启" : "关闭";
  if (v == null) return "—";
  return v >= activeAt ? "开启" : "关闭";
}

export function windowPosLabel(pos: number): string {
  if (pos <= 0) return "关闭";
  return `${Math.round(pos)}%`;
}

/** 充到多少会停。`lock_soc` 一直有值，锁定打开时才算数 */
export function chargeLimit(soc: object | null | undefined): number | null {
  const { charging_limit, soc_lock_status, lock_soc, max_soc } = (soc ?? {}) as Record<string, number | undefined>;
  return charging_limit ?? (soc_lock_status === 1 ? lock_soc : undefined) ?? max_soc ?? null;
}

export function chargerTypeLabel(t: number): string {
  return (
    {
      0: "无",
      1: "交流慢充",
      2: "直流快充",
      3: "充电桩",
    }[t] ?? `类型 ${t}`
  );
}

/** 蔚来 API charging_power 单位为 W，展示为 kW */
export function formatChargingPowerKw(watts: number | undefined | null): string {
  if (watts == null || !Number.isFinite(watts)) return "—";
  const kw = watts / 1000;
  if (kw === 0) return "0 kW";
  const rounded = Math.round(kw * 10) / 10;
  return `${Number.isInteger(rounded) ? rounded.toFixed(0) : rounded} kW`;
}

export function vehlModeLabel(m: number): string {
  return (
    {
      0: "未知",
      1: "舒适",
      2: "节能",
      3: "运动",
      4: "舒适+",
    }[m] ?? `模式 ${m}`
  );
}

export function maintainStatusLabel(s: number): string {
  return s >= 1 ? "有待办" : "正常";
}

export function tripShareLabel(s: number): string {
  return ({ 0: "关闭", 1: "开启", 2: "进行中" })[s] ?? `状态 ${s}`;
}

/** 温度最多一位小数；ES9 会返回 11.665751 这样的读数 */
export const degrees = (value: number | null | undefined, unit = "°") =>
  typeof value === "number" && Number.isFinite(value) ? `${Math.round(value * 10) / 10}${unit}` : "—";

/** `low`、`high` 是胎压偏低和偏高，`hot` 是胎温偏高，`warn` 是其中任何一种 */
export interface TyreReading { label: string; press: number | null; temp: number | null; low: boolean; high: boolean; hot: boolean; warn: boolean }

/** 四个轮胎的胎压（bar）和胎温。没有上报或为 0 时是 null；界限和胎压提醒的默认值一样 */
export function tyreReadings(block: Record<string, unknown> | null | undefined): TyreReading[] {
  const read = (key: string) => { const value = block?.[key]; return typeof value === "number" && Number.isFinite(value) ? value : null; };
  return ([["左前", "front_left"], ["右前", "front_right"], ["左后", "rear_left"], ["右后", "rear_right"]] as const).map(([label, side]) => {
    const press = read(`${side}_wheel_press_bar`) || null;
    const temp = press === null ? null : read(`${side}_wheel_temp`);
    const [low, high, hot] = [press !== null && press < 2.2, press !== null && press > 3.4, temp !== null && temp > 75];
    return { label, press, temp, low, high, hot, warn: low || high || hot };
  });
}

/** 对照行驶和锁车停放时的读数得出：行驶时是 0，锁车后是 1；2 很少见，还不清楚 */
export const mirrorLabel = (value: number) => ({ 0: "已展开", 1: "已折叠" })[value] ?? `状态 ${value}`;

/** 内部版本号 `ET7.G1.F.AO.01_l5ya6u*4.0.0` 里只有最后的 4.0.0 是给人看的 */
const versionName = (version: unknown) => typeof version === "string" ? (version.split("*").at(-1) ?? "").trim().replace(/^v/i, "") : "";

export interface SoftwareState {
  /** 正在用的版本和它之前的版本，不知道时为空 */
  running: string;
  before: string;
  /** 还没有装好的新版本 */
  coming: { version: string; step: string; percent: number | null } | null;
}

/**
 * 车上的软件。蔚来一开始下载就把新版本写成当前版本，装好之前车上仍是 `last_version`。
 */
export function softwareState(fota: Record<string, unknown> | null | undefined): SoftwareState {
  const [current, last] = [versionName(fota?.current_version), versionName(fota?.last_version)];
  const at = num(fota ?? null, "fota_status");
  // 安装进度是千分数
  const done = at === 7 ? num(fota!, "download_percent", NaN) : at === 4 ? num(fota!, "flash_progress", NaN) / 10 : NaN;
  const step = updateStep(at, done);
  if (!step || !last || !current || last === current) return { running: current, before: last === current ? "" : last, coming: null };
  return { running: last, before: "", coming: { version: current, step, percent: Number.isFinite(done) ? Math.max(0, Math.min(100, Math.round(done))) : null } };
}

export function rowsFromBlock(
  block: StatusBlock | null,
  labels: Record<string, string>,
  format?: (key: string, value: unknown) => string | null,
): Array<{ label: string; value: string }> {
  if (!block) return [];
  return Object.entries(labels)
    .map(([key, label]) => {
      const raw = block[key];
      if (raw === undefined || raw === null) return null;
      const formatted = format?.(key, raw);
      const value = formatted ?? (typeof raw === "boolean" ? (raw ? "是" : "否") : String(raw));
      return { label, value };
    })
    .filter((x): x is { label: string; value: string } => x != null);
}

const switchLabel = (v: number) => ({ 0: "关闭", 1: "开启" })[v] ?? `状态 ${v}`;

/** 蔚来没有公开这些字段的说明，数值含义不确定的只写“状态 N”“模式 N” */
const FIELDS: Record<string, [label: string, format: (value: number) => string]> = {
  lv_batt_soc_fr: ["前电瓶电量", (v) => `${v}%`],
  lv_batt_soc_re: ["后电瓶电量", (v) => `${v}%`],
  power_outlet_sts: ["车内电源插座", switchLabel],
  fridge_on_off_sts: ["冰箱开关", switchLabel],
  fridge_set_temp: ["设定温度", (v) => `${v}°C`],
  // 0 的名称由车主对照冰箱页面确认；ES9 共 6 种模式，其余编号还不知道名称
  fridge_mod_sts: ["冰箱模式", (v) => ({ 0: "冷藏" })[v] ?? `模式 ${v}`],
  // 没有官方说明：见过的采样都是 2，前后的车况是锁车停放，按关闭显示；1 是推断的，还没有见过
  fridge_door_sts: ["冰箱门", (v) => ({ 1: "打开", 2: "关闭" })[v] ?? `状态 ${v}`],
};

/** 列出整组字段；还没有中文名的显示原名 */
export function autoRows(block: StatusBlock | null, skipKeys = new Set(["sample_time"])): Array<{ label: string; value: string }> {
  if (!block) return [];
  return Object.entries(block)
    .filter(([key]) => !skipKeys.has(key))
    .map(([key, value]) => ({
      label: FIELDS[key]?.[0] ?? key,
      value: typeof value === "boolean" ? (value ? "是" : "否")
        : typeof value === "number" && FIELDS[key] ? FIELDS[key][1](value) : String(value),
    }));
}
