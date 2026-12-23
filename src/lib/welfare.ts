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

export async function fetchWelfareSnapshot(): Promise<WelfareSnapshot | null> {
  try {
    const res = await localFetch(`/api/welfare?_=${Date.now()}`);
    if (!res.ok) return null;
    const data = (await res.json()) as { ok: boolean; welfare?: WelfareSnapshot | null };
    return data.ok && data.welfare ? data.welfare : null;
  } catch {
    return null;
  }
}

export async function refreshWelfareSnapshot(): Promise<WelfareSnapshot | null> {
  const res = await localFetch("/api/welfare/refresh", { method: "POST" });
  const data = (await res.json().catch(() => null)) as
    | { ok?: boolean; welfare?: WelfareSnapshot; error?: string }
    | null;
  if (!res.ok || !data?.ok) throw new Error(data?.error ?? `福利检查失败 (${res.status})`);
  return data.welfare ?? null;
}
