import { t } from "../../apps/web/i18n.js";
import type { AUTH_SLOTS } from "./auth-slots";
import type { NioErrorKind } from "./nio-api-errors";

/** `ok` 是上次读取的结果，还没有读过时没有 */
export type AuthSlot = typeof AUTH_SLOTS[number] & { ok?: boolean | null; kind?: NioErrorKind | null };

const PROBLEMS: Record<NioErrorKind, string> = { sign: t`签名失效`, auth: t`登录失效`, generic: t`拉取失败` };
export const slotProblem = ({ ok, kind }: AuthSlot) => ok === false ? PROBLEMS[kind ?? "generic"] : "";

/** 签名失效的只能靠贴新地址，先修它；都正常时是第一个 */
export const slotToFix = (slots: AuthSlot[]): AuthSlot =>
  slots.find(slot => slot.ok === false && slot.kind === "sign") ?? slots.find(slot => slot.ok === false) ?? slots[0];

/** 导入后换了什么，`runs` 是接着重新读取的结果：ok，或者没有读到的原因 */
export interface ImportAnswer {
  result: { tokenUpdated: boolean; updated: string[]; power: string | null; warnings: string[] };
  runs?: Record<string, string>;
}
const RUNS: Record<string, string> = { vehicle: t`车况`, change: t`换电订单` };

export const importLines = ({ result: { tokenUpdated, updated, power, warnings }, runs = {} }: ImportAnswer): string[] => [
  tokenUpdated ? t`Token 已写入车况、换电和补充接口` : t`Token 未变`,
  ...(updated.length ? [t`地址已更新：${updated.join(t`、`)}`] : []),
  ...(power ? [t`加电：${power}`] : []),
  ...Object.entries(runs).map(([name, state]) => t`${RUNS[name] ?? name}：${state === "ok" ? t`已刷新` : t`刷新失败 · ${state}`}`),
  ...warnings,
];
