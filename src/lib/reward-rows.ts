import { fromServer, t } from "../../apps/web/i18n.js";
import type { WelfareSnapshot, WelfareTask } from "./welfare";

export interface RewardRow {
  key: string;
  title: string;
  reward: string;
  /** 在 App 的哪一处；福利中心的不写 */
  source: string;
  status: string;
  finished: number | null;
  total: number | null;
  /** 可领取的是领奖期限，其他是任务截止时间 */
  until: number | null;
}

const CENTER = "福利中心";

function fromTask(task: WelfareTask): RewardRow {
  return {
    key: `task-${task.recordId ?? task.id}`, title: fromServer(task.title), reward: fromServer(task.reward), source: "",
    status: task.statusLabel, finished: task.progress?.finished ?? null, total: task.progress?.total ?? null, until: task.expiresAt,
  };
}

/**
 * 蔚来把任务分在几个接口里，同一条领取记录会出现在两处；福利广场没有记录编号，按任务编号认。这里合成两份：ready 可以领奖的，open 还没做完的，
 * 先列已经开始的，再按截止时间排。
 */
export function rewardRows(welfare: Pick<WelfareSnapshot, "claimable" | "tasks" | "boxes" | "center" | "squareTasks" | "benefitTasks">): { ready: RewardRow[]; open: RewardRow[] } {
  const seen = new Set<string>();
  const listed = new Set([...welfare.claimable, ...welfare.tasks, ...(welfare.benefitTasks ?? [])].map(({ id }) => id));
  const first = (recordId: string | null) => {
    if (!recordId) return true;
    if (seen.has(recordId)) return false;
    seen.add(recordId);
    return true;
  };
  const ready = welfare.claimable.filter(task => first(task.recordId)).map(fromTask);
  const open: { started: boolean; row: RewardRow }[] = [];
  for (const task of [...welfare.tasks, ...(welfare.benefitTasks ?? []).filter(({ stepStatus }) => stepStatus === 0 || stepStatus === 1)]) {
    if (first(task.recordId)) open.push({ started: task.stepStatus !== 0, row: fromTask(task) });
  }
  for (const task of welfare.squareTasks ?? []) {
    // 做完、领过和过期的仍在广场里
    const step = task.stepStatus ?? (task.drawable ? 0 : 1);
    if (listed.has(task.id) || step < 0 || step > 2) continue;
    const row: RewardRow = {
      key: `square-${task.id}`, title: fromServer(task.title), reward: "", source: t`福利广场`,
      // drawable 是任务可以领，不是奖励可以领
      status: step === 0 ? t`待领取任务` : task.statusLabel,
      finished: task.progress?.finished ?? null, total: task.progress?.total ?? null, until: null,
    };
    if (step === 2) ready.push(row);
    else open.push({ started: step === 1, row });
  }
  for (const task of welfare.center?.tasks ?? []) {
    const claimable = task.state === "claimable";
    if (!claimable && task.state !== "in_progress" && task.state !== "todo") continue;
    if (!first(task.recordId)) continue;
    const row: RewardRow = {
      key: `center-${task.source}-${task.id}`, title: fromServer(task.title), reward: fromServer(task.award), source: task.source === CENTER ? "" : fromServer(task.source),
      status: claimable ? t`可领取` : task.state === "todo" ? t`未开始` : t`进行中`,
      finished: task.finished, total: task.total, until: claimable ? task.expiresAt : task.endAt,
    };
    if (claimable) ready.push(row);
    else open.push({ started: task.state === "in_progress", row });
  }
  open.sort((a, b) => Number(b.started) - Number(a.started) || (a.row.until ?? Infinity) - (b.row.until ?? Infinity) || 0);
  return { ready, open: open.map(({ row }) => row) };
}

/** 已经列在任务里的盲盒不再列一次 */
export function otherBoxes({ boxes, claimable, tasks }: Pick<WelfareSnapshot, "boxes" | "claimable" | "tasks">) {
  const listed = new Set([...claimable, ...tasks].map(({ id }) => id));
  return boxes.filter(({ taskId }) => !listed.has(taskId));
}
