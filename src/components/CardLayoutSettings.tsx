import { t } from "../../apps/web/i18n.js";
import { useCardLayout } from "../hooks/useCardLayout";
import { CARDS, resetCardLayout, toggleCardVisibility, type CardSection } from "../lib/card-layout";
import { SortableCards } from "./SortableCards";

function CardSectionSettings({ section, title }: { section: CardSection; title: string }) {
  const [layout, setLayout] = useCardLayout(section);
  const cards = CARDS[section], hidden = layout.hidden.length;
  return <details className="setting-more">
    <summary>{hidden ? t`${title}，隐藏了 ${hidden} 张` : t`${title}，${cards.length} 张都显示`}</summary>
    <div className="card-manager-head">
      <p className="muted api-hint">{t`勾选要显示的，拖拽调整顺序。看的时候也可以用卡片右上角的按钮隐藏。`}</p>
      <button type="button" className="btn ghost btn-sm" onClick={() => resetCardLayout(section)}>{t`恢复默认`}</button>
    </div>
    <SortableCards layout={layout} onLayout={setLayout} shown={layout.order} className="card-manager-list card-manager-list-cols2" placeClass="card-manager-row">
      {(id, handle) => {
        const card = cards.find(known => known.id === id)!;
        return <>
          {handle}
          <label className="card-manager-label">
            <input type="checkbox" checked={!layout.hidden.includes(id)} onChange={() => setLayout(toggleCardVisibility(layout, id))} />
            <span><strong>{card.label}</strong><span className="muted card-manager-desc">{card.description}</span></span>
          </label>
        </>;
      }}
    </SortableCards>
  </details>;
}

/** 显示哪些卡片、按什么顺序 */
export const CardLayoutSettings = () => <>
  <CardSectionSettings section="vehicle" title={t`车况卡片`} />
  <CardSectionSettings section="orders" title={t`服务订单卡片`} />
</>;
