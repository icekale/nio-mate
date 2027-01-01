import assert from "node:assert/strict";
import test from "node:test";
import { otherBoxes, rewardRows } from "./reward-rows";
import type { WelfareBox, WelfareCenterTask, WelfareTask } from "./welfare";

const task = (id: string, more: Partial<WelfareTask> = {}): WelfareTask => ({
  id, title: id, reward: "10 积分", stepStatus: 1, status: "in_progress", statusLabel: "进行中", claimable: false, recordId: `r-${id}`,
  expiresAt: null, progress: null, awardType: null, awardId: null, recordStatus: null, ...more,
});
const center = (id: string, state: WelfareCenterTask["state"], more: Partial<WelfareCenterTask> = {}): WelfareCenterTask => ({
  id, title: id, award: "", awardType: null, planId: null, state, recordId: null, startAt: null, endAt: null, expiresAt: null,
  finished: null, total: null, link: null, source: "福利中心", ...more,
});
const welfare = (more: Partial<Parameters<typeof rewardRows>[0]> = {}) => ({
  claimable: [], tasks: [], boxes: [], center: { credit: null, medals: [], communities: [], tasks: [] }, ...more,
});
const titles = (rows: { title: string }[]) => rows.map(({ title }) => title);

test("任务中心里可领取的也算进可领取", () => {
  const { ready, open } = rewardRows(welfare({
    claimable: [task("签到 30 天", { recordId: "a" })],
    center: { credit: 0, medals: [], communities: [], tasks: [center("试驾", "claimable", { recordId: "b", expiresAt: 9, endAt: 5 }), center("发帖", "todo")] },
  }));
  assert.deepEqual(titles(ready), ["签到 30 天", "试驾"]);
  assert.equal(ready[1]!.until, 9);
  assert.deepEqual(titles(open), ["发帖"]);
});

test("同一条领取记录只列一次，没有记录编号的都列出", () => {
  const { ready, open } = rewardRows(welfare({
    claimable: [task("海报", { recordId: "x" })],
    tasks: [task("海报", { recordId: "x" }), task("文章", { recordId: "y" })],
    benefitTasks: [task("文章", { recordId: "y" }), task("视频", { recordId: null, stepStatus: 0 }), task("落地页", { recordId: null, stepStatus: 0 }), task("做完的", { recordId: "z", stepStatus: 3 })],
  }));
  assert.deepEqual(titles(ready), ["海报"]);
  assert.deepEqual(titles(open), ["文章", "视频", "落地页"]);
});

test("先列开始了的，再按截止时间；结束的不列", () => {
  const { open } = rewardRows(welfare({
    tasks: [task("没有期限"), task("后天", { expiresAt: 300 })],
    squareTasks: [{ id: "s", title: "逛商城", stepStatus: 1, statusLabel: "今日未打卡", drawable: false, progress: { finished: 3, total: 7 }, todayDone: false }],
    center: { credit: 0, medals: [], communities: [], tasks: [center("没开始", "todo", { endAt: 1 }), center("明天", "in_progress", { endAt: 200 }), center("过期", "expired"), center("领过", "claimed")] },
  }));
  assert.deepEqual(titles(open), ["明天", "后天", "没有期限", "逛商城", "没开始"]);
  assert.deepEqual([open[3]!.finished, open[3]!.total, open[3]!.source], [3, 7, "福利广场"]);
});

test("福利广场里做完、领过的不算未完成，可以领的任务不当成奖励", () => {
  const square = (id: string, stepStatus: number | null, drawable = false) => ({ id, title: id, stepStatus, statusLabel: drawable ? "可领取" : "", drawable, progress: null, todayDone: null });
  const { ready, open } = rewardRows(welfare({
    tasks: [task("同一个任务")],
    squareTasks: [square("上个月的", 3), square("过期的", -1), square("进行中的", 1), square("奖励没领", 2), square("没领的任务", null, true), square("同一个任务", 1)],
  }));
  assert.deepEqual(titles(ready), ["奖励没领"]);
  assert.deepEqual(open.map(({ title, status }) => [title, status]), [["同一个任务", "进行中"], ["进行中的", ""], ["没领的任务", "待领取任务"]]);
});

test("盲盒已经在任务里时不再列", () => {
  const box = (taskId: string): WelfareBox => ({ planId: taskId, taskId, title: taskId, reward: "", recordId: null, recordStatus: 1, stepStatus: 3, expiresAt: null });
  assert.deepEqual(otherBoxes({ boxes: [box("a"), box("b"), box("c")], claimable: [task("a")], tasks: [task("b")] }).map(({ taskId }) => taskId), ["c"]);
});
