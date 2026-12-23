import test from "node:test";
import assert from "node:assert/strict";
import crypto from "node:crypto";
import {
  encryptPasswordWithKey,
  extractNioLogin,
  hashPassword,
  isValidMobile,
  loginErrorMessage,
  loginWithSms,
  pepperForPassword,
  requestLoginCode,
} from "./nio-login.js";

function mockFetch(body: unknown, status = 200, seen?: { url?: string; init?: RequestInit }) {
  return (async (input: string | URL | Request, init?: RequestInit) => {
    seen && (seen.url = String(input), seen.init = init);
    return new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });
  }) as typeof fetch;
}

test("validates mobile numbers and picks deterministic password pepper", () => {
  assert.equal(isValidMobile("13800138000"), true);
  assert.equal(isValidMobile("12345"), false);
  assert.equal(isValidMobile("138 0013 8000"), true);
  assert.equal(pepperForPassword("abc"), pepperForPassword("abc"));
  assert.equal(hashPassword("secret").length, 64);
  assert.notEqual(hashPassword("secret"), hashPassword("Secret"));
});

test("encrypts password into a base64url blob for the gateway key", () => {
  const { publicKey } = crypto.generateKeyPairSync("rsa", { modulusLength: 2048 });
  const derBase64Url = publicKey.export({ format: "der", type: "spki" }).toString("base64").replace(/\//g, "_").replace(/\+/g, "-");
  const encrypted = encryptPasswordWithKey(derBase64Url, "password123");
  assert.match(encrypted, /^[A-Za-z0-9_=-]+$/);
  assert.ok(encrypted.length > 300);
});

test("requestLoginCode reports success and captcha requirement", async () => {
  const seen: { url?: string; init?: RequestInit } = {};
  const ok = await requestLoginCode({ mobile: "13800138000" }, { fetchImpl: mockFetch({ result_code: "success" }, 200, seen) });
  assert.equal(ok.ok, true);
  assert.equal(seen.url!.includes("/n/a/user/access/verification_code?hash_type=sha256"), true);
  assert.equal(JSON.parse(String(seen.init!.body)).mobile, "13800138000");

  const captcha = await requestLoginCode({ mobile: "13800138000" }, {
    fetchImpl: mockFetch({ result_code: "require_captcha", data: { captcha_id: "cid-1" } }),
  });
  assert.equal(captcha.ok, false);
  assert.equal(captcha.requireCaptcha, true);
  assert.equal(captcha.captchaId, "cid-1");

  const invalid = await requestLoginCode({ mobile: "123" }, { fetchImpl: mockFetch({}) });
  assert.equal(invalid.code, "invalid_mobile");
});

test("loginWithSms sends the expected payload and extracts tokens", async () => {
  const seen: { url?: string; init?: RequestInit } = {};
  const token = "test-token-0123456789";
  const result = await loginWithSms({
    mobile: "13800138000", code: "123456", deviceId: "abcd-1234", terminal: '{"name":"otherH5","model":"other"}', blackbox: "bb",
  }, {
    fetchImpl: mockFetch({
      result_code: "success",
      data: { login_info: { token, token_type: "Bearer" }, account_login_info: { account_id: "u-1", expires_at: 1_900_000_000 } },
    }, 200, seen),
  });
  const body = JSON.parse(String(seen.init!.body));
  assert.equal(body.origin_app_id, "1100518");
  assert.equal(body.verification_code, "123456");
  assert.equal(body.authentication_type, "mobile_verification_code");
  assert.equal(new Headers(seen.init!.headers).get("Black-Box"), "bb");
  assert.equal(result.token, token);
  assert.equal(result.userId, "u-1");
  assert.equal(result.expiresAt, 1_900_000_000_000);
});

test("maps server error codes to readable messages", async () => {
  assert.equal(loginErrorMessage("vc_validation_failed"), "验证码错误，请重试");
  assert.equal(loginErrorMessage("frequent_operation"), "操作频繁，请稍后再试");
  await assert.rejects(
    () => loginWithSms({ mobile: "13800138000", code: "000000", deviceId: "d", terminal: "t", blackbox: "b" }, {
      fetchImpl: mockFetch({ result_code: "vc_expired" }),
    }),
    /验证码已过期/,
  );
});

test("extractNioLogin accepts flat and nested payloads", () => {
  const nested = extractNioLogin({ data: { account_login_info: { token: "a".repeat(20), account_id: "42", expires_in: 3600 } } }, 1000);
  assert.equal(nested?.token, "a".repeat(20));
  assert.equal(nested?.userId, "42");
  assert.equal(nested?.expiresAt, 1000 + 3_600_000);
  assert.equal(extractNioLogin({ data: { login_info: { token: "short" } } }), null);
});
