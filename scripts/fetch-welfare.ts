import fs from "node:fs";
import { writeJsonAtomic } from "./atomic-write.js";
import { localDayKey } from "./checkin-schedule.js";
import {
  appendFetchLog,
  setSlotSchedule,
  setWelfareRunning,
} from "./fetch-log.js";
import { notifyInBackground } from "./notify.js";
import { getWelfareFile } from "./paths.js";
import {
  claimWelfareReward,
  compensateYesterday,
  emptyWelfareAutoState,
  fetchWelfareSnapshot,
  hasWelfareLogin,
  normalizeWelfareAutoState,
  type WelfareAutoState,
  type WelfareSnapshot,
} from "./nio-welfare.js";
import { syncPublicData } from "./sync-public-data.js";

export const WELFARE_INTERVAL_MS = 30 * 60_000;
const CLAIM_RETRY_COOLDOWN_MS = 6 * 3600_000;

let runningWelfare: Promise<WelfareSnapshot> | null = null;

export function currentWelfare() {
  return runningWelfare;
}

export function readWelfareSnapshot(): WelfareSnapshot | null {
  try {
    const parsed = JSON.parse(fs.readFileSync(getWelfareFile(), "utf8")) as unknown;
    const raw = parsed && typeof parsed === "object" && "snapshot" in parsed
      ? (parsed as { snapshot?: unknown }).snapshot
      : parsed;
    if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
    const snap = raw as Partial<WelfareSnapshot>;
    if (typeof snap.ok !== "boolean") return null;
    return {
      ok: snap.ok,
      at: typeof snap.at === "number" ? snap.at : 0,
      error: typeof snap.error === "string" ? snap.error : null,
      checkin: snap.checkin ?? null,
      calendar: Array.isArray(snap.calendar) ? snap.calendar : [],
      tasks: Array.isArray(snap.tasks) ? snap.tasks : [],
      claimable: Array.isArray(snap.claimable) ? snap.claimable : [],
      auto: normalizeWelfareAutoState(snap.auto),
    };
  } catch {
    return null;
  }
}

function writeWelfareSnapshot(snapshot: WelfareSnapshot): void {
  writeJsonAtomic(getWelfareFile(), { snapshot });
}

function autoFlags(): string[] {
  const flags: string[] = [];
  if (process.env.NIO_WELFARE_AUTO_COMPENSATE === "1") flags.push("自动补签");
  if (process.env.NIO_WELFARE_AUTO_CLAIM === "1") flags.push("自动领奖");
  return flags;
}

export function welfareScheduleDetail(): string {
  const minutes = Math.round(WELFARE_INTERVAL_MS / 60_000);
  const flags = autoFlags();
  return `每 ${minutes} 分钟检查签到与福利任务${flags.length ? ` · ${flags.join(" / ")}` : ""}`;
}

function errorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

export function runWelfareOnce(options: { now?: Date } = {}): Promise<WelfareSnapshot> {
  if (runningWelfare) return runningWelfare;
  const now = options.now ?? new Date();
  const job = performWelfare(now).finally(() => {
    runningWelfare = null;
    setWelfareRunning(false);
  });
  runningWelfare = job;
  setWelfareRunning(true);
  return job;
}

async function performWelfare(now: Date): Promise<WelfareSnapshot> {
  const prior = readWelfareSnapshot();
  const auto: WelfareAutoState = prior ? normalizeWelfareAutoState(prior.auto) : emptyWelfareAutoState();
  let snapshot = await fetchWelfareSnapshot(now);
  const actionErrors: string[] = [];
  const actions: string[] = [];
  const day = localDayKey(now);

  if (
    process.env.NIO_WELFARE_AUTO_COMPENSATE === "1" &&
    snapshot.checkin?.canCompensate &&
    auto.lastCompensateDay !== day
  ) {
    try {
      await compensateYesterday();
      auto.lastCompensateDay = day;
      auto.lastAction = `已自动补签 ${day}`;
      auto.lastActionAt = now.getTime();
      actions.push("自动补签");
      notifyInBackground("福利自动补签成功", `已使用补签卡完成 ${day} 的昨日补签`, "welfare");
    } catch (err) {
      const message = errorMessage(err);
      auto.lastCompensateDay = day;
      auto.lastAction = `自动补签失败：${message}`;
      auto.lastActionAt = now.getTime();
      actionErrors.push(`补签：${message}`);
      notifyInBackground("福利自动补签失败", message, "welfare");
    }
  }

  if (process.env.NIO_WELFARE_AUTO_CLAIM === "1") {
    const failed = { ...auto.failedClaims };
    for (const task of snapshot.claimable) {
      const recordId = task.recordId;
      if (!recordId || auto.claimedRecordIds.includes(recordId)) continue;
      const failedAt = failed[recordId];
      if (failedAt && now.getTime() - failedAt < CLAIM_RETRY_COOLDOWN_MS) continue;
      try {
        await claimWelfareReward(recordId);
        if (!auto.claimedRecordIds.includes(recordId)) auto.claimedRecordIds.push(recordId);
        delete failed[recordId];
        const label = task.reward || task.title;
        actions.push(`领取奖励 ${label}`);
        auto.lastAction = `已领取 ${label}`;
        auto.lastActionAt = now.getTime();
        notifyInBackground("福利奖励已领取", `${label}（${task.title}）`, "welfare");
      } catch (err) {
        const message = errorMessage(err);
        failed[recordId] = now.getTime();
        actionErrors.push(`领奖 ${task.title}：${message}`);
        auto.lastAction = `自动领奖失败：${message}`;
        auto.lastActionAt = now.getTime();
        notifyInBackground("福利自动领奖失败", `${task.title}：${message}`, "welfare");
      }
    }
    auto.failedClaims = failed;
  }

  if (actions.length > 0 || actionErrors.length > 0) {
    try {
      const refreshed = await fetchWelfareSnapshot(now);
      refreshed.auto = auto;
      snapshot = refreshed;
    } catch {
      snapshot.auto = auto;
    }
  } else {
    snapshot.auto = auto;
  }
  if (actionErrors.length > 0) {
    snapshot.error = [snapshot.error, ...actionErrors].filter(Boolean).join("；");
  }

  writeWelfareSnapshot(snapshot);

  const parts: string[] = [];
  if (snapshot.checkin) {
    parts.push(snapshot.checkin.checkedIn ? "今日已签到" : "今日未签到");
    parts.push(`连续 ${snapshot.checkin.continuousDays} 天`);
  }
  parts.push(`进行中任务 ${snapshot.tasks.length}`);
  parts.push(`可领取 ${snapshot.claimable.length}`);
  if (actions.length) parts.push(actions.join("、"));
  appendFetchLog(
    "welfare",
    actionErrors.length ? "error" : "success",
    `福利 · ${parts.join(" · ")}`,
    {
      kind: "welfare",
      result: actionErrors.length ? "error" : "success",
      checkedIn: snapshot.checkin?.checkedIn ?? null,
      continuousDays: snapshot.checkin?.continuousDays ?? null,
      accumulateDays: snapshot.checkin?.accumulateDays ?? null,
      canCompensate: snapshot.checkin?.canCompensate ?? null,
      tasks: snapshot.tasks.map((task) => ({
        title: task.title,
        status: task.statusLabel,
        reward: task.reward || null,
      })),
      claimable: snapshot.claimable.map((task) => ({
        title: task.title,
        reward: task.reward || null,
      })),
      actions,
      errors: actionErrors,
    },
  );
  syncPublicData();
  return snapshot;
}

export interface WelfareScheduler {
  stop: () => void;
  reschedule: () => void;
}

export function startWelfareScheduler(onComplete?: () => void): WelfareScheduler {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let stopped = false;
  let running = false;

  const scheduleNext = () => {
    if (stopped) return;
    setSlotSchedule("welfare", {
      nextAt: Date.now() + WELFARE_INTERVAL_MS,
      intervalSec: Math.ceil(WELFARE_INTERVAL_MS / 1000),
      detail: welfareScheduleDetail(),
    });
    timer = setTimeout(() => void tick(), WELFARE_INTERVAL_MS);
  };

  const tick = async () => {
    if (stopped || running) return;
    clearTimeout(timer);
    running = true;
    try {
      if (hasWelfareLogin()) {
        await runWelfareOnce();
        onComplete?.();
      } else {
        setSlotSchedule("welfare", {
          nextAt: Date.now() + WELFARE_INTERVAL_MS,
          intervalSec: Math.ceil(WELFARE_INTERVAL_MS / 1000),
          detail: "登录后自动检查签到与福利任务",
        });
      }
    } catch (err) {
      appendFetchLog("welfare", "error", `福利检查失败：${errorMessage(err)}`, {
        kind: "welfare",
        result: "error",
        reason: errorMessage(err),
      });
      onComplete?.();
    } finally {
      running = false;
      if (!stopped) scheduleNext();
    }
  };

  void tick();
  return {
    stop: () => {
      stopped = true;
      clearTimeout(timer);
    },
    reschedule: () => {
      if (running) return;
      clearTimeout(timer);
      void tick();
    },
  };
}
