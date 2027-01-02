/**
 * 车况有几种写法：放在 `data.status` 里，或者直接平铺在 `data` 上，平铺的有时还省掉 `_status`。
 * 这里统一放进 `data.status`，页面只认这一种。crates/nio-fetch/src/vehicle.rs 存文件时用同样的规则。
 */
export type Block = Record<string, unknown>;

export const isRecord = (value: unknown): value is Block =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** 平铺时可能省掉 `_status` 的 */
const SHORTENED = [
  "soc", "position", "exterior", "hvac", "door", "window", "connection", "heating", "maintain", "fota", "mode",
  "tyre", "lv_batt", "light", "key", "special", "trip_share", "remote_operate", "offcar_power_swap", "box", "frdg",
];
/** 一直写全名的 */
const FULL = ["offcar_mode_status", "device_status", "charge_status_order", "nearby_car_ctrl", "power_swap_order", "mix_auth_status"];

export function normalizeRvsVehiclePayload(raw: Block): Block {
  const { data } = raw;
  if (!isRecord(data)) return raw;

  const status: Block = isRecord(data.status) ? { ...data.status } : {};
  const gather = (name: string, ...places: unknown[]) => {
    const found = [status[name], ...places].find(isRecord);
    if (found) status[name] = found;
  };
  for (const name of SHORTENED) gather(`${name}_status`, data[name], data[`${name}_status`]);
  for (const name of FULL) gather(name, data[name]);
  if (!status.vehicle_id && data.vehicle_id && typeof data.vehicle_id === "string") status.vehicle_id = data.vehicle_id;

  return Object.keys(status).length ? { ...raw, data: { ...data, status } } : raw;
}
