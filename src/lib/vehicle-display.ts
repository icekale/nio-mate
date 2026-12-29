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

export function tyreRows(block: StatusBlock | null): Array<{ label: string; press: string; temp: string }> {
  if (!block) return [];
  return [
    { label: "左前", press: `${num(block, "front_left_wheel_press_bar").toFixed(1)} bar`, temp: `${num(block, "front_left_wheel_temp")}°C` },
    { label: "右前", press: `${num(block, "front_right_wheel_press_bar").toFixed(1)} bar`, temp: `${num(block, "front_right_wheel_temp")}°C` },
    { label: "左后", press: `${num(block, "rear_left_wheel_press_bar").toFixed(1)} bar`, temp: `${num(block, "rear_left_wheel_temp")}°C` },
    { label: "右后", press: `${num(block, "rear_right_wheel_press_bar").toFixed(1)} bar`, temp: `${num(block, "rear_right_wheel_temp")}°C` },
  ];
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
