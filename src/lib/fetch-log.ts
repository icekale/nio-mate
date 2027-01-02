import { fromServer, t } from "../../apps/web/i18n.js";
import { localFetch } from "./local-api";
import type { Block } from "./rvs-normalize";
import { chargeStateLabel, fmtLogTime, vehicleStateLabel } from "./vehicle";

/** 定时读取的几个任务；`system` 是程序自己的日志 */
type Task = "vehicle" | "change" | "checkin" | "stock_watch" | "welfare";
export type FetchLogSlot = Task | "system";

export interface FetchLogEntry {
  id: string;
  at: number;
  slot: FetchLogSlot;
  level: "info" | "success" | "error";
  message: string;
  detail: Block | null;
}

export type SlotScheduleState = { nextAt: number | null; intervalSec: number | null; detail: string | null };

export interface FetchLogSnapshot {
  ok: true;
  at: number;
  /** 从新到旧 */
  logs: FetchLogEntry[];
  logCount: number;
  logLimit: number;
  schedule: Record<Task, SlotScheduleState>;
  running: Record<Task | "all", boolean>;
}

/** brief 只要每个任务最近的一条，不带详情；旧版服务器仍返回全部 */
export async function fetchRuntimeLog(brief = false): Promise<FetchLogSnapshot | null> {
  const query = new URLSearchParams({ ...(brief && { brief: "1" }), _: String(Date.now()) });
  const response = await localFetch(`/api/fetch-log?${query}`).catch(() => null);
  return response?.ok ? response.json().catch(() => null) : null;
}

export const SLOT_LABELS: Record<FetchLogSlot, string> = {
  vehicle: t`车辆`, change: t`换电`, checkin: t`签到`, stock_watch: t`库存`, welfare: t`福利`, system: t`系统`,
};

/** 服务器写在消息开头的槽位名，一直是中文 */
const SLOT_PREFIXES: Record<FetchLogSlot, string> = { vehicle: "车辆", change: "换电", checkin: "签到", stock_watch: "库存", welfare: "福利", system: "系统" };

/** 去掉消息开头重复的槽位前缀（如「库存 · 」），行首已经显示槽位标签 */
export function logMessageBody(slot: FetchLogSlot, message: string): string {
  const prefix = `${SLOT_PREFIXES[slot] ?? slot} · `;
  return fromServer(message.startsWith(prefix) ? message.slice(prefix.length) : message);
}

/* ---------- 点开一条日志 ---------- */

/**
 * 点开后显示什么，没有可看的为 null。「开始拉取」本身没有内容，显示它后来的结果；还没有结果时写正在读。
 */
export function resolveEntryDetail(entry: FetchLogEntry, logs: FetchLogEntry[], index: number, running?: Partial<Record<FetchLogSlot, boolean>>): Block | null {
  if (entry.detail) return entry.detail;
  if (!/开始(拉取|检查)/.test(entry.message)) return null;
  const result = logs.slice(0, index).filter(later => later.slot === entry.slot && later.level !== "info" && later.at >= entry.at).at(-1);
  if (result?.detail) return { ...result.detail, pairedMessage: result.message };
  if (!running?.[entry.slot]) return null;
  return { kind: entry.slot, result: "pending", message: entry.slot === "stock_watch" ? t`检查进行中，请稍后刷新或展开查看结果` : t`拉取进行中，请稍后刷新或展开查看结果` };
}

/** 能不能点开，和点开后有没有内容用同一个判断 */
export const entryHasDetail = (...asked: Parameters<typeof resolveEntryDetail>) => resolveEntryDetail(...asked) !== null;

export const extractRawResponse = (detail: Block): unknown => detail.rawResponse ?? detail.raw ?? null;

export function formatRawJson(raw: unknown): string {
  if (raw == null) return "";
  const cut = raw as { _truncated?: unknown; preview?: string; message?: string; originalSizeChars?: number };
  if (typeof raw !== "object" || !("_truncated" in raw)) return JSON.stringify(raw, null, 2);
  const size = cut.originalSizeChars ? ` ${t`（原始约 ${cut.originalSizeChars.toLocaleString()} 字符）`}` : "";
  return `${cut.message ?? t`响应体过大，以下为截断预览`}${size}\n\n${cut.preview ?? ""}`;
}

export function formatApiRequest({ apiRequest }: Block): string | null {
  const { method = "GET", url, body, bodyPreview } = (apiRequest ?? {}) as { method?: string; url?: string; body?: string | null; bodyPreview?: string | null };
  const sent = body ?? bodyPreview;
  return url ? `${method} ${url}${sent ? `\n\nBody:\n${sent}` : ""}` : null;
}

type Row = { label: string; value: string };

const yesNo = (value: unknown) => value ? t`是` : t`否`;
function written(value: unknown): string {
  if (value == null || value === "") return "—";
  if (typeof value === "string") return fromServer(value);
  return typeof value === "boolean" ? yesNo(value) : typeof value === "number" ? String(value) : JSON.stringify(value);
}

/** 一行一行地加，没有上报的不写 */
function rowsOf(...first: Row[]) {
  const rows = first;
  const add = <T,>(label: string, value: T, write: (value: NonNullable<T>) => string = written) => {
    if (value != null && value !== "") rows.push({ label, value: write(value) });
  };
  return { rows, add };
}

type Named = { title?: string; status?: string; reward?: string | null };
type StockItem = { name?: string; label?: string; detectedText?: string | null; evidence?: string | null };

function vehicleRows(detail: Block): Row[] {
  const { rows, add } = rowsOf({ label: t`结果`, value: t`成功` });
  const range = detail.rangeKm as { standard?: number; actual?: number } | undefined;
  const place = detail.location as { lat?: number; lng?: number; address?: string } | undefined;
  const climate = detail.temperature as { insideC?: number; outsideC?: number } | undefined;
  const { vehicleState: state, chargeState: charge } = detail;
  // 服务器写的是 UTC 时间
  add(t`采样时间`, detail.sampleTime, time => { const at = Date.parse(String(time)); return Number.isNaN(at) ? written(time) : fmtLogTime(at); });
  add(t`电量`, detail.socPercent, soc => `${soc}%`);
  add(t`续航`, range, ({ standard, actual }) => t`标准 ${standard ?? "—"} km / 实际 ${actual ?? "—"} km`);
  add(t`里程`, detail.mileageKm, km => `${km} km`);
  if (place?.address) add(t`位置`, place.address);
  else if (place?.lat != null && place.lng != null) add(t`坐标`, `${place.lat}, ${place.lng}`);
  add(t`温度`, climate, ({ insideC, outsideC }) => t`车内 ${insideC ?? "—"}°C / 车外 ${outsideC ?? "—"}°C`);
  add(t`车辆状态`, state, value => typeof value === "number" ? vehicleStateLabel(value, typeof charge === "number" ? charge : undefined) : written(value));
  add(t`充电状态`, charge, value => typeof value === "number" ? chargeStateLabel(value) : written(value));
  add(t`响应代码`, detail.resultCode);
  return rows;
}

/** 出错时也写出读到的内容和每一项错误 */
function welfareRows(detail: Block): Row[] {
  const { rows, add } = rowsOf({ label: t`结果`, value: detail.result === "success" ? t`成功` : t`异常` });
  const listed = <T,>(label: string, items: unknown, write: (item: T) => string) => {
    if (Array.isArray(items) && items.length) add(label, items.map(write).join(" · "), String);
  };
  add(t`失败原因`, detail.reason);
  listed(t`没有成功`, detail.errors, (error: string) => fromServer(error));
  add(t`今日签到`, detail.checkedIn, done => done ? t`已签到` : t`未签到`);
  add(t`连续天数`, detail.continuousDays, days => t`${days} 天`);
  add(t`累计天数`, detail.accumulateDays, days => t`${days} 天`);
  add(t`可补签`, detail.canCompensate, yesNo);
  listed(t`进行中任务`, detail.tasks, ({ title, status, reward }: Named) =>
    t`${fromServer(title) ?? t`任务`}（${fromServer(status) ?? "—"}${reward ? ` · ${fromServer(reward)}` : ""}）`);
  listed(t`可领取奖励`, detail.claimable, ({ title, reward }: Named) => fromServer(reward) || fromServer(title) || t`奖励`);
  listed(t`自动动作`, detail.actions, (action: string) => fromServer(action));
  return rows;
}

function stockRows(detail: Block): Row[] {
  const { rows, add } = rowsOf({ label: t`结果`, value: t`成功` });
  add(t`检查间隔`, detail.pollSec, sec => t`${sec} 秒`);
  add(t`登录 Cookie`, detail.cookieConfigured, saved => saved ? t`已配置` : t`未配置`);
  for (const item of (detail.items ?? []) as StockItem[]) {
    const name = item.name ?? t`商品`;
    add(t`${name} · 检测结果`, fromServer(item.detectedText) ?? fromServer(item.label) ?? t`无法确认`);
    add(t`${name} · 判断依据`, item.evidence, String);
  }
  if (detail.rawResponse) add(t`接口响应`, t`展开下方「完整 API 响应」查看 goodsDetail 返回`);
  return rows;
}

/** 签到和订单的日志没有详情，只有这三个任务有 */
export function formatLogDetailRows(detail: Block): Row[] {
  if (detail.result === "pending") return [{ label: t`状态`, value: t`拉取中` }, { label: t`说明`, value: written(detail.message) }];
  if (detail.kind === "welfare") return welfareRows(detail);
  if (detail.result === "error") {
    const { rows, add } = rowsOf({ label: t`结果`, value: t`失败` });
    add(t`失败原因`, detail.reason);
    add(t`建议`, detail.hint);
    return rows;
  }
  if (detail.kind === "vehicle") return vehicleRows(detail);
  if (detail.kind === "stock_watch") return stockRows(detail);
  return [{ label: t`详情`, value: written(detail) }];
}
