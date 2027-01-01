import { t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useState } from "react";
import { parseTrayDisplay, previewTrayTitle, serializeTrayDisplay, TRAY_DISPLAY_OPTIONS, type TrayDisplayField } from "../lib/tray-display";
import { saveTrayEnv } from "../lib/env-config";
import { settingSaver } from "../lib/setting-saver";
import type { Tell } from "./SettingsPage";

export function TrayDisplaySettings({ initialDisplay, tell }: { initialDisplay: string; tell: Tell }) {
  const [fields, setFields] = useState<TrayDisplayField[]>(() => parseTrayDisplay(initialDisplay));
  const [saver] = useState(() => {
    const made = settingSaver<"shown">(({ shown }) => saveTrayEnv(shown!));
    made.loaded({ shown: initialDisplay });
    return made;
  });
  const toggle = async (id: TrayDisplayField) => {
    const next = fields.includes(id) ? fields.filter(field => field !== id) : [...fields, id];
    if (!next.length) return;
    setFields(next);
    const kept = await saver.keep("shown", serializeTrayDisplay(next));
    if (!kept) return;
    setFields(parseTrayDisplay(kept.value));
    tell(kept.error);
  };
  return (
    <section>
      <h3>{t`菜单栏上的数字`}</h3>
      <p className="tray-display-preview">{say`预览：${<strong>{previewTrayTitle(fields)}</strong>}`}</p>

      <div className="tray-display-options">
        {TRAY_DISPLAY_OPTIONS.map((opt) => (
          <label key={opt.id} className="tray-display-option">
            <input type="checkbox" checked={fields.includes(opt.id)} onChange={() => void toggle(opt.id)} />
            <span className="tray-display-option-label">{opt.label}</span>
            <span className="tray-display-option-example">{opt.example}</span>
          </label>
        ))}
      </div>

      <p className="muted tray-display-hint">{t`可多选，按顺序用「 · 」连接；至少保留一项`}</p>
    </section>
  );
}