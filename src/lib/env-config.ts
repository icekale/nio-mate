import { t } from "../../apps/web/i18n.js";
import { localFetch } from "./local-api";
export type VehicleEnv = {
  NIO_VEHICLE_API_URL: string;
  NIO_VEHICLE_ACCESS_TOKEN: string;
  NIO_VEHICLE_USER_AGENT: string;
  NIO_VEHICLE_API_METHOD: string;
  NIO_VEHICLE_POLL_DRIVING_SEC: string;
  NIO_VEHICLE_POLL_DAY_SEC: string;
  NIO_VEHICLE_POLL_NIGHT_SEC: string;
  NIO_DRIVE_TRACKING: string;
  /** 暂停记录的车辆 id，逗号分隔 */
  NIO_PAUSED_CARS: string;
  NIO_CHECKIN_AUTO: string;
  NIO_CHECKIN_RANDOM: string;
  NIO_RADIO_CHECKIN_AUTO: string;
  NIO_WELFARE_AUTO_COMPENSATE: string;
  NIO_WELFARE_AUTO_CLAIM: string;
  NIO_WELFARE_AUTO_CLAIM_CENTER: string;
  NIO_WELFARE_AUTO_BROWSE: string;
  NIO_WELFARE_AUTO_DAILY: string;
  NIO_GROUP_BOX_AUTO_RECEIVE: string;
  NIO_GROUP_BOX_LINKS: string;
  NIO_LANDING_BOX_AUTO_OPEN: string;
  NIO_ACTIVITY_AUTO_CHECKIN: string;
  NIO_ACTIVITY_IDS: string;
  NIO_MYSTERY_BOX_AUTO_OPEN: string;
  NIO_MYSTERY_BOX_CHANNEL: string;
  NIO_MYSTERY_BOX_BLACKBOX: string;
  NIO_MYSTERY_BOX_APPVER: string;
  NIO_MYSTERY_BOX_DEVICE_ID: string;
  /** 乐道账号的每日刮卡和领奖 */
  NIO_ONVO_DAILY_AUTO: string;
  NIO_ONVO_AUTO_CLAIM: string;
  /** 萤火虫账号的每日签到 */
  NIO_FIREFLY_CHECKIN_AUTO: string;
  NIO_FIREFLY_BROWSE_AUTO: string;
  NIO_CHECKIN_API_URL: string;
  NIO_CHECKIN_ACCESS_TOKEN: string;
  NIO_VEHICLE_STATUS_URL: string;
  NIO_JOURNEY_API_URL: string;
  NIO_DAILY_API_URL: string;
  NIO_VEHICLE_EXTRA_TOKEN: string;
};

export type ChangeEnv = {
  NIO_CHANGE_API_URL: string;
  NIO_CHANGE_ACCESS_TOKEN: string;
  NIO_CHANGE_USER_AGENT: string;
  NIO_CHANGE_MOBILEINFO: string;
  NIO_CHANGE_API_METHOD: string;
  NIO_CHANGE_API_BODY: string;
  NIO_CHANGE_API_MODE: string;
  NIO_CHANGE_POLL_INTERVAL: string;
};

export type GeneralEnv = {
  NIO_POLL_INTERVAL: string;
  WEB_PORT: string;
  NIO_TRAY_DISPLAY: string;
};

export type MapEnv = {
  NIO_AMAP_WEB_SERVICE_KEY: string;
  NIO_PLACE_NAMES: string;
};

export type MqttEnv = {
  NIO_MQTT_ENABLED: string;
  NIO_MQTT_URL: string;
  NIO_MQTT_USERNAME: string;
  NIO_MQTT_PASSWORD: string;
  NIO_MQTT_TOPIC_PREFIX: string;
  NIO_MQTT_DISCOVERY_PREFIX: string;
  NIO_MQTT_PUBLISH_SEC: string;
};

export type AlertEnv = {
  /** 关掉的提醒类型，逗号分隔；没列出的都会提醒 */
  NIO_ALERT_OFF: string;
  /** 免打扰时段，例如 23:00-07:00；留空表示没有 */
  NIO_ALERT_QUIET: string;
  /** 提醒和推送用的语言；留空时 Mac 应用跟随系统，Docker 版用中文。旧版服务器没有这一项 */
  NIO_LANG?: string;
  NIO_NOTIFY_WEBHOOK: string;
  NIO_TELEGRAM_BOT_TOKEN: string;
  NIO_TELEGRAM_CHAT_ID: string;
};

export interface EnvConfigResponse {
  ok: boolean;
  path?: string;
  vehicle: VehicleEnv;
  change: ChangeEnv;
  general: GeneralEnv;
  map: MapEnv;
  mqtt: MqttEnv;
  alerts: AlertEnv;
  error?: string;
}

export interface EnvFieldDef {
  key: string;
  label: string;
  type?: "text" | "password" | "textarea";
  hint?: string;
}

export const CHANGE_API_FIELDS: EnvFieldDef[] = [
  {
    key: "NIO_CHANGE_API_URL",
    label: t`订单列表 URL（可留空）`,
    type: "textarea",
    hint: t`留空即用 App「换电订单」列表 serviceOrder/getTabOrder；分页参数 offset / limit / 游标由程序自己填`,
  },
  { key: "NIO_CHANGE_ACCESS_TOKEN", label: t`Authorization Token（可留空）`, type: "password", hint: t`可与车辆 Token 相同；留空则自动沿用车辆 Token。若报「用户名不能为空」通常是此 Token 过期` },
  {
    key: "NIO_CHANGE_USER_AGENT",
    label: t`User-Agent（可选，默认 NextevCar App）`,
    hint: t`缺省时会用内置蔚来 App UA；若仍报「用户名不能为空」，请从 Postman 复制完整 User-Agent`,
  },
];

export const CHANGE_POLL_FIELDS: EnvFieldDef[] = [
  {
    key: "NIO_CHANGE_POLL_INTERVAL",
    label: t`后台定时拉取间隔（秒，默认 86400 = 1 天）`,
  },
];

/** @deprecated use CHANGE_API_FIELDS + CHANGE_POLL_FIELDS */
export const CHANGE_FIELDS: EnvFieldDef[] = [...CHANGE_API_FIELDS, ...CHANGE_POLL_FIELDS];

export const VEHICLE_API_FIELDS: EnvFieldDef[] = [
  {
    key: "NIO_VEHICLE_API_URL",
    label: t`完整请求 URL（从 Postman 复制，含 sign / timestamp）`,
    type: "textarea",
    hint: "RVS: GET https://icar.nio.com/api/2/rvs/vehicle/.../status?field=...&sign=...\nWidget: GET https://app.nio.com/app/api/icar/v2/widget/info?widget_functions=...&sign=...",
  },
  { key: "NIO_VEHICLE_ACCESS_TOKEN", label: "Authorization Token", type: "password" },
];

export const VEHICLE_POLL_FIELDS: EnvFieldDef[] = [
  {
    key: "NIO_VEHICLE_POLL_DRIVING_SEC",
    label: t`行驶中`,
  },
  {
    key: "NIO_VEHICLE_POLL_DAY_SEC",
    label: t`白天 09:00–17:00`,
  },
  {
    key: "NIO_VEHICLE_POLL_NIGHT_SEC",
    label: t`夜间 17:01–08:59`,
  },
];

export const CHECKIN_API_FIELDS: EnvFieldDef[] = [
  {
    key: "NIO_CHECKIN_API_URL",
    label: t`签到状态查询地址（GET，可选）`,
    type: "textarea",
    hint: t`GET https://gateway-front-external.nio.com/moat/10086//n/c/award/square?event=checkin&collection_id=...
也可留空使用内置默认 URL；Widget 车辆接口已含签到时可不配`,
  },
  {
    key: "NIO_CHECKIN_ACCESS_TOKEN",
    label: t`签到 Authorization Token（可留空，沿用车辆 Token）`,
    type: "password",
  },
];

export const MAP_API_FIELDS: EnvFieldDef[] = [
  {
    key: "NIO_AMAP_WEB_SERVICE_KEY",
    label: t`高德 Web 服务 Key（可选）`,
    type: "password",
    hint: t`留空时用 OpenStreetMap 查询地名`,
  },
];

export const MQTT_FIELDS: EnvFieldDef[] = [
  { key: "NIO_MQTT_URL", label: t`服务器地址`, hint: t`例如 mqtt://192.168.1.10:1883；加密连接用 mqtts://` },
  { key: "NIO_MQTT_USERNAME", label: t`用户名（可选）` },
  { key: "NIO_MQTT_PASSWORD", label: t`密码（可选）`, type: "password" },
];

/** @deprecated use VEHICLE_API_FIELDS + VEHICLE_POLL_FIELDS */
export const VEHICLE_FIELDS: EnvFieldDef[] = [...VEHICLE_API_FIELDS, ...VEHICLE_POLL_FIELDS];

/** 自动签到、领奖和开盒的开关按账号分开，在福利页面里是选中的账号；其他设置所有账号共用 */
export async function fetchEnvConfig(): Promise<EnvConfigResponse> {
  const res = await localFetch("/api/config");
  const data = (await res.json()) as EnvConfigResponse;
  if (!res.ok || !data.ok) {
    throw new Error(data.error ?? t`加载配置失败 (${res.status})`);
  }
  return data;
}

export async function saveVehicleEnv(
  vehicle: Partial<VehicleEnv>,
): Promise<void> {
  const res = await localFetch("/api/config/vehicle", {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(vehicle),
  });
  const data = await res.json();
  if (!res.ok || !data.ok) {
    throw new Error(data.error ?? t`保存车辆配置失败 (${res.status})`);
  }
}

export async function saveTrayEnv(display: string): Promise<void> {
  const res = await localFetch("/api/config/tray", {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ NIO_TRAY_DISPLAY: display }),
  });
  const data = await res.json();
  if (!res.ok || !data.ok) {
    throw new Error(data.error ?? t`保存菜单栏配置失败 (${res.status})`);
  }
}

export async function saveChangeEnv(change: ChangeEnv): Promise<void> {
  const res = await localFetch("/api/config/change", {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(change),
  });
  const data = await res.json();
  if (!res.ok || !data.ok) {
    throw new Error(data.error ?? t`保存换电配置失败 (${res.status})`);
  }
}

export async function saveMqttEnv(mqtt: Partial<MqttEnv>): Promise<void> {
  const res = await localFetch("/api/config/mqtt", {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(mqtt),
  });
  const data = await res.json();
  if (!res.ok || !data.ok) throw new Error(data.error ?? t`保存 MQTT 设置失败 (${res.status})`);
}

export async function saveAlertEnv(alerts: AlertEnv): Promise<void> {
  const res = await localFetch("/api/config/alerts", {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(alerts),
  });
  const data = await res.json();
  if (!res.ok || !data.ok) throw new Error(data.error ?? t`保存提醒设置失败 (${res.status})`);
}

export interface MonthlyReportResult {
  report: { title: string; body: string };
  /** 已送达和没有送达的渠道 */
  sent: string[];
  failed: Array<{ name: string; error: string }>;
}

/** 按已保存的设置立刻发一份本月至今的月报 */
export async function sendMonthlyReport(): Promise<MonthlyReportResult> {
  const res = await localFetch("/api/monthly-report", { method: "POST" });
  const data = await res.json();
  if (!res.ok || !data.ok) throw new Error(data.error ?? t`发送失败 (${res.status})`);
  return data;
}

export async function saveMapEnv(map: MapEnv): Promise<void> {
  const res = await localFetch("/api/config/map", {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(map),
  });
  const data = await res.json();
  if (!res.ok || !data.ok) {
    throw new Error(data.error ?? t`保存地图配置失败 (${res.status})`);
  }
}
