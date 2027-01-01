import { carWarnings, openings } from "../../apps/web/car-status.js";
import { t } from "../../apps/web/i18n.js";
import type { VehicleResponse } from "./vehicle";

export { carWarnings, openings };

/** 需要留意的情况，按紧急程度排列；行驶和换电时只说车辆报警 */
export function vehicleIssues(data: VehicleResponse | null): string[] {
  const status = data?.data?.status;
  const warnings = carWarnings(data) ?? [];
  const state = status?.exterior_status?.vehicle_state;
  if (!status || (state !== 2 && state !== 3)) return warnings;
  const { doors, windows } = openings(data);
  const open = [...doors ?? [], ...windows ?? []];
  const { soc, charge_state } = status.soc_status ?? {};
  return [
    ...warnings,
    status.door_status?.vehicle_lock_status === 0 ? t`未锁车` : "",
    open.length ? t`${open.join(t`、`)}没关` : "",
    soc != null && soc <= 20 && charge_state !== 1 ? t`电量偏低` : "",
  ].filter(Boolean);
}
