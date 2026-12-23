import { activeSession } from "./nio-session.js";
import { loadCheckinFetchConfig } from "./nio-checkin.js";
import { fetchWithAsciiHeaders } from "./http-headers.js";

export const WELFARE_COLLECTION_ID = "1843940587332317185";
export const WELFARE_BUSINESS_TYPE = "5";
const GATEWAY_PREFIX = "https://gateway-front-external.nio.com/moat/10086";

export type WelfareTaskStatus =
  | "not_drawn"
  | "in_progress"
  | "claimable"
  | "claimed"
  | "task_expired"
  | "award_expired"
  | "unknown";

export interface WelfareTask {
  id: string;
  title: string;
  reward: string;
  stepStatus: number;
  status: WelfareTaskStatus;
  statusLabel: string;
  claimable: boolean;
  recordId: string | null;
  expiresAt: number | null;
  progress: { finished: number | null; total: number | null } | null;
  /** award_type=lottery 表示奖励是盲盒，需要到抽奖 H5 开盒。 */
  awardType: string | null;
  /** 盲盒的抽奖计划 id（lottery_plan_id），开盒接口的 plan_id。 */
  awardId: string | null;
  /** 0 任务完成未领奖，1 已领奖（盲盒已发放）。 */
  recordStatus: number | null;
}

export interface WelfareBox {
  planId: string;
  taskId: string;
  title: string;
  reward: string;
  recordId: string | null;
  recordStatus: number | null;
  stepStatus: number;
  expiresAt: number | null;
}

export interface WelfareCheckin {
  checkedIn: boolean;
  canCompensate: boolean;
  continuousDays: number;
  accumulateDays: number;
  credit: number;
  tip: string | null;
}

export interface WelfareCalendarDay {
  day: string;
  checked: boolean;
  today: boolean;
  future: boolean;
  tips: string | null;
}

export interface WelfareOpenedBox {
  planId: string;
  drawingId: string | null;
  prize: string;
  prizeType: string;
  received: boolean;
  at: number;
}

export interface WelfareAutoState {
  lastCompensateDay: string | null;
  lastAction: string | null;
  lastActionAt: number | null;
  claimedRecordIds: string[];
  failedClaims: Record<string, number>;
  openedBoxes: WelfareOpenedBox[];
  failedOpens: Record<string, number>;
}

export interface WelfareSnapshot {
  ok: boolean;
  at: number;
  error: string | null;
  checkin: WelfareCheckin | null;
  calendar: WelfareCalendarDay[];
  tasks: WelfareTask[];
  claimable: WelfareTask[];
  boxes: WelfareBox[];
  auto: WelfareAutoState;
}

export interface WelfareResponses {
  checkinInfo?: unknown;
  taskHome?: unknown;
  inProgress?: unknown;
  completed?: unknown;
}

function record(value: unknown): Record<string, unknown> {
  return value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {};
}

function array(value: unknown): unknown[] {
  return Array.isArray(value) ? value : [];
}

function text(value: unknown): string {
  return typeof value === "string" ? value.trim() : "";
}

function number(value: unknown): number | null {
  const n = Number(value);
  return Number.isFinite(n) ? n : null;
}

function bool(value: unknown): boolean {
  return value === true || value === 1 || value === "1" || value === "true";
}

function timestamp(value: unknown): number | null {
  const n = number(value);
  if (n === null || n <= 0) return null;
  return n < 1e11 ? n * 1000 : n;
}

export function emptyWelfareAutoState(): WelfareAutoState {
  return {
    lastCompensateDay: null,
    lastAction: null,
    lastActionAt: null,
    claimedRecordIds: [],
    failedClaims: {},
    openedBoxes: [],
    failedOpens: {},
  };
}

export function normalizeWelfareAutoState(value: unknown): WelfareAutoState {
  const raw = record(value);
  const claimed = array(raw.claimedRecordIds).filter((item): item is string => typeof item === "string");
  const failed: Record<string, number> = {};
  for (const [key, val] of Object.entries(record(raw.failedClaims))) {
    const n = number(val);
    if (n !== null) failed[key] = n;
  }
  const failedOpens: Record<string, number> = {};
  for (const [key, val] of Object.entries(record(raw.failedOpens))) {
    const n = number(val);
    if (n !== null) failedOpens[key] = n;
  }
  const openedBoxes: WelfareOpenedBox[] = [];
  for (const item of array(raw.openedBoxes)) {
    const box = record(item);
    const planId = text(box.planId);
    if (!planId) continue;
    openedBoxes.push({
      planId,
      drawingId: text(box.drawingId) || null,
      prize: text(box.prize),
      prizeType: text(box.prizeType),
      received: bool(box.received),
      at: number(box.at) ?? 0,
    });
  }
  return {
    lastCompensateDay: text(raw.lastCompensateDay) || null,
    lastAction: text(raw.lastAction) || null,
    lastActionAt: number(raw.lastActionAt),
    claimedRecordIds: [...new Set(claimed)],
    failedClaims: failed,
    openedBoxes: openedBoxes.slice(-50),
    failedOpens,
  };
}

export function welfareTaskStatus(stepStatus: number): WelfareTaskStatus {
  switch (stepStatus) {
    case 0:
      return "not_drawn";
    case 1:
      return "in_progress";
    case 2:
      return "claimable";
    case 3:
      return "claimed";
    case -1:
      return "task_expired";
    case -2:
      return "award_expired";
    default:
      return "unknown";
  }
}

export function welfareStatusLabel(status: WelfareTaskStatus): string {
  switch (status) {
    case "not_drawn":
      return "待领取任务";
    case "in_progress":
      return "进行中";
    case "claimable":
      return "可领取";
    case "claimed":
      return "已领取";
    case "task_expired":
      return "任务已失效";
    case "award_expired":
      return "奖励已过期";
    default:
      return "未知状态";
  }
}

export function parseWelfareTask(raw: unknown): WelfareTask | null {
  const item = record(raw);
  const id = text(item.id ?? item.task_id ?? item.todo_id) || text(item.record_id);
  if (!id) return null;
  const stepStatus = number(item.step_status ?? item.stepStatus) ?? -99;
  const status = welfareTaskStatus(stepStatus);
  const recordIdRaw = item.record_id ?? item.recordId ?? null;
  const recordId = recordIdRaw === null || recordIdRaw === undefined || recordIdRaw === ""
    ? null
    : String(recordIdRaw);
  const progressRaw = record(item.progress);
  const finished = number(progressRaw.finished_times ?? progressRaw.finished ?? item.finished_times);
  const total = number(progressRaw.times ?? progressRaw.total ?? item.times);
  const hasProgress = finished !== null || total !== null;
  const title = text(item.name ?? item.title ?? item.task_name ?? item.award_name) || "福利任务";
  const reward = text(item.award_name ?? item.award ?? item.reward);
  return {
    id,
    title,
    reward,
    stepStatus,
    status,
    statusLabel: welfareStatusLabel(status),
    claimable: status === "claimable",
    recordId,
    expiresAt: timestamp(item.expire_time ?? item.task_expire_time ?? progressRaw.task_expire_time),
    progress: hasProgress ? { finished, total } : null,
    awardType: text(item.award_type) || null,
    awardId: text(item.award_id) || null,
    recordStatus: number(item.record_status ?? item.recordStatus),
  };
}

/** 福利奖励里的盲盒：award_id 就是抽奖计划 id。 */
export function parseWelfareBox(task: WelfareTask): WelfareBox | null {
  if (task.awardType !== "lottery" || !task.awardId) return null;
  return {
    planId: task.awardId,
    taskId: task.id,
    title: task.title,
    reward: task.reward,
    recordId: task.recordId,
    recordStatus: task.recordStatus,
    stepStatus: task.stepStatus,
    expiresAt: task.expiresAt,
  };
}

function responseItems(value: unknown): unknown[] {
  if (Array.isArray(value)) return value;
  const data = record(value).data;
  if (Array.isArray(data)) return data;
  const dataRecord = record(data);
  if (Array.isArray(dataRecord.items)) return dataRecord.items;
  if (Array.isArray(dataRecord.list)) return dataRecord.list;
  return [];
}

export function buildWelfareSnapshotFromResponses(
  input: WelfareResponses,
  now = new Date(),
): WelfareSnapshot {
  const checkinData = record(record(input.checkinInfo).data);
  const homeData = record(record(input.taskHome).data);
  const homeInfo = record(homeData.check_in_info);

  let checkin: WelfareCheckin | null = null;
  if (Object.keys(checkinData).length || Object.keys(homeInfo).length) {
    checkin = {
      checkedIn: bool(checkinData.checked_in ?? homeInfo.checked_in),
      canCompensate: bool(checkinData.can_compensate ?? homeInfo.can_compensate),
      continuousDays: number(checkinData.continuous_checkin_days ?? homeInfo.continuous_days) ?? 0,
      accumulateDays: number(homeInfo.accumulate_days ?? checkinData.accumulate_days) ?? 0,
      credit: number(homeInfo.credit ?? checkinData.credit) ?? 0,
      tip: text(checkinData.tip) || null,
    };
  }

  const calendar: WelfareCalendarDay[] = array(homeData.calender)
    .map((raw) => {
      const item = record(raw);
      const day = text(item.date_str);
      if (!day) return null;
      return {
        day,
        checked: bool(item.has_checked),
        today: bool(item.is_today),
        future: bool(item.is_future),
        tips: text(item.tips) || null,
      };
    })
    .filter((item): item is WelfareCalendarDay => Boolean(item));

  const inProgressTasks = responseItems(input.inProgress)
    .map(parseWelfareTask)
    .filter((item): item is WelfareTask => Boolean(item));
  const completedItems = responseItems(input.completed)
    .map(parseWelfareTask)
    .filter((item): item is WelfareTask => Boolean(item));

  const claimableByKey = new Map<string, WelfareTask>();
  for (const task of [...inProgressTasks, ...completedItems]) {
    if (!task.claimable || !task.recordId) continue;
    claimableByKey.set(task.recordId, task);
  }

  const boxesByPlan = new Map<string, WelfareBox>();
  for (const task of [...inProgressTasks, ...completedItems]) {
    const box = parseWelfareBox(task);
    if (box) boxesByPlan.set(box.planId, box);
  }

  return {
    ok: true,
    at: now.getTime(),
    error: null,
    checkin,
    calendar,
    tasks: inProgressTasks,
    claimable: [...claimableByKey.values()],
    boxes: [...boxesByPlan.values()],
    auto: emptyWelfareAutoState(),
  };
}

function headerConfig(): Record<string, string> {
  const config = loadCheckinFetchConfig();
  if (!config) throw new Error("请先登录蔚来账号或配置签到 Token");
  return { ...config.headers, Accept: "application/json" };
}

export function hasWelfareLogin(): boolean {
  if (activeSession()) return true;
  try {
    return Boolean(loadCheckinFetchConfig());
  } catch {
    return false;
  }
}

async function requestWelfare(
  path: string,
  method: "GET" | "POST",
  options?: { body?: string; contentType?: string },
): Promise<Record<string, unknown>> {
  const url = new URL(GATEWAY_PREFIX + path);
  if (method === "POST") {
    url.searchParams.set("app_id", "10086");
    url.searchParams.set("timestamp", String(Math.floor(Date.now() / 1000)));
  }
  const headers = headerConfig();
  if (options?.contentType) headers["Content-Type"] = options.contentType;
  const response = await fetchWithAsciiHeaders(url.toString(), {
    method,
    headers,
    body: options?.body,
    redirect: "error",
    signal: AbortSignal.timeout(15_000),
  });
  if (!response.ok) throw new Error(`福利接口 HTTP ${response.status}`);
  let raw: Record<string, unknown>;
  try {
    raw = (await response.json()) as Record<string, unknown>;
  } catch {
    throw new Error("福利接口返回不是合法 JSON");
  }
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
    throw new Error("福利接口返回格式异常");
  }
  const code = raw.result_code ?? raw.resultCode;
  if (code !== undefined && code !== null && code !== "" && code !== "success" && code !== "0000") {
    const message = raw.display_msg ?? raw.message ?? raw.debug_msg ?? raw.result_desc ?? String(code);
    throw new Error(`福利接口失败: ${message}`);
  }
  return raw;
}

export async function fetchWelfareSnapshot(now = new Date()): Promise<WelfareSnapshot> {
  const requests: Array<Promise<Record<string, unknown>>> = [
    requestWelfare("/n/c/user/checkin/info", "GET"),
    requestWelfare(`/n/c/award/task/home?collection_id=${WELFARE_COLLECTION_ID}&event=checkin`, "GET"),
    requestWelfare(`/n/a/app/bs/csd-task/in/v2/welfare/task/in_progress?business_type=${WELFARE_BUSINESS_TYPE}`, "GET"),
    requestWelfare(`/n/a/app/bs/csd-task/in/v2/completed/page?business_type=${WELFARE_BUSINESS_TYPE}`, "GET"),
  ];
  const settled = await Promise.allSettled(requests);
  const errors: string[] = [];
  const values: unknown[] = [];
  for (const result of settled) {
    if (result.status === "fulfilled") values.push(result.value);
    else {
      values.push(undefined);
      errors.push(result.reason instanceof Error ? result.reason.message : String(result.reason));
    }
  }
  if (errors.length === settled.length) throw new Error(errors[0] ?? "福利接口失败");
  const snapshot = buildWelfareSnapshotFromResponses(
    {
      checkinInfo: values[0],
      taskHome: values[1],
      inProgress: values[2],
      completed: values[3],
    },
    now,
  );
  if (errors.length > 0) snapshot.error = errors.join("；");
  return snapshot;
}

export async function compensateYesterday(): Promise<Record<string, unknown>> {
  return requestWelfare("/c/award_cn/reparation", "POST", {
    body: "",
    contentType: "application/x-www-form-urlencoded",
  });
}

export async function claimWelfareReward(recordId: string): Promise<Record<string, unknown>> {
  return requestWelfare("/n/a/app/bs/csd-task/in/v2/award/receive", "POST", {
    body: JSON.stringify({ completed_id: recordId }),
    contentType: "application/json",
  });
}
