import { t } from "../../apps/web/i18n.js";
import { fmtTime } from "./vehicle";
import { formatFileSize } from "./storage-files";
import { reach } from "./local-api";

export type PlaceKind = "folder" | "webdav" | "s3";
export interface BackupTarget {
  on: boolean;
  /** 上次成功的时间，0 是还没有成功过 */
  doneAt: number;
  size: number;
  error: string;
  path?: string;
  url?: string;
  region?: string;
  user?: string;
}
export interface AutoBackup {
  app: "mac" | "docker";
  hasPassword: boolean;
  folder: BackupTarget;
  webdav: BackupTarget;
  /** 连着的服务器版本较旧时没有 */
  s3?: BackupTarget;
  running: "backup" | "restore" | null;
  restoreError: string;
  restored: { at: number; from: number } | null;
  keep: number;
}
export interface BackupFile {
  name: string;
  size: number;
  at: number | null;
  /** 这台设备自己备份的 */
  own: boolean;
}
export interface PlaceDraft { kind: PlaceKind; path: string; url: string; region: string; user: string; password: string }

export const PLACES: Record<PlaceKind, string> = { folder: t`目录`, webdav: "WebDAV", s3: "S3" };

async function ask<T>(input?: object): Promise<T> {
  const res = await reach("/api/auto-backup", input && { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(input) });
  const body = (await res.json().catch(() => ({}))) as { backup?: T; error?: string };
  if (!res.ok || !body.backup) throw new Error(res.status === 404 ? t`服务器的版本较旧，还没有自动备份` : body.error || t`操作失败（${res.status}）`);
  return body.backup;
}

export const loadAutoBackup = () => ask<AutoBackup>();
export const setBackupPassword = (password: string) => ask<AutoBackup>({ action: "password", password });
export const savePlace = (place: PlaceDraft) => ask<AutoBackup>({ action: "save", ...place });
export const turnOff = (kind: PlaceKind) => ask<AutoBackup>({ action: "off", kind });
export const backUpNow = () => ask<AutoBackup>({ action: "run" });
export const listBackups = (place: PlaceDraft) => ask<BackupFile[]>({ action: "list", ...place });
export const restoreFrom = (place: PlaceDraft, name: string, backupPassword: string) =>
  ask<AutoBackup>({ action: "restore", ...place, name, backupPassword });

export const draftOf = (kind: PlaceKind, saved?: BackupTarget): PlaceDraft =>
  ({ kind, path: saved?.path ?? "", url: saved?.url ?? "", region: saved?.region ?? "", user: saved?.user ?? "", password: "" });

/** 一个存放位置现在怎么样 */
export function targetState(target: BackupTarget, running: AutoBackup["running"]): { text: string; bad: boolean } {
  const last = target.doneAt ? t`上次备份 ${fmtTime(target.doneAt)}，${formatFileSize(target.size)}` : "";
  if (!target.on) return { text: last ? t`已关闭，${last}` : t`未开启`, bad: false };
  if (target.error) return { text: t`没有成功：${target.error}${last ? t`。${last}` : ""}`, bad: true };
  if (running === "backup" && !target.doneAt) return { text: t`正在备份…`, bad: false };
  return { text: last || t`等待第一次备份`, bad: false };
}
