import { localFetch } from "./local-api";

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
