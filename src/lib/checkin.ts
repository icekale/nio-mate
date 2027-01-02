import { isRecord, type Block } from "./rvs-normalize";

export interface CheckinData {
  checked_in: boolean;
  continuous_days: number;
  /** 读到的那天，例如 2027-01-03 */
  run_day?: string;
  server_time?: number;
  request_id?: string | null;
}

const YES: unknown[] = [true, 1, "1", "true"], NO: unknown[] = [false, 0, "0", "false"];
const answerOf = (value: unknown) => YES.includes(value) ? true : NO.includes(value) ? false : undefined;
function daysOf(value: unknown): number | undefined {
  const days = typeof value === "string" && value.trim() ? Number(value) : value;
  return Number.isFinite(days) ? days as number : undefined;
}

/** 从外到里的每一层。正常只有三四层，到第 9 层为止 */
function* layers(value: unknown, left = 9): Generator<Block> {
  if (!isRecord(value) || !left) return;
  yield value;
  for (const inner of Object.values(value)) yield* layers(inner, left - 1);
}

/**
 * 今天签到了没有、连续几天；没有写签到状态时为 null。
 * 几个接口把它放在不同的层里，车况接口还写成 `checked_in: { checked, days }`，所以一层层找，先找到的算数。
 */
export function extractCheckinFields(raw: unknown): Pick<CheckinData, "checked_in" | "continuous_days"> | null {
  let checked: boolean | undefined, days: number | undefined;
  for (const layer of layers(raw)) {
    if (checked === undefined) {
      const { checked_in: state } = layer;
      checked = answerOf(isRecord(state) ? state.checked : state ?? layer.checkedIn);
      if (isRecord(state)) days = daysOf(state.days) ?? days;
    }
    days ??= daysOf(layer.continuous_days ?? layer.continuous_checkin_days ?? layer.continuousDays ?? layer.days);
    if (checked !== undefined && days !== undefined) break;
  }
  return checked === undefined ? null : { checked_in: checked, continuous_days: days ?? 0 };
}

export function normalizeCheckinData(raw: unknown): CheckinData | null {
  const found = extractCheckinFields(raw);
  if (!found) return null;
  const { run_day, server_time, request_id } = raw as Block;
  return {
    ...found,
    run_day: typeof run_day === "string" ? run_day : undefined,
    server_time: typeof server_time === "number" ? server_time : undefined,
    request_id: typeof request_id === "string" ? request_id : null,
  };
}
