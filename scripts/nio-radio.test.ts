import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test, { after, beforeEach } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { setDesktopSession } from "./nio-session.js";
import { parseRadioCheckin, parseRadioRewards, runRadioCheckin } from "./nio-radio.js";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-radio-"));

interface Call {
  method: string;
  url: string;
  body: string | null;
  contentType: string | null;
}

interface Scenario {
  checkedIn?: boolean;
  rewards?: unknown[];
  submit?: Record<string, unknown>;
  receive?: Record<string, unknown>;
}

function gateway(scenario: Scenario) {
  let signed = scenario.checkedIn === true;
  return (url: URL, method: string) => {
    if (url.pathname === "/moat/10086/c/award_cn/checkin" && method === "GET") {
      return {
        result_code: "success",
        data: { checked_in: signed, tip: signed ? "已连续签到 1 天" : "立即签到", credit: 0, stats: { event: "listen", continuous_days: 1 } },
      };
    }
    if (url.pathname === "/moat/10086/c/award_cn/checkin" && method === "POST") {
      if (scenario.submit) return scenario.submit;
      signed = true;
      return { result_code: "success", data: { checked_in: true, tip: "已连续签到 1 天", credit: 0, stats: { event: "listen", continuous_days: 1 } } };
    }
    if (url.pathname === "/moat/10086/c/task_cn/home") {
      return { result_code: "success", data: { tasks: scenario.rewards ?? [], calender: [] } };
    }
    if (url.pathname === "/moat/10086/c/task_cn/award/receive") {
      return scenario.receive ?? { result_code: "success", data: true };
    }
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
    const headers = new Headers(init.headers);
    calls.push({
      method,
      url: input.toString(),
      body: typeof init.body === "string" ? init.body : null,
      contentType: headers.get("content-type"),
    });
    return Response.json(respond(url, method));
  });
  return calls;
}

beforeEach(() => {
  process.env.NIO_APP_MODE = "electron";
  process.env.NIO_DATA_DIR = fs.mkdtempSync(path.join(dir, "data-"));
  process.env.NIO_CHECKIN_ACCESS_TOKEN = "test-radio-login";
  setDesktopSession(null);
});

after(async () => {
  setDesktopSession(null);
  await delay(300);
  fs.rmSync(dir, { recursive: true, force: true });
});

test("parses listen check-in status and calendar rewards", () => {
  const status = parseRadioCheckin({
    result_code: "success",
    data: { checked_in: false, tip: "立即签到", credit: 0, stats: { event: "listen", continuous_days: 3 } },
  });
  assert.deepEqual(status, { checkedIn: false, continuousDays: 3, credit: 0, tip: "立即签到" });

  const rewards = parseRadioRewards({
    result_code: "success",
    data: {
      tasks: [
        { event: "listen", task_detail: { task_id: "t-1", completed: true, received: false, award: { check_day: "2026-12-23", award_id: "a-1", award_name: "7天奖励", prize_type: "credit", award_type: "normal_prize" } } },
        { event: "listen", task_detail: { task_id: "t-2", completed: true, received: true, award: { check_day: "2026-12-23", prize_type: "credit" } } },
        { event: "listen", task_detail: { task_id: "t-3", completed: false, received: false, award: { check_day: "2026-12-23", prize_type: "credit" } } },
        { event: "listen", task_detail: { task_id: "t-4", completed: true, received: false, award: { check_day: "2026-12-23", prize_type: "mall" } } },
      ],
    },
  });
  assert.deepEqual(rewards.map((reward) => [reward.taskId, reward.claimable]), [
    ["t-1", true],
    ["t-2", false],
    ["t-3", false],
    ["t-4", false],
  ]);
  assert.equal(rewards[0].awardName, "7天奖励");
  assert.equal(parseRadioRewards({ data: {} }).length, 0);
});

test("signs in without listening and claims finished calendar rewards", async (t) => {
  const calls = mockGateway(t, {
    rewards: [
      { event: "listen", task_detail: { task_id: "t-1", completed: true, received: false, award: { check_day: "2026-12-23", award_id: "a-1", award_name: "7天奖励", prize_type: "credit" } } },
      { event: "listen", task_detail: { task_id: "t-4", completed: true, received: false, award: { check_day: "2026-12-23", prize_type: "mall" } } },
    ],
  });
  const result = await runRadioCheckin();
  assert.deepEqual(result, { checkedIn: true, alreadyCheckedIn: false, continuousDays: 1, claimed: ["7天奖励"], errors: [] });

  const submit = calls.find((call) => call.method === "POST" && call.url.includes("/c/award_cn/checkin"));
  assert.equal(submit?.body, "event=listen");
  assert.equal(submit?.contentType, "application/x-www-form-urlencoded");
  assert.equal(new URL(submit!.url).search, "", "event must stay in the body, not the query");
  const receive = calls.find((call) => call.url.includes("/c/task_cn/award/receive"));
  assert.deepEqual(JSON.parse(receive?.body ?? "{}"), { task_id: "t-1", event: "listen", check_day: "2026-12-23" });
  assert.equal(calls.filter((call) => call.url.includes("/c/task_cn/award/receive")).length, 1, "physical prizes are left for the App");
});

test("an already signed-in day neither posts nor claims twice", async (t) => {
  const calls = mockGateway(t, { checkedIn: true, rewards: [] });
  const result = await runRadioCheckin();
  assert.deepEqual(result, { checkedIn: true, alreadyCheckedIn: true, continuousDays: 1, claimed: [], errors: [] });
  assert.equal(calls.some((call) => call.method === "POST"), false);
});

test("a rejected sign-in is reported and a failed claim is collected", async (t) => {
  const rejected = mockGateway(t, { submit: { result_code: "system_is_busy", message: "系统繁忙" } });
  await assert.rejects(runRadioCheckin(), /系统繁忙/);
  assert.equal(rejected.filter((call) => call.url.includes("/c/task_cn/award/receive")).length, 0);

  const failing = mockGateway(t, {
    rewards: [{ event: "listen", task_detail: { task_id: "t-1", completed: true, received: false, award: { check_day: "2026-12-23", award_name: "7天奖励", prize_type: "credit" } } }],
    receive: { result_code: "prize_stock_error", message: "奖品正在发放中" },
  });
  const result = await runRadioCheckin();
  assert.deepEqual(result.claimed, []);
  assert.equal(result.errors.length, 1);
  assert.match(result.errors[0], /奖品正在发放中/);
  assert.equal(failing.some((call) => call.url.includes("/c/task_cn/award/receive")), true);
});
