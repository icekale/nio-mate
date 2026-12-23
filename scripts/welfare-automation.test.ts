import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test, { after, beforeEach } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { runWelfareOnce } from "./fetch-welfare.js";
import { parseActivityScenes } from "./nio-activity.js";
import { parseGroupBoxLink, parseLandingBox } from "./nio-mystery-box.js";
import { setDesktopSession } from "./nio-session.js";
import { parseBrowseTarget } from "./nio-welfare.js";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-welfare-automation-"));
const day = new Date(2026, 11, 23, 10, 0, 0);
const now = day.getTime();
const PAGE_PATH = "/moat/10086/n/a/app/bs/csd-task/in/v2/page";
const DRAW_PATH = "/moat/10086/n/a/app/bs/csd-task/in/v2/task/draw";
const EVENT_PATH = "/moat/10086/n/c/app/event/sync";
const DETAIL_PATH = "/moat/10086/n/a/app/bs/csd-task/in/v2/detail";
const RECEIVE_PATH = "/moat/10086/n/a/app/bs/csd-task/in/v2/award/receive";
const PLAN_PATH = "/moat/2001244/n/a/app/interact/lottery/plan_info";
const OPEN_PATH = "/moat/2001244/n/a/app/interact/mystery_box/open";
const LANDING_PATH = "/moat/2001244/app/api/mercury/v1/landing-page/boxes";
const LANDING_BATCH_PATH = "/moat/2001244/app/api/mercury/v1/landing-page/open-box/batch";
const LANDING_SINGLE_PATH = "/moat/2001244/app/api/mercury/v1/landing-page/open-box";
const GROUP_RECEIVE_PATH = "/moat/2001248/v1/in/group-mystery-box/receive";
const CHECKIN_PATH = "/moat/10086/n/a/csd-activity/checkin";

const BROWSE_LINK =
  "https://app.nio.com/app/community_content_h5/module_10050/content?id=776951024135101&type=article&is_nav_show=false&wv=lg&ruleName=nio-community-h5.nio-community-h5.pgc-browse-task-rule-set";

interface Call {
  method: string;
  path: string;
  body: string | null;
}

interface Scenario {
  achieved?: boolean;
  drawn?: boolean;
  batchFails?: boolean;
  registered?: boolean;
  offline?: boolean;
  checkInOk?: boolean;
}

function gateway(scenario: Scenario) {
  let reported = 0;
  return (url: URL, _method: string, body: string | null) => {
    if (url.pathname === PAGE_PATH) {
      const finished = reported > 0 && scenario.achieved !== false
        ? { id: "rec-browse", status: 0, expire_time: now + 86_400_000 }
        : undefined;
      return {
        result_code: "success",
        data: {
          total: 1,
          has_more: false,
          items: [
            {
              id: "task-browse",
              name: "浏览「限时赢乐道L90」推文",
              award_name: "2积分",
              award_type: "normal_prize",
              award_id: "award-browse",
              times: 1,
              finished_times: 0,
              start_time: now - 86_400_000,
              end_time: now + 86_400_000,
              link: BROWSE_LINK,
              ...(finished ? { finished_task: finished } : {}),
            },
          ],
        },
      };
    }
    if (url.pathname === DRAW_PATH) return { result_code: "success", data: {} };
    if (url.pathname === "/moat/10086/n/c/csd-config/config") {
      return { result_code: "success", data: JSON.stringify({ duration: 15000, type: "content", isReadComplate: true }) };
    }
    if (url.pathname === EVENT_PATH) {
      reported += 1;
      return { result_code: "success", message: "success" };
    }
    if (url.pathname === DETAIL_PATH) {
      const finished = reported > 0 && scenario.achieved !== false
        ? { id: "rec-browse", status: 0, expire_time: now + 86_400_000 }
        : undefined;
      return {
        result_code: "success",
        data: {
          id: "task-browse",
          name: "浏览「限时赢乐道L90」推文",
          award_name: "2积分",
          award_type: "normal_prize",
          award_id: "award-browse",
          times: 1,
          end_time: now + 86_400_000,
          link: BROWSE_LINK,
          task_record_list: [scenario.drawn === false ? { id: "task-browse", step_status: 0 } : { id: "task-browse", step_status: 1 }],
          ...(finished ? { finished_task: finished } : {}),
        },
      };
    }
    if (url.pathname === RECEIVE_PATH) return { result_code: "success", data: { task_name: "浏览任务" } };
    if (url.pathname === PLAN_PATH) {
      return { result_code: "success", data: { id: "plan-group", name: "群聊盲盒", template_type: "mystery_box", status: 1, remain_times: 1 } };
    }
    if (url.pathname === OPEN_PATH) {
      return { result_code: "success", data: { drawing_id: "d-1", prize_id: "p-1", show_name: "换电券", prize_type: "coupon" } };
    }
    if (url.pathname === "/moat/2001244/n/a/app/interact/mystery_box/receive") return { result_code: "success", data: { issue_status: 2 } };
    if (url.pathname === LANDING_PATH) {
      return { result_code: "success", data: { total: 2, result: [{ box_code: "box-1", show_name: "盲盒一" }, { box_code: "box-2", show_name: "盲盒二" }] } };
    }
    if (url.pathname === LANDING_BATCH_PATH) {
      if (scenario.batchFails) return { result_code: "server_error", message: "批量接口不可用" };
      return {
        result_code: "success",
        data: {
          list: [
            { box_code: "box-1", prize_id: "p-1", prize_type: "coupon", show_name: "换电券", fail_stage: 0 },
            { box_code: "box-2", fail_stage: 1 },
          ],
        },
      };
    }
    if (url.pathname === LANDING_SINGLE_PATH) {
      const boxCode = String(JSON.parse(body ?? "{}").box_code ?? "");
      return boxCode === "box-1"
        ? { result_code: "success", data: { box_code: boxCode, prize_id: "p-1", prize_type: "coupon", show_name: "换电券", fail_stage: 0 } }
        : { result_code: "success", data: { box_code: boxCode, fail_stage: 1 } };
    }
    if (url.pathname === GROUP_RECEIVE_PATH) {
      return { result_code: "success", data: { is_issuer: false, is_drew_lottery: false, remain_draw_times: 1, is_received: false } };
    }
    if (url.pathname === "/moat/10086/n/a/csd-activity/collection/my_detail") {
      return scenario.registered === false
        ? { result_code: "INVALID_READ", message: "无报名详情" }
        : { result_code: "success", data: { participation_id: "rid-1" } };
    }
    if (url.pathname === "/moat/10086/n/a/csd-activity/collection/participation/detail") {
      return {
        result_code: "success",
        data: {
          title: "线上活动",
          activity_list: [
            { activity_id: "scene-ended", activity_name: "已结束场次", start_time: now / 1000 - 7200, end_time: now / 1000 - 3600 },
            { activity_id: "scene-live", activity_name: "进行中场次", start_time: now / 1000 - 3600, end_time: now / 1000 + 3600 },
          ],
        },
      };
    }
    if (url.pathname === "/moat/2001244/n/a/csd-activity/collection/list") {
      return {
        result_code: "success",
        data: {
          has_more: false,
          blocks: [
            { detail: { activity_collection_id: "act-1", title: "线上活动", online: true } },
            { detail: { activity_collection_id: "act-2", title: "线下活动", online: false } },
          ],
        },
      };
    }
    if (url.pathname === "/moat/10086/n/a/csd-activity/collection/detail") {
      return {
        result_code: "success",
        data: {
          title: "线上活动",
          online: scenario.offline !== true,
          checkin_start_time: now / 1000 - 7200,
          checkin_end_time: now / 1000 + 7200,
        },
      };
    }
    if (url.pathname === CHECKIN_PATH) {
      return scenario.checkInOk === false
        ? { result_code: "success", data: { action_result: false, result_code: "UNKNOWN_ERROR", checkin_credit: 0 } }
        : { result_code: "success", data: { action_result: true, checkin_credit: 20 } };
    }
    if (url.pathname.endsWith("/n/c/user/checkin/info")) {
      return { result_code: "success", data: { checked_in: true, can_compensate: false, continuous_checkin_days: 3 } };
    }
    if (url.pathname.endsWith("/n/c/award/task/home")) {
      return { result_code: "success", data: { calender: [], check_in_info: { checked_in: true, continuous_days: 3 } } };
    }
    if (url.pathname.endsWith("/welfare/task/in_progress")) return { result_code: "success", data: [] };
    if (url.pathname.endsWith("/completed/page")) return { result_code: "success", data: { items: [] } };
    return { result_code: "success", data: {} };
  };
}

function mockGateway(
  t: { mock: { method: (target: object, key: string, impl: unknown) => void } },
  scenario: Scenario = {},
): Call[] {
  const calls: Call[] = [];
  const respond = gateway(scenario);
  t.mock.method(globalThis, "fetch", async (input: string | URL, init: RequestInit = {}) => {
    const url = new URL(input);
    const method = init.method ?? "GET";
    calls.push({ method, path: url.pathname, body: typeof init.body === "string" ? init.body : null });
    return Response.json(respond(url, method, typeof init.body === "string" ? init.body : null));
  });
  return calls;
}

function run(extra: { sleep?: (ms: number) => Promise<void> } = {}) {
  return runWelfareOnce({
    now: day,
    pauseMs: () => 0,
    blackbox: async () => "bb-1",
    sleep: extra.sleep ?? (async () => {}),
  });
}

beforeEach(() => {
  process.env.NIO_APP_MODE = "electron";
  process.env.NIO_DATA_DIR = fs.mkdtempSync(path.join(dir, "data-"));
  process.env.NIO_CHECKIN_ACCESS_TOKEN = "test-automation-login";
  for (const key of [
    "NIO_WELFARE_AUTO_COMPENSATE",
    "NIO_WELFARE_AUTO_CLAIM",
    "NIO_WELFARE_AUTO_CLAIM_CENTER",
    "NIO_WELFARE_AUTO_BROWSE",
    "NIO_MYSTERY_BOX_AUTO_OPEN",
    "NIO_GROUP_BOX_AUTO_RECEIVE",
    "NIO_GROUP_BOX_LINKS",
    "NIO_LANDING_BOX_AUTO_OPEN",
    "NIO_ACTIVITY_AUTO_CHECKIN",
    "NIO_ACTIVITY_IDS",
  ]) delete process.env[key];
  setDesktopSession(null);
});

after(async () => {
  setDesktopSession(null);
  await delay(450);
  fs.rmSync(dir, { recursive: true, force: true });
});

test("parses browse targets, group box links, landing boxes and activity scenes", () => {
  const target = parseBrowseTarget(BROWSE_LINK);
  assert.deepEqual(target, {
    contentId: "776951024135101",
    subType: "article",
    ruleName: "nio-community-h5.nio-community-h5.pgc-browse-task-rule-set",
    scene: "browse_content",
  });
  assert.equal(parseBrowseTarget("https://app.nio.com/app/community_content_h5/module_10050/content?id=42&type=video")?.scene, "browse_video");
  assert.equal(parseBrowseTarget("https://app.nio.com/app/web/v2/share_topic?id=1"), null);
  assert.equal(parseBrowseTarget("https://evil.example.com/content?id=1"), null);
  assert.equal(parseBrowseTarget(""), null);

  const link = parseGroupBoxLink(
    "https://app.nio.com/app/community_app_h5/module_10018/lottery_draw/group_chat/receive_detail?mystery_box_instance_id=1001&source=x&group_id=c-room-1&drawing_task_id=plan-9",
  );
  assert.deepEqual(link, { groupId: "c-room-1", instanceId: "1001", planId: "plan-9" });
  assert.deepEqual(parseGroupBoxLink("c-room-1 1002 plan-8"), { groupId: "c-room-1", instanceId: "1002", planId: "plan-8" });
  assert.equal(parseGroupBoxLink("only-one"), null);
  assert.equal(parseGroupBoxLink("c-room-1 inst-2"), null, "instance ids are numeric");

  assert.deepEqual(parseLandingBox({ box_code: "box-1", show_name: "盲盒一" }), { boxCode: "box-1", name: "盲盒一" });
  assert.equal(parseLandingBox({ show_name: "无编码" }), null);
  assert.deepEqual(parseActivityScenes({ activity_list: [{ activity_id: "s-1", activity_name: "场次", start_time: 100, end_time: 200 }] }), [
    { id: "s-1", name: "场次", startAt: 100_000, endAt: 200_000 },
  ]);
});

test("browse tasks are opt-in and report the event after the configured dwell time", async (t) => {
  const idle = mockGateway(t);
  await run();
  assert.equal(idle.some((call) => call.path === DRAW_PATH || call.path === EVENT_PATH), false);

  process.env.NIO_WELFARE_AUTO_BROWSE = "1";
  process.env.NIO_WELFARE_AUTO_CLAIM_CENTER = "1";
  const calls = mockGateway(t, { drawn: false });
  const waits: number[] = [];
  const snapshot = await run({ sleep: async (ms) => { waits.push(ms); } });
  assert.deepEqual(waits.slice(0, 1), [15000]);
  const draw = calls.find((call) => call.path === DRAW_PATH);
  assert.deepEqual(JSON.parse(draw?.body ?? "{}"), { task_id: "task-browse" });
  const event = calls.find((call) => call.path === EVENT_PATH);
  const payload = JSON.parse(event?.body ?? "{}");
  assert.equal(payload.scene_code, "browse_content");
  assert.deepEqual(payload.biz_data, { content_id: "776951024135101", base_type: "pgc", sub_type: "article", source: "" });
  assert.equal(typeof payload.time, "number");
  assert.equal(snapshot.auto.browsedTasks["task-browse"], 1);
  assert.equal(calls.some((call) => call.path === RECEIVE_PATH), true, "the achieved task is claimed in the same run");
  assert.match(snapshot.auto.lastAction ?? "", /已领取|已完成浏览/);
});

test("an already drawn browse task is not drawn again", async (t) => {
  process.env.NIO_WELFARE_AUTO_BROWSE = "1";
  const calls = mockGateway(t, { drawn: true });
  const snapshot = await run();
  assert.equal(calls.some((call) => call.path === DRAW_PATH), false);
  assert.equal(calls.filter((call) => call.path === EVENT_PATH).length, 1);
  assert.equal(snapshot.auto.browsedTasks["task-browse"], 1);

  const fresh = mockGateway(t, { drawn: false });
  await run();
  assert.deepEqual(JSON.parse(fresh.find((call) => call.path === DRAW_PATH)?.body ?? "{}"), { task_id: "task-browse" });
});

test("a browse report that never completes stops after two attempts", async (t) => {
  process.env.NIO_WELFARE_AUTO_BROWSE = "1";
  for (let attempt = 1; attempt <= 3; attempt++) {
    const calls = mockGateway(t, { achieved: false });
    const snapshot = await run();
    const reports = calls.filter((call) => call.path === EVENT_PATH).length;
    assert.equal(reports, attempt <= 2 ? 1 : 0);
    assert.equal(snapshot.auto.browsedTasks["task-browse"], Math.min(attempt, 2));
  }
});

test("landing page boxes open in one batch and fall back to single opens", async (t) => {
  process.env.NIO_LANDING_BOX_AUTO_OPEN = "1";
  const batch = mockGateway(t);
  const first = await run();
  const batchCall = batch.find((call) => call.path === LANDING_BATCH_PATH);
  assert.deepEqual(JSON.parse(batchCall?.body ?? "{}"), { box_codes: "box-1,box-2" });
  assert.deepEqual(first.auto.openedBoxes.map((box) => [box.planId, box.prize, box.received]), [["landing:box-1", "换电券", true]]);
  assert.match(first.error ?? "", /box-2/);

  const fallback = mockGateway(t, { batchFails: true });
  const second = await run();
  assert.equal(fallback.filter((call) => call.path === LANDING_SINGLE_PATH).length, 2);
  assert.equal(second.auto.openedBoxes.at(-1)?.planId, "landing:box-1");
  assert.match(second.error ?? "", /box-2/);
});

test("group box links are received once and handed to the auto open step", async (t) => {
  process.env.NIO_GROUP_BOX_AUTO_RECEIVE = "1";
  process.env.NIO_MYSTERY_BOX_AUTO_OPEN = "1";
  process.env.NIO_GROUP_BOX_LINKS = `${BROWSE_LINK.replace("community_content_h5/module_10050/content?id=776951024135101&type=article&is_nav_show=false&wv=lg&ruleName=nio-community-h5.nio-community-h5.pgc-browse-task-rule-set", "community_app_h5/module_10018/lottery_draw/group_chat/receive_detail?mystery_box_instance_id=1001&source=x&group_id=c-room-1&drawing_task_id=plan-group")}`;
  const calls = mockGateway(t);
  const snapshot = await run();
  const receive = calls.find((call) => call.path === GROUP_RECEIVE_PATH);
  assert.deepEqual(JSON.parse(receive?.body ?? "{}"), { group_id: "c-room-1", mystery_box_instance_id: "1001" });
  const open = calls.find((call) => call.path === OPEN_PATH);
  assert.equal(JSON.parse(open?.body ?? "{}").plan_id, "plan-group");
  assert.deepEqual(snapshot.auto.receivedGroupBoxes, ["1001"]);
  assert.deepEqual(snapshot.auto.openedBoxes.map((box) => box.planId), ["plan-group"]);

  const again = mockGateway(t);
  await run();
  assert.equal(again.some((call) => call.path === GROUP_RECEIVE_PATH), false, "a received instance is not received twice");
});

test("activity check-in only runs for registered activities and once per scene and day", async (t) => {
  process.env.NIO_ACTIVITY_AUTO_CHECKIN = "1";
  process.env.NIO_ACTIVITY_IDS = "act-1";
  const skipped = mockGateway(t, { registered: false });
  await run();
  assert.equal(skipped.some((call) => call.path === CHECKIN_PATH), false);

  const offline = mockGateway(t, { offline: true });
  await run();
  assert.equal(offline.some((call) => call.path === CHECKIN_PATH), false, "offline activities are never checked in");

  const calls = mockGateway(t);
  const snapshot = await run();
  const checkins = calls.filter((call) => call.path === CHECKIN_PATH);
  assert.equal(checkins.length, 1, "only the scene that has not ended is attempted");
  assert.equal(new URL(`http://x${checkins[0].path}`).pathname, CHECKIN_PATH);
  assert.equal(snapshot.auto.checkedInActivities["scene-live"], "2026-12-23");
  assert.match(snapshot.auto.lastAction ?? "", /活动签到/);

  const again = mockGateway(t);
  await run();
  assert.equal(again.some((call) => call.path === CHECKIN_PATH), false);
});

test("online activities are discovered from the feed when no ids are configured", async (t) => {
  process.env.NIO_ACTIVITY_AUTO_CHECKIN = "1";
  const calls = mockGateway(t);
  const snapshot = await run();
  assert.equal(calls.some((call) => call.path === "/moat/2001244/n/a/csd-activity/collection/list"), true);
  assert.equal(calls.filter((call) => call.path === CHECKIN_PATH).length, 1, "only the online activity is attempted");
  assert.equal(snapshot.auto.checkedInActivities["scene-live"], "2026-12-23");
});
