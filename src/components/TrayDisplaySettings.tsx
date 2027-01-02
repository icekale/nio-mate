import { t } from "../../apps/web/i18n.js";
import { useState } from "react";
import { saveTrayEnv } from "../lib/env-config";
import { say } from "../lib/say";
import { settingSaver } from "../lib/setting-saver";
import { parseTrayDisplay, previewTrayTitle, serializeTrayDisplay, TRAY_DISPLAY_OPTIONS, type TrayDisplayField } from "../lib/tray-display";
import type { Tell } from "./SettingsPage";

/** 菜单栏上显示哪几个数字，勾选后马上保存 */
export function TrayDisplaySettings({ initialDisplay, tell }: { initialDisplay: string; tell: Tell }) {
  const [shown, setShown] = useState(() => parseTrayDisplay(initialDisplay));
  const [saver] = useState(() => {
    const made = settingSaver<"shown">(changed => saveTrayEnv(changed.shown!));
    made.loaded({ shown: initialDisplay });
    return made;
  });
  const toggle = async (id: TrayDisplayField) => {
    const next = shown.includes(id) ? shown.filter(other => other !== id) : [...shown, id];
    // 全部去掉的话，菜单栏上就什么也没有了
    if (!next.length) return;
    setShown(next);
    const kept = await saver.keep("shown", serializeTrayDisplay(next));
    if (!kept) return;
    setShown(parseTrayDisplay(kept.value));
    tell(kept.error);
  };
  return <section>
    <h3>{t`菜单栏上的数字`}</h3>
    <p className="tray-display-preview">{say`预览：${<strong>{previewTrayTitle(shown)}</strong>}`}</p>
    <div className="tray-display-options">
      {TRAY_DISPLAY_OPTIONS.map(({ id, label, example }) => <label key={id} className="tray-display-option">
        <input type="checkbox" checked={shown.includes(id)} onChange={() => void toggle(id)} />
        <span className="tray-display-option-label">{label}</span><span className="tray-display-option-example">{example}</span>
      </label>)}
    </div>
    <p className="muted tray-display-hint">{t`可多选，按顺序用「 · 」连接；至少保留一项`}</p>
  </section>;
}
