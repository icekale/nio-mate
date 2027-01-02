import { t } from "../../apps/web/i18n.js";
import { localFetch, sending } from "./local-api";

type Status = "in_stock" | "out_of_stock" | "unknown" | "error" | "disabled";

export interface StockWatchItem {
  id: string;
  name: string;
  url: string;
  /** 上次检查的时间，还没有检查过时为 0 */
  at: number;
  ok: boolean;
  status: Status;
  label: string;
  goodsName: string | null;
  detectedText: string | null;
  evidence: string | null;
  error: string | null;
  /** 刚有货，还没有提醒过 */
  alert: boolean;
}

export interface StockWatchState {
  items: StockWatchItem[];
  pollSec: number;
  cookieConfigured?: boolean;
  tokenConfigured?: boolean;
}

/** 没有成功时为 null，由页面决定怎么写 */
async function ask<T>(path = "", init?: RequestInit): Promise<T | null> {
  try {
    const response = await localFetch(`/api/stock-watch${path}`, init);
    return response.ok ? await response.json() as T : null;
  } catch {
    return null;
  }
}
const change = async (path: string, body: object) =>
  (await ask<{ state?: StockWatchState }>(path, sending("PUT", body)))?.state ?? null;

export const fetchStockWatch = () => ask<StockWatchState>();
export const saveStockWatchAuth = (login: { cookie?: string; token?: string }) => change("/auth", login);
export const saveStockWatchPollSec = (pollSec: number) => change("/poll-sec", { pollSec });
/** 马上检查；不写 `id` 时检查全部 */
export const triggerStockWatchCheck = (id?: string) =>
  ask<StockWatchState>(`/check${id ? `?id=${encodeURIComponent(id)}` : ""}`, { method: "POST" });
/** 提醒已经显示，不用再提醒 */
export const ackStockWatchAlert = async (id?: string): Promise<void> => { await ask("/ack-alert", sending("POST", id ? { id } : {})); };

export const STOCK_WATCH_POLL_OPTIONS = [
  { sec: 60, label: t`1 分钟` },
  { sec: 180, label: t`3 分钟` },
  { sec: 300, label: t`5 分钟` },
  { sec: 600, label: t`10 分钟` },
  { sec: 900, label: t`15 分钟` },
  { sec: 1800, label: t`30 分钟` },
];
export const formatStockWatchPollSec = (sec: number) => STOCK_WATCH_POLL_OPTIONS.find(option => option.sec === sec)?.label
  ?? (sec % 60 ? t`每 ${sec} 秒` : t`每 ${sec / 60} 分钟`);

const TONES = { in_stock: "success", out_of_stock: "danger", error: "warning", unknown: "neutral", disabled: "neutral" } as const;
export const stockStatusTone = (status: Status) => TONES[status] ?? "neutral";

/** 用浏览器的通知提醒有货；没有显示出来时为 false */
export async function notifyStockInStock({ name, goodsName, url }: StockWatchItem): Promise<boolean> {
  if (!("Notification" in window)) return false;
  const allowed = Notification.permission === "default" ? await Notification.requestPermission() : Notification.permission;
  if (allowed !== "granted") return false;
  const notice = new Notification(t`${name} 有货提醒`, { body: goodsName ? t`${goodsName} 现在有货了` : t`监控的商品现在有货了` });
  notice.onclick = () => {
    window.open(url, "_blank", "noopener,noreferrer");
    window.focus();
  };
  return true;
}
