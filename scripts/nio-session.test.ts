import assert from "node:assert/strict";
import test from "node:test";
import { NioAuthError, NioSignError } from "../src/lib/nio-api-errors.js";
import { discoverVehicles, fetchWithSession, vehicleUrl } from "./nio-desktop-api.js";
import { NioSession, parseWebLogin, type WebLogin } from "./nio-session.js";

const original: WebLogin = { token: "test-session-original", expiresAt: null, userId: "user-1" };
const renewed: WebLogin = { ...original, token: "test-session-renewed" };

test("reads a URI-encoded NIO login and only exposes status to the renderer", () => {
  const encoded = encodeURIComponent(JSON.stringify({ access_token: original.token, user_id: original.userId }));
  const login = parseWebLogin(encoded, 2_000_000_000);
  assert.deepEqual(login, { ...original, expiresAt: 2_000_000_000_000 });
  assert.equal(parseWebLogin("%ZZ"), null);
  assert.equal(parseWebLogin('{"token":"invalid token"}'), null);
  const session = new NioSession(async () => null, () => {});
  session.connect(login!);
  assert.match(session.login!.deviceId, /^[0-9a-f]{32}$/);
  assert.ok(!JSON.stringify(session.status()).includes(original.token));
  assert.ok(!JSON.stringify(session.status()).includes(original.userId));
});

test("concurrent pre-expiry requests share one renewal and store the new session", async () => {
  let calls = 0;
  const saved: string[] = [];
  const session = new NioSession(async () => { calls++; return renewed; }, value => saved.push(value?.token ?? ""));
  session.connect({ ...original, expiresAt: Date.now() + 120_000 });
  const results = await Promise.all([1, 2, 3].map(() => session.request(async login => login.token)));
  assert.deepEqual(results, [renewed.token, renewed.token, renewed.token]);
  assert.equal(calls, 1);
  assert.deepEqual(saved, [original.token, renewed.token]);
  assert.ok(session.status().lastRenewedAt);
});

test("a stale cookie, a different user or a late response after logout cannot overwrite a session", async () => {
  let next = original;
  const session = new NioSession(async () => next, () => {});
  session.connect(original);
  assert.equal(await session.refresh(true), false);
  assert.equal(session.status().lastRenewedAt, null);
  next = { ...renewed, userId: "user-2" };
  assert.equal(await session.refresh(true), false);
  assert.equal(session.login?.token, original.token);
  next = renewed;
  const task = session.refresh(true);
  session.disconnect();
  assert.equal(await task, false);
  assert.equal(session.login, null);
});

test("a rejected token gets one retry with a newly signed request, signature errors get none", async t => {
  let renewals = 0;
  const session = new NioSession(async () => { renewals++; return renewed; }, () => {});
  session.connect(original);
  const signatures: string[] = [];
  const auth: string[] = [];
  let rejectSign = false;
  t.mock.method(globalThis, "fetch", async (url: URL, init: RequestInit) => {
    const headers = new Headers(init.headers);
    auth.push(headers.get("authorization") ?? "");
    signatures.push(url.searchParams.get("sign") ?? "");
    assert.equal(init.redirect, "error");
    assert.equal(headers.has("cookie"), false);
    if (rejectSign) return Response.json({ result_code: "sign_failed" }, { status: 403 });
    if (auth.length === 1) return Response.json({ result_code: "token_expired" }, { status: 401 });
    return Response.json({ result_code: "success", data: { cars: [
      { display_name: "ES6", vehicle_profile: { vehicle_id: "car-one" } },
      { model_type: "ET5", vehicle_id: "car-two" },
    ] } });
  });
  session.setCars(await discoverVehicles(session));
  assert.equal(session.status().vehicleId, null);
  assert.equal(session.status().cars.length, 2);
  assert.deepEqual(auth, [`Bearer ${original.token}`, `Bearer ${renewed.token}`]);
  assert.match(signatures[0], /^[a-f0-9]{32}$/);
  assert.notEqual(signatures[0], signatures[1]);
  rejectSign = true;
  await assert.rejects(fetchWithSession(session, vehicleUrl("car-two"), {}), NioSignError);
  await assert.rejects(fetchWithSession(session, "https://example.org/status", {}), /不支持/);
  assert.equal(auth.length, 3);
  assert.equal(renewals, 1);
});

test("rejected credentials do not cause a retry loop when the website has no new token", async () => {
  let renewals = 0;
  const session = new NioSession(async () => { renewals++; return original; }, () => {});
  session.connect(original);
  const send = async () => { throw new NioAuthError("expired"); };
  await assert.rejects(session.request(send), NioAuthError);
  await assert.rejects(session.request(send), NioAuthError);
  assert.equal(renewals, 1);
  assert.match(session.status().message, /重新登录/);
});

test("the website can extend a valid session, but extending a rejected token is insufficient", async () => {
  const expiry = Date.now() + 60_000;
  const extended = { ...original, expiresAt: expiry + 86_400_000 };
  const session = new NioSession(async () => extended, () => {});
  session.connect({ ...original, expiresAt: expiry, partition: 1 });
  assert.equal(await session.refresh(), true);
  assert.equal(session.status().expiresAt, extended.expiresAt);
  assert.equal(session.login?.partition, 1);

  const rejected = new NioSession(async () => extended, () => {});
  rejected.connect({ ...original, expiresAt: expiry + 3600_000 });
  await assert.rejects(rejected.request(async () => { throw new NioAuthError("expired"); }), NioAuthError);
  assert.equal(rejected.status().lastRenewedAt, null);
});

test("a second rejection after renewal waits before asking the website again", async () => {
  let calls = 0;
  const session = new NioSession(async () => { calls++; return renewed; }, () => {});
  session.connect(original);
  const send = async () => { throw new NioAuthError("expired"); };
  await assert.rejects(session.request(send), NioAuthError);
  await assert.rejects(session.request(send), NioAuthError);
  assert.equal(calls, 1);
  assert.match(session.status().message, /重新登录/);
});
