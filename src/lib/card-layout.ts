/** 车况卡片和订单卡片的顺序，和收起了哪几张。存在服务器上；浏览器里也留一份，服务器读不到时用 */
import { t } from "../../apps/web/i18n.js";
import { localFetch, sending, workspaceKey } from "./local-api";

export type CardSection = "vehicle" | "orders";
export type CardDef = { id: string; label: string; description: string };
export type CardLayoutState = { order: string[]; hidden: string[] };
type Saved = Partial<Record<CardSection, Partial<CardLayoutState>>>;

const cards = (rows: [id: string, label: string, description: string][]): CardDef[] =>
  rows.map(([id, label, description]) => ({ id, label, description }));

/** 按这个顺序显示，直到用户自己排过 */
export const VEHICLE_CARDS = cards([
  ["battery", t`电池`, t`电量、续航、里程`],
  ["daily_mileage", t`当日里程`, t`今天行驶、累计里程、激活天数`],
  ["recent_journey", t`最近行程`, t`最近一段行程的起终点和用时`],
  ["charging", t`充电详情`, t`充电功率、电流、电压、充电上限`],
  ["home_charger", t`家充桩`, t`家充桩在线、枪状态、预约、上次充电`],
  ["doors_visual", t`车门`, t`车门示意、上锁状态`],
  ["window", t`车窗`, t`四窗开度、天窗、后视镜`],
  ["tyre", t`轮胎`, t`四轮胎压与胎温`],
  ["software_gps", t`软件版本 / GPS`, t`版本与位置`],
  ["modes", t`特殊模式`, t`宠物/露营/守卫/CPD 等`],
  ["warnings", t`车辆报警`, t`车机上正在显示的报警`],
  ["vehicle_info", t`车辆信息`, t`里程、ID、状态`],
  ["exterior_detail", t`行驶 / 泊车`, t`驾驶模式、遥控泊车等`],
  ["seat_heat", t`座椅加热`, t`方向盘/座椅/通风/预热`],
  ["connection", t`连接状态`, t`签到、CDC/ADC、在线状态`],
  ["stock_swap", t`换电券提醒`, t`监控蔚来换电券是否有货并提醒`],
  ["stock_drive", t`驾享券提醒`, t`监控蔚来驾享服务券是否有货并提醒`],
  ["temperature", t`温度 / 空调`, t`车内/车外温度与空调扩展`],
  ["maintain", t`维保`, t`维保状态与待办`],
  ["light", t`灯光`, t`大灯、示宽灯、日行灯`],
  ["key", t`钥匙`, t`近车解锁、门把手感应`],
  ["special", t`特殊状态`, t`维修等特殊标记`],
  ["trip_share", t`行程分享`, t`行程分享状态`],
  ["nearby_car", t`近车控制`, t`近车授权与登录`],
  ["power_swap_order", t`换电订单`, t`换电订单展示`],
  ["lv_batt", t`低压电瓶`, t`12V 电瓶状态`],
  ["device", t`设备状态`, t`车载设备在线状态`],
  ["charge_order", t`充电订单`, t`当前充电订单`],
  ["remote_operate", t`远程操作`, t`远程操作状态`],
  ["offcar_power_swap", t`离车换电`, t`离车换电状态`],
  ["box", t`储物箱`, t`前后备箱/储物`],
  ["frdg", t`冰箱`, t`车载冰箱`],
]);

export const ORDER_CARDS = cards([
  ["order_overview", t`订单概览`, t`总数与分类`],
  ["upgrade_stats", t`灵活升级`, t`花费与完成次数`],
]);

const SECTIONS: Record<CardSection, CardDef[]> = { vehicle: VEHICLE_CARDS, orders: ORDER_CARDS };

export const cardLabel = (defs: CardDef[], id: string) => defs.find(card => card.id === id)?.label ?? id;

/* ---------- 排列 ---------- */

/** 后来才有的卡片放在相关的那张后面，不放到最后 */
const BESIDE: Record<string, string> = { daily_mileage: "battery", recent_journey: "daily_mileage", home_charger: "charging" };
/** 一张卡片后来分成了两张 */
const SPLIT: Record<string, string[]> = { stock_watch: ["stock_swap", "stock_drive"] };

/** 以前存的排列换成现在的卡片：去掉已经没有的和重复的，补上新加的 */
function arranged(defs: CardDef[], saved: Partial<CardLayoutState> | undefined): CardLayoutState {
  const known = new Set(defs.map(card => card.id));
  const current = (ids: string[] = []) => [...new Set(ids.flatMap(id => SPLIT[id] ?? id))].filter(id => known.has(id));
  const order = current(saved?.order);
  for (const { id } of defs) {
    if (order.includes(id)) continue;
    const beside = order.indexOf(BESIDE[id]);
    order.splice(beside < 0 ? order.length : beside + 1, 0, id);
  }
  return { order, hidden: current(saved?.hidden) };
}

/** 收起或恢复一张；最后一张不能收起 */
export function toggleCardVisibility(layout: CardLayoutState, id: string): CardLayoutState {
  if (layout.hidden.includes(id)) return { ...layout, hidden: layout.hidden.filter(other => other !== id) };
  return layout.order.length - layout.hidden.length > 1 ? { ...layout, hidden: [...layout.hidden, id] } : layout;
}

/* ---------- 读和存 ---------- */

/** 从服务器读到后发出，页面按它重新排 */
export const CARD_LAYOUT_HYDRATE_EVENT = "nio-card-layout-hydrated";
const BROWSER = "nio_card_layout_v1";
/** 按车打开的页面不存在浏览器里：分不清是哪辆 */
const inBrowser = () => !workspaceKey && !window.nioAccount;

let layouts: Saved | undefined;
/** 在这里改过几次。正在读的时候改了，读回来的就是旧的 */
let changes = 0;

function fromBrowser(): Saved {
  try {
    return (inBrowser() && JSON.parse(localStorage.getItem(BROWSER) ?? "{}")) || {};
  } catch {
    return {};
  }
}
function keep(next: Saved) {
  layouts = next;
  try {
    if (inBrowser()) localStorage.setItem(BROWSER, JSON.stringify(next));
  } catch { /* 存不下时，这次打开仍然有效 */ }
}

export async function hydrateCardLayout(): Promise<void> {
  const before = changes;
  try {
    const response = await localFetch(`/api/card-layout?_=${Date.now()}`);
    const saved = response.ok ? await response.json() as Saved | null : null;
    // 服务器上还没有排过时，仍用浏览器里的
    if (saved && before === changes && (saved.vehicle || saved.orders || !inBrowser())) keep(saved);
  } catch { /* 读不到时用浏览器里的 */ }
  layouts ??= fromBrowser();
  window.dispatchEvent(new CustomEvent(CARD_LAYOUT_HYDRATE_EVENT));
}

export const loadCardLayout = (section: CardSection, defs: CardDef[]): CardLayoutState => arranged(defs, (layouts ?? fromBrowser())[section]);

/** 马上生效，再告诉服务器；服务器没有存上时浏览器里还有 */
export function saveCardLayout(section: CardSection, layout: CardLayoutState, defs: CardDef[]): CardLayoutState {
  const saved = arranged(defs, layout);
  const next = { vehicle: loadCardLayout("vehicle", VEHICLE_CARDS), orders: loadCardLayout("orders", ORDER_CARDS), [section]: saved };
  changes++;
  keep(next);
  void localFetch("/api/card-layout", sending("PUT", next)).then(response => {
    if (!response.ok) console.warn(t`[card-layout] 服务端保存失败`, response.status);
  }, err => console.warn(t`[card-layout] 服务端不可用，已写入 localStorage`, err));
  return saved;
}

export const resetCardLayout = (section: CardSection): CardLayoutState =>
  saveCardLayout(section, { order: SECTIONS[section].map(card => card.id), hidden: [] }, SECTIONS[section]);
