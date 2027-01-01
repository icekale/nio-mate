import { fromServer, t } from "../../apps/web/i18n.js";
import { localFetch } from "./local-api";
export type FetchLogSlot = "vehicle" | "change" | "checkin" | "stock_watch" | "welfare" | "system";
export type FetchLogLevel = "info" | "success" | "error";

export interface FetchLogEntry {
  id: string;
  at: number;
  slot: FetchLogSlot;
  level: FetchLogLevel;
  message: string;
  detail: Record<string, unknown> | null;
}

export interface SlotScheduleState {
  nextAt: number | null;
  intervalSec: number | null;
  detail: string | null;
}

export interface FetchLogSnapshot {
  ok: true;
  at: number;
  logCount: number;
  logLimit: number;
  schedule: {
    vehicle: SlotScheduleState;
    change: SlotScheduleState;
    checkin: SlotScheduleState;
    stock_watch: SlotScheduleState;
    welfare: SlotScheduleState;
  };
  running: {
    all: boolean;
    vehicle: boolean;
    change: boolean;
    checkin: boolean;
    stock_watch: boolean;
    welfare: boolean;
  };
  logs: FetchLogEntry[];
}

/** brief 只要每个任务最近的一条，不带详情；旧版服务器仍返回全部 */
export async function fetchRuntimeLog(brief = false): Promise<FetchLogSnapshot | null> {
  try {
    const res = await localFetch(`/api/fetch-log?${brief ? "brief=1&" : ""}_=${Date.now()}`);
    if (!res.ok) return null;
    return (await res.json()) as FetchLogSnapshot;
  } catch {
    return null;
  }
}

export const SLOT_LABELS: Record<FetchLogSlot, string> = {
  vehicle: t`车辆`,
  change: t`换电`,
  checkin: t`签到`,
  stock_watch: t`库存`,
  welfare: t`福利`,
  system: t`系统`,
};

/** 服务器写在消息开头的槽位名，一直是中文 */
const SLOT_PREFIXES: Record<FetchLogSlot, string> = { vehicle: "车辆", change: "换电", checkin: "签到", stock_watch: "库存", welfare: "福利", system: "系统" };

/** 去掉消息开头重复的槽位前缀（如「库存 · 」），行首已经显示槽位标签 */
export function logMessageBody(slot: FetchLogSlot, message: string): string {
  const prefix = `${SLOT_PREFIXES[slot] ?? slot} · `;
  return fromServer(message.startsWith(prefix) ? message.slice(prefix.length) : message);
}

/** 日志按时间倒序；为「开始拉取」找到随后同 slot 的成功/失败记录 */
export function findPairedFetchResult(
  logs: FetchLogEntry[],
  startIndex: number,
): FetchLogEntry | null {
  const start = logs[startIndex];
  if (!start.message.includes("开始拉取") && !start.message.includes("开始检查")) return null;
  for (let i = startIndex - 1; i >= 0; i -= 1) {
    const entry = logs[i];
    if (entry.slot !== start.slot) continue;
    if (entry.at < start.at) break;
    if (entry.level === "success" || entry.level === "error") return entry;
  }
  return null;
}

export function entryHasDetail(
  entry: FetchLogEntry,
  logs: FetchLogEntry[],
  index: number,
  running?: Pick<FetchLogSnapshot["running"], "vehicle" | "change" | "checkin" | "stock_watch" | "welfare">,
): boolean {
  if (entry.detail) return true;
  if (entry.message.includes("开始拉取") || entry.message.includes("开始检查")) {
    if (findPairedFetchResult(logs, index)) return true;
    if (running) {
      if (entry.slot === "vehicle" && running.vehicle) return true;
      if (entry.slot === "change" && running.change) return true;
      if (entry.slot === "checkin" && running.checkin) return true;
      if (entry.slot === "stock_watch" && running.stock_watch) return true;
      if (entry.slot === "welfare" && running.welfare) return true;
    }
  }
  return false;
}

export function resolveEntryDetail(
  entry: FetchLogEntry,
  logs: FetchLogEntry[],
  index: number,
  running?: Pick<FetchLogSnapshot["running"], "vehicle" | "change" | "checkin" | "stock_watch" | "welfare">,
): Record<string, unknown> | null {
  if (entry.detail) return entry.detail;
  const paired = findPairedFetchResult(logs, index);
  if (paired?.detail) {
    return { ...paired.detail, _fromStartLog: true, pairedMessage: paired.message };
  }
  if (entry.message.includes("开始拉取") || entry.message.includes("开始检查")) {
    const isRunning =
      running &&
      ((entry.slot === "vehicle" && running.vehicle) ||
        (entry.slot === "change" && running.change) ||
        (entry.slot === "checkin" && running.checkin) ||
        (entry.slot === "stock_watch" && running.stock_watch) ||
        (entry.slot === "welfare" && running.welfare));
    if (isRunning) {
      return {
        kind: entry.slot,
        result: "pending",
        message:
          entry.slot === "stock_watch"
            ? t`检查进行中，请稍后刷新或展开查看结果`
            : t`拉取进行中，请稍后刷新或展开查看结果`,
      };
    }
  }
  return null;
}

export interface DetailRow {
  label: string;
  value: string;
}

function fmtVal(value: unknown): string {
  if (value == null || value === "") return "—";
  if (typeof value === "boolean") return value ? t`是` : t`否`;
  if (typeof value === "number") return String(value);
  if (typeof value === "string") return fromServer(value);
  return JSON.stringify(value, null, 0);
}

export function extractRawResponse(detail: Record<string, unknown>): unknown {
  if (detail.rawResponse !== undefined) return detail.rawResponse;
  if (detail.raw !== undefined) return detail.raw;
  return null;
}

export function hasRawResponse(detail: Record<string, unknown>): boolean {
  return extractRawResponse(detail) != null;
}

export function formatRawJson(raw: unknown): string {
  if (raw == null) return "";
  if (typeof raw === "object" && raw !== null && "_truncated" in raw) {
    const cut = raw as { preview?: string; message?: string; originalSizeChars?: number };
    const header = [
      cut.message ?? t`响应体过大，以下为截断预览`,
      cut.originalSizeChars ? t`（原始约 ${cut.originalSizeChars.toLocaleString()} 字符）` : "",
    ]
      .filter(Boolean)
      .join(" ");
    return `${header}\n\n${cut.preview ?? ""}`;
  }
  return JSON.stringify(raw, null, 2);
}

export function formatApiRequest(detail: Record<string, unknown>): string | null {
  const apiRequest = detail.apiRequest as
    | { method?: string; url?: string; body?: string | null; bodyPreview?: string | null }
    | undefined;
  if (!apiRequest?.url) return null;
  const lines = [`${apiRequest.method ?? "GET"} ${apiRequest.url}`];
  const body = apiRequest.body ?? apiRequest.bodyPreview;
  if (body) lines.push(`Body:\n${body}`);
  return lines.join("\n\n");
}

export function formatLogDetailRows(detail: Record<string, unknown>): DetailRow[] {
  const rows: DetailRow[] = [];
  const kind = String(detail.kind ?? "");
  const result = String(detail.result ?? "");

  if (result === "pending") {
    rows.push({ label: t`状态`, value: t`拉取中` });
    if (detail.message) rows.push({ label: t`说明`, value: fmtVal(detail.message) });
    return rows;
  }

  if (result === "error") {
    rows.push({ label: t`结果`, value: t`失败` });
    if (detail.reason) rows.push({ label: t`失败原因`, value: fmtVal(detail.reason) });
    if (detail.hint) rows.push({ label: t`建议`, value: fmtVal(detail.hint) });
    const api = detail.api as Record<string, unknown> | undefined;
    if (api?.resultCode) rows.push({ label: t`响应代码`, value: fmtVal(api.resultCode) });
    if (api?.displayMsg) rows.push({ label: t`API 消息`, value: fmtVal(api.displayMsg) });
    if (detail.httpStatus) rows.push({ label: t`HTTP 状态`, value: fmtVal(detail.httpStatus) });
    return rows;
  }

  if (kind === "vehicle" && result === "success") {
    rows.push({ label: t`结果`, value: t`成功` });
    if (detail.sampleTime) rows.push({ label: t`采样时间`, value: fmtVal(detail.sampleTime) });
    if (detail.socPercent != null) rows.push({ label: t`电量`, value: `${detail.socPercent}%` });
    const range = detail.rangeKm as { standard?: number; actual?: number } | undefined;
    if (range) {
      rows.push({
        label: t`续航`,
        value: t`标准 ${range.standard ?? "—"} km / 实际 ${range.actual ?? "—"} km`,
      });
    }
    if (detail.mileageKm != null) rows.push({ label: t`里程`, value: `${detail.mileageKm} km` });
    const loc = detail.location as { lat?: number; lng?: number; address?: string } | undefined;
    if (loc?.address) rows.push({ label: t`位置`, value: fmtVal(loc.address) });
    else if (loc?.lat != null && loc?.lng != null) {
      rows.push({ label: t`坐标`, value: `${loc.lat}, ${loc.lng}` });
    }
    const temp = detail.temperature as { insideC?: number; outsideC?: number } | undefined;
    if (temp) {
      rows.push({
        label: t`温度`,
        value: t`车内 ${temp.insideC ?? "—"}°C / 车外 ${temp.outsideC ?? "—"}°C`,
      });
    }
    if (detail.vehicleState) rows.push({ label: t`车辆状态`, value: fmtVal(detail.vehicleState) });
    if (detail.connected != null) rows.push({ label: t`在线`, value: fmtVal(detail.connected) });
    if (detail.chargeState) rows.push({ label: t`充电状态`, value: fmtVal(detail.chargeState) });
    if (detail.resultCode) rows.push({ label: t`响应代码`, value: fmtVal(detail.resultCode) });
    return rows;
  }

  if (kind === "change" && result === "success") {
    rows.push({ label: t`结果`, value: t`成功` });
    const count = detail.orderCount;
    const total = detail.total;
    if (total != null && total !== count) {
      rows.push({ label: t`订单数`, value: t`${count} 条（接口 total ${total}）` });
    } else {
      rows.push({ label: t`订单数`, value: t`${count} 条` });
    }
    const byType = detail.byType as { label: string; count: number }[] | undefined;
    if (byType?.length) {
      rows.push({
        label: t`类型分布`,
        value: byType.map((item) => t`${fromServer(item.label)} ${item.count} 条`).join(" · "),
      });
    }
    const recentOrders = detail.recentOrders as
      | {
          index?: number;
          time?: string | null;
          type?: string | null;
          location?: string | null;
          status?: string | null;
          amount?: string | null;
        }[]
      | undefined;
    if (recentOrders?.length) {
      recentOrders.forEach((order) => {
        const parts = [fromServer(order.type), order.location, fromServer(order.status), fromServer(order.amount)].filter(Boolean);
        rows.push({
          label: order.time ?? t`最近 ${order.index ?? "?"}`,
          value: parts.join(" · ") || "—",
        });
      });
    } else {
      const legacyOrders = detail.orders as Record<string, unknown>[] | undefined;
      legacyOrders?.slice(0, 5).forEach((order) => {
        const idx = order.index ?? "?";
        rows.push({ label: t`订单 ${idx}`, value: fmtVal(order) });
      });
    }
    return rows;
  }

  if (kind === "checkin" && result === "success") {
    rows.push({ label: t`结果`, value: t`成功` });
    rows.push({ label: t`今日签到`, value: detail.checkedIn ? t`已签到` : t`未签到` });
    if (detail.continuousDays != null) {
      rows.push({ label: t`连续天数`, value: t`${detail.continuousDays} 天` });
    }
    if (detail.accumulateDays != null) {
      rows.push({ label: t`累计天数`, value: t`${detail.accumulateDays} 天` });
    }
    return rows;
  }

  if (kind === "welfare" && (result === "success" || result === "error")) {
    rows.push({ label: t`结果`, value: result === "success" ? t`成功` : t`异常` });
    if (detail.checkedIn != null) rows.push({ label: t`今日签到`, value: detail.checkedIn ? t`已签到` : t`未签到` });
    if (detail.continuousDays != null) rows.push({ label: t`连续天数`, value: t`${detail.continuousDays} 天` });
    if (detail.accumulateDays != null) rows.push({ label: t`累计天数`, value: t`${detail.accumulateDays} 天` });
    if (detail.canCompensate != null) rows.push({ label: t`可补签`, value: detail.canCompensate ? t`是` : t`否` });
    const tasks = detail.tasks as { title?: string; status?: string; reward?: string | null }[] | undefined;
    const claimable = detail.claimable as { title?: string; reward?: string | null }[] | undefined;
    if (tasks?.length) {
      rows.push({
        label: t`进行中任务`,
        value: tasks.map((task) => t`${fromServer(task.title) ?? t`任务`}（${fromServer(task.status) ?? "—"}${task.reward ? ` · ${fromServer(task.reward)}` : ""}）`).join(" · "),
      });
    }
    if (claimable?.length) {
      rows.push({
        label: t`可领取奖励`,
        value: claimable.map((task) => fromServer(task.reward) || fromServer(task.title) || t`奖励`).join(" · "),
      });
    }
    const actions = detail.actions as string[] | undefined;
    if (actions?.length) rows.push({ label: t`自动动作`, value: actions.map(fromServer).join(" · ") });
    const errors = detail.errors as string[] | undefined;
    if (errors?.length) rows.push({ label: t`异常`, value: errors.map(fromServer).join(" · ") });
    if (detail.reason) rows.push({ label: t`失败原因`, value: fmtVal(detail.reason) });
    return rows;
  }

  if (kind === "stock_watch" && result === "success") {
    rows.push({ label: t`结果`, value: t`成功` });
    if (detail.pollSec != null) rows.push({ label: t`检查间隔`, value: t`${detail.pollSec} 秒` });
    if (detail.cookieConfigured != null) {
      rows.push({ label: t`登录 Cookie`, value: detail.cookieConfigured ? t`已配置` : t`未配置` });
    }
    const items = detail.items as
      | {
          name?: string;
          label?: string;
          detectedText?: string | null;
          evidence?: string | null;
          goodsName?: string | null;
          status?: string;
        }[]
      | undefined;
    items?.forEach((item) => {
      rows.push({
        label: t`${item.name ?? t`商品`} · 检测结果`,
        value: fromServer(item.detectedText) ?? fromServer(item.label) ?? t`无法确认`,
      });
      if (item.evidence) {
        rows.push({
          label: t`${item.name ?? t`商品`} · 判断依据`,
          value: item.evidence,
        });
      }
    });
    if (detail.rawResponse) {
      rows.push({ label: t`接口响应`, value: t`展开下方「完整 API 响应」查看 goodsDetail 返回` });
    }
    return rows;
  }

  rows.push({ label: t`详情`, value: fmtVal(detail) });
  return rows;
}
