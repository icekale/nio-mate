import assert from "node:assert/strict";
import test from "node:test";
import {
  NioApiError,
  NioAuthError,
  NioSignError,
  classifyChangeApiFailure,
  classifyVehicleApiFailure,
  errorKindHint,
  errorKindLabel,
  extractErrorKind,
} from "../src/lib/nio-api-errors.js";
import {
  VehicleAccessError,
  fetchWithSession,
  signedVehicleGet,
  vehicleUrl,
  widgetUrl,
} from "./nio-desktop-api.js";
import { computeWidgetSign, type WidgetParams } from "./nio-widget.js";
import { NioSession, type SavedLogin } from "./nio-session.js";

function savedLogin(overrides: Partial<SavedLogin> = {}): SavedLogin {
  return {
    token: "test-session-token",
    expiresAt: null,
    userId: "user-1",
    deviceId: "device-1",
    profile: "profile-1",
    cars: [],
    vehicleId: null,
    lastRenewedAt: null,
    ...overrides,
  };
}

function connectedSession(token = "test-session-token"): NioSession {
  const session = new NioSession(async () => null, () => {});
  session.connect({ token, userId: "user-1", expiresAt: null });
  return session;
}

const WIDGET_PARAMS: WidgetParams = {
  region: "cn",
  app_id: "10002",
  timestamp: "1700000000",
  lang: "zh-CN",
  vehicle_id: "VIN123",
  app_ver: "6.5.3",
  device_id: "device-abc",
  widget_functions: "rvs_set_doorlock,rvs_exe_findme",
  widget_size: "medium",
};

test("signedVehicleGet golden vector sorts repeated fields and overrides constants", () => {
  const url = signedVehicleGet(
    "https://icar.nio.com/api/2/rvs/vehicle/VIN123/status?field=soc&field=door&field=soc&b=2&a=1&sign=stale&app_id=99999&region=us",
    savedLogin({ token: "token-alpha-123", deviceId: "device-alpha" }),
    1_700_000_000_123,
  );

  assert.equal(
    url.href,
    "https://icar.nio.com/api/2/rvs/vehicle/VIN123/status?field=soc&field=door&field=soc&b=2&a=1&app_id=10002&region=cn&app_ver=6.9.0&device_id=device-alpha&lang=zh-CN&timestamp=1700000000&sign=f4d7e1d1bf718777cc4bef590ccc0bfd",
  );
  assert.equal(url.searchParams.get("sign"), "f4d7e1d1bf718777cc4bef590ccc0bfd");
  assert.notEqual(url.searchParams.get("sign"), "stale");
  assert.deepEqual(url.searchParams.getAll("field"), ["soc", "door", "soc"]);
  assert.deepEqual(url.searchParams.getAll("app_id"), ["10002"]);
  assert.deepEqual(url.searchParams.getAll("region"), ["cn"]);
  assert.equal(url.searchParams.get("app_ver"), "6.9.0");
  assert.equal(url.searchParams.get("device_id"), "device-alpha");
  assert.equal(url.searchParams.get("lang"), "zh-CN");
  assert.equal(url.searchParams.get("timestamp"), "1700000000");
});

test("signedVehicleGet golden vector signs decoded values and encodes the returned query", () => {
  const url = signedVehicleGet(
    "https://icar.nio.com/api/2/rvs/vehicle/VIN123/status?q=hello%20world&city=%E4%B8%8A%E6%B5%B7&plus=a%2Bb&field=soc",
    savedLogin({ token: "token-beta-456", deviceId: "device-beta" }),
    1_712_345_678_999,
  );

  assert.equal(url.searchParams.get("sign"), "435b22f71dfae1c9e89807abfb15426d");
  assert.equal(url.searchParams.get("timestamp"), "1712345678");
  assert.equal(url.searchParams.get("q"), "hello world");
  assert.equal(url.searchParams.get("city"), "上海");
  assert.equal(url.searchParams.get("plus"), "a+b");
  assert.equal(url.searchParams.get("field"), "soc");
  assert.ok(url.search.includes("q=hello+world"));
  assert.ok(url.search.includes("city=%E4%B8%8A%E6%B5%B7"));
  assert.ok(url.search.includes("plus=a%2Bb"));
});

test("fetchWithSession signs allowed vehicle routes and sends the bearer token", async t => {
  const session = connectedSession();
  const calls: Array<{ url: URL; init: RequestInit }> = [];
  t.mock.method(globalThis, "fetch", async (url: URL, init: RequestInit) => {
    calls.push({ url, init });
    return Response.json({ result_code: "success" });
  });

  const widget = await fetchWithSession(session, widgetUrl("car-1"), {
    method: "GET",
    headers: { Cookie: "session=secret" },
  });
  assert.equal(widget.status, 200);
  assert.equal(calls.length, 1);
  const widgetCall = calls[0];
  assert.ok(widgetCall.url instanceof URL);
  assert.equal(widgetCall.url.origin, "https://app.nio.com");
  assert.equal(widgetCall.url.pathname, "/app/api/icar/v2/widget/info");
  assert.equal(widgetCall.url.searchParams.get("vehicle_id"), "car-1");
  assert.match(widgetCall.url.searchParams.get("sign") ?? "", /^[a-f0-9]{32}$/);
  const widgetHeaders = new Headers(widgetCall.init.headers);
  assert.equal(widgetHeaders.get("Authorization"), "Bearer test-session-token");
  assert.equal(widgetHeaders.get("Accept-Language"), "zh-CN,zh-Hans;q=0.9");
  assert.match(widgetHeaders.get("User-Agent") ?? "", /^VehicleWidgetExtension\/6\.9\.0 /);
  assert.equal(widgetHeaders.has("cookie"), false);
  assert.equal(widgetCall.init.redirect, "error");

  const status = await fetchWithSession(session, vehicleUrl("car-1"), { method: "GET" });
  assert.equal(status.status, 200);
  assert.equal(calls.length, 2);
  const statusCall = calls[1];
  assert.equal(statusCall.url.origin, "https://icar.nio.com");
  assert.equal(statusCall.url.pathname, "/api/2/rvs/vehicle/car-1/status");
  assert.equal(statusCall.url.searchParams.getAll("field").length, 13);
  assert.ok(statusCall.url.searchParams.getAll("field").includes("soc"));
  assert.match(statusCall.url.searchParams.get("sign") ?? "", /^[a-f0-9]{32}$/);
  const statusHeaders = new Headers(statusCall.init.headers);
  assert.equal(statusHeaders.get("Authorization"), "Bearer test-session-token");
  assert.equal(statusHeaders.get("widget_family"), "accessoryCircular");
  assert.equal(statusHeaders.get("widget_identifier"), "widget.small.watch.nio.guardian");
});

test("fetchWithSession only forwards whitelisted gateway routes and methods", async t => {
  const session = connectedSession();
  const calls: Array<{ url: URL; init: RequestInit }> = [];
  t.mock.method(globalThis, "fetch", async (url: URL, init: RequestInit) => {
    calls.push({ url, init });
    return Response.json({ result_code: "0000" });
  });

  const checkin = "https://gateway-front-external.nio.com/moat/10086/c/award_cn/checkin";
  await fetchWithSession(session, checkin, { method: "POST" });
  assert.equal(calls.length, 1);
  assert.equal(calls[0].url.href, checkin);
  assert.equal(calls[0].url.searchParams.get("sign"), null);
  assert.equal(new Headers(calls[0].init.headers).get("Authorization"), "Bearer test-session-token");

  await fetchWithSession(session, "https://gateway-front-external.nio.com/moat/10086/n/c/award/square", { method: "GET" });
  assert.equal(calls.length, 2);

  await fetchWithSession(
    session,
    "https://gateway-front-external.nio.com/moat/10086//c/award_cn/checkin",
    { method: "POST" },
  );
  assert.equal(calls.length, 3);

  await assert.rejects(
    fetchWithSession(
      session,
      "https://gateway-front-external.nio.com/moat/10086/c/award_cn/reparation",
      { method: "GET" },
    ),
    /不支持蔚来账号授权/,
  );
  await assert.rejects(
    fetchWithSession(session, "https://gateway-front-external.nio.com/moat/10086/unknown", { method: "GET" }),
    /不支持蔚来账号授权/,
  );
  await assert.rejects(
    fetchWithSession(session, "https://app.nio.com/app/api/icar/v2/unknown", { method: "GET" }),
    /不支持蔚来账号授权/,
  );
  await assert.rejects(
    fetchWithSession(session, "https://app.nio.com/app/api/icar/v2/widget/info", { method: "POST" }),
    /不支持蔚来账号授权/,
  );
  await assert.rejects(
    fetchWithSession(session, "https://icar.nio.com/api/2/rvs/vehicle/car-1/other", { method: "GET" }),
    /不支持蔚来账号授权/,
  );
  await assert.rejects(
    fetchWithSession(session, "https://example.org/status", { method: "GET" }),
    /不支持蔚来账号授权/,
  );
  await assert.rejects(
    fetchWithSession(
      session,
      "https://user:pass@gateway-front-external.nio.com/moat/10086/c/award_cn/checkin",
      { method: "POST" },
    ),
    /不支持蔚来账号授权/,
  );
  assert.equal(calls.length, 3);
});

test("fetchWithSession classifies sign, auth and vehicle access failures", async t => {
  let payload: Record<string, unknown> = { result_code: "sign_failed" };
  let status = 403;
  const mock = t.mock.method(globalThis, "fetch", async () => Response.json(payload, { status }));

  await assert.rejects(fetchWithSession(connectedSession(), vehicleUrl("car-1"), { method: "GET" }), (err: unknown) => {
    assert.ok(err instanceof NioSignError);
    assert.equal(extractErrorKind(err), "sign");
    return true;
  });

  payload = { result_code: "token_expired" };
  status = 401;
  await assert.rejects(fetchWithSession(connectedSession(), vehicleUrl("car-1"), { method: "GET" }), (err: unknown) => {
    assert.ok(err instanceof NioAuthError);
    assert.equal(extractErrorKind(err), "auth");
    return true;
  });

  payload = { result_code: "unauthorized" };
  status = 200;
  await assert.rejects(fetchWithSession(connectedSession(), vehicleUrl("car-1"), { method: "GET" }), (err: unknown) => {
    assert.ok(err instanceof VehicleAccessError);
    assert.ok(err instanceof NioApiError);
    assert.match(err.message, /实时车况未获授权/);
    assert.equal(extractErrorKind(err), "generic");
    return true;
  });

  payload = {};
  status = 403;
  await assert.rejects(fetchWithSession(connectedSession(), widgetUrl("car-1"), { method: "GET" }), (err: unknown) => {
    assert.ok(err instanceof VehicleAccessError);
    assert.match(err.message, /小组件车况未获授权/);
    return true;
  });

  assert.equal(mock.mock.callCount(), 4);
});

test("classifyVehicleApiFailure and classifyChangeApiFailure return typed errors", () => {
  const sign = classifyVehicleApiFailure({ result_code: "sign_failed" }, 403);
  assert.ok(sign instanceof NioSignError);
  assert.equal(sign.kind, "sign");
  assert.equal(sign.name, "NioSignError");
  assert.equal(extractErrorKind(sign), "sign");

  const auth = classifyVehicleApiFailure({ result_code: "token_invalid", display_msg: "请重新登录" }, 400);
  assert.ok(auth instanceof NioAuthError);
  assert.equal(auth.kind, "auth");
  assert.equal(extractErrorKind(auth), "auth");

  const authHttp = classifyVehicleApiFailure(null, 401);
  assert.ok(authHttp instanceof NioAuthError);
  assert.ok(classifyVehicleApiFailure({ result_code: "ok", message: "bad token" }, 500) instanceof NioAuthError);

  const generic = classifyVehicleApiFailure({ result_code: "biz_error", display_msg: "车辆服务繁忙" }, 500);
  assert.equal(generic instanceof NioAuthError, false);
  assert.equal(generic instanceof NioSignError, false);
  assert.ok(generic instanceof NioApiError);
  assert.equal(generic.kind, "generic");
  assert.equal(extractErrorKind(generic), "generic");

  const changeSuccess = classifyChangeApiFailure({ resultCode: "0000" }, 200);
  assert.equal(changeSuccess.kind, "generic");
  assert.match(changeSuccess.message, /换电接口不应在此分类/);

  const changeAuth = classifyChangeApiFailure({ resultCode: "0002", resultMsg: "用户名不能为空" }, 200);
  assert.ok(changeAuth instanceof NioAuthError);

  const changeHttp = classifyChangeApiFailure(null, 403);
  assert.ok(changeHttp instanceof NioAuthError);

  const changeGeneric = classifyChangeApiFailure({ resultCode: "E1", resultMsg: "系统繁忙" }, 502);
  assert.equal(changeGeneric.kind, "generic");
  assert.equal(changeGeneric instanceof NioAuthError, false);
});

test("extractErrorKind maps API errors and unknown values to stable kinds", () => {
  const vehicleAccess = new VehicleAccessError("小组件车况未获授权（HTTP 403）");
  assert.ok(vehicleAccess instanceof NioApiError);
  assert.equal(extractErrorKind(vehicleAccess), "generic");
  assert.equal(extractErrorKind(new NioSignError("bad signature")), "sign");
  assert.equal(extractErrorKind(new NioAuthError("expired")), "auth");
  assert.equal(extractErrorKind(new NioApiError("boom")), "generic");
  assert.equal(extractErrorKind(new Error("boom")), "generic");
  assert.equal(extractErrorKind(null), "generic");
  assert.equal(extractErrorKind("boom"), "generic");

  assert.equal(errorKindLabel("sign"), "签名错误");
  assert.equal(errorKindLabel("auth"), "Token 错误");
  assert.equal(errorKindLabel("generic"), "拉取错误");
  assert.equal(errorKindLabel(null), "拉取错误");
  assert.match(errorKindHint("sign") ?? "", /更新 Token/);
  assert.match(errorKindHint("auth") ?? "", /重新登录/);
  assert.equal(errorKindHint("generic"), null);
  assert.equal(errorKindHint(undefined), null);
});

test("computeWidgetSign matches golden MD5 vectors for every algorithm", () => {
  const secret = "widget-secret";
  assert.equal(computeWidgetSign(WIDGET_PARAMS, secret, "md5_append"), "6c28a684ae510118126bf17127557208");
  assert.equal(computeWidgetSign(WIDGET_PARAMS, secret, "md5_prepend"), "a4a5c47b603976ba6627be85050c454f");
  assert.equal(computeWidgetSign(WIDGET_PARAMS, secret, "md5_append_key"), "d5f7643d3d5ce107c0867173b8668298");
  assert.equal(computeWidgetSign(WIDGET_PARAMS, secret), "6c28a684ae510118126bf17127557208");
});

test("computeWidgetSign sorts the canonical query and ignores sign and key order", () => {
  const reordered: WidgetParams = {
    widget_size: "medium",
    widget_functions: "rvs_set_doorlock,rvs_exe_findme",
    device_id: "device-abc",
    vehicle_id: "VIN123",
    app_ver: "6.5.3",
    lang: "zh-CN",
    timestamp: "1700000000",
    app_id: "10002",
    region: "cn",
    sign: "should-not-be-signed",
  };
  assert.equal(computeWidgetSign(reordered, "widget-secret", "md5_append"), "6c28a684ae510118126bf17127557208");
  assert.equal(computeWidgetSign(reordered, "widget-secret", "md5_prepend"), "a4a5c47b603976ba6627be85050c454f");
  assert.equal(computeWidgetSign(reordered, "widget-secret", "md5_append_key"), "d5f7643d3d5ce107c0867173b8668298");
  assert.equal(
    computeWidgetSign(WIDGET_PARAMS, "widget-secret", "unknown_algorithm"),
    "6c28a684ae510118126bf17127557208",
  );
});
