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
