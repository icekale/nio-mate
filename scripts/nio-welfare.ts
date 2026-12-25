import { activeSession } from "./nio-session.js";
import { loadCheckinFetchConfig } from "./nio-checkin.js";
import { fetchWithAsciiHeaders } from "./http-headers.js";

export const WELFARE_COLLECTION_ID = "1843940587332317185";
export const WELFARE_BUSINESS_TYPE = "5";
/** 任务中心的资源位：5 是福利中心任务中心，社群任务用社群数字 id。 */
export const WELFARE_CENTER_RESOURCE_ID = "5";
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

export type WelfareCenterState = "todo" | "in_progress" | "claimable" | "claimed" | "expired";

/** 任务中心 / 社群任务列表里的一条任务。 */
export interface WelfareCenterTask {
  id: string;
  title: string;
  award: string;
  awardType: string | null;
  /** award_type=lottery 时就是抽奖计划 id。 */
  planId: string | null;
  state: WelfareCenterState;
  /** finished_task.id：达成后的领奖记录 id。 */
  recordId: string | null;
  startAt: number | null;
  endAt: number | null;
  expiresAt: number | null;
  finished: number | null;
  total: number | null;
  /** 任务入口链接；浏览类任务指向内容页。 */
  link: string | null;
  source: string;
}

export interface WelfareMedal {
  id: string;
  name: string;
  awardName: string;
  threshold: number | null;
  remainDays: number | null;
}

export interface WelfareCommunity {
  id: string;
  communityId: string;
  name: string;
}

export interface WelfareCenter {
  credit: number | null;
  medals: WelfareMedal[];
  tasks: WelfareCenterTask[];
  communities: WelfareCommunity[];
}

export interface WelfareCenterItem {
  raw: unknown;
  source: string;
}

export interface WelfareAutoState {
  lastCompensateDay: string | null;
  lastAction: string | null;
  lastActionAt: number | null;
  claimedRecordIds: string[];
  failedClaims: Record<string, number>;
  openedBoxes: WelfareOpenedBox[];
  failedOpens: Record<string, number>;
  /** 浏览任务 id → 已上报次数，最多两次。 */
  browsedTasks: Record<string, number>;
  /** 已领取过的群盲盒实例 id。 */
  receivedGroupBoxes: string[];
  /** 活动场次 id → 已签到日期。 */
  checkedInActivities: Record<string, string>;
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
  center: WelfareCenter;
  auto: WelfareAutoState;
}

export interface WelfareResponses {
  checkinInfo?: unknown;
  taskHome?: unknown;
  inProgress?: unknown;
  completed?: unknown;
  rewardConfig?: unknown;
  centerTasks?: WelfareCenterItem[];
  communities?: unknown;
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

/** 社群数字 id 等数值字段也要能当 id 用。 */
function scalarText(value: unknown): string {
  return typeof value === "number" && Number.isFinite(value) ? String(value) : text(value);
}

function number(value: unknown): number | null {
  const n = Number(value);
  return Number.isFinite(n) ? n : null;
}

/** 持久化后的 null 不能被当成 0。 */
function nullableNumber(value: unknown): number | null {
  return value === null || value === undefined || value === "" ? null : number(value);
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
    browsedTasks: {},
    receivedGroupBoxes: [],
    checkedInActivities: {},
  };
}

export function emptyWelfareCenter(): WelfareCenter {
  return { credit: null, medals: [], tasks: [], communities: [] };
}

export function normalizeWelfareCenter(value: unknown): WelfareCenter {
  const raw = record(value);
  return {
    credit: nullableNumber(raw.credit),
    medals: array(raw.medals)
      .map((item) => record(item))
      .filter((item) => text(item.id))
      .map((item) => ({
        id: text(item.id),
        name: text(item.name),
        awardName: text(item.awardName),
        threshold: nullableNumber(item.threshold),
        remainDays: nullableNumber(item.remainDays),
      })),
    tasks: array(raw.tasks)
      .map((item) => record(item))
      .filter((item) => text(item.id))
      .map((item) => ({
        id: text(item.id),
        title: text(item.title),
        award: text(item.award),
        awardType: text(item.awardType) || null,
        planId: text(item.planId) || null,
        state: (["todo", "in_progress", "claimable", "claimed", "expired"].includes(text(item.state))
          ? text(item.state)
          : "todo") as WelfareCenterState,
        recordId: text(item.recordId) || null,
        startAt: nullableNumber(item.startAt),
        endAt: nullableNumber(item.endAt),
        expiresAt: nullableNumber(item.expiresAt),
        finished: nullableNumber(item.finished),
        total: nullableNumber(item.total),
        link: text(item.link) || null,
        source: text(item.source) || "福利中心",
      })),
    communities: array(raw.communities)
      .map((item) => record(item))
      .filter((item) => text(item.id))
      .map((item) => ({ id: text(item.id), communityId: text(item.communityId), name: text(item.name) })),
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
  const browsedTasks: Record<string, number> = {};
  for (const [key, val] of Object.entries(record(raw.browsedTasks))) {
    const n = number(val);
    if (n !== null && n > 0) browsedTasks[key] = Math.trunc(n);
  }
  const checkedInActivities: Record<string, string> = {};
  for (const [key, val] of Object.entries(record(raw.checkedInActivities))) {
    const day = text(val);
    if (day) checkedInActivities[key] = day;
  }
  return {
    lastCompensateDay: text(raw.lastCompensateDay) || null,
    lastAction: text(raw.lastAction) || null,
    lastActionAt: number(raw.lastActionAt),
    claimedRecordIds: [...new Set(claimed)],
    failedClaims: failed,
    openedBoxes: openedBoxes.slice(-50),
    failedOpens,
    browsedTasks,
    receivedGroupBoxes: [...new Set(array(raw.receivedGroupBoxes).filter((item): item is string => typeof item === "string"))],
    checkedInActivities,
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

export function parseWelfareMedal(raw: unknown): WelfareMedal | null {
  const item = record(raw);
  const id = text(item.id);
  if (!id) return null;
  return {
    id,
    name: text(item.name) || "勋章任务",
    awardName: text(item.award_name),
    threshold: number(item.threshold ?? item.times),
    remainDays: number(item.remain_days),
  };
}

export function parseWelfareCommunities(raw: unknown): WelfareCommunity[] {
  const data = record(record(raw).data);
  return array(data.communities)
    .map((item) => record(item))
    .filter((item) => scalarText(item.id) || text(item.community_id))
    .map((item) => ({
      id: scalarText(item.id),
      communityId: text(item.community_id),
      name: text(item.name) || "社群",
    }));
}

/**
 * 任务中心 / 社群任务的状态：finished_task.status 0 是达成未领奖、1 是已领奖；
 * 没有 finished_task 时按进度和结束时间区分未开始、进行中、已结束。
 */
export function parseCenterTask(raw: unknown, now = Date.now(), source = "福利中心"): WelfareCenterTask | null {
  const item = record(raw);
  const id = text(item.id ?? item.task_id);
  if (!id) return null;
  const finishedTask = record(item.finished_task);
  const recordId = text(finishedTask.id) || null;
  const expiresAt = timestamp(finishedTask.expire_time);
  const endAt = timestamp(item.end_time);
  const status = number(finishedTask.status);
  const finished = number(item.finished_times);
  const total = number(item.times);
  let state: WelfareCenterState;
  if (recordId) {
    if (status !== 0) state = "claimed";
    else state = expiresAt !== null && expiresAt <= now ? "expired" : "claimable";
  } else if (endAt !== null && endAt <= now) {
    state = "expired";
  } else if (finished !== null && finished > 0) {
    state = "in_progress";
  } else {
    state = "todo";
  }
  return {
    id,
    title: text(item.name) || "任务",
    award: text(item.award_name),
    awardType: text(item.award_type) || null,
    planId: text(item.award_id) || null,
    state,
    recordId,
    startAt: timestamp(item.start_time),
    endAt,
    expiresAt,
    finished,
    total,
    link: text(item.link) || null,
    source,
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

/** 过期记录不再算作待领，也不再列为可开盲盒。 */
export function isNotExpired(task: { expiresAt: number | null }, now: number): boolean {
  return task.expiresAt === null || task.expiresAt > now;
}

/**
 * 领取后蔚来仍回 step_status=2，只把 record_status 置 1，所以待领还要看领取状态。
 * 盲盒不能这样判断：领完奖之后盲盒本身还要单独开，record_status=1 时仍应保留。
 */
export function isUnclaimed(task: { recordStatus: number | null }): boolean {
  return task.recordStatus !== 1;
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
    if (!isUnclaimed(task) || !isNotExpired(task, now.getTime())) continue;
    claimableByKey.set(task.recordId, task);
  }

  const boxesByPlan = new Map<string, WelfareBox>();
  for (const task of [...inProgressTasks, ...completedItems]) {
    const box = parseWelfareBox(task);
    if (!box || !isNotExpired(box, now.getTime())) continue;
    boxesByPlan.set(box.planId, box);
  }

  const rewardData = record(record(input.rewardConfig).data);
  const center: WelfareCenter = {
    credit: number(rewardData.credit),
    medals: array(homeData.medal_task)
      .map(parseWelfareMedal)
      .filter((item): item is WelfareMedal => Boolean(item)),
    tasks: (input.centerTasks ?? [])
      .map(({ raw, source }) => parseCenterTask(raw, now.getTime(), source))
      .filter((item): item is WelfareCenterTask => Boolean(item)),
    communities: parseWelfareCommunities(input.communities),
  };

  return {
    ok: true,
    at: now.getTime(),
    error: null,
    checkin,
    calendar,
    tasks: inProgressTasks,
    claimable: [...claimableByKey.values()],
    boxes: [...boxesByPlan.values()],
    center,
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
  options?: { body?: string; contentType?: string; gatewayParams?: boolean },
): Promise<Record<string, unknown>> {
  const url = new URL(GATEWAY_PREFIX + path);
  if (method === "POST" && options?.gatewayParams !== false) {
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

async function settle<T>(work: Promise<T>): Promise<{ value?: T; error?: string }> {
  try {
    return { value: await work };
  } catch (err) {
    return { error: err instanceof Error ? err.message : String(err) };
  }
}

/** 任务中心分页：page_no 从 1 开始，每页 10 条。 */
async function fetchTaskCenterItems(resourceId: string, maxPages = 6): Promise<unknown[]> {
  const items: unknown[] = [];
  for (let page = 1; page <= maxPages; page++) {
    const raw = await requestWelfare(
      `/n/a/app/bs/csd-task/in/v2/page?resource_id=${encodeURIComponent(resourceId)}&page_no=${page}`,
      "GET",
    );
    const data = record(raw.data);
    const pageItems = array(data.items);
    items.push(...pageItems);
    if (!bool(data.has_more) || pageItems.length === 0) break;
  }
  return items;
}

export async function fetchWelfareSnapshot(now = new Date()): Promise<WelfareSnapshot> {
  const core: Array<Promise<Record<string, unknown>>> = [
    requestWelfare("/n/c/user/checkin/info", "GET"),
    requestWelfare(`/n/c/award/task/home?collection_id=${WELFARE_COLLECTION_ID}&event=checkin`, "GET"),
    requestWelfare(`/n/a/app/bs/csd-task/in/v2/welfare/task/in_progress?business_type=${WELFARE_BUSINESS_TYPE}`, "GET"),
    requestWelfare(`/n/a/app/bs/csd-task/in/v2/completed/page?business_type=${WELFARE_BUSINESS_TYPE}`, "GET"),
  ];
  const settled = await Promise.allSettled(core);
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

  // 任务中心、积分余额和社群任务只读；任何一项失败都不影响签到与福利记录。
  const rewardConfig = await settle(requestWelfare("/n/a/csd/reward/config", "GET"));
  const centerItems = await settle(fetchTaskCenterItems(WELFARE_CENTER_RESOURCE_ID));
  const joined = await settle(requestWelfare("/n/a/csd_community/h5/community/joined", "GET"));
  const communities = parseWelfareCommunities(joined.value);
  const centerTasks: WelfareCenterItem[] = (centerItems.value ?? []).map((raw) => ({ raw, source: "福利中心" }));
  for (const community of communities) {
    const items = await settle(fetchTaskCenterItems(community.id, 2));
    if (items.error) errors.push(`${community.name}：${items.error}`);
    for (const raw of items.value ?? []) centerTasks.push({ raw, source: community.name });
  }
  if (rewardConfig.error) errors.push(`积分：${rewardConfig.error}`);
  if (centerItems.error) errors.push(`任务中心：${centerItems.error}`);
  if (joined.error) errors.push(`社群：${joined.error}`);

  const snapshot = buildWelfareSnapshotFromResponses(
    {
      checkinInfo: values[0],
      taskHome: values[1],
      inProgress: values[2],
      completed: values[3],
      rewardConfig: rewardConfig.value,
      centerTasks,
      communities: joined.value,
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

export interface BrowseTarget {
  contentId: string;
  subType: string;
  ruleName: string | null;
  scene: "browse_content" | "browse_video";
}

export interface BrowseRule {
  durationMs: number;
  readComplete: boolean;
}

export interface BrowseOutcome {
  reported: boolean;
  achieved: boolean;
  waitedMs: number;
  error: string | null;
}

const BROWSE_DEFAULT_WAIT_MS = 15_000;
const BROWSE_MAX_WAIT_MS = 120_000;

/** 浏览类任务的链接形如 .../content?id=<content_id>&type=article&ruleName=<规则名>。 */
export function parseBrowseTarget(link: unknown): BrowseTarget | null {
  if (typeof link !== "string" || !link.trim()) return null;
  let url: URL;
  try {
    url = new URL(link);
  } catch {
    return null;
  }
  if (url.protocol !== "https:" || !/(^|\.)nio\.com$/i.test(url.hostname) || !/\/content$/.test(url.pathname)) return null;
  const contentId = url.searchParams.get("id")?.trim();
  if (!contentId) return null;
  const subType = url.searchParams.get("type")?.trim() || "article";
  return {
    contentId,
    subType,
    ruleName: url.searchParams.get("ruleName")?.trim() || null,
    scene: subType === "video" ? "browse_video" : "browse_content",
  };
}

/** 浏览完成的上报规则在客户端执行：停留时长 + 是否滚到结尾。 */
export async function fetchBrowseRule(ruleName: string): Promise<BrowseRule | null> {
  const raw = await requestWelfare(`/n/c/csd-config/config?key=${encodeURIComponent(ruleName)}&biz_code=nio-h5-cn`, "GET");
  if (typeof raw.data !== "string") return null;
  try {
    const rule = record(JSON.parse(raw.data));
    return { durationMs: Math.max(0, number(rule.duration) ?? 0), readComplete: bool(rule.isReadComplate) };
  } catch {
    return null;
  }
}

export async function drawWelfareTask(taskId: string): Promise<void> {
  await requestWelfare("/n/a/app/bs/csd-task/in/v2/task/draw", "POST", {
    body: JSON.stringify({ task_id: taskId }),
    contentType: "application/json",
    gatewayParams: false,
  });
}

/** 与活动 H5 的 welfareTaskRequest 上报一致：文章 browse_content，视频 browse_video。 */
export async function reportWelfareEvent(scene: string, bizData: Record<string, unknown>): Promise<void> {
  await requestWelfare("/n/c/app/event/sync", "POST", {
    body: JSON.stringify({ scene_code: scene, time: Date.now(), biz_data: bizData }),
    contentType: "application/json",
    gatewayParams: false,
  });
}

export async function fetchWelfareTaskDetail(taskId: string, now: number = Date.now()): Promise<{ task: WelfareCenterTask | null; drawn: boolean }> {
  const raw = await requestWelfare(`/n/a/app/bs/csd-task/in/v2/detail?task_id=${encodeURIComponent(taskId)}`, "GET");
  const data = record(raw.data);
  // task_record_list 是该用户在这条任务上的状态：step_status 0 才是未领取任务。
  const drawn = array(data.task_record_list).some((item) => {
    const entry = record(item);
    return (number(entry.step_status) ?? 0) >= 1 || Boolean(text(entry.record_id));
  });
  return { task: parseCenterTask(data, now), drawn };
}

/**
 * 完成一个浏览类任务：未领取先领取任务，按规则等待，再上报浏览事件，最后确认是否达成。
 * 奖励领取仍由自动领奖开关负责。
 */
export async function browseWelfareTask(
  task: Pick<WelfareCenterTask, "id" | "link" | "state">,
  options: { sleep?: (ms: number) => Promise<void>; now?: number } = {},
): Promise<BrowseOutcome> {
  const sleep = options.sleep ?? ((ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms)));
  const now = options.now ?? Date.now();
  const target = parseBrowseTarget(task.link);
  if (!target) return { reported: false, achieved: false, waitedMs: 0, error: "不是浏览类任务" };
  const before = await fetchWelfareTaskDetail(task.id, now);
  if (!before.drawn) {
    try {
      await drawWelfareTask(task.id);
    } catch (err) {
      // 已经领取过任务时接口返回参数错误，继续上报即可。
      if (!/参数|invalid_param/.test(err instanceof Error ? err.message : String(err))) throw err;
    }
  }
  const rule = target.ruleName ? await fetchBrowseRule(target.ruleName).catch(() => null) : null;
  const waitedMs = Math.min(BROWSE_MAX_WAIT_MS, rule && rule.durationMs > 0 ? rule.durationMs : BROWSE_DEFAULT_WAIT_MS);
  await sleep(waitedMs);
  const bizData = target.scene === "browse_video"
    ? { content_id: target.contentId, source: "welfare" }
    : { content_id: target.contentId, base_type: "pgc", sub_type: target.subType, source: "" };
  await reportWelfareEvent(target.scene, bizData);
  for (let attempt = 0; attempt < 3; attempt++) {
    const state = (await fetchWelfareTaskDetail(task.id, now)).task;
    if (state?.state === "claimable" || state?.state === "claimed") {
      return { reported: true, achieved: true, waitedMs, error: null };
    }
    if (attempt < 2) await sleep(3000);
  }
  return { reported: true, achieved: false, waitedMs, error: null };
}
