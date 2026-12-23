import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test, { after, beforeEach } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { runVehicleOnce } from "./fetch-vehicle.js";
import { getHistoryFile, getVehicleFile, getVehicleMetaFile } from "./paths.js";
import { parseSnapshotHistory } from "../src/lib/vehicle.js";
import { buildDailyPaths } from "../src/lib/path-history.js";
import { activeSession, NioSession, setDesktopSession } from "./nio-session.js";
import { NioSignError } from "../src/lib/nio-api-errors.js";
import { getEnergySession, listEnergySessions } from "./energy-log.js";

const root = fs.mkdtempSync(path.join(os.tmpdir(), "nio-vehicle-"));
let attempts = 0;

beforeEach(() => {
  process.env.NIO_APP_MODE = "electron";
  process.env.NIO_DATA_DIR = path.join(fs.mkdtempSync(path.join(root, "profile-")), "data");
  attempts = 0;
  const session = new NioSession(async () => { attempts++; return null; }, () => {});
  session.connect({ token: "test-vehicle-session", userId: "test-user", expiresAt: null });
  session.setCars([{ id: "selected", name: "ES6" }]);
  setDesktopSession(session);
});

after(async () => {
  setDesktopSession(null);
  await delay(450);
  fs.rmSync(root, { recursive: true, force: true });
});

function widgetData(vehicleId: string) {
  return Response.json({
    result_code: "success",
    data: { status: { vehicle_id: vehicleId, soc_status: { soc: 73, sample_time: Date.now() } } },
  });
}

function chargingWidgetData(
  vehicleId: string,
  opts: { soc: number; sampleTime: number; range?: number; actualRange?: number; powerW?: number },
) {
  return Response.json({
    result_code: "success",
    data: {
      status: {
        vehicle_id: vehicleId,
        soc_status: {
          soc: opts.soc,
          sample_time: opts.sampleTime,
          charge_state: 1,
          charging_power: opts.powerW ?? 7000,
          remaining_range: opts.range ?? 320,
          remaining_actual_range: opts.actualRange ?? 300,
        },
        exterior_status: { vehicle_state: 2, mileage: 12345, sample_time: opts.sampleTime },
        hvac_status: {
          temperature: 22,
          outside_temperature: 15,
          air_conditioner_on: false,
          sample_time: opts.sampleTime,
        },
      },
    },
  });
}

function activeScope(): { profile: string; vehicleId: string } {
  const login = activeSession()?.login;
  assert.ok(login?.profile && login.vehicleId);
  return { profile: login.profile, vehicleId: login.vehicleId };
}

test("a vehicle-specific denial can use the selected car's widget without invalidating the account", async t => {
  const paths: string[] = [];
  t.mock.method(globalThis, "fetch", async (url: URL, init: RequestInit) => {
    paths.push(url.pathname);
    assert.equal(init.method, "GET");
    assert.equal(new Headers(init.headers).get("Authorization"), "Bearer test-vehicle-session");
    if (url.pathname.endsWith("/status")) return Response.json({ result_code: "unauthorized" }, { status: 401 });
    assert.equal(url.searchParams.get("vehicle_id"), "selected");
    return widgetData("selected");
  });
  await runVehicleOnce();
  assert.deepEqual(paths, ["/api/2/rvs/vehicle/selected/status", "/app/api/icar/v2/widget/info"]);
  assert.equal(attempts, 0);
  assert.equal(JSON.parse(fs.readFileSync(getVehicleFile(), "utf8")).data.status.soc_status.soc, 73);
  assert.equal(JSON.parse(fs.readFileSync(getHistoryFile(), "utf8")).length, 1);
  assert.equal(JSON.parse(fs.readFileSync(getVehicleMetaFile(), "utf8")).ok, true);
});

test("HTTP 200 with the RVS login error still checks the authorized vehicle widget", async t => {
  const mock = t.mock.method(globalThis, "fetch", async (url: URL) => {
    if (url.pathname.endsWith("/status")) return Response.json({ result_code: "auth_failed" });
    assert.equal(url.pathname, "/app/api/icar/v2/widget/info");
    assert.equal(url.searchParams.get("vehicle_id"), "selected");
    return widgetData("selected");
  });
  await runVehicleOnce();
  assert.equal(attempts, 0);
  assert.equal(mock.mock.callCount(), 2);
  assert.equal(JSON.parse(fs.readFileSync(getVehicleFile(), "utf8")).data.status.soc_status.soc, 73);
});

test("a response for another car cannot overwrite the dashboard or its history", async t => {
  t.mock.method(globalThis, "fetch", async (url: URL) => {
    if (url.pathname.endsWith("/status")) return new Response(null, { status: 403 });
    return widgetData("another");
  });
  await assert.rejects(runVehicleOnce(), /不匹配/);
  assert.equal(fs.existsSync(getVehicleFile()), false);
  assert.equal(fs.existsSync(getHistoryFile()), false);
});

test("a signed request error stays explicit and does not trigger additional requests", async t => {
  const mock = t.mock.method(globalThis, "fetch", async () => Response.json({ result_code: "sign_failed" }, { status: 403 }));
  await assert.rejects(runVehicleOnce(), NioSignError);
  assert.equal(mock.mock.callCount(), 1);
  assert.equal(attempts, 0);
});

test("explicit token expiry triggers renewal and preserves the server error code", async t => {
  const mock = t.mock.method(globalThis, "fetch", async () => Response.json({ result_code: "token_expired" }, { status: 401 }));
  await assert.rejects(runVehicleOnce(), /HTTP 401 · token_expired/);
  assert.equal(mock.mock.callCount(), 1);
  assert.equal(attempts, 1);
});

test("when both sources deny access, report the widget error without manufacturing a snapshot", async t => {
  const mock = t.mock.method(globalThis, "fetch", async () => Response.json({ result_code: "unauthorized" }, { status: 401 }));
  await assert.rejects(runVehicleOnce(), /小组件车况未获授权（HTTP 401 · unauthorized）/);
  assert.equal(mock.mock.callCount(), 2);
  assert.equal(fs.existsSync(getVehicleFile()), false);
  assert.equal(JSON.parse(fs.readFileSync(getVehicleMetaFile(), "utf8")).ok, false);
});


test("a widget sample without location contributes to trends only", async t => {
  t.mock.method(globalThis, "fetch", async () => widgetData("selected"));
  await runVehicleOnce();
  const rows = parseSnapshotHistory(JSON.parse(fs.readFileSync(getHistoryFile(), "utf8")));
  assert.equal(rows?.[0].soc, 73);
  assert.deepEqual(buildDailyPaths(rows!), []);
});

test("a multi-car widget cannot overwrite history with missing or conflicting vehicle IDs", async t => {
  activeSession()!.setCars([{ id: "selected", name: "ES6" }, { id: "other", name: "ET7" }], "selected");
  let response: Record<string, unknown> = {};
  t.mock.method(globalThis, "fetch", async (url: URL) => {
    if (url.pathname.endsWith("/status")) return new Response(null, { status: 403 });
    return Response.json({ result_code: "success", data: response });
  });
  for (response of [
    { soc_status: { soc: 55 } },
    { vehicle_id: "selected", status: { vehicle_id: "other", soc_status: { soc: 31 } } },
  ]) {
    await assert.rejects(runVehicleOnce(), /不匹配/);
    assert.equal(fs.existsSync(getVehicleFile()), false);
    assert.equal(fs.existsSync(getHistoryFile()), false);
  }
});

test("a charging widget run ingests a charge session and its energy samples", async t => {
  const now = Date.now();
  const start = now - 30 * 60_000;
  let payload = chargingWidgetData("selected", { soc: 60, sampleTime: start, range: 320, actualRange: 300 });
  t.mock.method(globalThis, "fetch", async (url: URL) => {
    if (url.pathname.endsWith("/status")) return new Response(null, { status: 403 });
    assert.equal(url.pathname, "/app/api/icar/v2/widget/info");
    assert.equal(url.searchParams.get("vehicle_id"), "selected");
    return payload;
  });

  await runVehicleOnce();
  payload = chargingWidgetData("selected", { soc: 75, sampleTime: now, range: 340, actualRange: 315 });
  await runVehicleOnce();

  const scope = activeScope();
  const listed = listEnergySessions(scope, { kind: "charge" });
  assert.equal(listed.total, 1);
  const session = listed.sessions[0];
  const sessionId = `charge:${scope.profile}:${scope.vehicleId}:${start}`;
  assert.equal(session.id, sessionId);
  assert.equal(session.kind, "charge");
  assert.equal(session.source, "positions");
  assert.equal(session.startAt, start);
  assert.equal(session.endAt, now);
  assert.equal(session.durationMin, 30);
  assert.equal(session.startSoc, 60);
  assert.equal(session.endSoc, 75);
  assert.equal(session.energySource, "soc_delta");
  assert.equal(session.energyKwh, 11.25);
  assert.equal(session.maxPowerW, 7000);
  assert.equal(session.confidence, "medium");
  assert.equal(listEnergySessions(scope, { kind: "swap" }).total, 0);

  const detail = getEnergySession(scope, sessionId);
  assert.ok(detail);
  assert.deepEqual(detail.samples.map(sample => sample.sampledAt), [start, now]);
  assert.deepEqual(detail.samples.map(sample => sample.soc), [60, 75]);
  assert.deepEqual(detail.samples.map(sample => sample.powerW), [7000, 7000]);
  assert.deepEqual(detail.samples.map(sample => sample.rangeKm), [320, 340]);
  assert.deepEqual(detail.samples.map(sample => sample.insideTemp), [22, 22]);
  assert.deepEqual(detail.samples.map(sample => sample.outsideTemp), [15, 15]);
});

test("a charging sample older than the 7-day window is not emitted", async t => {
  const now = Date.now();
  const old = now - 8 * 86400_000;
  let payload = chargingWidgetData("selected", { soc: 55, sampleTime: old });
  t.mock.method(globalThis, "fetch", async (url: URL) => {
    if (url.pathname.endsWith("/status")) return new Response(null, { status: 403 });
    return payload;
  });

  await runVehicleOnce();
  const scope = activeScope();
  assert.equal(listEnergySessions(scope).total, 0);
  assert.equal(getEnergySession(scope, `charge:${scope.profile}:${scope.vehicleId}:${old}`), null);
  assert.equal(JSON.parse(fs.readFileSync(getVehicleFile(), "utf8")).data.status.soc_status.soc, 55);

  payload = chargingWidgetData("selected", { soc: 70, sampleTime: now });
  await runVehicleOnce();

  const listed = listEnergySessions(scope, { kind: "charge" });
  assert.equal(listed.total, 1);
  const session = listed.sessions[0];
  assert.equal(session.startAt, now);
  assert.equal(session.endAt, now);
  const detail = getEnergySession(scope, session.id);
  assert.ok(detail);
  assert.equal(detail.samples.length, 1);
  assert.equal(detail.samples[0].sampledAt, now);
  assert.equal(detail.samples[0].soc, 70);
  assert.equal(detail.samples.some(sample => sample.sampledAt === old), false);
});

test("a charging run that straddles the 7-day window keeps its pre-window lookback sample", async t => {
  const base = Date.now();
  const old = base - 7 * 86400_000 - 30 * 60_000;
  const current = base - 7 * 86400_000 + 30 * 60_000;
  let payload = chargingWidgetData("selected", { soc: 40, sampleTime: old });
  t.mock.method(globalThis, "fetch", async (url: URL) => {
    if (url.pathname.endsWith("/status")) return new Response(null, { status: 403 });
    return payload;
  });

  await runVehicleOnce();
  const scope = activeScope();
  assert.equal(listEnergySessions(scope).total, 0);

  payload = chargingWidgetData("selected", { soc: 55, sampleTime: current });
  await runVehicleOnce();

  const listed = listEnergySessions(scope, { kind: "charge" });
  assert.equal(listed.total, 1);
  const session = listed.sessions[0];
  assert.equal(session.startAt, old);
  assert.equal(session.endAt, current);
  assert.equal(session.startSoc, 40);
  assert.equal(session.endSoc, 55);
  const detail = getEnergySession(scope, session.id);
  assert.ok(detail);
  assert.deepEqual(detail.samples.map(sample => sample.sampledAt), [old, current]);
});

test("persist still succeeds when the energy database is unavailable", async t => {
  const dataDir = process.env.NIO_DATA_DIR;
  assert.ok(dataDir);
  fs.mkdirSync(path.join(dataDir, "nio-mate.db"), { recursive: true });
  const now = Date.now();
  t.mock.method(globalThis, "fetch", async (url: URL) => {
    if (url.pathname.endsWith("/status")) return new Response(null, { status: 403 });
    return chargingWidgetData("selected", { soc: 64, sampleTime: now });
  });

  await runVehicleOnce();

  assert.equal(JSON.parse(fs.readFileSync(getVehicleFile(), "utf8")).data.status.soc_status.soc, 64);
  assert.equal(JSON.parse(fs.readFileSync(getVehicleMetaFile(), "utf8")).ok, true);
  assert.deepEqual(listEnergySessions(activeScope()), { sessions: [], total: 0 });
});
