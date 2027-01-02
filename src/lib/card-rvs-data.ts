/** 每张车况卡片用到哪几组读数：决定卡片要不要收起，和点开「原始数据」时显示什么 */
import { extractCheckinFields, type CheckinData } from "./checkin";
import type { PowerFile } from "./power";
import { isRecord, type Block } from "./rvs-normalize";
import type { DailyFile, JourneyFile } from "./trip";
import type { VehicleResponse } from "./vehicle";

/** 卡片和读数同名的：`tyre` 对应 `tyre_status` */
const SAME_NAME = ["window", "tyre", "light", "key", "special", "trip_share", "lv_batt", "device", "maintain", "remote_operate", "offcar_power_swap", "box", "frdg"];
const BLOCKS: Record<string, string[]> = {
  ...Object.fromEntries(SAME_NAME.map(card => [card, [`${card}_status`]])),
  battery: ["soc_status", "exterior_status"],
  charging: ["soc_status"],
  charge_order: ["charge_status_order"],
  connection: ["connection_status"],
  doors_visual: ["door_status"],
  exterior_detail: ["exterior_status"],
  modes: ["offcar_mode_status"],
  nearby_car: ["nearby_car_ctrl"],
  power_swap_order: ["power_swap_order"],
  seat_heat: ["heating_status"],
  software_gps: ["fota_status", "position_status"],
  temperature: ["hvac_status"],
  vehicle_info: ["exterior_status"],
};

/** 这些卡片还有别的来源，对应的字段没上报时也有内容 */
const ALWAYS_SHOWN = new Set(["battery", "charging", "software_gps", "vehicle_info", "connection"]);

/** 卡片是否没有任何数据。读取出错的不算，错误要留在页面上。 */
export function isCardEmpty(
  { data }: VehicleResponse, card: string,
  files: { daily?: DailyFile | null; journey?: JourneyFile | null; power?: PowerFile | null } = {},
): boolean {
  if (card === "daily_mileage") return !files.daily;
  if (card === "recent_journey") return !files.journey?.journey && !files.journey?.error;
  if (card === "home_charger") return !files.power?.spot;
  if (card === "warnings") return !Array.isArray(data.alarm);
  if (!BLOCKS[card] || ALWAYS_SHOWN.has(card)) return false;
  return BLOCKS[card].every(name => {
    const block: unknown = Reflect.get(data.status, name);
    return !isRecord(block) || Object.keys(block).every(key => key === "sample_time");
  });
}

/** 读数来自车况接口的卡片，可以看原始数据 */
export const hasRawData = (card: string) => card === "warnings" || card in BLOCKS;

/** 卡片的原始数据；应该有却没有上报的写成 null */
export function getCardRvsPayload(response: VehicleResponse, card: string, checkin?: CheckinData | null): Block {
  const data = response.data as unknown as Block, status = isRecord(data.status) ? data.status : {};
  const payload: Block = Object.fromEntries((BLOCKS[card] ?? []).map(name => [name, status[name] ?? data[name] ?? null]));
  if (card === "warnings" && data.alarm !== undefined) payload.alarm = data.alarm;
  const id = status.vehicle_id || data.vehicle_id;
  if (card === "vehicle_info" && id) payload.vehicle_id = id;
  if (card === "connection") {
    // 没有单独读签到时，车况里可能带着
    const inStatus = checkin ? null : extractCheckinFields(data);
    if (checkin) payload.checkin_api = checkin;
    else if (inStatus) payload.checkin_widget = inStatus;
  }
  return payload;
}
