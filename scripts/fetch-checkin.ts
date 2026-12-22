import fs from "node:fs";
import path from "node:path";
import { config as loadEnv } from "dotenv";
import { extractCheckinFields } from "../src/lib/checkin.js";
import {
  CHECKIN_RETRY_COOLDOWN_MS, confirmedToday, localDayKey, readCheckinMeta,
  shouldRunCheckinNow, startCheckinScheduler, type CheckinScheduler,
} from "./checkin-schedule.js";
import { fetchCheckinFromApi, hasCheckinLogin, loadCheckinFetchConfig, submitDailyCheckin, SUBMIT_URL } from "./nio-checkin.js";
import { getCheckinFile, getCheckinHistoryFile, getCheckinMetaFile, getProjectRoot } from "./paths.js";
import { syncPublicData } from "./sync-public-data.js";
import { isDirectCliInvocation } from "./cli-main.js";
import { appendFetchLog, setCheckinRunning } from "./fetch-log.js";
import { writeJsonAtomic } from "./atomic-write.js";
import { recordAuthSlot } from "./auth-slots.js";
import { buildApiRequestDetail, checkinErrorDetail, checkinSuccessDetail } from "./fetch-log-detail.js";
import { notifyInBackground } from "./notify.js";
import { recordCheckinHistory } from "./analytics-store.js";
import { activeSession } from "./nio-session.js";

let runningCheckin: Promise<void> | null = null;
export function currentCheckin() { return runningCheckin; }

export function persistCheckinFromPayload(
  raw: Record<string, unknown>,
  options?: { source?: string; runDay?: string },
): boolean {
  const extracted = extractCheckinFields(raw);
  if (!extracted) return false;
  const day = options?.runDay ?? localDayKey();
  const source = options?.source ?? "checkin_api";
  if (source === "vehicle_widget" && (runningCheckin || confirmedToday())) return false;
  const data = raw.data as Record<string, unknown> | undefined;
  const serverTime = raw.server_time ?? data?.server_time;
  const payload = {
    ...extracted, run_day: day, source,
    server_time: typeof serverTime === "number" ? serverTime : Date.now(),
    request_id: typeof raw.request_id === "string" ? raw.request_id : null,
  };
  writeJsonAtomic(getCheckinFile(), payload);
  if (source !== "vehicle_widget" || extracted.checked_in) {
    writeJsonAtomic(getCheckinMetaFile(), { ok: true, run_day: day, at: Date.now(), source, error: null });
  }
  if (source !== "vehicle_widget" || extracted.checked_in) {
    const historyFile = getCheckinHistoryFile();
    let history: Array<Record<string, unknown>> = [];
    try { history = JSON.parse(fs.readFileSync(historyFile, "utf8")) as Array<Record<string, unknown>>; } catch { /* 首次记录 */ }
    if (!Array.isArray(history)) history = [];
    history = history.filter(item => item.day !== day);
    history.push({ day, checked_in: extracted.checked_in, continuous_days: extracted.continuous_days, source, at: Date.now() });
    history.sort((a, b) => String(a.day).localeCompare(String(b.day)));
    writeJsonAtomic(historyFile, history.slice(-400));
    recordCheckinHistory({
      profile: activeSession()?.login?.profile, day, checkedIn: extracted.checked_in,
      continuousDays: extracted.continuous_days, source, at: Date.now(),
    });
  }
  syncPublicData();
  return true;
}

async function performCheckin(now: Date, submit: boolean) {
  if (confirmedToday(now)) return;
  const day = localDayKey(now);
  const prev = readCheckinMeta();
  const attempts = prev.run_day === day ? prev.attempts ?? 0 : 0;
  let pending = prev.run_day === day && Boolean(prev.pending);
  const coolingDown = pending && now.getTime() < (prev.nextRetryAt ?? 0);
  let source = "checkin_api";
  const retry = () => ({
    ok: false, run_day: day, at: now.getTime(), attempts: attempts + 1, pending, source,
    nextRetryAt: now.getTime() + CHECKIN_RETRY_COOLDOWN_MS * 2 ** Math.min(attempts, 3),
  });
  let request = null as ReturnType<typeof buildApiRequestDetail> | null;
  try {
    const config = loadCheckinFetchConfig();
    if (!config) throw new Error("请先登录蔚来账号或配置签到 Token");
    request = buildApiRequestDetail({ url: config.url, method: "GET" });
    let payload = await fetchCheckinFromApi(config);
    if (coolingDown && !payload.checked_in) throw new Error("上次提交待确认，请稍后再试");
    if (submit && payload.checked_in === false) {
      // 上次结果不明时必须先取得明确的未签到状态，避免网络中断后直接重放 POST。
      source = "checkin_submit";
      request = buildApiRequestDetail({ url: SUBMIT_URL, method: "POST", body: "event=checkin" });
      pending = true;
      writeJsonAtomic(getCheckinMetaFile(), { ...retry(), error: "签到提交待确认" });
      const result = await submitDailyCheckin(config);
      payload = extractCheckinFields(result)?.checked_in ? result : await fetchCheckinFromApi(config);
      if (!extractCheckinFields(payload)?.checked_in) throw new Error("签到已提交，服务端尚未确认");
    }
    const fields = extractCheckinFields(payload);
    if (!fields) throw new Error("未能确认签到结果");
    persistCheckinFromPayload(payload, { source, runDay: day });
    recordAuthSlot("checkin", true);
    appendFetchLog("checkin", "success", `今日${fields.checked_in ? "已" : "未"}签到 · 连续 ${fields.continuous_days} 天`,
      checkinSuccessDetail(payload, request));
    if (submit && fields.checked_in) {
      notifyInBackground("积分签到成功", `连续签到 ${fields.continuous_days} 天 · ${day}`, "checkin");
    }
  } catch (err) {
    const message = err instanceof Error ? err.message : "签到失败";
    recordAuthSlot("checkin", false, err);
    appendFetchLog("checkin", "error", message, checkinErrorDetail(message, request));
    if (submit && attempts + 1 >= 4) {
      notifyInBackground("积分签到失败", `${day} 连续失败 ${attempts + 1} 次：${message}`, "checkin");
    }
    if (!coolingDown) writeJsonAtomic(getCheckinMetaFile(), { ...retry(), error: message });
    syncPublicData();
    throw err;
  }
}

function runLocked(now: Date, submit: boolean): Promise<void> {
  if (runningCheckin) return runningCheckin;
  setCheckinRunning(true);
  runningCheckin = performCheckin(now, submit).finally(() => {
    runningCheckin = null;
    setCheckinRunning(false);
  });
  return runningCheckin;
}

export function runCheckinOnce(): Promise<void> {
  return runLocked(new Date(), false);
}

export async function runCheckinForce(submit = false): Promise<void> {
  if (!submit) return runCheckinOnce();
  if (runningCheckin) await runningCheckin;
  const now = new Date();
  if (!confirmedToday(now)) await runLocked(now, true);
}

export async function runCheckinIfDue(now = new Date()): Promise<boolean> {
  if (!shouldRunCheckinNow(now)) return false;
  const submit = process.env.NIO_CHECKIN_AUTO === "1";
  if (!hasCheckinLogin()) return false;
  try {
    await runLocked(now, submit);
    return true;
  } catch {
    return false;
  }
}

export function startDailyCheckinScheduler(onComplete?: () => void): CheckinScheduler {
  return startCheckinScheduler(async () => { await runCheckinIfDue(); }, onComplete);
}

if (isDirectCliInvocation("fetch-checkin.ts")) {
  const ROOT = path.resolve(getProjectRoot());
  loadEnv({ path: path.join(ROOT, "deploy", ".env") });
  loadEnv({ path: path.join(ROOT, ".env") });
  const task = process.argv.includes("--force") ? runCheckinForce(process.argv.includes("--submit")) : runCheckinIfDue();
  void task.catch(err => {
    console.error(err instanceof Error ? err.message : "签到失败");
    process.exitCode = 1;
  });
}
