import { language, t } from "../../apps/web/i18n.js";
import { saveInApp } from "../../apps/web/modules/core.js";
import { localDayKey } from "./date-utils";
import { localFetch, workspaceKey } from "./local-api";
export type StorageFileKind = "config" | "data";

export interface StorageFileEntry {
  id: string;
  label: string;
  path: string;
  kind: StorageFileKind;
  exists: boolean;
  sizeBytes: number | null;
  modifiedAt: number | null;
}

export interface StorageFilesResponse {
  ok: boolean;
  dataDir: string;
  userDataDir: string;
  envFile: string;
  files: StorageFileEntry[];
  error?: string;
}

export function formatFileSize(bytes: number | null): string {
  if (bytes == null) return "—";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export async function fetchStorageFiles(): Promise<StorageFilesResponse> {
  const res = await localFetch("/api/storage-files");
  const data = (await res.json()) as StorageFilesResponse;
  if (!res.ok || !data.ok) {
    throw new Error(data.error ?? t`无法加载文件列表 (${res.status})`);
  }
  return data;
}

export interface BackupBundle {
  ok?: boolean;
  format: string;
  version: number;
  exportedAt: number;
  files: Record<string, unknown>;
  error?: string;
}

export function saveFile(name: string, file: Blob) {
  if (saveInApp(name, file)) return;
  const url = URL.createObjectURL(file);
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
}

/** 每辆车的全部记录，一个 ZIP；返回大小 */
export async function downloadEverything(): Promise<number> {
  const res = await localFetch(`/api/export?lang=${language}`);
  if (!res.ok) throw new Error(((await res.json().catch(() => null)) as { error?: string } | null)?.error ?? t`导出失败 (${res.status})`);
  const file = await res.blob();
  saveFile(`nio-mate-${localDayKey()}.zip`, file);
  return file.size;
}

/** 当前车辆的备份；正在看老伙伴时是它的 */
export async function downloadBackup(): Promise<number> {
  const res = await localFetch("/api/backup");
  const data = (await res.json()) as BackupBundle;
  if (!res.ok || !data.ok) throw new Error(data.error ?? t`导出失败 (${res.status})`);
  const stamp = new Date().toISOString().slice(0, 19).replace(/[:T]/g, "-");
  const blob = new Blob([JSON.stringify(data)], { type: "application/json" });
  saveFile(`nio-mate-backup-${stamp}.json`, blob);
  return Object.keys(data.files ?? {}).length;
}

/** `companion` 表示这辆车已经不在账号里，记录放到了老伙伴 */
export async function restoreBackup(file: File): Promise<{ imported: string[]; companion: boolean }> {
  let parsed: unknown;
  try {
    parsed = JSON.parse(await file.text());
  } catch {
    throw new Error(t`备份文件不是合法 JSON`);
  }
  const res = await localFetch("/api/backup", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(parsed),
  });
  const data = (await res.json()) as { ok?: boolean; imported?: string[]; companion?: boolean; error?: string };
  if (!res.ok || !data.ok) throw new Error(data.error ?? t`恢复失败 (${res.status})`);
  if (data.companion) {
    // 「我的账号」里多了一位老伙伴
    if (workspaceKey) parent.postMessage("refresh-state", location.origin);
    else window.dispatchEvent(new Event("nio-cars"));
  }
  return { imported: data.imported ?? [], companion: data.companion === true };
}
