import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test, { after, beforeEach } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { readWelfareSnapshot, runWelfareOnce } from "./fetch-welfare.js";
import { setDesktopSession } from "./nio-session.js";
import {
  buildWelfareSnapshotFromResponses,
  normalizeWelfareCenter,
  parseCenterTask,
  parseWelfareCommunities,
  parseWelfareMedal,
} from "./nio-welfare.js";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-welfare-center-"));
const day = new Date(2026, 11, 23, 10, 0, 0);
const now = day.getTime();
const PAGE_PATH = "/moat/10086/n/a/app/bs/csd-task/in/v2/page";
const RECEIVE_PATH = "/moat/10086/n/a/app/bs/csd-task/in/v2/award/receive";
const OPEN_PATH = "/moat/2001244/n/a/app/interact/mystery_box/open";
const PLAN_PATH = "/moat/2001244/n/a/app/interact/lottery/plan_info";

interface Call {
  method: string;
  path: string;
  body: string | null;
}

const centerTask = (overrides: Record<string, unknown> = {}) => ({
  id: "center-1",
  name: "任务中心任务",
  award_name: "28积分",
  award_type: "normal_prize",
  award_id: "award-1",
  times: 1,
  finished_times: 0,
  start_time: now - 86_400_000,
  end_time: now + 86_400_000,
  ...overrides,
});

function gateway(overrides: { receive?: Record<string, unknown>; open?: Array<Record<string, unknown>> } = {}) {
  let opened = 0;
  return (url: URL, method: string) => {
    if (url.pathname === PAGE_PATH) {
      const resource = url.searchParams.get("resource_id");
      if (resource === "5") {
        return {
          result_code: "success",
          data: {
            total: 3,
            has_more: false,
            items: [
              centerTask({ id: "center-claimable", name: "可领取任务", finished_task: { id: "rec-1", status: 0, expire_time: now + 86_400_000 } }),
              centerTask({ id: "center-claimed", name: "已领取任务", finished_task: { id: "rec-2", status: 1 } }),
              centerTask({ id: "center-expired", name: "过期任务", finished_task: { id: "rec-3", status: 0, expire_time: now - 1000 } }),
            ],
          },
        };
      }
      if (resource === "7") {
        return {
          result_code: "success",
          data: {
            total: 1,
            has_more: false,
            items: [centerTask({ id: "community-1", name: "社群任务", award_name: "社群盲盒", award_type: "lottery", award_id: "plan-community", finished_task: { id: "rec-4", status: 0, expire_time: now + 86_400_000 } })],
          },
        };
      }
      return { result_code: "success", data: { total: 0, has_more: false, items: [] } };
    }
    if (url.pathname === RECEIVE_PATH && method === "POST") {
      return overrides.receive ?? { result_code: "success", data: { task_name: "可领取任务", award_type: "normal_prize" } };
    }
    if (url.pathname === PLAN_PATH) {
      return { result_code: "success", data: { id: "plan-community", name: "社群盲盒", template_type: "mystery_box", status: 1, remain_times: 1 } };
    }
    if (url.pathname === OPEN_PATH && method === "POST") {
      const script = overrides.open ?? [{ result_code: "success", data: { drawing_id: "d-1", prize_id: "p-1", show_name: "换电券", prize_type: "coupon" } }];
      return script[Math.min(opened++, script.length - 1)];
    }
    if (url.pathname.endsWith("/n/a/app/interact/mystery_box/receive")) return { result_code: "success", data: { issue_status: 2 } };
    if (url.pathname.endsWith("/n/a/csd/reward/config")) return { result_code: "success", data: { credit: 19650 } };
    if (url.pathname.endsWith("/n/a/csd_community/h5/community/joined")) {
      return {
        result_code: "success",
        data: { total: 1, communities: [{ id: 7, community_id: "c-1", name: "NIO Radio大本营" }] },
      };
    }
    if (url.pathname.endsWith("/n/c/user/checkin/info")) {
      return { result_code: "success", data: { checked_in: true, can_compensate: false, continuous_checkin_days: 3 } };
    }
    if (url.pathname.endsWith("/n/c/award/task/home")) {
      return {
        result_code: "success",
        data: {
          calender: [],
          check_in_info: { checked_in: true, continuous_days: 3, accumulate_days: 427 },
          medal_task: [{ id: "medal-1", name: "App连续签到成就", award_name: "365天勋章", threshold: 365, remain_days: 360 }],
        },
      };
    }
    if (url.pathname.endsWith("/welfare/task/in_progress")) return { result_code: "success", data: [] };
    if (url.pathname.endsWith("/completed/page")) return { result_code: "success", data: { items: [] } };
    return { result_code: "success", data: {} };
  };
}

function mockGateway(
  t: { mock: { method: (target: object, key: string, impl: unknown) => void } },
  overrides: Parameters<typeof gateway>[0] = {},
): Call[] {
  const calls: Call[] = [];
  const respond = gateway(overrides);
  t.mock.method(globalThis, "fetch", async (input: string | URL, init: RequestInit = {}) => {
    const url = new URL(input);
    const method = init.method ?? "GET";
    calls.push({ method, path: url.pathname, body: typeof init.body === "string" ? init.body : null });
    return Response.json(respond(url, method));
  });
  return calls;
}

beforeEach(() => {
  process.env.NIO_APP_MODE = "electron";
  process.env.NIO_DATA_DIR = fs.mkdtempSync(path.join(dir, "data-"));
  process.env.NIO_CHECKIN_ACCESS_TOKEN = "test-welfare-center-login";
  delete process.env.NIO_WELFARE_AUTO_COMPENSATE;
  delete process.env.NIO_WELFARE_AUTO_CLAIM;
  delete process.env.NIO_WELFARE_AUTO_CLAIM_CENTER;
  delete process.env.NIO_MYSTERY_BOX_AUTO_OPEN;
  setDesktopSession(null);
});

after(async () => {
  setDesktopSession(null);
  await delay(450);
  fs.rmSync(dir, { recursive: true, force: true });
});

test("parses task center states, medals and communities", () => {
  const claimable = parseCenterTask(centerTask({ finished_task: { id: "rec-1", status: 0, expire_time: now + 1000 } }), now);
  assert.equal(claimable?.state, "claimable");
  assert.equal(claimable?.recordId, "rec-1");
  assert.equal(parseCenterTask(centerTask({ finished_task: { id: "rec-2", status: 1 } }), now)?.state, "claimed");
  assert.equal(parseCenterTask(centerTask({ finished_task: { id: "rec-3", status: 0, expire_time: now - 1 } }), now)?.state, "expired");
  assert.equal(parseCenterTask(centerTask({ finished_times: 2, times: 5 }), now)?.state, "in_progress");
  assert.equal(parseCenterTask(centerTask(), now)?.state, "todo");
  assert.equal(parseCenterTask(centerTask({ end_time: now - 1 }), now)?.state, "expired");
  assert.equal(parseCenterTask({ name: "无 id" }, now), null);

  const lottery = parseCenterTask(centerTask({ award_type: "lottery", award_id: "plan-9" }), now, "社群");
  assert.equal(lottery?.planId, "plan-9");
  assert.equal(lottery?.source, "社群");

  assert.deepEqual(parseWelfareMedal({ id: "m-1", name: "成就", award_name: "勋章", threshold: 365, remain_days: 360 }), {
    id: "m-1",
    name: "成就",
    awardName: "勋章",
    threshold: 365,
    remainDays: 360,
  });
  assert.equal(parseWelfareMedal({ name: "无 id" }), null);
  assert.deepEqual(parseWelfareCommunities({ data: { communities: [{ id: 7, community_id: "c-1", name: "社群" }] } }), [
    { id: "7", communityId: "c-1", name: "社群" },
  ]);
});

test("snapshot carries credit, medals, task center tasks and communities", () => {
  const snapshot = buildWelfareSnapshotFromResponses(
    {
      taskHome: {
        result_code: "success",
        data: {
          check_in_info: { checked_in: true, continuous_days: 3 },
          medal_task: [{ id: "m-1", name: "成就", award_name: "勋章", threshold: 365, remain_days: 360 }],
        },
      },
      rewardConfig: { result_code: "success", data: { credit: 19650 } },
      centerTasks: [
        { raw: centerTask({ id: "t-1", finished_task: { id: "r-1", status: 0, expire_time: now + 1000 } }), source: "福利中心" },
        { raw: centerTask({ id: "t-2", award_type: "lottery", award_id: "plan-1" }), source: "NIO Radio大本营" },
      ],
      communities: { result_code: "success", data: { communities: [{ id: 7, community_id: "c-1", name: "NIO Radio大本营" }] } },
    },
    day,
  );
  assert.equal(snapshot.center.credit, 19650);
  assert.deepEqual(snapshot.center.medals.map((medal) => medal.remainDays), [360]);
  assert.deepEqual(snapshot.center.tasks.map((task) => [task.id, task.state, task.source]), [
    ["t-1", "claimable", "福利中心"],
    ["t-2", "todo", "NIO Radio大本营"],
  ]);
  assert.deepEqual(snapshot.center.communities.map((community) => community.name), ["NIO Radio大本营"]);

  assert.deepEqual(normalizeWelfareCenter(undefined), { credit: null, medals: [], tasks: [], communities: [] });
  const restored = normalizeWelfareCenter(JSON.parse(JSON.stringify(snapshot.center)));
  assert.deepEqual(restored, snapshot.center);
});

test("task center and community awards are claimed only when opted in", async (t) => {
  const idle = mockGateway(t);
  const passive = await runWelfareOnce({ now: day });
  assert.equal(idle.some((call) => call.path === RECEIVE_PATH), false);
  assert.equal(passive.center.credit, 19650);
  assert.deepEqual(passive.center.tasks.map((task) => task.state), ["claimable", "claimed", "expired", "claimable"]);

  process.env.NIO_WELFARE_AUTO_CLAIM_CENTER = "1";
  const calls = mockGateway(t);
  const snapshot = await runWelfareOnce({ now: day });
  const receives = calls.filter((call) => call.path === RECEIVE_PATH);
  assert.deepEqual(receives.map((call) => JSON.parse(call.body ?? "{}")), [{ completed_id: "rec-1" }, { completed_id: "rec-4" }]);
  assert.deepEqual(snapshot.auto.claimedRecordIds, ["rec-1", "rec-4"]);
  assert.equal(readWelfareSnapshot()?.auto.claimedRecordIds.length, 2);
  assert.equal(snapshot.auto.failedClaims.rec ?? snapshot.auto.failedClaims["rec-3"], undefined);

  const again = mockGateway(t);
  await runWelfareOnce({ now: day });
  assert.equal(again.some((call) => call.path === RECEIVE_PATH), false, "claimed records must not be claimed twice");
});

test("a claimed community box flows into the auto open step", async (t) => {
  process.env.NIO_WELFARE_AUTO_CLAIM_CENTER = "1";
  process.env.NIO_MYSTERY_BOX_AUTO_OPEN = "1";
  const calls = mockGateway(t);
  const snapshot = await runWelfareOnce({ now: day, pauseMs: () => 0, blackbox: async () => "bb-1" });
  const opens = calls.filter((call) => call.path === OPEN_PATH);
  assert.equal(opens.length, 1);
  assert.equal(JSON.parse(opens[0].body ?? "{}").plan_id, "plan-community");
  assert.deepEqual(snapshot.auto.openedBoxes.map((box) => [box.planId, box.prize, box.received]), [
    ["plan-community", "换电券", true],
  ]);
});

test("a failed center claim is retried only after the cooldown", async (t) => {
  process.env.NIO_WELFARE_AUTO_CLAIM_CENTER = "1";
  const failing = mockGateway(t, { receive: { result_code: "system_is_busy", message: "系统繁忙" } });
  const first = await runWelfareOnce({ now: day });
  assert.equal(failing.filter((call) => call.path === RECEIVE_PATH).length, 2);
  assert.equal(typeof first.auto.failedClaims["rec-1"], "number");
  assert.match(first.error ?? "", /系统繁忙/);

  const later = mockGateway(t);
  await runWelfareOnce({ now: day });
  assert.equal(later.some((call) => call.path === RECEIVE_PATH), false);
});
