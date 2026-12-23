import { loadCheckinFetchConfig } from "./nio-checkin.js";
import { fetchWithAsciiHeaders } from "./http-headers.js";

/**
 * NIO Radio 每日「收听签到」：签到接口不校验收听时长（实测当天收听 0 秒也能签到），
 * event 放在表单 body 里，放 query 会 sign_failed。收听日历的奖励走 task_cn/award/receive。
 */
const GATEWAY = "https://gateway-front-external.nio.com/moat/10086";
export const RADIO_EVENT = "listen";
export const RADIO_MODULE_ID = "114";

export interface RadioCheckinStatus {
  checkedIn: boolean;
  continuousDays: number;
  credit: number;
  tip: string | null;
}

export interface RadioReward {
  taskId: string;
  checkDay: string;
  awardId: string;
  awardName: string;
  prizeType: string;
  awardType: string;
  claimable: boolean;
}

export interface RadioSubmitResult {
  checkedIn: boolean;
  alreadyCheckedIn: boolean;
}

export interface RadioRunResult {
  checkedIn: boolean;
  alreadyCheckedIn: boolean;
  continuousDays: number;
  claimed: string[];
  errors: string[];
}

function record(value: unknown): Record<string, unknown> {
  return value && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : {};
}

function array(value: unknown): unknown[] {
  return Array.isArray(value) ? value : [];
}

function text(value: unknown): string {
  return typeof value === "string" ? value.trim() : typeof value === "number" ? String(value) : "";
}

function number(value: unknown): number | null {
  const n = Number(value);
  return Number.isFinite(n) ? n : null;
}

function bool(value: unknown): boolean {
  return value === true || value === 1 || value === "1" || value === "true";
}

function resultCode(raw: Record<string, unknown>): string {
  return text(raw.result_code ?? raw.resultCode).toLowerCase();
}

function resultMessage(raw: Record<string, unknown>, fallback: string): string {
  return text(raw.display_msg ?? raw.message ?? raw.debug_msg ?? raw.result_desc) || fallback;
}

async function request(
  path: string,
  method: "GET" | "POST",
  options?: { body?: string; contentType?: string },
): Promise<Record<string, unknown>> {
  const config = loadCheckinFetchConfig();
  if (!config) throw new Error("请先登录蔚来账号或配置签到 Token");
  const headers: Record<string, string> = { ...config.headers, Accept: "application/json" };
  if (options?.contentType) headers["Content-Type"] = options.contentType;
  const response = await fetchWithAsciiHeaders(GATEWAY + path, {
    method,
    headers,
    body: options?.body,
    redirect: "error",
    signal: AbortSignal.timeout(15_000),
  });
  if (!response.ok) throw new Error(`NIO Radio 接口 HTTP ${response.status}`);
  const raw = await response.json().catch(() => null);
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) throw new Error("NIO Radio 接口返回格式异常");
  return raw as Record<string, unknown>;
}

export function parseRadioCheckin(raw: unknown): RadioCheckinStatus {
  const data = record(record(raw).data);
  const stats = record(data.stats);
  return {
    checkedIn: bool(data.checked_in),
    continuousDays: number(stats.continuous_days) ?? 0,
    credit: number(data.credit) ?? 0,
    tip: text(data.tip) || null,
  };
}

/** 已完成且未领取的日历奖励才算可领；实物（mall）留给 App 填地址。 */
export function parseRadioRewards(raw: unknown): RadioReward[] {
  return array(record(raw).data && record(record(raw).data).tasks)
    .map((item) => record(item))
    .map((item) => {
      const detail = record(item.task_detail);
      const award = record(detail.award);
      const taskId = text(detail.task_id);
      const prizeType = text(award.prize_type);
      return {
        taskId,
        checkDay: text(award.check_day),
        awardId: text(award.award_id),
        awardName: text(award.award_name ?? award.name ?? detail.task_name) || taskId,
        prizeType,
        awardType: text(award.award_type),
        claimable: Boolean(taskId) && bool(detail.completed) && !bool(detail.received) && prizeType !== "mall",
      };
    })
    .filter((reward) => Boolean(reward.taskId));
}

export async function fetchRadioCheckinStatus(): Promise<RadioCheckinStatus> {
  return parseRadioCheckin(await request(`/c/award_cn/checkin?event=${RADIO_EVENT}`, "GET"));
}

export async function submitRadioCheckin(): Promise<RadioSubmitResult> {
  const raw = await request("/c/award_cn/checkin", "POST", {
    body: `event=${RADIO_EVENT}`,
    contentType: "application/x-www-form-urlencoded",
  });
  const code = resultCode(raw);
  if (code === "already_checked_in" || code === "repeat_checkin") {
    return { checkedIn: true, alreadyCheckedIn: true };
  }
  const status = parseRadioCheckin(raw);
  if (code === "success" || code === "0000" || status.checkedIn) return { checkedIn: status.checkedIn, alreadyCheckedIn: false };
  throw new Error(`收听签到失败: ${resultMessage(raw, code || "未知错误")}`);
}

export async function fetchRadioRewards(): Promise<RadioReward[]> {
  return parseRadioRewards(await request(`/c/task_cn/home?module_id=${RADIO_MODULE_ID}&event=${RADIO_EVENT}`, "GET"));
}

export async function claimRadioReward(reward: RadioReward): Promise<void> {
  const raw = await request("/c/task_cn/award/receive", "POST", {
    body: JSON.stringify({ task_id: reward.taskId, event: RADIO_EVENT, check_day: reward.checkDay }),
    contentType: "application/json",
  });
  const code = resultCode(raw);
  if (code !== "success" && code !== "0000" && raw.data !== true) {
    throw new Error(`领取 ${reward.awardName} 失败: ${resultMessage(raw, code || "未知错误")}`);
  }
}

/** 签到（未签才签）并领取收听日历里已达成未领取的奖励。 */
export async function runRadioCheckin(options: { claim?: boolean } = {}): Promise<RadioRunResult> {
  const status = await fetchRadioCheckinStatus();
  const result: RadioRunResult = {
    checkedIn: status.checkedIn,
    alreadyCheckedIn: status.checkedIn,
    continuousDays: status.continuousDays,
    claimed: [],
    errors: [],
  };
  if (!status.checkedIn) {
    const submitted = await submitRadioCheckin();
    result.checkedIn = submitted.checkedIn;
    result.alreadyCheckedIn = submitted.alreadyCheckedIn;
    const after = await fetchRadioCheckinStatus();
    result.continuousDays = after.continuousDays;
  }
  if (options.claim === false || !result.checkedIn) return result;
  for (const reward of await fetchRadioRewards()) {
    if (!reward.claimable) continue;
    try {
      await claimRadioReward(reward);
      result.claimed.push(reward.awardName);
    } catch (err) {
      result.errors.push(err instanceof Error ? err.message : String(err));
    }
  }
  return result;
}
