import { t } from "../../apps/web/i18n.js";

/** 服务器给失败分的类：签名不对、登录失效、其他 */
export type NioErrorKind = "sign" | "auth" | "generic";

/** 用户能做什么；别的失败没有固定的做法 */
export const errorKindHint = (kind: NioErrorKind | null | undefined): string | null =>
  kind === "sign" ? t`手动填写的地址过期了，请在「设置 → 同步与设置 → 高级」里换成新的。`
    : kind === "auth" ? t`请重新登录；手动填写 Token 的，请在「设置 → 同步与设置 → 高级」里换成新的。` : null;
