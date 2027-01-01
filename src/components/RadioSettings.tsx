import { t } from "../../apps/web/i18n.js";
import { useEffect, useState } from "react";
import type { RadioShown } from "../lib/radio";

const PLACES = [
  { id: "panel", label: t`在菜单栏面板显示` },
  { id: "widget", label: t`桌面小组件`, hint: t`播放器和节目单，和车辆小组件分开，可以单独移动和移除` },
] as const;

/** 只有 Mac 应用有；改了立即生效 */
export function RadioSettings() {
  const [shown, setShown] = useState<RadioShown | null>(null);
  const [error, setError] = useState("");
  const apply = (place?: keyof RadioShown, on?: boolean) =>
    window.nioAccount!.radioShown(place, on).then(next => { setShown(next); setError(""); }, () => setError(t`设置没有保存，请重试`));
  useEffect(() => {
    void apply();
    // 小组件也能从右键菜单开关
    const reread = () => void apply();
    window.addEventListener("focus", reread);
    return () => window.removeEventListener("focus", reread);
  }, []);

  return <div className="sync-hub-panel-body api-form">
    <h3>NIO Radio</h3>
    <p className="muted">{t`在 Mac 上听 NIO Radio，不用登录。两项都关闭时停止播放，也不读取节目单。`}</p>
    {PLACES.map(place => <label key={place.id} className="row checkin-switch">
      <input type="checkbox" role="switch" checked={shown?.[place.id] ?? false} disabled={!shown} onChange={event => void apply(place.id, event.target.checked)} />
      <span>{place.label}{"hint" in place && <small className="muted">{place.hint}</small>}</span>
    </label>)}
    {error && <p className="problem" role="alert">{error}</p>}
  </div>;
}
