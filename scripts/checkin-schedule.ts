import fs from "node:fs";
import { appendFetchLog, setSlotSchedule } from "./fetch-log.js";
import { getCheckinFile, getCheckinMetaFile } from "./paths.js";
import { localDayKey as dayKey } from "../src/lib/date-utils.js";

export const CHECKIN_HOUR = 9;
export const CHECKIN_RANDOM_START_HOUR = 9;
export const CHECKIN_RANDOM_END_HOUR = 22;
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

/** 每天固定 09:00，或开启 NIO_CHECKIN_RANDOM 后在 09:00–22:00 内按日期取一个稳定随机时刻。 */
export function randomCheckinEnabled(): boolean {
  return process.env.NIO_CHECKIN_RANDOM === "1";
}

function daySeed(day: string): number {
  let hash = 2166136261;
  for (let index = 0; index < day.length; index++) {
    hash ^= day.charCodeAt(index);
    hash = Math.imul(hash, 16777619);
  }
  return hash >>> 0;
}

export function checkinSlotFor(day: Date): Date {
  const slot = new Date(day);
  if (!randomCheckinEnabled()) {
    slot.setHours(CHECKIN_HOUR, 0, 0, 0);
    return slot;
  }
  const span = (CHECKIN_RANDOM_END_HOUR - CHECKIN_RANDOM_START_HOUR) * 60;
  const seed = daySeed(localDayKey(day));
  slot.setHours(CHECKIN_RANDOM_START_HOUR, seed % span, Math.floor(seed / span) % 60, 0);
  return slot;
}

export function nextCheckinSlot(now = new Date()): Date {
  const meta = readCheckinMeta();
  const today = meta.run_day === localDayKey(now);
  const queried = today && meta.ok && process.env.NIO_CHECKIN_AUTO !== "1";
  const done = confirmedToday(now) || queried || (today && (meta.attempts ?? 0) >= MAX_ATTEMPTS);
  const slot = checkinSlotFor(now);
  if (done) slot.setDate(slot.getDate() + 1);
  // 跨天后的日期不同，随机时刻也要按目标日期重新计算。
  return done ? checkinSlotFor(slot) : slot;
}

export function msUntilNextCheckinWake(now = new Date()): number {
  const meta = readCheckinMeta();
  const today = meta.run_day === localDayKey(now);
  const slot = nextCheckinSlot(now);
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
        const random = randomCheckinEnabled();
        const auto = process.env.NIO_CHECKIN_AUTO === "1";
        const slot = nextCheckinSlot();
        const clock = `${String(slot.getHours()).padStart(2, "0")}:${String(slot.getMinutes()).padStart(2, "0")}`;
        const dayLabel = localDayKey(slot) === localDayKey() ? "今日" : "明日";
        setSlotSchedule("checkin", {
          nextAt: Date.now() + ms, intervalSec: Math.ceil(ms / 1000),
          detail: random
            ? `每天 09:00–22:00 随机时间${auto ? "自动签到" : "查询签到状态"}（${dayLabel} ${clock}）`
            : `每天 9:00 ${auto ? "自动签到" : "查询签到状态"}`,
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
