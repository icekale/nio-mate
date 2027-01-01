import { t } from "../../apps/web/i18n.js";
import type { ComponentType } from "react";

/** 多半是服务器更新了，这个页面还是以前打开的。手机应用里没有刷新按钮，页面上要给一个 */
export const INCOMPLETE = t`页面没有载入完整，重新载入后再试。`;

/**
 * 代码另外下载的页面部件。先等 ready() 完成再显示，不用 React 的 lazy：
 * lazy 会先画出“正在载入”，代码到了还要再等 300 毫秒才换成内容。
 */
export function part<P extends object>(load: () => Promise<ComponentType<P>>) {
  let View: ComponentType<P> | undefined;
  const Part = (props: P) => {
    if (!View) throw new Error(t`页面部件还没有下载`);
    return <View {...props} />;
  };
  const ready = async () => {
    try { View ??= await load(); } catch (cause) { throw new Error(INCOMPLETE, { cause }); }
  };
  return Object.assign(Part, { ready });
}
