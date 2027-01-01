import { t } from "../../apps/web/i18n.js";
import type { VehicleResponse } from "./vehicle";

type Block = Record<string, unknown> | undefined;
export interface Openings { doors: string[] | null; windows: string[] | null }

const doorKeys = [["door_ajar_front_left_status", t`左前门`], ["door_ajar_front_right_status", t`右前门`],
  ["door_ajar_rear_left_status", t`左后门`], ["door_ajar_rear_right_status", t`右后门`],
  ["tailgate_ajar_status", t`尾门`], ["engine_hood_ajar_status", t`前舱盖`]] as const;
const windowKeys = [["win_front_left_posn", t`左前窗`], ["win_front_right_posn", t`右前窗`],
  ["win_rear_left_posn", t`左后窗`], ["win_rear_right_posn", t`右后窗`], ["sun_roof_posn", t`天窗`]] as const;

/** 没关好的门窗；这辆车没有上报时为 null */
export function openings(data: VehicleResponse | null): Openings {
  const status = data?.data?.status;
  const read = (block: Block, keys: ReadonlyArray<readonly [string, string]>, open: (value: number) => boolean) => {
    const known = keys.filter(([key]) => typeof block?.[key] === "number");
    return known.length ? known.filter(([key]) => open(block![key] as number)).map(([, label]) => label) : null;
  };
  return {
    doors: read(status?.door_status, doorKeys, value => value !== 1),
    // 开度是 0–100，更大的值表示没有读到
    windows: read(status?.window_status, windowKeys, value => value > 0 && value <= 100),
  };
}

/** 车机上正在显示的报警，用蔚来的文字；没有读到时为 null */
export function carWarnings(data: VehicleResponse | null): string[] | null {
  const alarm = data?.data?.alarm;
  if (!Array.isArray(alarm)) return null;
  return [...new Set(alarm.flatMap(({ wti_info: info }) => info?.app_display?.trim() || info?.description?.trim() || []))];
}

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
