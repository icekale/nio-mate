import { t } from "../../apps/web/i18n.js";
import { chargeStateLabel, isValidGps, mapsUrl, vehicleStateLabel } from "../../apps/web/car-status.js";
import type { Brand } from "../../apps/web/nav.js";
import { dateWriter, localDayKey, toMillis } from "./date-utils";
import { isRecord, normalizeRvsVehiclePayload, type Block } from "./rvs-normalize";

export { chargeStateLabel, isValidGps, mapsUrl, vehicleStateLabel };

type Readings = Record<string, number>;
type Sampled<Name extends string, More = object> = Record<Name | "sample_time", number> & More;

/** 每辆车都有的几组读数，缺的由 `withMissing` 补上；其余的看车型，可能没有 */
export interface VehicleStatus extends
  Partial<Record<"tyre_status" | "light_status" | "key_status" | "trip_share_status", Readings>>,
  Partial<Record<"nearby_car_ctrl" | "power_swap_order", Record<string, boolean>>>,
  Partial<Record<"mode_status" | "special_status" | "lv_batt_status" | "device_status" | "charge_status_order"
    | "remote_operate_status" | "offcar_power_swap_status" | "box_status" | "frdg_status", Block>> {
  vehicle_id: string;
  /** `charging_power` 的单位是 W；`estimate_charge_time` 是充到上限还要多少分钟 */
  soc_status: Sampled<"soc" | "max_soc" | "lock_soc" | "remaining_range" | "remaining_actual_range"
    | "charge_state" | "charging_power" | "charger_type", { estimate_charge_time?: number }>;
  exterior_status: Sampled<"vehicle_state" | "vehl_mode" | "mileage">;
  /** GCJ-02 坐标 */
  position_status: Sampled<"latitude" | "longitude">;
  hvac_status: Sampled<"temperature" | "outside_temperature", { air_conditioner_on: boolean }>;
  fota_status: Sampled<"fota_status", { download_percent?: number }
    & Record<"current_version" | "current_part_no" | "last_version" | "last_part_no", string>>;
  maintain_status: Sampled<"maintain_status", { current_maintenance_list: { code: string; name: string; is_health_check: boolean }[] }>;
  connection_status: Record<"connected" | "cdc_connected" | "adc_connected", boolean> & { update_time: number };
  door_status: Readings;
  window_status: Readings;
  heating_status: Readings;
  offcar_mode_status: Readings;
}

export interface VehicleResponse {
  request_id: string;
  result_code: string;
  server_time: number;
  data: {
    status: VehicleStatus;
    checked_in?: { checked: boolean; days: number };
    /** 车机上正在显示的报警；没有读到时缺少这一项 */
    alarm?: { wti_info?: { app_display?: string | null; description?: string | null } | null }[];
  };
}

/* ---------- 车况 ---------- */

const all = <T>(value: T, names: string) => Object.fromEntries(names.split(" ").map(name => [name, value]));

/** 没有上报时当作什么：门是关着的（1），别的都是 0 */
const MISSING: Record<string, Block> = {
  soc_status: { ...all(0, "soc lock_soc remaining_range remaining_actual_range charge_state charging_power charger_type sample_time"), max_soc: 100 },
  exterior_status: all(0, "vehicle_state vehl_mode mileage sample_time"),
  position_status: all(0, "latitude longitude sample_time"),
  hvac_status: { ...all(0, "temperature outside_temperature sample_time"), air_conditioner_on: false },
  connection_status: { ...all(false, "connected cdc_connected adc_connected"), update_time: 0 },
  door_status: {
    vehicle_lock_status: 0,
    ...all(1, "door_ajar_front_left_status door_ajar_front_right_status door_ajar_rear_left_status door_ajar_rear_right_status"),
    ...all(1, "engine_hood_ajar_status tailgate_ajar_status second_charge_port_ajar_status"),
  },
  heating_status: {
    ...all(0, "steer_wheel_heat_sts seat_heat_frnt_le_sts seat_heat_frnt_ri_sts seat_heat_re_le_sts seat_heat_re_ri_sts"),
    ...all(0, "seat_vent_frnt_le_sts seat_vent_frnt_ri_sts seat_vent_re_le_sts seat_vent_re_ri_sts"),
  },
  offcar_mode_status: all(0, "pet_mode camping_mode defender_mode defender_mode_warn_count power_hold_mode remote_video cpd_mode"),
  fota_status: { ...all("", "current_version current_part_no last_version last_part_no"), ...all(0, "fota_status sample_time") },
  maintain_status: { ...all(0, "maintain_status sample_time"), current_maintenance_list: [] },
  window_status: {},
};

/** 有些接口和车型缺几组读数，补上以后页面不用逐项判断 */
const withMissing = (status: Block) => ({
  ...status,
  ...Object.fromEntries(Object.entries(MISSING).map(([name, empty]) =>
    [name, isRecord(status[name]) ? { ...empty, ...status[name] } : empty])),
}) as unknown as VehicleStatus;

/** 车况里的读数，各种写法都认；连电量都没有时不算读到，为 null */
export function extractVehicleStatus(payload: unknown): VehicleStatus | null {
  const data = isRecord(payload) ? normalizeRvsVehiclePayload(payload).data : null;
  const status = isRecord(data) ? data.status : null;
  return isRecord(status) && isRecord(status.soc_status) ? withMissing(status) : null;
}

export const normalizeVehicleResponse = (payload: VehicleResponse) =>
  normalizeRvsVehiclePayload(payload as unknown as Block) as unknown as VehicleResponse;

/* ---------- 怎么写 ---------- */

const shortTime = dateWriter({ month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
const clock = dateWriter({ hour: "2-digit", minute: "2-digit", hourCycle: "h23" });

export const fmtTime = (at: number) => at ? shortTime(toMillis(at)) : "—";
/** 日志里的时间写到秒 */
export const fmtLogTime = dateWriter({ month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" });

/** 前后一天的只写今天、昨天、明天和几点，更远的写日期 */
export function nearTime(at: number, now = Date.now()): string {
  const dayNumber = (time: number) => Date.parse(localDayKey(time)) / 86_400_000;
  const time = clock(at);
  switch (dayNumber(at) - dayNumber(now)) {
    case 0: return t`今天 ${time}`;
    case -1: return t`昨天 ${time}`;
    case 1: return t`明天 ${time}`;
    default: return fmtTime(at);
  }
}

/** 车辆编号很长，只写头尾 */
export const formatVehicleId = (id: string | undefined) =>
  !id ? "—" : id.length < 10 ? id : `${id.slice(0, 4)}…${id.slice(-5)}`;

/** 按现在的电量和续航，充满能开多少 km */
export const fullChargeRangeKm = (range: number, soc: number) => soc > 0 ? Math.round(range / soc * 100) : null;

/**
 * 每个品牌的电池，按满电续航（CLTC）从小到大，续航不到界限的是这一种：
 * 乐道 60 度约 525–555 km（L60），85 度约 605 km（L90）和 700–730 km（L60）；
 * 萤火虫 42.1 度 420 km，60 度 560 km，从中间分开。蔚来在 549 和 550 km 时分不清，不写。
 */
const PACKS: Record<Brand, [below: number, label: string][]> = {
  nio: [[549, t`（75 度电池）`], [551, ""], [Infinity, t`（100 度电池）`]],
  onvo: [[620, t`（60 度电池）`], [Infinity, t`（85 度电池）`]],
  firefly: [[490, t`（42.1 度电池）`], [Infinity, t`（60 度电池）`]],
};

export function batteryPackLabel(fullRangeKm: number, brand: Brand = "nio", model?: string): string {
  // L90 只有 85 度一种，满电续航却低于 620 km
  const range = brand === "onvo" && model?.toUpperCase() === "L90" ? Infinity : fullRangeKm;
  const packs = PACKS[brand];
  return (packs.find(([below]) => range < below) ?? packs[packs.length - 1])[1];
}

export const heatLevelLabel = (level: number) => level <= 0 ? t`关闭‖开关` : level === 1 ? t`低` : level === 2 ? t`中` : t`高`;
