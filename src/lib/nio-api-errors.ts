import { t } from "../../apps/web/i18n.js";

/** 服务器给失败分的类：签名不对、登录失效、其他 */
export type NioErrorKind = "sign" | "auth" | "generic";

/** 用户能做什么；别的失败没有固定的做法 */
export const errorKindHint = (kind: NioErrorKind | null | undefined): string | null =>
  kind === "sign" ? t`打开「更新 Token」，选中失效的那条，完整地址贴在上面。`
    : kind === "auth" ? t`请在「数据同步」重新登录或更新 Token。` : null;
