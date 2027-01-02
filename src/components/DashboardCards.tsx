import { t } from "../../apps/web/i18n.js";
import { may } from "../../apps/web/access.js";
import { Fragment, memo, useCallback, useState, type ReactNode } from "react";
import { useCardLayout } from "../hooks/useCardLayout";
import { cardLabel, toggleCardVisibility } from "../lib/card-layout";
import { getCardRvsPayload, hasRawData, isCardEmpty } from "../lib/card-rvs-data";
import { NIO_SITE_CERT } from "../lib/power";
import type { Block } from "../lib/rvs-normalize";
import { say } from "../lib/say";
import type { UiLook } from "../lib/ui-look";
import { extractVehicleStatus } from "../lib/vehicle";
import { RawDataDialog } from "./RawDataDialog";
import { CardGrid } from "./SortableCards";
import { DashCard, useEscape } from "./ui";
import { Blank, vehicleCard, type Card, type CardInput, type Tone } from "./vehicle-cards";

type Tab = "all" | "car" | "charge" | "swap" | "system";
/** 紧凑视图里照常画出来的几张，其余每张只写一句 */
const LARGE: Record<string, { tab: Tab; tone: Tone }> = {
  battery: { tab: "car", tone: "blue" }, daily_mileage: { tab: "car", tone: "" }, recent_journey: { tab: "car", tone: "" }, home_charger: { tab: "charge", tone: "warm" },
};
const GROUPS: { tab: Tab; title: string; ids: string[] }[] = [
  { tab: "car", title: t`车况`, ids: ["doors_visual", "window", "tyre", "light", "temperature", "modes", "warnings", "seat_heat", "exterior_detail", "key", "vehicle_info",
    "frdg", "box", "special", "nearby_car", "trip_share"] },
  { tab: "charge", title: t`充电`, ids: ["charging", "charge_order", "lv_batt"] },
  { tab: "swap", title: t`换电与券`, ids: ["power_swap_order", "offcar_power_swap", "stock_swap", "stock_drive"] },
  { tab: "system", title: t`系统`, ids: ["software_gps", "connection", "maintain", "remote_operate", "device"] },
];

/** 紧凑视图：按类别筛选，点一张看详情 */
function Board({ shown, cardOf, draw, children }: { shown: string[]; cardOf: (id: string) => Card; draw: (id: string) => ReactNode; children: ReactNode }) {
  const [tab, setTab] = useState<Tab>("all");
  const [opened, setOpened] = useState("");
  const close = useCallback(() => setOpened(""), []);
  const open = shown.includes(opened);
  useEscape(close, open);
  const groups = GROUPS.map(group => ({ ...group, cards: shown.filter(id => group.ids.includes(id)).map(id => ({ id, ...cardOf(id) })) }));
  const hot = (which: Tab) => groups.filter(group => which === "all" || group.tab === which).flatMap(group => group.cards).filter(card => card.tone === "hot").length;
  const inTab = (of: Tab) => tab === "all" || tab === of;
  const large = shown.filter(id => LARGE[id] && inTab(LARGE[id].tab)), attention = hot("all");
  return <div className="adjust-board">
    <div className="adjust-toolbar">
      {[{ tab: "all" as Tab, title: t`全部` }, ...GROUPS].map(({ tab: id, title }) => <button key={id} type="button" aria-pressed={tab === id}
        className={"adjust-tab" + (tab === id ? " active" : "")} onClick={() => setTab(id)}>{title}{id !== "all" && hot(id) > 0 && <i>{hot(id)}</i>}</button>)}
      <span className="adjust-spacer" />
      <span className="adjust-meta">{say`共 ${<b>{shown.length}</b>} 项${attention > 0 && <>{say` · ${<b className="adjust-hot-text">{attention}</b>} 项需注意`}</>}`}</span>
    </div>
    {large.length > 0 && <>
      <p className="adjust-section">{t`重点`}</p>
      <div className="adjust-bigs">{large.map(id => <div key={id} className={`adjust-big ${LARGE[id].tone}`} data-card={id}>{draw(id)}</div>)}</div>
    </>}
    {groups.filter(group => group.cards.length > 0 && inTab(group.tab)).map(group => <div key={group.tab}>
      <p className="adjust-section">{group.title}</p>
      <div className="adjust-smalls">
        {group.cards.map(({ id, icon, glance, tone }) => <button key={id} type="button" className={`adjust-small ${tone}`} title={t`点开看详情`} onClick={() => setOpened(id)}>
          <span className="adjust-ic">{icon}</span>
          <span className="adjust-txt"><span className="adjust-t">{cardLabel("vehicle", id)}</span><span className="adjust-s">{glance}</span></span>
        </button>)}
      </div>
    </div>)}
    {children}
    {open && <div className="adjust-overlay" role="dialog" aria-modal="true" aria-label={cardLabel("vehicle", opened)} onClick={close}>
      <div className="adjust-detail" onClick={event => event.stopPropagation()}>
        <button type="button" className="adjust-close" aria-label={t`关闭`} onClick={close}>×</button>
        {draw(opened)}
      </div>
    </div>}
  </div>;
}

/** 全部车况：可以拖动排序的卡片，或者紧凑视图 */
export const DashboardCards = memo(function DashboardCards({ look, ...given }: Omit<CardInput, "status" | "onCertificate"> & { look: UiLook }) {
  const { data, stock, checkin } = given;
  const [layout, setLayout] = useCardLayout("vehicle");
  const [raw, setRaw] = useState<{ title: string; data: Block } | null>(null);
  const [showEmpty, setShowEmpty] = useState(false);
  const [justHidden, setJustHidden] = useState("");
  const closeRaw = useCallback(() => setRaw(null), []);
  const status = extractVehicleStatus(data);
  if (!status) return <section className="panel muted"><p>{t`车辆数据不完整，请刷新或检查 API 配置。`}</p></section>;

  const input = { ...given, status, onCertificate: () => setRaw({ title: `${t`站点证书`} · ${t`证书信息`}`, data: NIO_SITE_CERT }) };
  const isEmpty = (id: string) => isCardEmpty(data, id, given);
  // 这台设备没有权限看的卡片，不说成没有数据。读不到库存，就是没有蔚来账号或账号没有分享
  const withheld = [...(may("all") ? [] : ["daily_mileage", "recent_journey", "home_charger"]), ...(stock ? [] : ["stock_swap", "stock_drive"])];
  const allowed = layout.order.filter(id => !layout.hidden.includes(id) && !withheld.includes(id)), empty = allowed.filter(isEmpty);
  const cardOf = (id: string): Card => {
    const card = vehicleCard(id, input);
    // 家充桩没有数据时写着怎样导入
    return id === "home_charger" || !isEmpty(id) ? card : { icon: card.icon, title: card.title, body: <Blank />, glance: t`暂无数据`, tone: "" };
  };
  const toggle = (id: string) => setLayout(toggleCardVisibility(layout, id));
  const draw = (id: string, handle?: ReactNode) => {
    const { icon, title, badge, extra, body } = cardOf(id);
    return <DashCard icon={icon} title={title} badge={badge} extra={extra} tools={{
      handle,
      onHide: () => { toggle(id); setJustHidden(id); },
      onShowRvs: hasRawData(id) ? () => setRaw({ title: `${cardLabel("vehicle", id)} · ${t`RVS 原始数据`}`, data: getCardRvsPayload(data, id, checkin) }) : undefined,
    }}>{body}</DashCard>;
  };
  const notes = <>
    {/* 刚隐藏的可以马上放回来，以后在设置里恢复；家庭成员没有那一页，隐藏也只在这次打开时有效 */}
    {layout.hidden.includes(justHidden) && <p className="empty-cards" role="status">
      <span>{say`已隐藏「${cardLabel("vehicle", justHidden)}」${may("admin") && t`，以后可以在「设置 → 同步与设置 → 外观与卡片」里恢复`}`}</span>
      <button type="button" className="btn ghost" onClick={() => toggle(justHidden)}>{t`撤销`}</button>
    </p>}
    {empty.length > 0 && <p className="empty-cards">
      <span>{t`${empty.length} 张卡片没有数据${showEmpty ? "" : t`，已收起：${empty.map(id => cardLabel("vehicle", id)).join(t`、`)}`}`}</span>
      <button type="button" className="btn ghost" onClick={() => setShowEmpty(!showEmpty)}>{showEmpty ? t`收起` : t`显示`}</button>
    </p>}
  </>;
  return <Fragment>
    {look === "adjust" ? <Board shown={showEmpty ? allowed : allowed.filter(id => !empty.includes(id))} cardOf={cardOf} draw={draw}>{notes}</Board>
      : <><CardGrid layout={layout} onLayout={setLayout} skip={showEmpty ? withheld : [...withheld, ...empty]}>{draw}</CardGrid>{notes}</>}
    {raw && <RawDataDialog {...raw} onClose={closeRaw} />}
  </Fragment>;
});
