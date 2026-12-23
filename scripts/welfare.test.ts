import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test, { after, beforeEach } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { buildWelfareSnapshotFromResponses } from "./nio-welfare.js";
import { readWelfareSnapshot, runWelfareOnce } from "./fetch-welfare.js";
import { getWelfareFile } from "./paths.js";
import { NioSession, setDesktopSession } from "./nio-session.js";
import { fetchWelfareSnapshot } from "./nio-welfare.js";
import { startAppServer } from "./app-server.js";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-welfare-"));
const day = new Date(2026, 11, 23, 10, 0, 0);

beforeEach(() => {
  process.env.NIO_APP_MODE = "electron";
  process.env.NIO_DATA_DIR = fs.mkdtempSync(path.join(dir, "data-"));
  process.env.NIO_CHECKIN_ACCESS_TOKEN = "test-welfare-login";
  delete process.env.NIO_WELFARE_AUTO_COMPENSATE;
  delete process.env.NIO_WELFARE_AUTO_CLAIM;
  delete process.env.NIO_CHECKIN_API_URL;
  delete process.env.NIO_CHECKIN_API_HEADERS;
  setDesktopSession(null);
});

after(async () => {
  setDesktopSession(null);
  await delay(450);
  fs.rmSync(dir, { recursive: true, force: true });
});

function json(body: unknown) {
  return Response.json(body);
}

function responses(overrides: { canCompensate?: boolean; claimable?: boolean } = {}) {
  const canCompensate = overrides.canCompensate ?? false;
  return (url: URL, init: RequestInit) => {
    if (init.method === "POST" && url.pathname.endsWith("/c/award_cn/reparation")) {
      return json({ result_code: "success", data: true });
    }
    if (init.method === "POST" && url.pathname.endsWith("/n/a/app/bs/csd-task/in/v2/award/receive")) {
      return json({ result_code: "success", data: { task_name: "2积分" } });
    }
    if (url.pathname.endsWith("/n/c/user/checkin/info")) {
      return json({
        result_code: "success",
        data: {
          checked_in: !canCompensate,
          can_compensate: canCompensate,
          continuous_checkin_days: 2,
          tip: "已连续签到 2 天",
        },
      });
    }
    if (url.pathname.endsWith("/n/c/award/task/home")) {
      return json({
        result_code: "success",
        data: {
          calender: [
            { date_str: "2026-12-22", has_checked: false, is_today: false, is_future: false, tips: "漏签" },
            { date_str: "2026-12-23", has_checked: true, is_today: true, is_future: false },
          ],
          check_in_info: {
            checked_in: !canCompensate,
            can_compensate: canCompensate,
            credit: 0,
            continuous_days: 2,
            accumulate_days: 424,
          },
          achievable_task: [],
        },
      });
    }
    if (url.pathname.endsWith("/n/a/app/bs/csd-task/in/v2/welfare/task/in_progress")) {
      return json({
        result_code: "success",
        data: [
          {
            id: "task-1",
            name: "每日浏览资讯",
            award_name: "2积分",
            step_status: 1,
            task_expire_time: day.getTime() + 86_400_000,
            progress: { finished_times: 1, times: 3 },
          },
        ],
      });
    }
    if (url.pathname.endsWith("/n/a/app/bs/csd-task/in/v2/completed/page")) {
      return json({
        result_code: "success",
        data: {
          has_more: false,
          items: overrides.claimable === false
            ? []
            : [
                {
                  id: "record-task-1",
                  name: "签到任务",
                  award_name: "2积分",
                  step_status: 2,
                  record_status: 0,
                  record_id: "rec-1",
                  expire_time: day.getTime() + 86_400_000,
                },
                {
                  id: "record-task-2",
                  name: "已领取任务",
                  award_name: "勋章",
                  step_status: 3,
                  record_status: 1,
                  record_id: "rec-2",
                },
              ],
        },
      });
    }
    return json({ result_code: "success", data: {} });
  };
}

test("parses welfare snapshot, calendar and only step_status=2 records as claimable", () => {
  const snap = buildWelfareSnapshotFromResponses(
    {
      checkinInfo: {
        result_code: "success",
        data: { checked_in: true, can_compensate: false, continuous_checkin_days: 2, tip: "已连续签到 2 天" },
      },
      taskHome: {
        result_code: "success",
        data: {
          calender: [
            { date_str: "2026-12-22", has_checked: false, is_today: false, is_future: false, tips: "漏签" },
            { date_str: "2026-12-23", has_checked: true, is_today: true, is_future: false },
          ],
          check_in_info: { checked_in: true, can_compensate: false, credit: 0, continuous_days: 2, accumulate_days: 424 },
        },
      },
      inProgress: {
        result_code: "success",
        data: [
          { id: "task-1", name: "每日浏览资讯", award_name: "2积分", step_status: 1, progress: { finished_times: 1, times: 3 } },
          { id: "task-2", name: "待领取", award_name: "5积分", step_status: 2, record_id: "rec-2" },
        ],
      },
      completed: {
        result_code: "success",
        data: {
          items: [
            { id: "record-task-1", name: "签到任务", award_name: "2积分", step_status: 2, record_id: "rec-1", record_status: 0 },
            { id: "record-task-2", name: "已领取任务", award_name: "勋章", step_status: 3, record_id: "rec-3", record_status: 1 },
          ],
        },
      },
    },
    day,
  );
  assert.equal(snap.ok, true);
  assert.equal(snap.checkin?.checkedIn, true);
  assert.equal(snap.checkin?.continuousDays, 2);
  assert.equal(snap.checkin?.accumulateDays, 424);
  assert.deepEqual(snap.calendar.map((x) => [x.day, x.checked, x.today, x.future]), [
    ["2026-12-22", false, false, false],
    ["2026-12-23", true, true, false],
  ]);
  assert.equal(snap.tasks.length, 2);
  assert.equal(snap.tasks[0].status, "in_progress");
  assert.equal(snap.tasks[0].progress?.finished, 1);
  assert.equal(snap.claimable.length, 2);
  assert.deepEqual(snap.claimable.map((x) => x.recordId).sort(), ["rec-1", "rec-2"]);
  assert.equal(snap.claimable.every((x) => x.claimable && x.status === "claimable"), true);
});

test("default monitoring only performs read-only GET requests", async (t) => {
  const calls: Array<{ method: string; path: string }> = [];
  t.mock.method(globalThis, "fetch", async (input: string | URL, init: RequestInit = {}) => {
    const url = new URL(input);
    const method = init.method ?? "GET";
    calls.push({ method, path: url.pathname });
    return responses()(url, init);
  });
  const snap = await runWelfareOnce({ now: day });
  assert.equal(snap.ok, true);
  assert.equal(calls.every((x) => x.method === "GET"), true);
  // 4 个签到/福利记录接口 + 积分余额 + 任务中心首页 + 已加入社群。
  assert.equal(calls.length, 7);
  for (const path of [
    "/moat/10086/n/a/csd/reward/config",
    "/moat/10086/n/a/app/bs/csd-task/in/v2/page",
    "/moat/10086/n/a/csd_community/h5/community/joined",
  ]) {
    assert.equal(calls.some((x) => x.path === path), true, path);
  }
  assert.equal(readWelfareSnapshot()?.checkin?.accumulateDays, 424);
  assert.equal(JSON.parse(fs.readFileSync(getWelfareFile(), "utf8")).snapshot.checkin.continuousDays, 2);
});

test("auto compensate and auto claim are opt-in and idempotent per day/record", async (t) => {
  process.env.NIO_WELFARE_AUTO_COMPENSATE = "1";
  process.env.NIO_WELFARE_AUTO_CLAIM = "1";
  const posts: Array<{ method: string; path: string; body: string | null; contentType: string | null }> = [];
  t.mock.method(globalThis, "fetch", async (input: string | URL, init: RequestInit = {}) => {
    const url = new URL(input);
    const method = init.method ?? "GET";
    const headers = new Headers(init.headers);
    if (method !== "GET") {
      posts.push({
        method,
        path: url.pathname,
        body: typeof init.body === "string" ? init.body : null,
        contentType: headers.get("content-type"),
      });
    }
    return responses({ canCompensate: true, claimable: true })(url, init);
  });
  const first = await runWelfareOnce({ now: day });
  assert.equal(first.auto.lastCompensateDay, "2026-12-23");
  assert.deepEqual(first.auto.claimedRecordIds, ["rec-1"]);
  assert.equal(posts.length, 2);
  assert.equal(posts[0].path.endsWith("/c/award_cn/reparation"), true);
  assert.equal(posts[1].path.endsWith("/n/a/app/bs/csd-task/in/v2/award/receive"), true);
  assert.deepEqual(JSON.parse(posts[1].body ?? "{}"), { completed_id: "rec-1" });
  assert.equal(posts[1].contentType?.includes("application/json"), true);

  const second = await runWelfareOnce({ now: day });
  assert.equal(second.auto.lastCompensateDay, "2026-12-23");
  assert.deepEqual(second.auto.claimedRecordIds, ["rec-1"]);
  assert.equal(posts.length, 2, "same day and same record must not POST again");
});

test("desktop session is allowed to access welfare gateway routes", async (t) => {
  const login = new NioSession(async () => null, () => {});
  login.connect({ token: "test-desktop-welfare", userId: "one", expiresAt: null });
  setDesktopSession(login);
  const authHeaders: Array<string | null> = [];
  t.mock.method(globalThis, "fetch", async (input: string | URL, init: RequestInit = {}) => {
    const url = new URL(input);
    authHeaders.push(new Headers(init.headers).get("authorization"));
    return responses()(url, init);
  });
  const snap = await fetchWelfareSnapshot(day);
  assert.equal(snap.ok, true);
  assert.equal(authHeaders.length, 7);
  assert.equal(authHeaders.every((x) => x === "Bearer test-desktop-welfare"), true);
});

test("app server exposes cached welfare snapshot and manual refresh route", async (t) => {
  const realFetch = globalThis.fetch;
  t.mock.method(globalThis, "fetch", async (input: string | URL, init: RequestInit = {}) => {
    const url = new URL(input);
    if (url.hostname === "127.0.0.1" || url.hostname === "localhost") return realFetch(input, init);
    return responses()(url, init);
  });
  const dataDir = path.join(dir, "server-data");
  const envFile = path.join(dir, "server-config.env");
  const handle = await startAppServer({ staticDir: dir, dataDir, envFile });
  const base = `http://127.0.0.1:${handle.port}`;
  try {
    const before = await realFetch(`${base}/api/welfare`);
    assert.equal(before.status, 200);
    assert.equal((await before.json()).welfare, null);
    const refreshed = await realFetch(`${base}/api/welfare/refresh`, { method: "POST" });
    assert.equal(refreshed.status, 200);
    const body = await refreshed.json() as { ok: boolean; welfare: { checkin?: { accumulateDays?: number } } };
    assert.equal(body.ok, true);
    assert.equal(body.welfare.checkin?.accumulateDays, 424);
    const cached = await (await realFetch(`${base}/api/welfare`)).json() as { welfare: { checkin?: { continuousDays?: number } } };
    assert.equal(cached.welfare.checkin?.continuousDays, 2);
  } finally {
    await handle.close();
  }
});

test("已领取的不再算待领，已过期的不再列为盲盒，已领未开的盲盒保留", () => {
  const snap = buildWelfareSnapshotFromResponses(
    {
      checkinInfo: { result_code: "success", data: { checked_in: true, continuous_checkin_days: 2 } },
      taskHome: { result_code: "success", data: {} },
      inProgress: { result_code: "success", data: [] },
      completed: {
        result_code: "success",
        data: {
          items: [
            // 蔚来在领取后仍回 step_status=2，只把 record_status 置 1，过期时间也不会变
            { id: "t-claimed", name: "已领过", award_name: "盲盒", step_status: 2, record_status: 1, record_id: "rec-claimed", award_type: "lottery", award_id: "plan-claimed", expire_time: day.getTime() + 86_400_000 },
            // 已过期但状态没变
            { id: "t-expired", name: "已过期", award_name: "盲盒", step_status: 2, record_status: 0, record_id: "rec-expired", award_type: "lottery", award_id: "plan-expired", expire_time: day.getTime() - 86_400_000 },
            // 真正待领
            { id: "t-live", name: "待领取", award_name: "盲盒", step_status: 2, record_status: 0, record_id: "rec-live", award_type: "lottery", award_id: "plan-live", expire_time: day.getTime() + 86_400_000 },
          ],
        },
      },
    },
    day,
  );
  assert.deepEqual(snap.claimable.map((x) => x.recordId), ["rec-live"]);
  // 奖励领了不等于盲盒开了，record_status=1 但未过期的仍要留着提示开盒
  assert.deepEqual(snap.boxes.map((x) => x.planId), ["plan-claimed", "plan-live"]);
});

test("开启自动领取后，已领记录 id 会从待领里滤掉", async () => {
  process.env.NIO_WELFARE_AUTO_CLAIM = "1";
  fs.mkdirSync(process.env.NIO_DATA_DIR!, { recursive: true });
  fs.writeFileSync(getWelfareFile(), JSON.stringify({ snapshot: {
    ok: true, at: day.getTime(), error: null, checkin: null, calendar: [], tasks: [],
    claimable: [],
    boxes: [],
    center: { credit: 0, medals: [], tasks: [], communities: [] },
    auto: { claimedRecordIds: ["rec-1"], failedClaims: {}, openedBoxes: [], failedOpens: {}, browsedTasks: {}, receivedGroupBoxes: [], checkedInActivities: {}, lastCompensateDay: null, lastAction: null, lastActionAt: null },
  } }));
  const snap = await runWelfareOnce({ now: day });
  assert.equal(snap.claimable.some((x) => x.recordId === "rec-1"), false);
});
