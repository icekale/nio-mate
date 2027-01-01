import { chooseLanguage, languages, readLanguage, t, type LanguageChoice } from "../../apps/web/i18n.js";
import { chooseSkin, readChoice, skins } from "../../apps/web/skin.js";
import { useState } from "react";
import { applyUiLook, readUiLook, type UiLook } from "../lib/ui-look";
import { CardLayoutSettings } from "./CardLayoutSettings";

const LOOKS: [UiLook, string][] = [["classic", t`经典列表`], ["new", t`概要`], ["adjust", t`紧凑视图`]];

/** `cards` 是能不能选显示哪些卡片：这一项对所有设备一样，只有管理员能改；「提醒」也只有管理员有 */
export function LookPanel({ cards = false }: { cards?: boolean }) {
  const [look, setLook] = useState<UiLook>(() => readUiLook());
  const [skin, setSkin] = useState(readChoice);
  return <>
    <section>
      <h3>{t`这台设备的外观`}</h3>
      <label className="setting-row">
        <span>{t`语言`}{cards && <small>{t`提醒和推送用什么语言，在「提醒」里选`}</small>}</span>
        <select value={readLanguage()} onChange={event => chooseLanguage(event.target.value as LanguageChoice)}>
          {languages.map(({ id, label }) => <option key={id} value={id}>{id === "auto" ? t`跟随系统` : label}</option>)}
        </select>
      </label>
      <fieldset className="skin-options">
        <legend>{t`皮肤`}</legend>
        {skins.map(({ id, label }) => <label key={id}>
          <input type="radio" name="skin" checked={skin === id} onChange={() => { setSkin(id); chooseSkin(id); }} />
          <span className={`skin-preview skin-${id}`} aria-hidden="true"><i /><i /><i /></span>
          {label}
        </label>)}
      </fieldset>
    </section>
    <section>
      <h3>{t`概览里的「全部车况」`}</h3>
      <p className="muted api-hint">{t`经典列表直接列出全部卡片；紧凑视图支持分类筛选，点按卡片可展开。`}</p>
      <div className="look-options" role="radiogroup" aria-label={t`显示方式`}>
        {LOOKS.map(([id, label]) => <button key={id} type="button" role="radio" aria-checked={look === id} className={`look-option${look === id ? " active" : ""}`}
          onClick={() => { setLook(id); applyUiLook(id); }}>{label}</button>)}
      </div>
      {cards && <CardLayoutSettings />}
    </section>
  </>;
}
