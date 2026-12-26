import fs from "node:fs";
import path from "node:path";
import {
  LOGIN_APP_ID,
  LOGIN_GATEWAY,
  LOGIN_ORIGIN,
  LOGIN_UA,
  NioLoginError,
  extractNioLogin,
  loginErrorMessage,
  loginWithPassword,
  requestLoginCode,
} from "../../scripts/nio-login.js";
import { getLoginBlackbox, getMysteryBoxBlackbox } from "../../scripts/mystery-box-blackbox.js";

interface Input {
  action?: string;
  mode?: string;
  mobile?: string;
  countryCode?: string;
  code?: string;
  password?: string;
  captcha?: { id: string; ticket: string; type?: string };
  deviceId?: string;
  terminal?: string;
  blackbox?: string;
  planId?: string;
  channel?: string;
  pageUrl?: string | null;
  token?: string | null;
}

function deviceIdentity(input: Input): { deviceId: string; terminal: string } {
  if (input.deviceId && input.terminal) return { deviceId: input.deviceId, terminal: input.terminal };
  const dataDir = process.env.NIO_DATA_DIR?.trim() || "/data";
  const file = path.join(dataDir, "login-device.json");
  try {
    const saved = JSON.parse(fs.readFileSync(file, "utf8")) as { deviceId?: string; terminal?: string };
    if (saved.deviceId && saved.terminal) return { deviceId: saved.deviceId, terminal: saved.terminal };
  } catch { /* first login */ }
  const segment = (len: number) =>
    Array.from({ length: len }, () => "abcdefghijklmnopqrstuvwxyz0123456789"[Math.floor(Math.random() * 36)]).join("");
  const identity = {
    deviceId: `${segment(4)}-${segment(23)}`,
    terminal: JSON.stringify({ name: "otherH5", model: "other" }),
  };
  try {
    fs.mkdirSync(dataDir, { recursive: true });
    fs.writeFileSync(file, JSON.stringify(identity), { mode: 0o600 });
  } catch { /* use this visit only */ }
  return identity;
}

async function loginWithAppSms(input: {
  mobile: string;
  countryCode: string;
  code: string;
  deviceId: string;
  terminal: string;
  blackbox: string;
}) {
  const headers: Record<string, string> = {
    Accept: "application/json, text/plain, */*",
    "Accept-Language": "zh-CN,zh;q=0.9",
    Origin: LOGIN_ORIGIN,
    Referer: `${LOGIN_ORIGIN}/`,
    "User-Agent": LOGIN_UA,
    "Content-Type": "application/json",
  };
  if (input.blackbox) headers["Black-Box"] = input.blackbox;
  const response = await fetch(`${LOGIN_GATEWAY}/n/a/user/access/app/login?hash_type=sha256`, {
    method: "POST",
    headers,
    body: JSON.stringify({
      origin_app_id: "10002",
      country_code: input.countryCode,
      mobile: input.mobile,
      device_id: input.deviceId,
      terminal: input.terminal,
      verification_code: input.code.trim(),
      authentication_type: "mobile_verification_code",
      classifier: "login",
    }),
    signal: AbortSignal.timeout(20_000),
  });
  const body = (await response.json().catch(() => ({}))) as Record<string, unknown>;
  if (body.result_code !== "success") {
    const code = String(body.result_code ?? "");
    const message = String(body.display_msg ?? body.message ?? "");
    throw new NioLoginError(code || "login_failed", loginErrorMessage(code, message || "登录失败"));
  }
  const login = extractNioLogin(body);
  if (!login) throw new NioLoginError("token_missing", "登录响应中未找到会话凭据");
  return login;
}

async function run(input: Input): Promise<unknown> {
  const mobile = String(input.mobile ?? "").trim();
  const countryCode = String(input.countryCode ?? "86");
  if (input.action === "send-code") {
    return requestLoginCode({ mobile, countryCode, captcha: input.captcha });
  }
  if (input.action === "mystery-box-blackbox") {
    if (input.pageUrl) process.env.NIO_MYSTERY_BOX_PAGE_URL = input.pageUrl;
    return { blackbox: await getMysteryBoxBlackbox({
      planId: input.planId, channel: input.channel === "iOS" ? "iOS" : "Android", token: input.token ?? null,
    }) };
  }
  if (input.action !== "login") throw new Error("未知操作");
  const { deviceId, terminal } = deviceIdentity(input);
  const blackbox = input.blackbox
    || (await getLoginBlackbox(8_000).catch(() => ""));
  const common = { mobile, countryCode, deviceId, terminal, blackbox };
  if (input.mode === "password") {
    return loginWithPassword({ ...common, password: String(input.password ?? "") }, { originAppId: "10002" });
  }
  return loginWithAppSms({ ...common, code: String(input.code ?? "") });
}

async function main() {
  let text = "";
  process.stdin.setEncoding("utf8");
  for await (const chunk of process.stdin) text += chunk;
  try {
    const input = JSON.parse(text.trim() || "{}") as Input;
    const result = await run(input);
    process.stdout.write(JSON.stringify({ ok: true, result }) + "\n");
  } catch (err) {
    const code = typeof (err as { code?: unknown })?.code === "string" ? (err as { code: string }).code : "login_failed";
    const message = err instanceof Error && err.message ? err.message : "登录失败，请稍后重试";
    process.stdout.write(JSON.stringify({ ok: false, code, message }) + "\n");
  }
}

void main();
