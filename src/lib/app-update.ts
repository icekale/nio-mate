import { english, t } from "../../apps/web/i18n.js";
import { localFetch } from "./local-api";

export interface AppUpdate {
  current: string;
  app: "mac" | "docker";
  /** false：Docker 没有挂载 /data，删除容器时记录也会丢失 */
  dataMounted?: boolean;
  /** 上次成功查询的时间，0 表示还没有查过 */
  checkedAt: number;
  /** 比当前版本新的版本 */
  latest: { version: string; publishedAt: string; notes: string; page: string; download: string | null } | null;
  /** 最新的安卓安装包，和服务器的版本无关。urls 按先后次序试 */
  android: { version: string; urls: string[]; sha256: string } | null;
}

export async function loadAppUpdate(check = false): Promise<AppUpdate> {
  const res = await localFetch("/api/app-update", { method: check ? "POST" : "GET" });
  const body = (await res.json().catch(() => ({}))) as { update?: AppUpdate; error?: string };
  if (!res.ok || !body.update) throw new Error(body.error || t`检查更新失败，请稍后重试`);
  return body.update;
}

/** 发布说明里的更新条目；安装方法在页面上另外给出。没有英文时照列中文 */
export function releaseNotes(notes: string, inEnglish = english): Array<{ title: string; text: string }> {
  const translated = inEnglish && /^## What's new\s*$([\s\S]*?)^<\/details>/m.exec(notes);
  const changes = translated ? translated[1]! : notes.split(/^## 更新内容\s*$/m).pop()!;
  return changes.split(/\r?\n/).filter(line => /^[-*] /.test(line)).map(line => {
    const [, title = "", text] = /^\*\*(.+?)\*\*[：:]?\s*(.*)$/.exec(line.slice(2)) ?? [, "", line.slice(2)];
    return { title, text: text!.replace(/\*\*|`/g, "").replace(/\[([^\]]+)\]\([^)]*\)/g, "$1") };
  });
}
