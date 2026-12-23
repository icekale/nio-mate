import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test, { after, beforeEach } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { readWelfareSnapshot, runWelfareOnce } from "./fetch-welfare.js";
import { getMysteryBoxBlackbox, lotteryPageUrl, tongdunLoaderScript } from "./mystery-box-blackbox.js";
import { needsPrizeReceive, parseMysteryBoxPlan, parseMysteryBoxPrize } from "./nio-mystery-box.js";
import { setDesktopSession } from "./nio-session.js";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-mystery-box-"));
const day = new Date(2026, 11, 23, 10, 0, 0);
const OPEN_PATH = "/moat/2001244/n/a/app/interact/mystery_box/open";
const RECEIVE_PATH = "/moat/2001244/n/a/app/interact/mystery_box/receive";
const PLAN_PATH = "/moat/2001244/n/a/app/interact/lottery/plan_info";

interface Call {
  method: string;
  path: string;
  blackbox: string | null;
  body: string | null;
}

interface GatewayOptions {
  plan?: Record<string, unknown> | null;
  open?: Array<Record<string, unknown>>;
  receive?: Record<string, unknown>;
}

const couponPrize = (id: string) => ({
  result_code: "success",
  data: { drawing_id: `drawing-${id}`, prize_id: `prize-${id}`, show_name: `奖品${id}`, prize_type: "coupon", issue_status: 1 },
});

function gateway(options: GatewayOptions) {
  let opened = 0;
  return (url: URL, method: string) => {
    if (url.pathname === PLAN_PATH) {
      return options.plan === null
        ? { result_code: "server_error", message: "活动不存在" }
        : { result_code: "success", data: options.plan ?? { id: "plan-1", name: "签到盲盒", template_type: "mystery_box", status: 1, remain_times: 2 } };
    }
    if (url.pathname === OPEN_PATH && method === "POST") {
      const script = options.open ?? [couponPrize("1"), couponPrize("2")];
      return script[Math.min(opened++, script.length - 1)];
    }
    if (url.pathname === RECEIVE_PATH && method === "POST") {
      return options.receive ?? { result_code: "success", data: { issue_status: 2 } };
    }
    if (url.pathname.endsWith("/n/c/user/checkin/info")) {
      return { result_code: "success", data: { checked_in: true, can_compensate: false, continuous_checkin_days: 3 } };
    }
    if (url.pathname.endsWith("/n/c/award/task/home")) {
      return { result_code: "success", data: { calender: [], check_in_info: { checked_in: true, continuous_days: 3 } } };
    }
    if (url.pathname.endsWith("/welfare/task/in_progress")) return { result_code: "success", data: [] };
    if (url.pathname.endsWith("/completed/page")) {
      return {
        result_code: "success",
        data: {
          items: [
            {
              id: "task-box",
              name: "活动签到",
              award_name: "签到盲盒",
              award_type: "lottery",
              award_id: "plan-1",
              step_status: 3,
              record_status: 1,
              record_id: "rec-box",
            },
          ],
        },
      };
    }
    return { result_code: "success", data: {} };
  };
}

function mockGateway(t: { mock: { method: (target: object, key: string, impl: unknown) => void } }, options: GatewayOptions = {}): Call[] {
  const calls: Call[] = [];
  const respond = gateway(options);
  t.mock.method(globalThis, "fetch", async (input: string | URL, init: RequestInit = {}) => {
    const url = new URL(input);
    const method = init.method ?? "GET";
    calls.push({
      method,
      path: url.pathname,
      blackbox: new Headers(init.headers).get("black-box"),
      body: typeof init.body === "string" ? init.body : null,
    });
    return Response.json(respond(url, method));
  });
  return calls;
}

function run(blackboxValues = ["bb-1", "bb-2", "bb-3"]) {
  let used = 0;
  return runWelfareOnce({
    now: day,
    pauseMs: () => 0,
    blackbox: async () => blackboxValues[Math.min(used++, blackboxValues.length - 1)],
  });
}

beforeEach(() => {
  process.env.NIO_APP_MODE = "electron";
  process.env.NIO_DATA_DIR = fs.mkdtempSync(path.join(dir, "data-"));
  process.env.NIO_CHECKIN_ACCESS_TOKEN = "test-mystery-box-login";
  delete process.env.NIO_WELFARE_AUTO_COMPENSATE;
  delete process.env.NIO_WELFARE_AUTO_CLAIM;
  delete process.env.NIO_MYSTERY_BOX_AUTO_OPEN;
  delete process.env.NIO_MYSTERY_BOX_CHANNEL;
  delete process.env.NIO_MYSTERY_BOX_BLACKBOX;
  setDesktopSession(null);
});

after(async () => {
  setDesktopSession(null);
  await delay(450);
  fs.rmSync(dir, { recursive: true, force: true });
});

test("parses plans, prizes and decides which prizes can be received automatically", () => {
  const plan = parseMysteryBoxPlan({
    id: "152111040125301",
    name: "蔚来之夏首次活动签到盲盒",
    template_type: "mystery_box",
    status: 1,
    remain_times: "2",
    start_time: 1781679600,
    end_time: 1788278340,
    campaign_code: "A3UuvCQN",
  });
  assert.deepEqual(plan, {
    id: "152111040125301",
    name: "蔚来之夏首次活动签到盲盒",
    templateType: "mystery_box",
    status: 1,
    remainTimes: 2,
    startAt: 1781679600000,
    endAt: 1788278340000,
    campaignCode: "A3UuvCQN",
  });
  assert.equal(parseMysteryBoxPlan({ name: "无 id" }), null);

  const coupon = parseMysteryBoxPrize({ drawing_id: "d-1", prize_id: "p-1", show_name: "换电券", prize_type: "coupon" });
  assert.equal(coupon?.drawingId, "d-1");
  assert.equal(needsPrizeReceive(coupon!), true);
  const mall = parseMysteryBoxPrize({ drawing_id: "d-2", prize_id: "p-2", show_name: "收纳箱", prize_type: "mall" });
  assert.equal(needsPrizeReceive(mall!), false);
  const thanks = parseMysteryBoxPrize({ show_name: "谢谢参与" });
  assert.equal(needsPrizeReceive(thanks!), false);
  assert.equal(parseMysteryBoxPrize(null), null);
});

test("replicates the H5 Tongdun loader and page entry", async () => {
  const script = tongdunLoaderScript(5000);
  assert.match(script, /window\._fmOpt/);
  assert.match(script, /partner: "nio"/);
  assert.match(script, /appName: "community-app-h5"/);
  assert.match(script, /fpHost: host/);
  assert.match(script, /var host = "https:\/\/palm\.nio\.com"/);
  assert.match(script, /host \+ "\/static\/fm\.js\?t="/);
  assert.match(script, /success: function \(blackbox\)/);

  const url = new URL(lotteryPageUrl("plan-1"));
  assert.equal(url.origin, "https://app.nio.com");
  assert.equal(url.pathname, "/app/community_app_h5/module_10018/lottery_draw/lottery_page");
  assert.equal(url.searchParams.get("drawing_task_id"), "plan-1");

  process.env.NIO_MYSTERY_BOX_BLACKBOX = "manual-box";
  assert.equal(await getMysteryBoxBlackbox({ planId: "plan-1" }), "manual-box");
});

test("auto open is opt-in and opens every remaining box with a fresh Black-Box", async (t) => {
  const idle = mockGateway(t);
  await run();
  assert.equal(idle.some((call) => call.path.startsWith("/moat/2001244/")), false);

  process.env.NIO_MYSTERY_BOX_AUTO_OPEN = "1";
  const calls = mockGateway(t);
  const snapshot = await run();
  const opens = calls.filter((call) => call.path === OPEN_PATH);
  const receives = calls.filter((call) => call.path === RECEIVE_PATH);
  assert.equal(opens.length, 2);
  assert.deepEqual(opens.map((call) => call.blackbox), ["bb-1", "bb-2"]);
  assert.deepEqual(opens.map((call) => JSON.parse(call.body ?? "{}")), [
    { plan_id: "plan-1", channel_source: "Android" },
    { plan_id: "plan-1", channel_source: "Android" },
  ]);
  assert.deepEqual(receives.map((call) => JSON.parse(call.body ?? "{}")), [
    { mystery_box_id: "drawing-1" },
    { mystery_box_id: "drawing-2" },
  ]);
  assert.equal(snapshot.auto.openedBoxes.length, 2);
  assert.deepEqual(snapshot.auto.openedBoxes.map((box) => [box.prize, box.received]), [["奖品1", true], ["奖品2", true]]);
  assert.deepEqual(snapshot.boxes.map((box) => box.planId), ["plan-1"]);
  assert.equal(readWelfareSnapshot()?.auto.openedBoxes.length, 2);
});

test("physical prizes stay for the App and an exhausted plan stops without retrying", async (t) => {
  process.env.NIO_MYSTERY_BOX_AUTO_OPEN = "1";
  const mall = mockGateway(t, {
    plan: { id: "plan-1", name: "签到盲盒", template_type: "mystery_box", status: 1, remain_times: 1 },
    open: [{ result_code: "success", data: { drawing_id: "d-mall", prize_id: "p-mall", show_name: "收纳箱", prize_type: "mall" } }],
  });
  const first = await run();
  assert.equal(mall.filter((call) => call.path === RECEIVE_PATH).length, 0);
  assert.deepEqual(first.auto.openedBoxes.map((box) => [box.prize, box.received]), [["收纳箱", false]]);

  const exhausted = mockGateway(t, {
    plan: { id: "plan-1", name: "签到盲盒", template_type: "mystery_box", status: 1, remain_times: 1 },
    open: [{ result_code: "exceed_times", message: "已无抽奖次数" }],
  });
  const failed = await run();
  assert.equal(exhausted.filter((call) => call.path === OPEN_PATH).length, 1);
  assert.deepEqual(failed.auto.openedBoxes.map((box) => box.prize), ["收纳箱"], "no new prize is recorded");
  assert.equal(typeof failed.auto.failedOpens["plan-1"], "number");
  assert.match(failed.error ?? "", /已无抽奖次数/);

  const again = mockGateway(t, {
    plan: { id: "plan-1", name: "签到盲盒", template_type: "mystery_box", status: 1, remain_times: 1 },
    open: [{ result_code: "exceed_times", message: "已无抽奖次数" }],
  });
  await run();
  assert.equal(again.filter((call) => call.path === OPEN_PATH).length, 0, "cooldown must suppress the retry");
});

test("a transient failure retries once with a new Black-Box and expired plans are skipped", async (t) => {
  process.env.NIO_MYSTERY_BOX_AUTO_OPEN = "1";
  const busy = mockGateway(t, {
    plan: { id: "plan-1", name: "签到盲盒", template_type: "mystery_box", status: 1, remain_times: 1 },
    open: [{ result_code: "system_is_busy", message: "系统繁忙" }, couponPrize("1")],
  });
  const snapshot = await run();
  const opens = busy.filter((call) => call.path === OPEN_PATH);
  assert.deepEqual(opens.map((call) => call.blackbox), ["bb-1", "bb-2"]);
  assert.equal(snapshot.auto.openedBoxes.length, 1);
  assert.deepEqual(snapshot.auto.failedOpens, {});

  const expired = mockGateway(t, {
    plan: { id: "plan-1", name: "签到盲盒", template_type: "mystery_box", status: 2, remain_times: 1 },
  });
  const skipped = await run();
  assert.equal(expired.some((call) => call.path === OPEN_PATH), false);
  assert.deepEqual(skipped.auto.openedBoxes.map((box) => box.prize), ["奖品1"], "an ended plan adds nothing");
  assert.deepEqual(skipped.auto.failedOpens, {});
});

test("a claim response that grants a box is opened in the same run", async (t) => {
  process.env.NIO_MYSTERY_BOX_AUTO_OPEN = "1";
  process.env.NIO_WELFARE_AUTO_CLAIM = "1";
  const calls: Call[] = [];
  const respond = gateway({
    plan: { id: "plan-9", name: "新盲盒", template_type: "mystery_box", status: 1, remain_times: 1 },
    open: [couponPrize("9")],
  });
  t.mock.method(globalThis, "fetch", async (input: string | URL, init: RequestInit = {}) => {
    const url = new URL(input);
    const method = init.method ?? "GET";
    calls.push({ method, path: url.pathname, blackbox: new Headers(init.headers).get("black-box"), body: typeof init.body === "string" ? init.body : null });
    if (url.pathname.endsWith("/completed/page")) {
      return Response.json({
        result_code: "success",
        data: { items: [{ id: "task-new", name: "新任务", award_name: "新盲盒", award_type: "lottery", award_id: "plan-9", step_status: 2, record_status: 0, record_id: "rec-new" }] },
      });
    }
    if (url.pathname.endsWith("/n/a/app/bs/csd-task/in/v2/award/receive")) {
      return Response.json({ result_code: "success", data: { task_name: "新任务", award_type: "lottery", award_id: "plan-9" } });
    }
    return Response.json(respond(url, method));
  });
  const snapshot = await run();
  assert.equal(calls.some((call) => call.path.endsWith("/n/a/app/bs/csd-task/in/v2/award/receive")), true);
  const opens = calls.filter((call) => call.path === OPEN_PATH);
  assert.equal(opens.length, 1);
  assert.equal(JSON.parse(opens[0].body ?? "{}").plan_id, "plan-9");
  assert.deepEqual(snapshot.auto.openedBoxes.map((box) => box.planId), ["plan-9"]);
});
