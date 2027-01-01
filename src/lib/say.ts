import { createElement, Fragment, type ReactNode } from "react";
import { tParts } from "../../apps/web/i18n.js";

/** 一句话里夹着链接、输入框等页面元素时用，译文可以调换它们的位置 */
export function say(parts: TemplateStringsArray, ...values: ReactNode[]): ReactNode {
  return createElement(Fragment, null, ...tParts(parts, ...values));
}
