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
import { getMysteryBoxBlackbox } from "./mystery-box-blackbox.js";
import { checkInActivity, fetchActivityRegistration, fetchOnlineActivityIds } from "./nio-activity.js";
import {
  fetchLandingBoxes,
  openLandingBoxes,
  openMysteryBoxPlan,
  parseGroupBoxLink,
  receiveGroupBox,
  type MysteryBoxChannel,
} from "./nio-mystery-box.js";
import {
  browseWelfareTask,
  claimWelfareReward,
  compensateYesterday,
  emptyWelfareAutoState,
  fetchWelfareSnapshot,
  hasWelfareLogin,
  normalizeWelfareCenter,
  normalizeWelfareAutoState,
  parseBrowseTarget,
  type WelfareAutoState,
  type WelfareBox,
  type WelfareCenterTask,
  type WelfareSnapshot,
} from "./nio-welfare.js";
import { syncPublicData } from "./sync-public-data.js";

export const WELFARE_INTERVAL_MS = 30 * 60_000;
const CLAIM_RETRY_COOLDOWN_MS = 6 * 3600_000;
const OPEN_RETRY_COOLDOWN_MS = 6 * 3600_000;
const MAX_OPENED_BOXES = 50;

/** 每个盲盒开盒前现取一次 Black-Box；测试可注入固定值。 */
export type BlackboxProvider = (context: { planId: string; attempt: number }) => Promise<string>;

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
      boxes: Array.isArray(snap.boxes) ? snap.boxes : [],
      center: normalizeWelfareCenter(snap.center),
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
  if (process.env.NIO_WELFARE_AUTO_CLAIM_CENTER === "1") flags.push("自动领取任务中心与社群奖励");
  if (process.env.NIO_WELFARE_AUTO_BROWSE === "1") flags.push("自动浏览");
  if (process.env.NIO_MYSTERY_BOX_AUTO_OPEN === "1") flags.push("自动开盒");
  if (process.env.NIO_GROUP_BOX_AUTO_RECEIVE === "1") flags.push("自动领取群盲盒");
  if (process.env.NIO_LANDING_BOX_AUTO_OPEN === "1") flags.push("自动开落地页盲盒");
  if (process.env.NIO_ACTIVITY_AUTO_CHECKIN === "1") flags.push("自动活动签到");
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

export interface WelfareRunOptions {
  now?: Date;
  blackbox?: BlackboxProvider;
  pauseMs?: (attempt: number) => number;
  /** 浏览任务按规则等待用；测试可注入空等待。 */
  sleep?: (ms: number) => Promise<void>;
}

export function runWelfareOnce(options: WelfareRunOptions = {}): Promise<WelfareSnapshot> {
  if (runningWelfare) return runningWelfare;
  const now = options.now ?? new Date();
  const job = performWelfare(now, options).finally(() => {
    runningWelfare = null;
    setWelfareRunning(false);
  });
  runningWelfare = job;
  setWelfareRunning(true);
  return job;
}

function mysteryBoxChannel(): MysteryBoxChannel {
  return process.env.NIO_MYSTERY_BOX_CHANNEL?.trim().toLowerCase() === "ios" ? "iOS" : "Android";
}

/** 领奖响应里会带上盲盒的 award_id（= 抽奖计划 id），不必等下一次快照。 */
function lotteryPlanFromClaim(raw: unknown): { planId: string; title: string } | null {
  const outer = raw && typeof raw === "object" && !Array.isArray(raw) ? (raw as { data?: unknown }).data : null;
  const item = outer && typeof outer === "object" && !Array.isArray(outer) ? (outer as Record<string, unknown>) : {};
  if (item.award_type !== "lottery") return null;
  const planId = typeof item.award_id === "string" ? item.award_id.trim() : "";
  if (!planId) return null;
  const title = typeof item.task_name === "string" && item.task_name
    ? item.task_name
    : typeof item.award_name === "string" && item.award_name ? item.award_name : "盲盒";
  return { planId, title };
}

async function performWelfare(now: Date, options: WelfareRunOptions): Promise<WelfareSnapshot> {
  const prior = readWelfareSnapshot();
  const auto: WelfareAutoState = prior ? normalizeWelfareAutoState(prior.auto) : emptyWelfareAutoState();
  let snapshot = await fetchWelfareSnapshot(now);
  const actionErrors: string[] = [];
  const actions: string[] = [];
  const day = localDayKey(now);
  const boxPlans = new Map<string, string>();
  for (const box of snapshot.boxes) boxPlans.set(box.planId, box.title);

  if (process.env.NIO_WELFARE_AUTO_BROWSE === "1") {
    const browsed = { ...auto.browsedTasks };
    let achieved = false;
    for (const task of snapshot.center.tasks) {
      if (task.state !== "todo" && task.state !== "in_progress") continue;
      if (!parseBrowseTarget(task.link) || (browsed[task.id] ?? 0) >= 2) continue;
      try {
        const outcome = await browseWelfareTask(task, { sleep: options.sleep, now: now.getTime() });
        browsed[task.id] = (browsed[task.id] ?? 0) + 1;
        if (outcome.achieved) {
          achieved = true;
          actions.push(`完成浏览 ${task.title}`);
          auto.lastAction = `已完成浏览 ${task.title}`;
          auto.lastActionAt = now.getTime();
        } else if (outcome.error) {
          actionErrors.push(`浏览 ${task.title}：${outcome.error}`);
        }
      } catch (err) {
        const message = errorMessage(err);
        actionErrors.push(`浏览 ${task.title}：${message}`);
        auto.lastAction = `自动浏览失败：${message}`;
        auto.lastActionAt = now.getTime();
        notifyInBackground("浏览任务自动完成失败", `${task.title}：${message}`, "welfare");
      }
    }
    auto.browsedTasks = browsed;
    if (achieved) {
      // 重新读取一次，让本轮的自动领奖能看到刚达成的任务。
      try {
        snapshot = await fetchWelfareSnapshot(now);
        for (const box of snapshot.boxes) boxPlans.set(box.planId, box.title);
      } catch {
        // 保留旧快照，下一轮再领。
      }
    }
  }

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
        const claimed = await claimWelfareReward(recordId);
        const plan = lotteryPlanFromClaim(claimed);
        if (plan) boxPlans.set(plan.planId, plan.title);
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

  if (process.env.NIO_WELFARE_AUTO_CLAIM_CENTER === "1") {
    const failed = { ...auto.failedClaims };
    for (const task of snapshot.center.tasks) {
      const recordId = task.recordId;
      if (task.state !== "claimable" || !recordId || auto.claimedRecordIds.includes(recordId)) continue;
      const failedAt = failed[recordId];
      if (failedAt && now.getTime() - failedAt < CLAIM_RETRY_COOLDOWN_MS) continue;
      try {
        const claimed = await claimWelfareReward(recordId);
        const plan = lotteryPlanFromClaim(claimed);
        // 任务本身的 award_id 就是抽奖计划 id，领奖后交给自动开盒。
        if (plan) boxPlans.set(plan.planId, plan.title);
        else if (task.awardType === "lottery" && task.planId) boxPlans.set(task.planId, task.title);
        if (!auto.claimedRecordIds.includes(recordId)) auto.claimedRecordIds.push(recordId);
        delete failed[recordId];
        const label = task.award || task.title;
        actions.push(`领取${task.source === "福利中心" ? "任务中心" : "社群"}奖励 ${label}`);
        auto.lastAction = `已领取 ${label}`;
        auto.lastActionAt = now.getTime();
        notifyInBackground("任务奖励已领取", `${label}（${task.title}）`, "welfare");
      } catch (err) {
        const message = errorMessage(err);
        failed[recordId] = now.getTime();
        actionErrors.push(`领取 ${task.title}：${message}`);
        auto.lastAction = `自动领取失败：${message}`;
        auto.lastActionAt = now.getTime();
        notifyInBackground("任务奖励自动领取失败", `${task.title}：${message}`, "welfare");
      }
    }
    auto.failedClaims = failed;
  }

  if (process.env.NIO_GROUP_BOX_AUTO_RECEIVE === "1") {
    const links = (process.env.NIO_GROUP_BOX_LINKS ?? "")
      .split(/[\s,]+/)
      .map(parseGroupBoxLink)
      .filter((link): link is NonNullable<typeof link> => Boolean(link));
    const received = [...auto.receivedGroupBoxes];
    for (const link of links) {
      if (received.includes(link.instanceId)) continue;
      try {
        const result = await receiveGroupBox(link);
        if (!result.ok) {
          actionErrors.push(`群盲盒 ${link.instanceId}：${result.error}`);
          continue;
        }
        received.push(link.instanceId);
        actions.push("领取群盲盒");
        auto.lastAction = "已领取群盲盒";
        auto.lastActionAt = now.getTime();
        const drawable = !result.drewLottery || result.remainTimes > 0;
        if (link.planId && drawable) boxPlans.set(link.planId, "群聊盲盒");
        notifyInBackground(
          "群盲盒已领取",
          !drawable ? "已领取，没有可开的次数" : link.planId ? "已交给自动开盒" : "链接里没有抽奖计划 id，请在 App 里开盒",
          "welfare",
        );
      } catch (err) {
        actionErrors.push(`群盲盒 ${link.instanceId}：${errorMessage(err)}`);
      }
    }
    auto.receivedGroupBoxes = received.slice(-100);
  }

  if (process.env.NIO_MYSTERY_BOX_AUTO_OPEN === "1") {
    const channel = mysteryBoxChannel();
    const failed = { ...auto.failedOpens };
    const opened: WelfareAutoState["openedBoxes"] = [...auto.openedBoxes];
    for (const [planId, title] of boxPlans) {
      const failedAt = failed[planId];
      if (failedAt && now.getTime() - failedAt < OPEN_RETRY_COOLDOWN_MS) continue;
      try {
        const result = await openMysteryBoxPlan(planId, {
          channelSource: channel,
          appver: process.env.NIO_MYSTERY_BOX_APPVER?.trim() || undefined,
          deviceId: process.env.NIO_MYSTERY_BOX_DEVICE_ID?.trim() || undefined,
          pauseMs: options.pauseMs,
          blackbox: options.blackbox ?? ((context) => getMysteryBoxBlackbox({ planId: context.planId, channel })),
        });
        for (const item of result.opened) {
          const label = item.prize?.showName || "谢谢参与";
          opened.push({
            planId,
            drawingId: item.prize?.drawingId ?? null,
            prize: label,
            prizeType: item.prize?.prizeType ?? "",
            received: item.received,
            at: now.getTime(),
          });
          actions.push(`开出 ${label}`);
          auto.lastAction = `已开出 ${label}`;
          auto.lastActionAt = now.getTime();
          notifyInBackground("盲盒已开启", `${label}（${title}）`, "welfare");
          if (item.receiveError) actionErrors.push(`领取奖品 ${label}：${item.receiveError}`);
        }
        if (result.error) {
          failed[planId] = now.getTime();
          actionErrors.push(`开盒 ${title}：${result.error}`);
          auto.lastAction = `自动开盒失败：${result.error}`;
          auto.lastActionAt = now.getTime();
          notifyInBackground("盲盒自动开启失败", `${title}：${result.error}`, "welfare");
        } else {
          delete failed[planId];
        }
      } catch (err) {
        const message = errorMessage(err);
        failed[planId] = now.getTime();
        actionErrors.push(`开盒 ${title}：${message}`);
        auto.lastAction = `自动开盒失败：${message}`;
        auto.lastActionAt = now.getTime();
        notifyInBackground("盲盒自动开启失败", `${title}：${message}`, "welfare");
      }
    }
    auto.failedOpens = failed;
    auto.openedBoxes = opened.slice(-MAX_OPENED_BOXES);
  }

  if (process.env.NIO_LANDING_BOX_AUTO_OPEN === "1") {
    try {
      const boxes = await fetchLandingBoxes();
      if (boxes.length > 0) {
        const opened: WelfareAutoState["openedBoxes"] = [...auto.openedBoxes];
        for (const item of await openLandingBoxes(boxes)) {
          if (!item.opened) {
            actionErrors.push(`落地页盲盒 ${item.boxCode}：${item.error ?? "打开失败"}`);
            continue;
          }
          opened.push({
            planId: `landing:${item.boxCode}`,
            drawingId: null,
            prize: item.prize,
            prizeType: item.prizeType,
            received: item.received,
            at: now.getTime(),
          });
          actions.push(`开出 ${item.prize}`);
          auto.lastAction = `已开出 ${item.prize}`;
          auto.lastActionAt = now.getTime();
          notifyInBackground("落地页盲盒已开启", item.prize, "welfare");
          if (!item.received) actionErrors.push(`领取奖品 ${item.prize}：请在 App「我的奖励」里重试`);
        }
        auto.openedBoxes = opened.slice(-MAX_OPENED_BOXES);
      }
    } catch (err) {
      actionErrors.push(`落地页盲盒：${errorMessage(err)}`);
    }
  }

  if (process.env.NIO_ACTIVITY_AUTO_CHECKIN === "1") {
    let ids = (process.env.NIO_ACTIVITY_IDS ?? "").split(/[\s,]+/).filter(Boolean);
    if (ids.length === 0) {
      // 没填活动 id 时自动发现线上活动，报名仍需在 App 里完成。
      try {
        ids = await fetchOnlineActivityIds();
      } catch (err) {
        actionErrors.push(`活动发现：${errorMessage(err)}`);
      }
    }
    const checked = { ...auto.checkedInActivities };
    const failed = { ...auto.failedClaims };
    for (const id of ids) {
      try {
        const registration = await fetchActivityRegistration(id);
        if (!registration.registered || !registration.online) continue;
        const title = registration.title ?? id;
        for (const scene of registration.scenes) {
          if (checked[scene.id] === day) continue;
          const failedAt = failed[`activity:${scene.id}`];
          if (failedAt && now.getTime() - failedAt < CLAIM_RETRY_COOLDOWN_MS) continue;
          if (scene.endAt !== null && scene.endAt < now.getTime()) continue;
          if (registration.checkInStartAt !== null && registration.checkInStartAt > now.getTime()) continue;
          if (registration.checkInEndAt !== null && registration.checkInEndAt < now.getTime()) continue;
          const result = await checkInActivity(scene.id);
          if (result.ok) {
            checked[scene.id] = day;
            delete failed[`activity:${scene.id}`];
            actions.push(`活动签到 ${title}`);
            auto.lastAction = `已活动签到 ${title}`;
            auto.lastActionAt = now.getTime();
            notifyInBackground("活动签到成功", `${title}${result.credit ? ` · +${result.credit} 积分` : ""}`, "welfare");
          } else {
            failed[`activity:${scene.id}`] = now.getTime();
            actionErrors.push(`活动签到 ${title}：${result.error}`);
          }
        }
      } catch (err) {
        actionErrors.push(`活动签到 ${id}：${errorMessage(err)}`);
      }
    }
    auto.checkedInActivities = checked;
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
      boxes: snapshot.boxes.map((box: WelfareBox) => ({ title: box.title, planId: box.planId })),
      center: {
        credit: snapshot.center.credit,
        tasks: snapshot.center.tasks.length,
        claimable: snapshot.center.tasks.filter((task: WelfareCenterTask) => task.state === "claimable").length,
      },
      opened: auto.openedBoxes.slice(-10).map((box) => ({ prize: box.prize, received: box.received })),
      browsed: Object.keys(auto.browsedTasks).length,
      groupBoxes: auto.receivedGroupBoxes.length,
      activities: Object.keys(auto.checkedInActivities).length,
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
