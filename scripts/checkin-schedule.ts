import fs from "node:fs";
import { appendFetchLog, setSlotSchedule } from "./fetch-log.js";
import { getCheckinFile, getCheckinMetaFile } from "./paths.js";
import { localDayKey as dayKey } from "../src/lib/date-utils.js";

export const CHECKIN_HOUR = 9;
export const CHECKIN_RETRY_COOLDOWN_MS = 5 * 60_000;
const MAX_ATTEMPTS = 4;

interface CheckinMeta {
  ok?: boolean;
  at?: number;
  error?: string | null;
  run_day?: string;
  source?: string | null;
  attempts?: number;
  nextRetryAt?: number;
  pending?: boolean;
}

export function localDayKey(now = new Date()): string {
  return dayKey(now.getTime());
}

export function readCheckinMeta(): CheckinMeta {
  try {
    return JSON.parse(fs.readFileSync(getCheckinMetaFile(), "utf8")) ?? {};
  } catch {
    return {};
  }
}

export function confirmedToday(now = new Date()): boolean {
  const day = localDayKey(now);
  try {
    const data = JSON.parse(fs.readFileSync(getCheckinFile(), "utf8"));
    if (data?.checked_in !== true) return false;
    if (data.run_day) return data.run_day === day;
    const meta = readCheckinMeta();
    return meta.ok === true && meta.run_day === day;
  } catch {
    return false;
  }
}

export function msUntilNextCheckinWake(now = new Date()): number {
  const slot = new Date(now);
  slot.setHours(CHECKIN_HOUR, 0, 0, 0);
  const meta = readCheckinMeta();
  const today = meta.run_day === localDayKey(now);
  const queried = today && meta.ok && process.env.NIO_CHECKIN_AUTO !== "1";
  if (confirmedToday(now) || queried || (today && (meta.attempts ?? 0) >= MAX_ATTEMPTS)) {
    slot.setDate(slot.getDate() + 1);
  }
  const retryAt = today ? meta.nextRetryAt ?? 0 : 0;
  return Math.max(0, Math.max(slot.getTime(), retryAt) - now.getTime());
}

export function shouldRunCheckinNow(now = new Date()): boolean {
  return msUntilNextCheckinWake(now) === 0;
}

export interface CheckinScheduler {
  stop: () => void;
  reschedule: () => void;
}

export function startCheckinScheduler(runDue: () => Promise<void>, onComplete?: () => void): CheckinScheduler {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let stopped = false;
  let running = false;

  const tick = async () => {
    if (stopped || running) return;
    clearTimeout(timer);
    running = true;
    try {
      await runDue();
      onComplete?.();
    } catch (err) {
      appendFetchLog("checkin", "error", err instanceof Error ? err.message : "签到调度失败");
    } finally {
      running = false;
      if (!stopped) {
        // 无登录态或配置缺失时也必须有下限，避免 9 点后零间隔循环。
        const ms = msUntilNextCheckinWake() || CHECKIN_RETRY_COOLDOWN_MS;
        setSlotSchedule("checkin", {
          nextAt: Date.now() + ms, intervalSec: Math.ceil(ms / 1000),
          detail: process.env.NIO_CHECKIN_AUTO === "1" ? "每天 9:00 自动签到" : "每天 9:00 查询签到状态",
        });
        timer = setTimeout(() => void tick(), ms);
      }
    }
  };
  void tick();
  return {
    stop: () => { stopped = true; clearTimeout(timer); },
    reschedule: () => void tick(),
  };
}
