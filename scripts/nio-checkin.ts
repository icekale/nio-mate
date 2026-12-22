import { extractCheckinFields } from "../src/lib/checkin.js";
import { activeSession } from "./nio-session.js";
import { fetchWithAsciiHeaders, normalizeBearerToken, sanitizeHeaders } from "./http-headers.js";

const DEFAULT_CHECKIN_URL =
  "https://gateway-front-external.nio.com/moat/10086//n/c/award/square?event=checkin&collection_id=1843940587332317185";

const DEFAULT_USER_AGENT =
  "VehicleWidgetExtension/6.5.3 (com.do1.WeiLaiApp.NIOVehicleWidget; build:2612; iOS 26.5.0) Alamofire/5.9.1";

export interface CheckinFetchConfig {
  url: string;
  headers: Record<string, string>;
}

function manualToken() {
  return process.env.NIO_CHECKIN_ACCESS_TOKEN?.trim()
    || process.env.NIO_VEHICLE_ACCESS_TOKEN?.trim()
    || process.env.NIO_ACCESS_TOKEN?.trim();
}

export function hasCheckinLogin() {
  return Boolean(activeSession() || manualToken());
}

export function loadCheckinFetchConfig(): CheckinFetchConfig | null {
  const customUrl = process.env.NIO_CHECKIN_API_URL?.trim();
  const url = customUrl && !customUrl.includes("/award_cn/checkin") ? customUrl : DEFAULT_CHECKIN_URL;
  if (activeSession()) return { url: DEFAULT_CHECKIN_URL, headers: { Accept: "application/json", "User-Agent": DEFAULT_USER_AGENT } };
  const token = manualToken();

  if (!token) return null;

  const headers: Record<string, string> = {
    Accept: "application/json",
    "User-Agent": process.env.NIO_CHECKIN_USER_AGENT ?? process.env.NIO_VEHICLE_USER_AGENT ?? DEFAULT_USER_AGENT,
  };

  const headersJson = process.env.NIO_CHECKIN_API_HEADERS?.trim();
  if (headersJson) {
    try {
      Object.assign(headers, JSON.parse(headersJson) as Record<string, string>);
    } catch {
      throw new Error("NIO_CHECKIN_API_HEADERS 不是合法 JSON");
    }
  }

  const auth = normalizeBearerToken(token, "NIO_CHECKIN_ACCESS_TOKEN");
  if (auth && !headers.Authorization && !headers.authorization) {
    headers.Authorization = auth;
  }

  return { url, headers: sanitizeHeaders(headers) };
}

export function assertCheckinPayload(payload: Record<string, unknown>): void {
  const code = payload.result_code ?? payload.resultCode;
  if (code === "success" || code === "0000") return;

  const desc =
    payload.display_msg ??
    payload.message ??
    payload.debug_msg ??
    payload.result_desc ??
    String(code ?? "unknown");
  throw new Error(`签到接口失败: ${desc}`);
}

export function normalizeCheckinPayload(raw: Record<string, unknown>): Record<string, unknown> {
  const extracted = extractCheckinFields(raw);
  if (!extracted) {
    throw new Error("签到状态未确认，响应缺少 checked_in");
  }

  return {
    checked_in: extracted.checked_in,
    continuous_days: extracted.continuous_days,
    server_time: typeof raw.server_time === "number" ? raw.server_time : Date.now(),
    request_id: raw.request_id ?? null,
  };
}

export async function fetchCheckinFromApi(config: CheckinFetchConfig): Promise<Record<string, unknown>> {
  const res = await fetchWithAsciiHeaders(config.url, {
    method: "GET",
    headers: config.headers,
    signal: AbortSignal.timeout(15_000),
    redirect: "error",
  });

  const text = await res.text();
  if (!res.ok) {
    throw new Error(`签到 API HTTP ${res.status}`);
  }

  let raw: Record<string, unknown>;
  try {
    raw = JSON.parse(text.trim()) as Record<string, unknown>;
  } catch {
    throw new Error("签到 API 不是合法 JSON");
  }

  assertCheckinPayload(raw);
  return normalizeCheckinPayload(raw);
}

export const SUBMIT_URL = "https://gateway-front-external.nio.com/moat/10086/c/award_cn/checkin";

export async function submitDailyCheckin(config: CheckinFetchConfig): Promise<Record<string, unknown>> {
  const url = new URL(SUBMIT_URL);
  url.searchParams.set("app_id", "10086");
  url.searchParams.set("timestamp", String(Math.floor(Date.now() / 1000)));
  const headers: Record<string, string> = {
    Accept: "application/json",
    "Content-Type": "application/x-www-form-urlencoded",
    "User-Agent": process.env.NIO_CHECKIN_USER_AGENT || "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148 NIOAppCN/6.10.0 (com.do1.WeiLaiApp; build:2682; OS:iOS) webview/lg _dsbridge",
  };
  const authorization = config.headers.Authorization ?? config.headers.authorization;
  if (authorization) headers.Authorization = authorization;
  const response = await fetchWithAsciiHeaders(url.toString(), {
    method: "POST", headers, body: "event=checkin", redirect: "error", signal: AbortSignal.timeout(15_000),
  });
  if (!response.ok) throw new Error(`签到提交 HTTP ${response.status}`);
  const raw = await response.json();
  const code = raw?.result_code ?? raw?.resultCode;
  if (code === "credit_limit_reached") return raw; // 达到积分上限时再查当天签到状态
  if (code === "already_checked_in" || code === "repeat_checkin") {
    return { ...raw, checked_in: true };
  }
  assertCheckinPayload(raw);
  return raw;
}
