import { t } from "../../apps/web/i18n.js";
import { localFetch } from "./local-api";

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
  awardType: string | null;
  awardId: string | null;
  recordStatus: number | null;
  link?: string;
  finishedAt?: number;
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

export interface WelfareOpenedBox {
  planId: string;
  drawingId: string | null;
  prize: string;
  prizeType: string;
  received: boolean;
  at: number;
}

export type WelfareCenterState = "todo" | "in_progress" | "claimable" | "claimed" | "expired";

export interface WelfareCenterTask {
  id: string;
  title: string;
  award: string;
  awardType: string | null;
  planId: string | null;
  state: WelfareCenterState;
  recordId: string | null;
  startAt: number | null;
  endAt: number | null;
  expiresAt: number | null;
  finished: number | null;
  total: number | null;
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

export interface WelfareCheckin {
  checkedIn: boolean;
  canCompensate: boolean;
  continuousDays: number;
  accumulateDays: number;
  credit: number;
  tip: string | null;
}

export interface WelfareExchangeCard {
  total: number;
  normal: number;
  special: number;
}

/** 福利广场主页任务及今日打卡进度（v2/square 的 task_page.task_list） */
export interface WelfareSquareTask {
  id: string;
  title: string;
  stepStatus: number | null;
  statusLabel: string;
  drawable: boolean;
  progress: { finished: number | null; total: number | null } | null;
  todayDone: boolean | null;
  link?: string;
}

export interface WelfareCalendarDay {
  day: string;
  checked: boolean;
  today: boolean;
  future: boolean;
  tips: string | null;
}

export interface WelfareAutoState {
  lastCompensateDay: string | null;
  lastAction: string | null;
  lastActionAt: number | null;
  claimedRecordIds: string[];
  failedClaims: Record<string, number>;
  openedBoxes: WelfareOpenedBox[];
  /** 开出来还没领到的奖品，和已经试了几次；连接的服务器版本较旧时没有 */
  pendingPrizes?: Record<string, { tries: number; at: number }>;
  /** 领到了还没打开的盲盒 */
  pendingBoxes?: Record<string, { title: string; at: number }>;
  /** 没有成功的事和原因，隔几小时再试 */
  problems?: Record<string, string>;
  failedOpens: Record<string, number>;
  browsedTasks: Record<string, number>;
  receivedGroupBoxes: string[];
  checkedInActivities: Record<string, string>;
}

/** 乐道 APP 的「每日乐到」：每天刮一张卡，刮了就算签到 */
export interface OnvoDaily {
  done: boolean;
  /** 这一轮连续了几天，满 cycle 天多一次机会 */
  streak: number;
  cycle: number;
  left: number;
}

/** 萤火虫「萤光计划」进行中的赛季 */
export interface FireflySeason {
  name: string;
  /** 在 APP 里开启过赛季，任务才算数 */
  joined: boolean;
  points: number;
  endsAt: number | null;
  tasks: { id: string; title: string; detail: string; points: number; finished: number; total: number; open: boolean }[];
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
  /** 没有读到时为 null */
  exchangeCard?: WelfareExchangeCard | null;
  squareTasks?: WelfareSquareTask[];
  benefitTasks?: WelfareTask[];
  auto: WelfareAutoState;
  /** 今天的刮卡，只有乐道账号有 */
  daily?: OnvoDaily | null;
  /** 进行中的赛季，只有萤火虫账号有 */
  season?: FireflySeason | null;
  /** 已结束的任务，只有乐道账号有 */
  finished?: WelfareTask[];
}

/** 还没有检查过时为 null；没有读到时报错 */
export async function fetchWelfareSnapshot(): Promise<WelfareSnapshot | null> {
  const res = await localFetch(`/api/welfare?_=${Date.now()}`);
  if (res.status === 401 || res.status === 403 || res.status === 404) return null;
  if (!res.ok) throw new Error(t`无法读取福利 (${res.status})`);
  return ((await res.json()) as { welfare?: WelfareSnapshot | null }).welfare ?? null;
}

export async function refreshWelfareSnapshot(): Promise<WelfareSnapshot | null> {
  const res = await localFetch("/api/welfare/refresh", { method: "POST" });
  const data = (await res.json().catch(() => null)) as
    | { ok?: boolean; welfare?: WelfareSnapshot; error?: string }
    | null;
  if (!res.ok || !data?.ok) throw new Error(data?.error ?? t`福利检查失败 (${res.status})`);
  return data.welfare ?? null;
}
