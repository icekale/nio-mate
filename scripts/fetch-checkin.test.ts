import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test, { after, beforeEach } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { startAppServer } from "./app-server.js";
import { checkinSlotFor, confirmedToday, localDayKey, msUntilNextCheckinWake, nextCheckinSlot, readCheckinMeta } from "./checkin-schedule.js";
import { persistCheckinFromPayload, runCheckinForce, runCheckinIfDue } from "./fetch-checkin.js";
import { getCheckinFile, getDataDir } from "./paths.js";
import { NioSession, setDesktopSession } from "./nio-session.js";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-checkin-"));
const today = new Date();
today.setHours(9, 0, 0, 0);
const success = (checked: boolean) => Response.json({
  result_code: "success", data: { checked_in: checked, stats: { continuous_checkin_days: 9 } },
});

beforeEach(() => {
  process.env.NIO_APP_MODE = "electron";
  process.env.NIO_DATA_DIR = fs.mkdtempSync(path.join(dir, "data-"));
  process.env.NIO_CHECKIN_AUTO = "1";
  delete process.env.NIO_CHECKIN_RANDOM;
  process.env.NIO_CHECKIN_ACCESS_TOKEN = "test-manual-login";
  setDesktopSession(null);
});

after(async () => {
  setDesktopSession(null);
  await delay(450); // 等待运行日志落盘
  fs.rmSync(dir, { recursive: true, force: true });
});

test("auto check-in waits until 09:00, coalesces manual requests and survives stale widget data", async t => {
  const methods: string[] = [];
  t.mock.method(globalThis, "fetch", async (url: string, init: RequestInit) => {
    methods.push(init.method!);
    if (init.method === "GET") return success(false);
    assert.equal(new URL(url).pathname, "/moat/10086/c/award_cn/checkin");
    assert.equal(init.body, "event=checkin");
    return success(true);
  });
  const early = new Date(today.getTime() - 60_000);
  assert.equal(msUntilNextCheckinWake(early), 60_000);
  assert.equal(await runCheckinIfDue(early), false);
  await Promise.all([runCheckinIfDue(today), runCheckinForce(true), runCheckinForce(true)]);
  assert.equal(confirmedToday(today), true);
  assert.equal(JSON.parse(fs.readFileSync(getCheckinFile(), "utf8")).continuous_days, 9);
  assert.equal(persistCheckinFromPayload({ checked_in: false }, { source: "vehicle_widget" }), false);
  assert.equal(await runCheckinIfDue(today), false);
  assert.deepEqual(methods, ["GET", "POST"]);
});

test("unknown status never triggers a POST, yesterday's confirmed result does not suppress retry", async t => {
  const yesterday = new Date(today);
  yesterday.setDate(yesterday.getDate() - 1);
  persistCheckinFromPayload({ checked_in: true }, { runDay: localDayKey(yesterday) });
  const mock = t.mock.method(globalThis, "fetch", async () => Response.json({ result_code: "success", data: { days: 2 } }));
  assert.equal(await runCheckinIfDue(today), false);
  assert.equal(mock.mock.callCount(), 1);
  assert.equal(confirmedToday(today), false);
  assert.equal(msUntilNextCheckinWake(today), 300_000);
  mock.mock.mockImplementation(async () => success(true));
  assert.equal(await runCheckinIfDue(new Date(today.getTime() + 300_000)), true);
  assert.equal(confirmedToday(today), true);
  assert.equal(mock.mock.callCount(), 2);
});

test("uncertain POST is reconciled via GET and no duplicate action occurs", async t => {
  const methods: string[] = [];
  t.mock.method(globalThis, "fetch", async (_input: string, init: RequestInit) => {
    methods.push(init.method!);
    if (init.method === "POST") throw new Error("timeout");
    return success(methods.length === 3);
  });
  assert.equal(await runCheckinIfDue(today), false);
  assert.equal(readCheckinMeta().pending, true);
  assert.equal(await runCheckinIfDue(today), false);
  assert.equal(await runCheckinIfDue(new Date(today.getTime() + 300_000)), true);
  assert.deepEqual(methods, ["GET", "POST", "GET"]);
});

test("query-only mode and unconfirmed success responses cannot set checked_in", async t => {
  process.env.NIO_CHECKIN_AUTO = "0";
  const methods: string[] = [];
  t.mock.method(globalThis, "fetch", async (_input: string, init: RequestInit) => {
    methods.push(init.method!);
    return init.method === "POST" ? Response.json({ result_code: "success" }) : success(false);
  });
  await runCheckinIfDue(today);
  assert.deepEqual(methods, ["GET"]);
  await assert.rejects(runCheckinForce(true), /尚未确认/);
  assert.deepEqual(methods, ["GET", "GET", "POST", "GET"]);
  assert.equal(confirmedToday(today), false);
});

test("desktop API shares login across vehicles, keeps credentials private and isolates account data", async t => {
  const login = new NioSession(async () => null, () => {});
  const web = { token: "test-desktop-login", userId: "one", expiresAt: null };
  login.connect(web);
  login.setCars([{ id: "one", name: "ES6" }, { id: "two", name: "ET5" }], "one");
  setDesktopSession(login);
  const dataDir = path.join(dir, "app", "data");
  const envFile = path.join(dir, "app", "config.env");
  const handle = await startAppServer({ staticDir: dir, dataDir, envFile });
  const base = `http://127.0.0.1:${handle.port}`;
  const request = globalThis.fetch;
  const routes: string[] = [];
  t.mock.method(globalThis, "fetch", async (input: URL, init: RequestInit) => {
    const url = new URL(input);
    routes.push(url.pathname);
    assert.equal(new Headers(init.headers).get("authorization"), `Bearer ${web.token}`);
    if (url.pathname.endsWith("/status")) {
      return Response.json({ result_code: "success", data: { vehicle_id: "one", soc_status: { soc: 57, sample_time: Date.now() } } });
    }
    if (url.pathname.endsWith("getTabOrder")) return Response.json({ resultCode: "0000", resultData: { data: [], hasMore: false } });
    return success(init.method === "POST");
  });
  try {
    for (const target of ["vehicle", "change", "checkin"]) {
      const response = await request(`${base}/api/fetch-${target}`, {
        method: "POST",
        headers: target === "checkin" ? { "X-NIO-Checkin": "submit" } : {},
      });
      assert.equal(response.status, 200, await response.text());
    }
    assert.equal(routes.length, 4);
    for (const route of ["/api/config", "/api/fetch-log", "/data/checkin.json"]) {
      const response = await request(base + route);
      assert.equal(response.status, 200);
      assert.equal((await response.text()).includes(web.token), false);
    }
    const firstDir = getDataDir();
    assert.equal(confirmedToday(), true);
    login.setCars(login.status().cars, "two");
    assert.notEqual(getDataDir(), firstDir);
    assert.equal(confirmedToday(), true);
    login.connect({ ...web, userId: "other", token: "test-other-login" });
    assert.equal(confirmedToday(), false);
    assert.equal((await request(base + "/data/vehicle.json")).status, 404);
    login.disconnect();
    assert.equal(getDataDir(), dataDir);
  } finally {
    await handle.close();
  }
});

test("a read-only client cannot submit and clicking again cannot extend a pending retry", async t => {
  const methods: string[] = [];
  t.mock.method(globalThis, "fetch", async (_input: string, init: RequestInit) => {
    methods.push(init.method!);
    if (init.method === "POST") throw new Error("timeout");
    return success(false);
  });
  await runCheckinForce();
  assert.deepEqual(methods, ["GET"]);
  await assert.rejects(runCheckinForce(true), /timeout/);
  const pending = readCheckinMeta();
  await assert.rejects(runCheckinForce(true), /待确认/);
  assert.deepEqual(readCheckinMeta(), pending);
  assert.deepEqual(methods, ["GET", "GET", "POST", "GET"]);
});

test("automatic attempts stop after four failures and start anew the next day", async t => {
  const mock = t.mock.method(globalThis, "fetch", async () => { throw new Error("offline"); });
  for (const minutes of [0, 5, 15, 35, 80]) {
    await runCheckinIfDue(new Date(today.getTime() + minutes * 60_000));
  }
  assert.equal(mock.mock.callCount(), 4);
  assert.equal(readCheckinMeta().attempts, 4);
  const tomorrow = new Date(today);
  tomorrow.setDate(today.getDate() + 1);
  mock.mock.mockImplementation(async () => success(true));
  assert.equal(await runCheckinIfDue(tomorrow), true);
  assert.equal(confirmedToday(tomorrow), true);
});

test("random check-in picks one stable time per day between 09:00 and 22:00", async t => {
  process.env.NIO_CHECKIN_RANDOM = "1";
  const day = new Date(today);
  const slot = checkinSlotFor(day);
  assert.ok(slot.getHours() >= 9 && slot.getHours() < 22);
  assert.equal(checkinSlotFor(new Date(day)).getTime(), slot.getTime());
  const times = new Set<number>();
  for (let offset = 0; offset < 14; offset++) {
    const probe = new Date(today);
    probe.setDate(probe.getDate() + offset);
    const picked = checkinSlotFor(probe);
    assert.ok(picked.getHours() >= 9 && picked.getHours() < 22);
    assert.equal(picked.getSeconds() < 60, true);
    times.add(picked.getTime() - new Date(probe).setHours(0, 0, 0, 0));
  }
  assert.ok(times.size > 1, "different days should not all share the same time");
  const before = new Date(slot.getTime() - 60_000);
  assert.equal(msUntilNextCheckinWake(before), 60_000);
  assert.equal(await runCheckinIfDue(before), false);
  t.mock.method(globalThis, "fetch", async () => success(true));
  assert.equal(await runCheckinIfDue(slot), true);
  const tomorrow = new Date(today);
  tomorrow.setDate(tomorrow.getDate() + 1);
  const nextSlot = nextCheckinSlot(slot);
  assert.equal(nextSlot.getTime(), checkinSlotFor(tomorrow).getTime());
  assert.equal(msUntilNextCheckinWake(slot), nextSlot.getTime() - slot.getTime());
});
