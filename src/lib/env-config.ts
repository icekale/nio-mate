/** 服务器的设置。每一项都是文字，没有填写时是空的 */
import { t } from "../../apps/web/i18n.js";
import { answered, localFetch, sending } from "./local-api";

type Texts<Key extends string> = Record<Key, string>;

/** 签到页上改了就保存的项 */
export type CheckinKey =
  | "NIO_CHECKIN_AUTO"
  | "NIO_CHECKIN_RANDOM"
  | "NIO_RADIO_CHECKIN_AUTO"
  | "NIO_WELFARE_AUTO_COMPENSATE"
  | "NIO_WELFARE_AUTO_CLAIM"
  | "NIO_WELFARE_AUTO_CLAIM_CENTER"
  | "NIO_WELFARE_AUTO_BROWSE"
  | "NIO_WELFARE_AUTO_DAILY"
  | "NIO_LANDING_BOX_AUTO_OPEN"
  | "NIO_GROUP_BOX_AUTO_RECEIVE"
  | "NIO_GROUP_BOX_LINKS"
  | "NIO_ACTIVITY_AUTO_CHECKIN"
  | "NIO_ACTIVITY_IDS"
  | "NIO_MYSTERY_BOX_AUTO_OPEN"
  | "NIO_MYSTERY_BOX_CHANNEL"
  | "NIO_MYSTERY_BOX_BLACKBOX"
  | "NIO_ONVO_DAILY_AUTO"
  | "NIO_ONVO_AUTO_CLAIM"
  | "NIO_FIREFLY_CHECKIN_AUTO"
  | "NIO_FIREFLY_BROWSE_AUTO";

/** `NIO_PAUSED_CARS` 是暂停记录的车辆 id，逗号分隔 */
export type VehicleEnv = Texts<CheckinKey
  | "NIO_VEHICLE_API_URL" | "NIO_VEHICLE_API_METHOD" | "NIO_VEHICLE_ACCESS_TOKEN" | "NIO_VEHICLE_USER_AGENT"
  | "NIO_VEHICLE_STATUS_URL" | "NIO_VEHICLE_EXTRA_TOKEN" | "NIO_JOURNEY_API_URL" | "NIO_DAILY_API_URL"
  | "NIO_VEHICLE_POLL_DRIVING_SEC" | "NIO_VEHICLE_POLL_DAY_SEC" | "NIO_VEHICLE_POLL_NIGHT_SEC" | "NIO_DRIVE_TRACKING" | "NIO_PAUSED_CARS"
  | "NIO_CHECKIN_API_URL" | "NIO_CHECKIN_ACCESS_TOKEN" | "NIO_MYSTERY_BOX_APPVER" | "NIO_MYSTERY_BOX_DEVICE_ID">;

type ChangeEnv = Texts<"NIO_CHANGE_API_URL" | "NIO_CHANGE_API_METHOD" | "NIO_CHANGE_API_BODY" | "NIO_CHANGE_API_MODE"
  | "NIO_CHANGE_ACCESS_TOKEN" | "NIO_CHANGE_USER_AGENT" | "NIO_CHANGE_MOBILEINFO" | "NIO_CHANGE_POLL_INTERVAL">;

type MapEnv = Texts<"NIO_AMAP_WEB_SERVICE_KEY" | "NIO_PLACE_NAMES">;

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

/** 一次读回来的全部设置 */
export interface EnvConfigResponse {
  ok: boolean;
  /** 存在哪个文件里 */
  path?: string;
  general: Texts<"NIO_POLL_INTERVAL" | "NIO_TRAY_DISPLAY" | "WEB_PORT">;
  vehicle: VehicleEnv;
  change: ChangeEnv;
  map: MapEnv;
  mqtt: MqttEnv;
  alerts: AlertEnv;
}

/* ---------- 读和存 ---------- */

/** 自动签到、领奖和开盒的开关按账号分开，在福利页面里是选中的账号；其他设置所有账号共用 */
export const fetchEnvConfig = async () =>
  answered<EnvConfigResponse>(await localFetch("/api/config"), status => t`加载配置失败 (${status})`);

/** 只提交改了的几项 */
const saver = <Env,>(group: string, failed: (status: number) => string) => async (changed: Partial<Env>): Promise<void> => {
  await answered(await localFetch(`/api/config/${group}`, sending("PUT", changed)), failed);
};
export const saveVehicleEnv = saver<VehicleEnv>("vehicle", status => t`保存车辆配置失败 (${status})`);
export const saveChangeEnv = saver<ChangeEnv>("change", status => t`保存换电配置失败 (${status})`);
export const saveMapEnv = saver<MapEnv>("map", status => t`保存地图配置失败 (${status})`);
export const saveMqttEnv = saver<MqttEnv>("mqtt", status => t`保存 MQTT 设置失败 (${status})`);
export const saveAlertEnv = saver<AlertEnv>("alerts", status => t`保存提醒设置失败 (${status})`);
const saveTray = saver<Texts<"NIO_TRAY_DISPLAY">>("tray", status => t`保存菜单栏配置失败 (${status})`);
export const saveTrayEnv = (display: string) => saveTray({ NIO_TRAY_DISPLAY: display });

export interface MonthlyReportResult {
  report: { title: string; body: string };
  /** 已送达和没有送达的渠道 */
  sent: string[];
  failed: Array<{ name: string; error: string }>;
}

/** 按已保存的设置立刻发一份本月至今的月报 */
export const sendMonthlyReport = async () =>
  answered<MonthlyReportResult>(await localFetch("/api/monthly-report", { method: "POST" }), status => t`发送失败 (${status})`);

/* ---------- 设置页上的输入框 ---------- */

export type EnvFieldDef = { key: string; label: string; hint?: string; type?: "text" | "password" | "textarea" };

export const VEHICLE_POLL_FIELDS: EnvFieldDef[] = [
  { key: "NIO_VEHICLE_POLL_DRIVING_SEC", label: t`行驶中` },
  { key: "NIO_VEHICLE_POLL_DAY_SEC", label: t`白天 09:00–17:00` },
  { key: "NIO_VEHICLE_POLL_NIGHT_SEC", label: t`夜间 17:01–08:59` },
];

export const CHECKIN_API_FIELDS: EnvFieldDef[] = [
  {
    key: "NIO_CHECKIN_API_URL", label: t`签到状态查询地址（GET，可选）`, type: "textarea",
    hint: t`GET https://gateway-front-external.nio.com/moat/10086//n/c/award/square?event=checkin&collection_id=...
也可留空使用内置默认 URL；Widget 车辆接口已含签到时可不配`,
  },
  { key: "NIO_CHECKIN_ACCESS_TOKEN", label: t`签到 Authorization Token（可留空，沿用车辆 Token）`, type: "password" },
];

export const MAP_API_FIELDS: EnvFieldDef[] = [
  { key: "NIO_AMAP_WEB_SERVICE_KEY", label: t`高德 Web 服务 Key（可选）`, hint: t`留空时用 OpenStreetMap 查询地名`, type: "password" },
];

export const MQTT_FIELDS: EnvFieldDef[] = [
  { key: "NIO_MQTT_URL", label: t`服务器地址`, hint: t`例如 mqtt://192.168.1.10:1883；加密连接用 mqtts://` },
  { key: "NIO_MQTT_USERNAME", label: t`用户名（可选）` },
  { key: "NIO_MQTT_PASSWORD", label: t`密码（可选）`, type: "password" },
];
