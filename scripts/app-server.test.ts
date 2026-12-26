import assert from "node:assert/strict";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import test, { after, before } from "node:test";
import { startAppServer, type AppServerHandle } from "./app-server.js";
import { setDesktopSession } from "./nio-session.js";

const root = fs.mkdtempSync(path.join(os.tmpdir(), "nio-app-server-"));
const staticDir = path.join(root, "static");
const dataDir = path.join(root, "data");
const envFile = path.join(root, "config.env");

const ENV_KEYS = [
  "NIO_DATA_DIR",
  "NIO_ENV_FILE",
  "NIO_STOCK_WATCH_POLL_SEC",
  "NIO_STOCK_WATCH_COOKIE",
  "NIO_STOCK_WATCH_TOKEN",
  "NIO_STOCK_WATCH_URL",
] as const;
const originalEnv = new Map<string, string | undefined>();

let server!: AppServerHandle;
let baseUrl = "";

before(async () => {
  for (const key of ENV_KEYS) originalEnv.set(key, process.env[key]);
  delete process.env.NIO_STOCK_WATCH_COOKIE;
  delete process.env.NIO_STOCK_WATCH_TOKEN;
  delete process.env.NIO_STOCK_WATCH_URL;
  process.env.NIO_STOCK_WATCH_POLL_SEC = "300";
  setDesktopSession(null);

  fs.mkdirSync(staticDir, { recursive: true });
  fs.writeFileSync(
    path.join(staticDir, "index.html"),
    "<!doctype html><html><body>nio-mate-test</body></html>",
    "utf8",
  );

  server = await startAppServer({
    port: 0,
    host: "127.0.0.1",
    staticDir,
    dataDir,
    envFile,
    enableScheduler: false,
  });
  baseUrl = `http://127.0.0.1:${server.port}`;
});

after(async () => {
  if (server) await server.close();
  setDesktopSession(null);
  for (const [key, value] of originalEnv) {
    if (value === undefined) delete process.env[key];
    else process.env[key] = value;
  }
  fs.rmSync(root, { recursive: true, force: true });
});

async function request(pathname: string, init: RequestInit = {}) {
  const headers = new Headers(init.headers);
  if (init.method && init.method !== "GET" && init.method !== "HEAD" && !headers.has("Origin")) {
    headers.set("Origin", baseUrl);
  }
  return fetch(`${baseUrl}${pathname}`, { ...init, headers });
}

function rawRequest(
  pathname: string,
  headers: Record<string, string>,
): Promise<{ status: number; headers: http.IncomingHttpHeaders; body: string }> {
  return new Promise((resolve, reject) => {
    const req = http.request(
      { host: "127.0.0.1", port: server.port, path: pathname, method: "GET", headers },
      (res) => {
        const chunks: Buffer[] = [];
        res.on("data", (chunk: Buffer) => chunks.push(chunk));
        res.on("end", () => {
          resolve({
            status: res.statusCode ?? 0,
            headers: res.headers,
            body: Buffer.concat(chunks).toString("utf8"),
          });
        });
      },
    );
    req.on("error", reject);
    req.end();
  });
}

test("GET /health reports ok and idle fetch state", async () => {
  const res = await request("/health");
  assert.equal(res.status, 200);
  assert.match(res.headers.get("content-type") ?? "", /application\/json/);
  const body = await res.json() as {
    ok: boolean;
    running: { all: boolean; vehicle: boolean; change: boolean };
    at: number;
  };
  assert.equal(body.ok, true);
  assert.equal(typeof body.at, "number");
  assert.deepEqual(body.running, { all: false, vehicle: false, change: false });
});

test("GET /api/fetch-log and GET /fetch-log return equivalent snapshots", async () => {
  const [apiRes, aliasRes] = await Promise.all([request("/api/fetch-log"), request("/fetch-log")]);
  assert.equal(apiRes.status, 200);
  assert.equal(aliasRes.status, 200);
  for (const res of [apiRes, aliasRes]) {
    assert.equal(res.headers.get("cache-control"), "no-store, no-cache, must-revalidate");
  }
  const api = await apiRes.json() as Record<string, unknown>;
  const alias = await aliasRes.json() as Record<string, unknown>;
  assert.equal(api.ok, true);
  assert.equal(typeof api.at, "number");
  assert.deepEqual(Object.keys(api).sort(), Object.keys(alias).sort());
  for (const key of Object.keys(api)) {
    if (key === "at") continue;
    assert.deepEqual(alias[key], api[key], key);
  }
  assert.deepEqual(api.running, {
    all: false,
    vehicle: false,
    change: false,
    checkin: false,
    stock_watch: false,
    welfare: false,
  });
  assert.equal(Array.isArray(api.logs), true);
  assert.equal(api.logCount, (api.logs as unknown[]).length);
  assert.equal(api.logLimit, 500);
});

test("POST /__internal/fetch-log appends quick-auth logs and validates input", async () => {
  const ok = await request("/__internal/fetch-log", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      slot: "vehicle",
      level: "info",
      message: "快速更新 · Token · 车况 widget",
    }),
  });
  assert.equal(ok.status, 200);
  assert.deepEqual(await ok.json(), { ok: true });
  const snapshot = await (await request("/api/fetch-log")).json() as {
    logs: Array<{ slot: string; level: string; message: string }>;
  };
  assert.equal(
    snapshot.logs.some(
      (entry) =>
        entry.slot === "vehicle" &&
        entry.level === "info" &&
        entry.message === "快速更新 · Token · 车况 widget",
    ),
    true,
  );

  const badSlot = await request("/__internal/fetch-log", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ slot: "nope", level: "info", message: "x" }),
  });
  assert.equal(badSlot.status, 400);
  assert.deepEqual(await badSlot.json(), { ok: false, error: "bad_request" });

  const emptyMessage = await request("/__internal/fetch-log", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ slot: "vehicle", level: "info", message: "   " }),
  });
  assert.equal(emptyMessage.status, 400);

  const oversized = await request("/__internal/fetch-log", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ slot: "vehicle", level: "info", message: "x".repeat(3 * 1024 * 1024) }),
  });
  assert.equal(oversized.status, 400);
});

test("POST /__internal/fetch-log keeps structured detail and internal blackbox route returns manual token", async () => {
  const withDetail = await request("/__internal/fetch-log", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      slot: "welfare",
      level: "success",
      message: "福利 · 详情",
      detail: { kind: "welfare", tasks: [{ title: "签到任务" }], actions: ["自动补签"] },
    }),
  });
  assert.equal(withDetail.status, 200);
  const snapshot = (await (await request("/api/fetch-log")).json()) as {
    logs: Array<{ slot: string; message: string; detail: unknown }>;
  };
  const entry = snapshot.logs.find(
    (item) => item.slot === "welfare" && item.message === "福利 · 详情",
  );
  assert.deepEqual(entry?.detail, {
    kind: "welfare",
    tasks: [{ title: "签到任务" }],
    actions: ["自动补签"],
  });

  process.env.NIO_MYSTERY_BOX_BLACKBOX = "manual-bb";
  try {
    const res = await request("/__internal/mystery-box-blackbox", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ planId: "plan-1", channel: "iOS" }),
    });
    assert.equal(res.status, 200);
    assert.deepEqual(await res.json(), { ok: true, blackbox: "manual-bb" });
  } finally {
    delete process.env.NIO_MYSTERY_BOX_BLACKBOX;
  }
});

test("GET /api/stock-watch lists placeholder targets and POST ack-alert persists them", async () => {
  const getRes = await request("/api/stock-watch");
  assert.equal(getRes.status, 200);
  assert.equal(getRes.headers.get("cache-control"), "no-store, no-cache, must-revalidate");
  const initial = await getRes.json() as {
    items: Array<{ id: string; status: string; label: string; alert: boolean }>;
    pollSec: number;
    cookieConfigured: boolean;
    tokenConfigured: boolean;
  };
  assert.equal(initial.pollSec, 300);
  assert.equal(initial.cookieConfigured, false);
  assert.equal(initial.tokenConfigured, false);
  assert.deepEqual(initial.items.map(item => item.id), ["swap", "drive"]);
  assert.equal(
    initial.items.every(item => item.status === "unknown" && item.label === "尚未检查" && item.alert === false),
    true,
  );
  const stateFile = path.join(dataDir, "stock-watch.json");
  assert.equal(fs.existsSync(stateFile), false);

  const ackRes = await request("/api/stock-watch/ack-alert", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ id: "swap" }),
  });
  assert.equal(ackRes.status, 200);
  const acked = await ackRes.json() as typeof initial;
  assert.deepEqual(acked.items.map(item => item.id), ["swap", "drive"]);
  assert.equal(acked.items.every(item => item.alert === false), true);
  assert.equal(fs.existsSync(stateFile), true);
  const saved = JSON.parse(fs.readFileSync(stateFile, "utf8")) as {
    items: Array<{ id: string }>;
    pollSec: number;
  };
  assert.deepEqual(saved.items.map(item => item.id), ["swap", "drive"]);
  assert.equal(saved.pollSec, 300);
});

test("PUT /api/stock-watch/poll-sec rejects malformed JSON and leaves config untouched", async () => {
  assert.equal(fs.existsSync(envFile), false);
  const res = await request("/api/stock-watch/poll-sec", {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: "{not valid json",
  });
  assert.equal(res.status, 400);
  assert.match(res.headers.get("content-type") ?? "", /application\/json/);
  const body = await res.json() as { ok: boolean; error: string };
  assert.equal(body.ok, false);
  assert.equal(typeof body.error, "string");
  assert.equal(fs.existsSync(envFile), false);

  const state = await (await request("/api/stock-watch")).json() as { pollSec: number };
  assert.equal(state.pollSec, 300);
});

test("vehicle photo routes validate angles and uploads", async () => {
  const empty = await request("/api/vehicle-photos");
  assert.equal(empty.status, 200);
  assert.deepEqual(await empty.json(), {
    ok: true,
    photos: { side: null, front45: null, rear45: null, front: null, rear: null },
  });

  const missing = await request("/api/vehicle-photos/side");
  assert.equal(missing.status, 404);
  assert.deepEqual(await missing.json(), { ok: false, error: "not_found" });

  const unknown = await request("/api/vehicle-photos/top");
  assert.equal(unknown.status, 404);
  assert.deepEqual(await unknown.json(), { ok: false, error: "unknown_angle" });

  const invalid = await request("/api/vehicle-photos/side", { method: "PUT", body: "not-an-image" });
  assert.equal(invalid.status, 400);
  assert.deepEqual(await invalid.json(), { ok: false, error: "只支持 PNG / JPG / WebP" });

  const png = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0, 0, 0, 0, 0]);
  const uploaded = await request("/api/vehicle-photos/side", { method: "PUT", body: png });
  assert.equal(uploaded.status, 200);
  const uploadedBody = await uploaded.json() as { ok: boolean; photos: Record<string, number | null> };
  assert.equal(uploadedBody.ok, true);
  assert.equal(typeof uploadedBody.photos.side, "number");
  assert.equal(uploadedBody.photos.front, null);
  const photoFile = path.join(dataDir, "vehicle-photos", "side.png");
  assert.equal(fs.existsSync(photoFile), true);

  const fetched = await request("/api/vehicle-photos/side");
  assert.equal(fetched.status, 200);
  assert.equal(fetched.headers.get("content-type"), "image/png");
  assert.equal(fetched.headers.get("cache-control"), "no-store");
  assert.deepEqual(Buffer.from(await fetched.arrayBuffer()), png);

  const wrongMethod = await request("/api/vehicle-photos/side", { method: "POST" });
  assert.equal(wrongMethod.status, 405);
  assert.deepEqual(await wrongMethod.json(), { ok: false, error: "method_not_allowed" });
});

test("analytics, drives, vehicle states, energy summary and geofences start empty", async () => {
  const analytics = await request("/api/analytics");
  assert.equal(analytics.status, 200);
  assert.deepEqual(await analytics.json(), {
    ok: true,
    summary: {
      profile: "local",
      checkinDays: 0,
      checkedInDays: 0,
      lastCheckinDay: null,
      orders: 0,
      snapshots: 0,
      notifications: 0,
      latestSnapshotAt: null,
    },
  });

  const drives = await request("/api/drives");
  assert.equal(drives.status, 200);
  assert.deepEqual(await drives.json(), { ok: true, drives: [] });

  const states = await request("/api/vehicle-states");
  assert.equal(states.status, 200);
  assert.deepEqual(await states.json(), { ok: true, states: [] });

  const energy = await request("/api/energy-summary");
  assert.equal(energy.status, 200);
  const energyBody = await energy.json() as { ok: boolean; summary: Record<string, unknown> };
  assert.equal(energyBody.ok, true);
  assert.deepEqual(energyBody.summary, {
    sessionCount: 0,
    chargeCount: 0,
    swapCount: 0,
    energyKwh: 0,
    chargeEnergyKwh: 0,
    swapEnergyKwh: 0,
    cost: 0,
    chargeCost: 0,
    swapCost: 0,
    durationMin: 0,
    chargeDurationMin: 0,
    swapDurationMin: 0,
    from: null,
    to: null,
    currency: "CNY",
    avgCostPerKwh: null,
    monthly: [],
  });

  const geofences = await request("/api/geofences");
  assert.equal(geofences.status, 200);
  assert.deepEqual(await geofences.json(), { ok: true, geofences: [] });
});

test("energy summary validates filters and method", async () => {
  const badKind = await request("/api/energy-summary?kind=bogus");
  assert.equal(badKind.status, 400);
  assert.deepEqual(await badKind.json(), { ok: false, error: "无效的能源类型" });

  const badRange = await request("/api/energy-summary?from=200&to=100");
  assert.equal(badRange.status, 400);
  assert.deepEqual(await badRange.json(), { ok: false, error: "时间范围无效" });

  const wrongMethod = await request("/api/energy-summary", { method: "POST" });
  assert.equal(wrongMethod.status, 405);
  assert.deepEqual(await wrongMethod.json(), { ok: false, error: "method_not_allowed" });
});

test("geofences reject invalid bodies and unsupported methods", async () => {
  const empty = await request("/api/geofences", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: "{}",
  });
  assert.equal(empty.status, 400);
  assert.deepEqual(await empty.json(), { ok: false, error: "地理围栏参数无效" });

  const invalid = await request("/api/geofences", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ name: "home", lat: 31.2, lng: 121.4, radiusM: 0 }),
  });
  assert.equal(invalid.status, 400);
  assert.deepEqual(await invalid.json(), { ok: false, error: "地理围栏参数无效" });

  const malformed = await request("/api/geofences", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: "{",
  });
  assert.equal(malformed.status, 400);
  assert.deepEqual(await malformed.json(), { ok: false, error: "请求内容格式不正确" });

  const wrongMethod = await request("/api/geofences", { method: "PUT" });
  assert.equal(wrongMethod.status, 405);
  assert.deepEqual(await wrongMethod.json(), { ok: false, error: "method_not_allowed" });

  const list = await request("/api/geofences");
  assert.equal(list.status, 200);
  assert.deepEqual(await list.json(), { ok: true, geofences: [] });
});

test("the app server rejects mismatched Host and Origin headers", async () => {
  const wrongHost = await rawRequest("/health", { Host: `evil.example:${server.port}` });
  assert.equal(wrongHost.status, 403);
  assert.deepEqual(JSON.parse(wrongHost.body), { ok: false, error: "forbidden" });

  const goodHost = await rawRequest("/health", { Host: `127.0.0.1:${server.port}` });
  assert.equal(goodHost.status, 200);
  assert.equal(JSON.parse(goodHost.body).ok, true);

  const wrongOrigin = await fetch(`${baseUrl}/health`, { headers: { Origin: "http://evil.example" } });
  assert.equal(wrongOrigin.status, 403);
  assert.deepEqual(await wrongOrigin.json(), { ok: false, error: "forbidden" });

  const goodOrigin = await fetch(`${baseUrl}/health`, { headers: { Origin: baseUrl } });
  assert.equal(goodOrigin.status, 200);
  assert.equal(((await goodOrigin.json()) as { ok: boolean }).ok, true);
});

test("GET / serves the configured static index.html", async () => {
  const res = await fetch(`${baseUrl}/`);
  assert.equal(res.status, 200);
  assert.equal(res.headers.get("content-type"), "text/html; charset=utf-8");
  assert.match(await res.text(), /nio-mate-test/);
});

test("skipStockWatchScheduler prevents the Node stock-watch scheduler from starting", async () => {
  const skipRoot = fs.mkdtempSync(path.join(os.tmpdir(), "nio-app-server-skip-stock-"));
  const prevDataDir = process.env.NIO_DATA_DIR;
  const prevEnvFile = process.env.NIO_ENV_FILE;
  const skipServer = await startAppServer({
    port: 0,
    host: "127.0.0.1",
    staticDir,
    dataDir: path.join(skipRoot, "data"),
    envFile: path.join(skipRoot, "config.env"),
    enableScheduler: true,
    deferInitialTick: true,
    skipVehicleScheduler: true,
    skipChangeScheduler: true,
    skipCheckinScheduler: true,
    skipWelfareScheduler: true,
    skipStockWatchScheduler: true,
  });
  try {
    const res = await fetch(`http://127.0.0.1:${skipServer.port}/api/fetch-log`);
    assert.equal(res.status, 200);
    const snapshot = (await res.json()) as {
      schedule: { stock_watch: { nextAt: number | null; intervalSec: number | null; detail: string | null } };
    };
    assert.equal(snapshot.schedule.stock_watch.nextAt, null);
    assert.equal(snapshot.schedule.stock_watch.intervalSec, null);
    assert.equal(snapshot.schedule.stock_watch.detail, null);
  } finally {
    await skipServer.close();
    if (prevDataDir === undefined) delete process.env.NIO_DATA_DIR;
    else process.env.NIO_DATA_DIR = prevDataDir;
    if (prevEnvFile === undefined) delete process.env.NIO_ENV_FILE;
    else process.env.NIO_ENV_FILE = prevEnvFile;
    fs.rmSync(skipRoot, { recursive: true, force: true });
  }
});
