import { t } from "../../apps/web/i18n.js";

/** 从抓包里取出的家充桩数据，只列出页面用到的 */
export interface PowerFile {
  at: number;
  /** 抓包里最后一条加电请求的时间 */
  capturedAt?: number;
  spot?: {
    name?: string;
    model?: string;
    resource_type?: string;
    work_state?: string;
    is_online?: boolean;
    mobile_network_state?: boolean;
    reservation_state?: boolean;
    reservation_starttime?: string;
    reservation_endtime?: string;
    software_version?: string;
  };
  realtime?: { effective_state_desc?: string };
  /** 充电记录，新的在前；`charge_duration` 是毫秒 */
  services?: { start_time?: number; consume_power?: number; charge_duration?: number }[];
  /** 每月合计，按 2027-01 这样的月份取 */
  months?: Record<string, { total_charging_times: number; total_real_charge_kwh: number }>;
}

export const isPowerFile = (raw: unknown): raw is PowerFile => typeof (raw as PowerFile | null)?.at === "number";

const PLUGGED = t`已插枪`;
const WORK_STATES: Record<string, string> = { unplugin: t`未插枪`, plugin: PLUGGED, plugged: PLUGGED, charging: t`充电中`, fault: t`故障` };
export const workStateLabel = (state = "—") => WORK_STATES[state] ?? state;

export function formatDurationSec(sec: number | undefined): string {
  if (!sec || !Number.isFinite(sec) || sec < 0) return "—";
  const minutes = Math.round(sec / 60), hours = Math.floor(minutes / 60), rest = minutes % 60;
  return !hours ? t`${rest} 分钟` : rest ? t`${hours} 小时 ${rest} 分` : t`${hours} 小时`;
}

/** *.nio.com 网站的证书，2026-10-16 用 openssl 看过。说的是访问家充接口的网站，不是充电桩到期 */
export const NIO_SITE_CERT: Record<string, unknown> = {
  host: "*.nio.com",
  subject: { commonName: "*.nio.com", organization: t`上海蔚来汽车有限公司`, locality: t`上海市`, state: t`上海市`, country: "CN" },
  issuer: "GlobalSign RSA OV SSL CA 2018",
  notBefore: "2026-01-06T09:07:34Z",
  notAfter: "2027-02-07T09:07:33Z",
  publicKey: "RSA 2048",
  signatureAlgorithm: "sha256WithRSAEncryption",
  selfSigned: false,
  verifiedOn: "2026-10-16",
};
export const NIO_SITE_CERT_NOT_AFTER = "2027-02-07";
