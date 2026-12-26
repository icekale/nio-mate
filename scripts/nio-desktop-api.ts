import { createHash } from "node:crypto";
import type { NioCar } from "../src/lib/nio-account.js";
import { classifyVehicleApiFailure, NioApiError, NioAuthError, NioSignError } from "../src/lib/nio-api-errors.js";
import type { NioSession, SavedLogin } from "./nio-session.js";

const CAR_LIST = "https://app.nio.com/app/api/icar/v2/switch/cars";
const APP_VERSION = "6.9.0";
const FIELDS = ["offcar_mode_status", "special", "connection", "exterior", "position", "soc", "hvac", "ac_status", "door", "window", "light_status", "tyre", "fota"];

export function vehicleUrl(vehicleId: string): string {
  const url = new URL(`https://icar.nio.com/api/2/rvs/vehicle/${encodeURIComponent(vehicleId)}/status`);
  for (const field of FIELDS) url.searchParams.append("field", field);
  return url.toString();
}

export function widgetUrl(vehicleId: string): string {
  const url = new URL("https://app.nio.com/app/api/icar/v2/widget/info");
  url.searchParams.set("vehicle_id", vehicleId);
  url.searchParams.set("widget_size", "large");
  url.searchParams.set("widget_functions", "rvs_set_doorlock,rvs_set_air_conditioner,rvs_set_tailgate,rvs_exe_findme");
  return url.toString();
}

export class VehicleAccessError extends NioApiError {}

// NIO 车况 GET 协议，保留重复 field，按键和值排序。仅用于本次登录的只读请求。
export function signedVehicleGet(input: string, { token, deviceId }: SavedLogin, now = Date.now()) {
  const url = new URL(input);
  const params = url.searchParams;
  params.delete("sign");
  params.set("app_id", "10002");
  params.set("app_ver", APP_VERSION);
  params.set("device_id", deviceId);
  params.set("region", "cn");
  params.set("lang", "zh-CN");
  params.set("timestamp", String(Math.floor(now / 1000)));
  const canonical = [...params]
    .sort(([keyA, valueA], [keyB, valueB]) => {
      if (keyA !== keyB) return keyA < keyB ? -1 : 1;
      if (valueA === valueB) return 0;
      return valueA < valueB ? -1 : 1;
    })
    .map(([key, value]) => `${key}=${value}`)
    .join("&");
  const material = `GET${url.pathname}?${canonical}2bc9b00fdcf8f7ded6d77afdd7077e79Bearer ${token}`;
  params.set("sign", createHash("md5").update(material).digest("hex"));
  return url;
}

function vehicleRoute(url: URL): boolean {
  if (url.origin === "https://app.nio.com") {
    return ["/app/api/icar/v2/switch/cars", "/app/api/icar/v2/widget/info"].includes(url.pathname);
  }
  return url.origin === "https://icar.nio.com" && (
    /^\/api\/2\/rvs\/vehicle\/[\w-]+\/status$/.test(url.pathname) ||
    ["/api/1/vehicle/journey_merge/status", "/api/1/vehicle/journeys/daily_data"].includes(url.pathname)
  );
}

const GATEWAY = "https://gateway-front-external.nio.com";
const gatewayRoutes: Record<string, string | string[]> = {
  "/moat/10086/n/c/award/square": "GET",
  "/moat/10086/n/c/award/task/home": "GET",
  "/moat/10086/n/c/user/checkin/info": "GET",
  "/moat/10086/n/a/app/bs/csd-task/in/v2/welfare/task/in_progress": "GET",
  "/moat/10086/n/a/app/bs/csd-task/in/v2/completed/page": "GET",
  "/moat/10086/n/a/app/bs/csd-task/in/v2/failed/page": "GET",
  "/moat/10086/n/a/app/bs/csd-task/in/v2/welfare/task/finished": "GET",
  "/moat/10086/n/a/app/bs/csd-task/in/v2/page": "GET",
  "/moat/10086/n/a/app/bs/csd-task/in/v2/detail": "GET",
  "/moat/10086/n/c/csd-config/config": "GET",
  "/moat/10086/n/a/csd-activity/collection/my_detail": "GET",
  "/moat/10086/n/a/csd-activity/collection/participation/detail": "GET",
  "/moat/10086/n/a/csd-activity/collection/detail": "GET",
  "/moat/10086/n/a/csd/reward/config": "GET",
  "/moat/10086/n/a/csd_community/h5/community/joined": "GET",
  "/moat/10086/c/award_cn/checkin": ["GET", "POST"],
  "/moat/10086/c/task_cn/home": "GET",
  "/moat/10086/c/award_cn/reparation": "POST",
  "/moat/10086/c/task_cn/award/receive": "POST",
  "/moat/10086/n/a/app/bs/csd-task/in/v2/award/receive": "POST",
  "/moat/10086/n/a/app/bs/csd-task/in/v2/task/draw": "POST",
  "/moat/10086/n/c/app/event/sync": "POST",
  "/moat/10086/n/a/csd-activity/checkin": "POST",
  "/moat/2001244/n/a/csd-activity/collection/list": "GET",
  "/moat/2001244/n/a/app/interact/lottery/plan_info": "GET",
  "/moat/2001244/n/a/app/interact/lottery/mystery_box/record_list": "GET",
  "/moat/2001244/n/a/app/interact/mystery_box/open": "POST",
  "/moat/2001244/n/a/app/interact/mystery_box/receive": "POST",
  "/moat/2001244/app/api/mercury/v1/landing-page/boxes": "GET",
  "/moat/2001244/app/api/mercury/v1/landing-page/open-box": "POST",
  "/moat/2001244/app/api/mercury/v1/landing-page/open-box/batch": "POST",
  "/moat/2001248/v1/in/group-mystery-box/receive": "POST",
  "/moat/1100367/api/v1/otd/car/ext/general/serviceOrder/getTabOrder": "POST",
};

/** 桌面凭据只发给明确支持的蔚来接口。每次重试都用当前 Token 重新构造请求。 */
export async function fetchWithSession(session: NioSession, input: string, init: RequestInit): Promise<Response> {
  const url = new URL(input);
  const method = init.method ?? "GET";
  const vehicle = method === "GET" && vehicleRoute(url);
  const allowed = gatewayRoutes[url.pathname.replace(/\/{2,}/g, "/")];
  const gateway = url.origin === GATEWAY && (Array.isArray(allowed) ? allowed.includes(method) : allowed === method);
  if ((!vehicle && !gateway) || url.username || url.password) throw new Error("该地址不支持蔚来账号授权");
  return session.request(async login => {
    const headers = new Headers(init.headers);
    headers.delete("cookie");
    headers.delete("host");
    headers.set("Authorization", `Bearer ${login.token}`);
    if (vehicle) {
      headers.set("Accept", "application/json,text/json,text/plain");
      headers.set("Accept-Language", "zh-CN,zh-Hans;q=0.9");
      headers.set("User-Agent", `VehicleWidgetExtension/${APP_VERSION} (com.do1.WeiLaiApp.NIOVehicleWidget; build:2672) Alamofire/5.9.1`);
      if (url.pathname.endsWith("/status")) {
        headers.set("widget_family", "accessoryCircular");
        headers.set("widget_identifier", "widget.small.watch.nio.guardian");
      }
    }
    const target = vehicle ? signedVehicleGet(input, login) : url;
    const response = await fetch(target, { ...init, headers, redirect: "error", signal: AbortSignal.timeout(20_000) });
    const payload = await response.clone().json().catch(() => null);
    const code = String(payload?.result_code ?? payload?.resultCode ?? "");
    const result = /^[a-z][a-z0-9_]{0,48}$|^\d{1,6}$/i.test(code) ? ` · ${code}` : "";
    const reason = `HTTP ${response.status}${result}`;
    if (code.toLowerCase().includes("sign")) throw new NioSignError(`蔚来拒绝了请求签名（${reason}）`);
    const rvs = url.pathname.startsWith("/api/2/rvs/vehicle/");
    const widget = url.pathname.endsWith("/widget/info");
    const expired = /^(?:token_expired|expired_token|access_token_expired)$/i.test(code);
    const denied = response.status === 401 || /^(?:invalid_token|token_invalid|unauthorized|not_login|auth_failed|invalid_access_token|0002)$/i.test(code);
    // RVS 也会用 HTTP 200 表示该服务未登录。只有明确过期才先续期。
    if ((rvs || widget) && !expired && (denied || response.status === 403)) {
      throw new VehicleAccessError(`${rvs ? "实时车况" : "小组件车况"}未获授权（${reason}）`);
    }
    if (expired || denied || payload?.resultMsg === "用户名不能为空") {
      throw new NioAuthError(`蔚来会话失效（${reason}）`);
    }
    return response;
  });
}

export async function discoverVehicles(session: NioSession) {
  const res = await fetchWithSession(session, CAR_LIST, { method: "GET" });
  const body = await res.json();
  if (!res.ok || body?.result_code !== "success") throw classifyVehicleApiFailure(body, res.status);
  const list = Array.isArray(body.data) ? body.data : body.data?.cars;
  if (!Array.isArray(list)) throw new Error("未能识别车辆列表");
  const cars: NioCar[] = [];
  for (const car of list) {
    const id = car?.vehicle_profile?.vehicle_id || car?.vehicle_id;
    if (typeof id !== "string" || !/^[\w-]{1,100}$/.test(id)) continue;
    if (cars.some(item => item.id === id)) continue;
    const profile = car.vehicle_profile;
    const name = String(car.display_name || car.auth_display_name || car.model_type || "蔚来");
    const labels = [car.model_type, profile?.model_type, car.model_name, profile?.model_name, name];
    const model = labels.join(" ").toUpperCase().match(/E[SCTLP]\s?\d{1,2}(?:\s?TOURING|T)?/)
      ?.[0].replace(/\s/g, "").replace("TOURING", "T");
    cars.push({ id, name, model });
  }
  return cars;
}
