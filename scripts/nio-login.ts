import crypto from "node:crypto";
import type { WebLogin } from "./nio-session.js";

/** 蔚来官网登录组件（@nio-fe/nio-web-community-login-component）使用的网关与 App ID。 */
export const LOGIN_APP_ID = "1100518";
export const LOGIN_GATEWAY = `https://gateway-front-external.nio.com/moat/${LOGIN_APP_ID}`;
export const LOGIN_ORIGIN = "https://www.nio.cn";
export const LOGIN_UA =
  "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/** 与官网 SDK 一致：密码先拼首字符对应的 pepper 再做 SHA3-256，再用 RSA-OAEP 加密。 */
const PASSWORD_PEPPERS = [
  "2976ae25f6b04f719f351e2fd890fa50",
  "ed8abe8d1fc3456a8a1e366151c2a6b7",
  "6b10b3f89d1c4bfa8199ff3f74aa2887",
  "a76d51834a4f4609a38d1a0f5e3d6465",
  "e6be849e07c64511a17b777743021af3",
  "3edb5e23e8b34f848af4888feb169e9b",
  "c527b8e5816346c6a586e7ea9db27fa5",
  "bb719cd4f60d4567a19103187e855b30",
  "85c9ff17d6cf46bbbea8e8671d25a944",
  "9341dc8b84bb422598a890273a28fe09",
];

export interface CaptchaInput {
  id: string;
  ticket: string;
  type?: string;
}

export interface LoginRequestOptions {
  fetchImpl?: typeof fetch;
  timeoutMs?: number;
  originAppId?: string;
}

export interface CodeRequestResult {
  ok: boolean;
  requireCaptcha: boolean;
  captchaId?: string;
  code: string;
  message: string;
}

export interface NioLoginResult extends WebLogin {
  tokenType?: string;
}

export class NioLoginError extends Error {
  constructor(public readonly code: string, message: string) {
    super(message);
    this.name = "NioLoginError";
  }
}

export function normalizeMobile(raw: string): string {
  return raw.replace(/[\s-]/g, "");
}

export function isValidMobile(mobile: string, countryCode = "86"): boolean {
  const digits = normalizeMobile(mobile);
  if (countryCode === "86") return /^1\d{10}$/.test(digits);
  return /^\d{5,15}$/.test(digits);
}

export function pepperForPassword(password: string): string {
  const first = password.charAt(0);
  return PASSWORD_PEPPERS[Math.abs(first.charCodeAt(0) % PASSWORD_PEPPERS.length)] ?? PASSWORD_PEPPERS[0];
}

export function hashPassword(password: string): string {
  return crypto.createHash("sha3-256").update(password + pepperForPassword(password), "utf8").digest("hex");
}

function base64UrlToBuffer(value: string): Buffer {
  const normalized = value.replace(/_/g, "/").replace(/-/g, "+");
  return Buffer.from(normalized, "base64");
}

function bufferToBase64Url(buffer: Buffer): string {
  return buffer.toString("base64").replace(/\//g, "_").replace(/\+/g, "-");
}

function mgf1(seed: Buffer, length: number): Buffer {
  const chunks: Buffer[] = [];
  let counter = 0;
  let total = 0;
  while (total < length) {
    const c = Buffer.alloc(4);
    c.writeUInt32BE(counter++, 0);
    const digest = crypto.createHash("sha256").update(seed).update(c).digest();
    chunks.push(digest);
    total += digest.length;
  }
  return Buffer.concat(chunks).subarray(0, length);
}

function modPow(base: bigint, exp: bigint, mod: bigint): bigint {
  let result = 1n;
  let b = base % mod;
  let e = exp;
  while (e > 0n) {
    if (e & 1n) result = (result * b) % mod;
    e >>= 1n;
    b = (b * b) % mod;
  }
  return result;
}

/** 官网 SDK 使用 OAEP（label 哈希 SHA3-256，MGF1 使用 SHA-256），Node 的 publicEncrypt 不支持分开指定。 */
export function encryptPasswordWithKey(publicKeyValue: string, password: string): string {
  const der = base64UrlToBuffer(publicKeyValue);
  const key = crypto.createPublicKey({ key: der, format: "der", type: "spki" });
  const jwk = key.export({ format: "jwk" }) as { n?: string; e?: string };
  if (!jwk.n || !jwk.e) throw new Error("登录公钥格式无效");
  const n = BigInt(`0x${Buffer.from(jwk.n, "base64url").toString("hex")}`);
  const e = BigInt(`0x${Buffer.from(jwk.e, "base64url").toString("hex")}`);
  const k = Math.ceil(n.toString(16).length / 2);
  const hLen = 32;
  const message = Buffer.from(hashPassword(password), "utf8");
  const lHash = crypto.createHash("sha3-256").update("").digest();
  const ps = Buffer.alloc(Math.max(0, k - message.length - 2 * hLen - 2), 0);
  const db = Buffer.concat([lHash, ps, Buffer.from([0x01]), message]);
  const seed = crypto.randomBytes(hLen);
  const dbMask = mgf1(seed, k - hLen - 1);
  const maskedDb = Buffer.from(db.map((byte, index) => byte ^ (dbMask[index] ?? 0)));
  const seedMask = mgf1(maskedDb, hLen);
  const maskedSeed = Buffer.from(seed.map((byte, index) => byte ^ (seedMask[index] ?? 0)));
  const em = Buffer.concat([Buffer.from([0x00]), maskedSeed, maskedDb]);
  const m = BigInt(`0x${em.toString("hex")}`);
  const c = modPow(m, e, n);
  const encrypted = Buffer.from(c.toString(16).padStart(k * 2, "0"), "hex");
  return bufferToBase64Url(encrypted);
}

function gatewayHeaders(blackbox?: string): Record<string, string> {
  const headers: Record<string, string> = {
    Accept: "application/json, text/plain, */*",
    "Accept-Language": "zh-CN,zh;q=0.9",
    Origin: LOGIN_ORIGIN,
    Referer: `${LOGIN_ORIGIN}/`,
    "User-Agent": LOGIN_UA,
  };
  if (blackbox) headers["Black-Box"] = blackbox;
  return headers;
}

async function readJson(res: Response): Promise<Record<string, unknown>> {
  try {
    return (await res.json()) as Record<string, unknown>;
  } catch {
    return {};
  }
}

function bodyMessage(body: Record<string, unknown>, fallback: string): string {
  const display = typeof body.display_msg === "string" ? body.display_msg : "";
  const message = typeof body.message === "string" ? body.message : "";
  return display || message || fallback;
}

export function loginErrorMessage(code: string, message?: string): string {
  switch (code) {
    case "frequent_operation":
      return message || "操作频繁，请稍后再试";
    case "vc_sending_upper_limit_reached":
      return "短信获取次数已达当日上限";
    case "vc_expired":
      return "验证码已过期，请重新获取";
    case "vc_validation_failed":
      return "验证码错误，请重试";
    case "vc_validation_failed_times":
      return "验证码错误次数过多，请稍后再试";
    case "no_registration":
      return "该手机号尚未注册，请先注册蔚来账号";
    case "require_captcha":
      return "需要完成安全验证";
    case "password_error":
    case "password_incorrect":
    case "mobile_password_error":
      return "手机号或密码不正确";
    default:
      return message || `登录失败（${code || "未知错误"}）`;
  }
}

export async function requestLoginCode(
  input: { mobile: string; countryCode?: string; captcha?: CaptchaInput },
  options: LoginRequestOptions = {},
): Promise<CodeRequestResult> {
  const mobile = normalizeMobile(input.mobile);
  const countryCode = input.countryCode || "86";
  if (!isValidMobile(mobile, countryCode)) {
    return { ok: false, requireCaptcha: false, code: "invalid_mobile", message: "请输入正确的手机号" };
  }
  const payload: Record<string, string> = { mobile, country_code: countryCode, classifier: "login" };
  if (input.captcha) {
    payload.captcha_id = input.captcha.id;
    payload.captcha_ticket = input.captcha.ticket;
    payload.captcha_type = input.captcha.type || "netease";
  }
  const fetchImpl = options.fetchImpl ?? fetch;
  const res = await fetchImpl(`${LOGIN_GATEWAY}/n/a/user/access/verification_code?hash_type=sha256`, {
    method: "POST",
    headers: { ...gatewayHeaders(), "Content-Type": "application/json" },
    body: JSON.stringify(payload),
    signal: AbortSignal.timeout(options.timeoutMs ?? 20_000),
  });
  const body = await readJson(res);
  const code = String(body.result_code ?? "");
  if (code === "success") {
    return { ok: true, requireCaptcha: false, code, message: "验证码已发送" };
  }
  if (code === "require_captcha") {
    const data = (body.data ?? {}) as Record<string, unknown>;
    return {
      ok: false,
      requireCaptcha: true,
      captchaId: typeof data.captcha_id === "string" ? data.captcha_id : undefined,
      code,
      message: loginErrorMessage(code, bodyMessage(body, "需要完成安全验证")),
    };
  }
  return {
    ok: false,
    requireCaptcha: false,
    code: code || `http_${res.status}`,
    message: loginErrorMessage(code, bodyMessage(body, "获取验证码失败")),
  };
}

/** 从登录响应中读取 token 与用户标识；响应结构可能随官网版本变化，做宽松兼容。 */
export function extractNioLogin(body: Record<string, unknown>, now = Date.now()): NioLoginResult | null {
  const data = (body.data ?? body) as Record<string, unknown>;
  const candidates: Record<string, unknown>[] = [];
  for (const key of ["login_info", "account_login_info", "account_info", "user_info"]) {
    const value = data[key];
    if (value && typeof value === "object") candidates.push(value as Record<string, unknown>);
  }
  candidates.push(data);
  for (const item of candidates) {
    const token = item.token ?? item.access_token ?? item.accessToken;
    if (typeof token !== "string" || !/^[\w.~+/-]{16,8192}={0,2}$/.test(token)) continue;
    let userId = String(item.account_id ?? item.userId ?? item.user_id ?? item.accountId ?? "");
    const findOther = (keys: string[]): unknown => {
      for (const source of [item, ...candidates]) {
        for (const key of keys) {
          const value = source[key];
          if (value != null && value !== "") return value;
        }
      }
      return undefined;
    };
    if (!userId) {
      const value = findOther(["account_id", "userId", "user_id", "accountId"]);
      if (value != null) userId = String(value);
    }
    let expiresAt: number | null = null;
    const rawExpire = findOther(["expires_at", "expire_time", "expiresAt", "expires"]);
    if (typeof rawExpire === "number" && Number.isFinite(rawExpire) && rawExpire > 0) {
      expiresAt = rawExpire < 1e11 ? rawExpire * 1000 : rawExpire;
    } else {
      const rawIn = findOther(["expires_in"]);
      if (typeof rawIn === "number" && Number.isFinite(rawIn) && rawIn > 0) expiresAt = now + rawIn * 1000;
    }
    if (!expiresAt && token.split(".").length === 3) {
      try {
        const payload = JSON.parse(Buffer.from(token.split(".")[1], "base64url").toString("utf8")) as { exp?: number };
        if (typeof payload.exp === "number") expiresAt = payload.exp * 1000;
      } catch { /* 不透明 Token */ }
    }
    const tokenType = typeof item.token_type === "string" ? item.token_type : undefined;
    return { token, expiresAt, userId, tokenType };
  }
  return null;
}

function loginFailure(body: Record<string, unknown>, fallback: string): NioLoginError {
  const code = String(body.result_code ?? body.resultCode ?? "");
  return new NioLoginError(code || "login_failed", loginErrorMessage(code, bodyMessage(body, fallback)));
}

export async function loginWithSms(
  input: { mobile: string; countryCode?: string; code: string; deviceId: string; terminal: string; blackbox: string },
  options: LoginRequestOptions = {},
): Promise<NioLoginResult> {
  const mobile = normalizeMobile(input.mobile);
  const countryCode = input.countryCode || "86";
  const fetchImpl = options.fetchImpl ?? fetch;
  const res = await fetchImpl(`${LOGIN_GATEWAY}/n/a/user/access/h5/login?hash_type=sha256`, {
    method: "POST",
    headers: { ...gatewayHeaders(input.blackbox), "Content-Type": "application/json" },
    body: JSON.stringify({
      origin_app_id: options.originAppId ?? LOGIN_APP_ID,
      country_code: countryCode,
      mobile,
      device_id: input.deviceId,
      terminal: input.terminal,
      verification_code: input.code.trim(),
      authentication_type: "mobile_verification_code",
      classifier: "login",
    }),
    signal: AbortSignal.timeout(options.timeoutMs ?? 20_000),
  });
  const body = await readJson(res);
  if (body.result_code !== "success") throw loginFailure(body, "登录失败");
  const login = extractNioLogin(body);
  if (!login) throw new NioLoginError("token_missing", "登录响应中未找到会话凭据");
  return login;
}

export async function fetchEncryptKey(options: LoginRequestOptions = {}): Promise<{ keyId: string; key: string }> {
  const fetchImpl = options.fetchImpl ?? fetch;
  const res = await fetchImpl(`${LOGIN_GATEWAY}/n/a/user/access/encrypt_key?hash_type=sha256`, {
    method: "GET",
    headers: gatewayHeaders(),
    signal: AbortSignal.timeout(options.timeoutMs ?? 20_000),
  });
  const body = await readJson(res);
  const data = (body.data ?? {}) as Record<string, unknown>;
  if (body.result_code !== "success" || typeof data.key !== "string" || typeof data.key_id !== "string") {
    throw new NioLoginError("encrypt_key_failed", bodyMessage(body, "无法获取登录加密公钥"));
  }
  return { keyId: data.key_id, key: data.key };
}

export async function loginWithPassword(
  input: { mobile: string; countryCode?: string; password: string; deviceId: string; terminal: string; blackbox: string },
  options: LoginRequestOptions = {},
): Promise<NioLoginResult> {
  const mobile = normalizeMobile(input.mobile);
  const countryCode = input.countryCode || "86";
  const { keyId, key } = await fetchEncryptKey(options);
  const encrypted = encryptPasswordWithKey(key, input.password);
  const form = new URLSearchParams({
    origin_app_id: options.originAppId ?? LOGIN_APP_ID,
    country_code: countryCode,
    mobile,
    device_id: input.deviceId,
    terminal: input.terminal,
    password_e: encrypted,
    key_id: keyId,
    authentication_type: "password",
  });
  const fetchImpl = options.fetchImpl ?? fetch;
  const res = await fetchImpl(`${LOGIN_GATEWAY}/n/a/user/access/mobile/login?hash_type=sha256`, {
    method: "POST",
    headers: {
      ...gatewayHeaders(input.blackbox),
      "Content-Type": "application/x-www-form-urlencoded;charset=UTF-8",
    },
    body: form.toString(),
    signal: AbortSignal.timeout(options.timeoutMs ?? 20_000),
  });
  const body = await readJson(res);
  if (body.result_code !== "success") throw loginFailure(body, "登录失败");
  const login = extractNioLogin(body);
  if (!login) throw new NioLoginError("token_missing", "登录响应中未找到会话凭据");
  return login;
}
