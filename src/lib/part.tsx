import type { ComponentType } from "react";

/**
 * 代码另外下载的页面部件。先等 ready() 完成再显示，不用 React 的 lazy：
 * lazy 会先画出“正在载入”，代码到了还要再等 300 毫秒才换成内容。
 */
export function part<P extends object>(load: () => Promise<ComponentType<P>>) {
  let View: ComponentType<P> | undefined;
  const Part = (props: P) => {
    if (!View) throw new Error("页面部件还没有下载");
    return <View {...props} />;
  };
  const ready = async () => {
    try { View ??= await load(); } catch (cause) { throw new Error("页面没有载入完整，请刷新后重试", { cause }); }
  };
  return Object.assign(Part, { ready });
}
