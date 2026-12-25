import fs from "node:fs";
import path from "node:path";
import { writeJsonAtomic } from "./atomic-write.js";

/**
 * 桌面壳原生通知队列：sidecar 把需要本地弹出的提醒追加到共享 JSON 文件，
 * Tauri 壳轮询该文件并通过系统通知中心展示。Docker 未设置该变量时不写入。
 */
export interface DesktopNotification {
  id: number;
  title: string;
  body: string;
  tag: string;
  at: number;
}

const MAX_ITEMS = 50;

export function desktopNotifyFile(): string | null {
  const file = process.env.NIO_DESKTOP_NOTIFY_FILE?.trim();
  return file ? path.resolve(file) : null;
}

function readQueue(file: string): DesktopNotification[] {
  try {
    const raw = JSON.parse(fs.readFileSync(file, "utf8")) as unknown;
    if (!Array.isArray(raw)) return [];
    return raw.filter(
      (item): item is DesktopNotification =>
        !!item &&
        typeof item === "object" &&
        typeof (item as DesktopNotification).id === "number" &&
        typeof (item as DesktopNotification).title === "string",
    );
  } catch {
    return [];
  }
}

export function enqueueDesktopNotification(
  title: string,
  body = "",
  tag = "nio",
  now = Date.now(),
): DesktopNotification | null {
  const file = desktopNotifyFile();
  if (!file) return null;
  const queue = readQueue(file);
  const nextId = queue.reduce((max, item) => Math.max(max, item.id), 0) + 1;
  const item: DesktopNotification = { id: nextId, title, body, tag, at: now };
  queue.push(item);
  try {
    writeJsonAtomic(file, queue.slice(-MAX_ITEMS));
    return item;
  } catch (err) {
    console.warn("[desktop-notify] 写入提醒队列失败", err instanceof Error ? err.message : err);
    return null;
  }
}
