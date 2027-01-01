import { t } from "../../apps/web/i18n.js";
import { localFetch, shownCompanion, workspaceKey } from "./local-api";

/** 老伙伴：已经离开账号、还有记录的车 */
export interface Companion {
  key: string;
  /** 安装前就离开的车没有名字，由车主填写 */
  name: string | null;
  model?: string | null;
  image?: string | null;
  brand?: string | null;
  /** 不列在切换栏里，合计仍然算它 */
  hidden: boolean;
  /** 第一条和最后一条记录 */
  firstAt: number;
  lastAt: number;
}

export const monthName = (at: number) => new Date(at + 288e5).toISOString().slice(0, 7).replace("-", "/");

export async function fetchCompanions(): Promise<Companion[]> {
  const res = await localFetch("/api/session");
  if (!res.ok) throw new Error(t`无法读取车辆 (${res.status})`);
  return ((await res.json()) as { session?: { companions?: Companion[] } | null }).session?.companions ?? [];
}

export const fetchCompanion = async () => (await fetchCompanions()).find(car => car.key === shownCompanion()) ?? null;

/** 名字留空时恢复蔚来的名字 */
export async function saveCompanion(key: string, change: { name?: string; hidden?: boolean; leftOut?: boolean }): Promise<void> {
  const res = await localFetch("/api/companion", { method: "PUT", headers: { "Content-Type": "application/json", "X-Vehicle": key }, body: JSON.stringify(change) });
  if (!res.ok) throw new Error(((await res.json().catch(() => ({}))) as { error?: string }).error || t`保存失败 (${res.status})`);
  // 切换栏跟着更新
  if (workspaceKey) parent.postMessage("refresh-state", location.origin);
  else window.dispatchEvent(new Event("nio-cars"));
}
