import { useEffect, useRef, useState } from "react";
import type { Companion } from "../lib/companions";
import { saveFile } from "../lib/storage-files";
import { pageLabels, type ModulePageId } from "../../apps/web/nav.js";

/** 桌面端内嵌的网页版页面，文件由 scripts/build-tauri.mjs 放进 modules/ */
export function ModulePage({ page, vehicleId, companion, revision, onAccount }: {
  page: ModulePageId; vehicleId: string | null; companion?: Companion; revision: number; onAccount: () => void;
}) {
  const [current, setKey] = useState<string | null>();
  const key = companion?.key ?? current;
  const frame = useRef<HTMLIFrameElement>(null);

  // 页面请求必须带上当前车辆的标识，切换车辆后重新读取
  useEffect(() => {
    let current = true;
    setKey(undefined);
    fetch("/api/session")
      .then(res => res.json())
      .then((body: { session?: { workspaceKey?: string } | null }) => { if (current) setKey(body.session?.workspaceKey ?? null); })
      .catch(() => { if (current) setKey(null); });
    return () => { current = false; };
  }, [vehicleId]);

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

  if (key === undefined) return <p className="muted module-note" role="status">正在读取…</p>;
  if (!key || (!vehicleId && !companion)) return <div className="module-note">
    <p className="muted">{key ? "请从边栏选择车辆。" : "登录后可以使用。"}</p>
    {!key && <button className="mac-primary" onClick={onAccount}>打开我的账号</button>}
  </div>;
  return <iframe ref={frame} className="module-frame" title={pageLabels[page]}
    src={`/modules/index.html?desktop=1&vehicle=${encodeURIComponent(key)}${companion ? `&until=${companion.lastAt}` : ""}#${page}`} />;
}
