import { useCallback, useEffect, useState } from "react";
import { keepLevel } from "../../apps/web/access.js";
import { brandOf } from "../../apps/web/nav.js";
import { followBrand } from "../../apps/web/skin.js";
import type { TrayBridge } from "./tray-bridge";
import type { TrayDashboard } from "./tray-panel";

/** 菜单栏面板和桌面小组件读取的数据；有新读数时立即更新，平时每 30 秒一次 */
export function useTray(bridge: TrayBridge) {
  const [board, setBoard] = useState<TrayDashboard | null>(null);
  /** 读不到数据的原因：没有登录，或服务暂时没有响应 */
  const [problem, setProblem] = useState<"login" | "offline" | null>(null);
  const [now, setNow] = useState(Date.now());

  const load = useCallback(async () => {
    try {
      const res = await fetch(`/api/tray?_=${Date.now()}`);
      if (res.status === 401) { setBoard(null); setProblem("login"); return; }
      if (!res.ok) { setProblem("offline"); return; }
      const data = (await res.json()) as TrayDashboard;
      if (data.ok) {
        keepLevel(data.access);
        setBoard(data);
        setProblem(null);
        if (data.account.loggedIn) followBrand(brandOf(data.account.brand));
      }
    } catch { setProblem("offline"); }
  }, []);

  useEffect(() => {
    void load();
    const off = bridge.onRefresh(() => void load());
    const timer = window.setInterval(() => { setNow(Date.now()); void load(); }, 30_000);
    return () => { off(); window.clearInterval(timer); };
  }, [bridge, load]);

  return { board, problem, now, load };
}
