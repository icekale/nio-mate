import { loadCheckinFetchConfig } from "./nio-checkin.js";
import { fetchWithAsciiHeaders } from "./http-headers.js";
import { activeSession } from "./nio-session.js";

/**
 * 盲盒（抽奖）接口属于活动 H5「community_app_h5」的网关应用 2001244，
 * 与福利中心（10086）不是同一个应用：plan_id 来自福利任务的 award_id（award_type=lottery）。
 * 开盒接口必须带同盾设备指纹头 Black-Box，取值方式见 mystery-box-blackbox.ts。
 */
export const MYSTERY_BOX_GATEWAY = "https://gateway-front-external.nio.com/moat/2001244";
export const MYSTERY_BOX_PLAN_PATH = "/n/a/app/interact/lottery/plan_info";
export const MYSTERY_BOX_OPEN_PATH = "/n/a/app/interact/mystery_box/open";
export const MYSTERY_BOX_RECEIVE_PATH = "/n/a/app/interact/mystery_box/receive";

/** H5 的 channel_source 取值：getChannelSource() 按 UA 返回 iOS / Android / HarmonyOS / WeChat。 */
export type MysteryBoxChannel = "Android" | "iOS";

/** plan_info.status：0 未开始，1 进行中，2 已结束（H5 只在「进行中」时允许开盒）。 */
export const MYSTERY_BOX_STATUS_ACTIVE = 1;

/** 实物类奖品需要填写寄件地址，H5 不会自动领取。 */
const MANUAL_PRIZE_TYPES = new Set(["mall", "car_mall"]);

export interface MysteryBoxPlan {
  id: string;
  name: string;
  templateType: string;
  status: number;
  remainTimes: number;
  startAt: number | null;
  endAt: number | null;
  campaignCode: string | null;
}

export interface MysteryBoxPrize {
  drawingId: string | null;
  prizeId: string | null;
  showName: string;
  prizeType: string;
  issueStatus: number | null;
  imageUrl: string | null;
}

export type MysteryBoxOpenOutcome =
  | { ok: true; prize: MysteryBoxPrize | null; raw: Record<string, unknown> }
  | { ok: false; code: string; message: string; terminal: boolean; raw: Record<string, unknown> };

export interface MysteryBoxReceiveOutcome {
  ok: boolean;
  code: string;
  message: string | null;
  issueStatus: number | null;
}

export interface MysteryBoxOpenInput {
  planId: string;
  blackbox: string;
  channelSource: MysteryBoxChannel;
  appver?: string;
  deviceId?: string;
}

export interface MysteryBoxOpened {
  prize: MysteryBoxPrize | null;
  received: boolean;
  receiveError: string | null;
}

export type MysteryBoxStop = "done" | "not_active" | "no_times" | "terminal" | "error" | "limit";

export interface MysteryBoxOpenSummary {
  plan: MysteryBoxPlan | null;
  opened: MysteryBoxOpened[];
  attempts: number;
  stopped: MysteryBoxStop;
  error: string | null;
}

export interface MysteryBoxOpenOptions {
  /** 每个盲盒都重新取一次 Black-Box，避免指纹过期或被判定为重复使用。 */
  blackbox: (context: { planId: string; attempt: number }) => Promise<string>;
  channelSource?: MysteryBoxChannel;
  appver?: string;
  deviceId?: string;
  maxOpens?: number;
  pauseMs?: (attempt: number) => number;
}

const DEFAULT_MAX_OPENS = 10;
const TERMINAL_CODES = new Set([
  "task_finished",
  "exceed_times",
  "not_start",
  "task_not_start",
  "auth_failed",
  "invalid_param",
  "activity_not_exist",
]);

function record(value: unknown): Record<string, unknown> {
  return value && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : {};
}

function text(value: unknown): string {
  return typeof value === "string" ? value.trim() : typeof value === "number" ? String(value) : "";
}

function number(value: unknown): number | null {
  const n = Number(value);
  return Number.isFinite(n) ? n : null;
}

function seconds(value: unknown): number | null {
  const n = number(value);
  return n === null || n <= 0 ? null : n * 1000;
}

function resultCode(raw: Record<string, unknown>): string {
  return text(raw.result_code ?? raw.resultCode).toLowerCase();
}

function resultMessage(raw: Record<string, unknown>, fallback: string): string {
  return text(raw.display_msg ?? raw.message ?? raw.debug_msg ?? raw.result_desc) || fallback;
}

export function parseMysteryBoxPlan(raw: unknown): MysteryBoxPlan | null {
  const item = record(raw);
  const id = text(item.id ?? item.lottery_plan_id ?? item.plan_id);
  if (!id) return null;
  return {
    id,
    name: text(item.name) || "盲盒活动",
    templateType: text(item.template_type),
    status: number(item.status) ?? -1,
    remainTimes: Math.max(0, Math.trunc(number(item.remain_times) ?? 0)),
    startAt: seconds(item.start_time),
    endAt: seconds(item.end_time),
    campaignCode: text(item.campaign_code) || null,
  };
}

export function parseMysteryBoxPrize(raw: unknown): MysteryBoxPrize | null {
  const item = record(raw);
  if (!Object.keys(item).length) return null;
  return {
    drawingId: text(item.drawing_id ?? item.mystery_box_id ?? item.id) || null,
    prizeId: text(item.prize_id) || null,
    showName: text(item.show_name ?? item.name ?? item.prize_name),
    prizeType: text(item.prize_type),
    issueStatus: number(item.issue_status),
    imageUrl: text(item.image_url) || null,
  };
}

/** 卡券、积分等虚拟奖品由 receive 接口直接发放；实物奖品留给 App 内填写地址。 */
export function needsPrizeReceive(prize: MysteryBoxPrize): boolean {
  return Boolean(prize.prizeId) && !MANUAL_PRIZE_TYPES.has(prize.prizeType);
}

function authHeaders(): Record<string, string> {
  const config = loadCheckinFetchConfig();
  if (!config) throw new Error("请先登录蔚来账号或配置签到 Token");
  return { ...config.headers, Accept: "application/json" };
}

/** H5 页面用 Cookie nio-token-c 识别登录态，生成指纹时带上可避免页面跳转登录。 */
export function currentAccessToken(): string | null {
  const session = activeSession();
  if (session?.login?.token) return session.login.token;
  try {
    const headers = loadCheckinFetchConfig()?.headers ?? {};
    const auth = headers.Authorization ?? headers.authorization;
    return auth ? auth.replace(/^Bearer\s+/i, "").trim() || null : null;
  } catch {
    return null;
  }
}

async function request(
  path: string,
  method: "GET" | "POST",
  options?: { body?: string; headers?: Record<string, string> },
): Promise<Record<string, unknown>> {
  const headers = { ...authHeaders(), ...(options?.headers ?? {}) };
  if (options?.body) headers["Content-Type"] = "application/json";
  const response = await fetchWithAsciiHeaders(MYSTERY_BOX_GATEWAY + path, {
    method,
    headers,
    body: options?.body,
    redirect: "error",
    signal: AbortSignal.timeout(15_000),
  });
  if (!response.ok) throw new Error(`盲盒接口 HTTP ${response.status}`);
  let raw: unknown;
  try {
    raw = await response.json();
  } catch {
    throw new Error("盲盒接口返回不是合法 JSON");
  }
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) throw new Error("盲盒接口返回格式异常");
  return raw as Record<string, unknown>;
}

export async function fetchMysteryBoxPlan(planId: string): Promise<MysteryBoxPlan | null> {
  const query = `lottery_plan_id=${encodeURIComponent(planId)}&is_major_event=false`;
  const raw = await request(`${MYSTERY_BOX_PLAN_PATH}?${query}`, "GET");
  if (resultCode(raw) !== "success") return null;
  return parseMysteryBoxPlan(raw.data);
}

export async function openMysteryBox(input: MysteryBoxOpenInput): Promise<MysteryBoxOpenOutcome> {
  const body: Record<string, string> = { plan_id: input.planId, channel_source: input.channelSource };
  if (input.appver) body.appver = input.appver;
  if (input.deviceId) body.device_id = input.deviceId;
  const raw = await request(MYSTERY_BOX_OPEN_PATH, "POST", {
    body: JSON.stringify(body),
    headers: { "Black-Box": input.blackbox },
  });
  const code = resultCode(raw);
  if (code === "success") return { ok: true, prize: parseMysteryBoxPrize(raw.data), raw };
  const message = resultMessage(raw, code || "开盒失败");
  const terminal = TERMINAL_CODES.has(code) || /已结束|未开始|不存在|登录|次数/.test(message);
  return { ok: false, code, message, terminal, raw };
}

export async function receiveMysteryBoxPrize(drawingId: string): Promise<MysteryBoxReceiveOutcome> {
  const raw = await request(MYSTERY_BOX_RECEIVE_PATH, "POST", {
    body: JSON.stringify({ mystery_box_id: drawingId }),
  });
  const code = resultCode(raw);
  return {
    ok: code === "success",
    code,
    message: code === "success" ? null : resultMessage(raw, code || "领取失败"),
    issueStatus: number(record(raw.data).issue_status),
  };
}

function defaultPause(attempt: number): number {
  return 1200 + (attempt % 4) * 400 + Math.floor(Math.random() * 600);
}

/**
 * 把一个 plan 下剩余的盲盒全部开完：每次开盒前重新生成 Black-Box，
 * 虚拟奖品顺带调用 receive 发放；遇到风控类错误换新指纹重试一次。
 */
export async function openMysteryBoxPlan(
  planId: string,
  options: MysteryBoxOpenOptions,
): Promise<MysteryBoxOpenSummary> {
  const summary: MysteryBoxOpenSummary = { plan: null, opened: [], attempts: 0, stopped: "error", error: null };
  const plan = await fetchMysteryBoxPlan(planId);
  summary.plan = plan;
  if (!plan) {
    summary.stopped = "terminal";
    summary.error = "活动不存在";
    return summary;
  }
  if (plan.status !== MYSTERY_BOX_STATUS_ACTIVE) {
    summary.stopped = "not_active";
    return summary;
  }
  if (plan.remainTimes <= 0) {
    summary.stopped = "no_times";
    return summary;
  }

  const maxOpens = Math.max(1, options.maxOpens ?? DEFAULT_MAX_OPENS);
  const pause = options.pauseMs ?? defaultPause;
  let remaining = Math.min(plan.remainTimes, maxOpens);
  let failures = 0;

  while (remaining > 0) {
    summary.attempts += 1;
    const blackbox = (await options.blackbox({ planId, attempt: summary.attempts })).trim();
    if (!blackbox) throw new Error("未能生成同盾 Black-Box");
    const outcome = await openMysteryBox({
      planId,
      blackbox,
      channelSource: options.channelSource ?? "Android",
      appver: options.appver,
      deviceId: options.deviceId,
    });

    if (outcome.ok) {
      failures = 0;
      summary.error = null;
      remaining -= 1;
      const entry: MysteryBoxOpened = { prize: outcome.prize, received: false, receiveError: null };
      if (outcome.prize && needsPrizeReceive(outcome.prize) && outcome.prize.drawingId) {
        const received = await receiveMysteryBoxPrize(outcome.prize.drawingId);
        entry.received = received.ok;
        entry.receiveError = received.ok ? null : received.message;
      }
      summary.opened.push(entry);
      summary.stopped = remaining > 0 ? "limit" : "done";
      if (remaining > 0) await new Promise((resolve) => setTimeout(resolve, pause(summary.attempts)));
      continue;
    }

    summary.error = outcome.message;
    if (outcome.terminal) {
      summary.stopped = "terminal";
      break;
    }
    failures += 1;
    if (failures >= 2) {
      summary.stopped = "error";
      break;
    }
    // 换新指纹重试前多等一会；显式传入 pauseMs 时完全按调用方的节奏来。
    await new Promise((resolve) => setTimeout(resolve, options.pauseMs ? pause(summary.attempts) : pause(summary.attempts) + 1500));
  }

  if (remaining > 0 && summary.stopped === "done") summary.stopped = "limit";
  return summary;
}
