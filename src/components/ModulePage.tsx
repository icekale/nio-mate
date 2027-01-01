import { t } from "../../apps/web/i18n.js";
import { useEffect, useRef } from "react";
import type { Companion } from "../lib/companions";
import { saveFile } from "../lib/storage-files";
import { pageLabels, type ModulePageId } from "../../apps/web/nav.js";

/** 桌面端内嵌的网页版页面，文件由 scripts/build-tauri.mjs 放进 modules/ */
export function ModulePage({ page, vehicle, companion, revision, signedIn, onAccount }: {
  page: ModulePageId; /** 现在的车，没有时是空的 */ vehicle: string; companion?: Companion; revision: number; signedIn: boolean; onAccount: () => void;
}) {
  const key = companion?.key ?? vehicle;
  const frame = useRef<HTMLIFrameElement>(null);

  // 与网页版相同：有新采样时通知页面重新读取
  useEffect(() => { frame.current?.contentWindow?.postMessage("sample", location.origin); }, [revision]);

  // macOS 的网页组件会忽略内嵌页面发起的下载，由主窗口代为保存
  useEffect(() => {
    const onMessage = (event: MessageEvent) => {
      if (event.origin !== location.origin || event.source !== frame.current?.contentWindow) return;
      const { save, file } = (event.data ?? {}) as { save?: unknown; file?: unknown };
      if (typeof save === "string" && file instanceof Blob) saveFile(save, file);
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, []);

  if (!key) return <div className="module-note">
    <p className="muted">{signedIn ? t`请从边栏选择车辆。` : t`登录后可以使用。`}</p>
    {!signedIn && <button className="mac-primary" onClick={onAccount}>{t`打开我的账号`}</button>}
  </div>;
  return <iframe ref={frame} className="module-frame" title={pageLabels[page]}
    src={`/modules/index.html?desktop=1&vehicle=${encodeURIComponent(key)}${companion ? `&until=${companion.lastAt}` : ""}#${page}`} />;
}
