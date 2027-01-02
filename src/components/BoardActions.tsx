import { t } from "../../apps/web/i18n.js";
import { may } from "../../apps/web/access.js";
import { IconAccount, IconLog, IconSliders, IconSwap } from "./icons";

export type BoardAction = "change" | "account" | "log" | "settings";
const ACTIONS = [
  { id: "change", label: t`刷新换电`, Icon: IconSwap, level: "operate" },
  { id: "account", label: t`我的账号`, Icon: IconAccount, level: "admin" },
  { id: "log", label: t`运行日志`, Icon: IconLog, level: "admin" },
  { id: "settings", label: t`数据同步`, Icon: IconSliders, level: "admin" },
] as const;

/** 紧凑视图最上面的几个按钮；刷新车况的按钮在页面标题旁边 */
export function BoardActions({ busy, onAction }: { busy: string | null; onAction: (action: BoardAction) => void }) {
  const shown = ACTIONS.filter(({ level }) => may(level));
  return shown.length > 0 && <div className="hero-actions">
    {shown.map(({ id, label, Icon }) => <button key={id} type="button" className="hero-action" disabled={id === "change" && !!busy} onClick={() => onAction(id)}>
      <Icon />{busy === id ? "…" : label}
    </button>)}
  </div>;
}
