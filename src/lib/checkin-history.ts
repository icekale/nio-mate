import { localFetch } from "./local-api";
import { shiftDay } from "./statistics";

export interface CheckinHistoryEntry {
  day: string;
  checkedIn: boolean;
  continuousDays: number;
  source: string;
  at: number;
}

export interface AnalyticsSummary {
  profile: string;
  checkinDays: number;
  checkedInDays: number;
  lastCheckinDay: string | null;
  orders: number;
  snapshots: number;
  notifications: number;
  latestSnapshotAt: number | null;
}

export interface CheckinHistoryResponse {
  ok: boolean;
  history: CheckinHistoryEntry[];
  summary?: AnalyticsSummary;
}

/** 每天是否签到；没有记录的日期不在结果里。签到当天的连续天数说明之前几天也签到了，据此补上没记到的日期 */
export function checkinDays(history: CheckinHistoryEntry[]): Map<string, boolean> {
  const days = new Map(history.map((entry) => [entry.day, entry.checkedIn]));
  const streaks = new Set<string>();
  // 从最近的记录往前看，已被更近的连续天数覆盖的不必重算
  for (const entry of [...history].reverse()) {
    if (!entry.checkedIn || streaks.has(entry.day)) continue;
    for (let back = 0; back < entry.continuousDays; back++) streaks.add(shiftDay(entry.day, -back));
  }
  for (const day of streaks) days.set(day, true);
  return days;
}

export async function fetchCheckinHistory(): Promise<CheckinHistoryEntry[]> {
  try {
    const res = await localFetch(`/api/checkin-history?_=${Date.now()}`);
    if (!res.ok) return [];
    const data = (await res.json()) as CheckinHistoryResponse;
    return Array.isArray(data.history) ? data.history : [];
  } catch {
    return [];
  }
}

export async function fetchAnalyticsSummary(): Promise<AnalyticsSummary | null> {
  try {
    const res = await localFetch(`/api/analytics?_=${Date.now()}`);
    if (!res.ok) return null;
    const data = (await res.json()) as { ok: boolean; summary?: AnalyticsSummary };
    return data.summary ?? null;
  } catch {
    return null;
  }
}
