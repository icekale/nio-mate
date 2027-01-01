import { t } from "../../apps/web/i18n.js";
import { localFetch, workspaceKey } from "./local-api";
export type CardSection = "vehicle" | "orders";

export interface CardDef {
  id: string;
  label: string;
  description?: string;
}

export interface CardLayoutState {
  order: string[];
  hidden: string[];
}

const STORAGE_KEY = "nio_card_layout_v1";
export const CARD_LAYOUT_HYDRATE_EVENT = "nio-card-layout-hydrated";

let memoryCache: Partial<Record<CardSection, CardLayoutState>> | null = null;

export const VEHICLE_CARDS: CardDef[] = [
  { id: "battery", label: t`电池`, description: t`电量、续航、里程` },
  { id: "daily_mileage", label: t`当日里程`, description: t`今天行驶、累计里程、激活天数` },
  { id: "recent_journey", label: t`最近行程`, description: t`最近一段行程的起终点和用时` },
  { id: "charging", label: t`充电详情`, description: t`充电功率、电流、电压、充电上限` },
  { id: "home_charger", label: t`家充桩`, description: t`家充桩在线、枪状态、预约、上次充电` },
  { id: "doors_visual", label: t`车门`, description: t`车门示意、上锁状态` },
  { id: "window", label: t`车窗`, description: t`四窗开度、天窗、后视镜` },
  { id: "tyre", label: t`轮胎`, description: t`四轮胎压与胎温` },
  { id: "software_gps", label: t`软件版本 / GPS`, description: t`版本与位置` },
  { id: "modes", label: t`特殊模式`, description: t`宠物/露营/守卫/CPD 等` },
  { id: "warnings", label: t`车辆报警`, description: t`车机上正在显示的报警` },
  { id: "vehicle_info", label: t`车辆信息`, description: t`里程、ID、状态` },
  { id: "exterior_detail", label: t`行驶 / 泊车`, description: t`驾驶模式、遥控泊车等` },
  { id: "seat_heat", label: t`座椅加热`, description: t`方向盘/座椅/通风/预热` },
  { id: "connection", label: t`连接状态`, description: t`签到、CDC/ADC、在线状态` },
  { id: "stock_swap", label: t`换电券提醒`, description: t`监控蔚来换电券是否有货并提醒` },
  { id: "stock_drive", label: t`驾享券提醒`, description: t`监控蔚来驾享服务券是否有货并提醒` },
  { id: "temperature", label: t`温度 / 空调`, description: t`车内/车外温度与空调扩展` },
  { id: "maintain", label: t`维保`, description: t`维保状态与待办` },
  { id: "light", label: t`灯光`, description: t`大灯、示宽灯、日行灯` },
  { id: "key", label: t`钥匙`, description: t`近车解锁、门把手感应` },
  { id: "special", label: t`特殊状态`, description: t`维修等特殊标记` },
  { id: "trip_share", label: t`行程分享`, description: t`行程分享状态` },
  { id: "nearby_car", label: t`近车控制`, description: t`近车授权与登录` },
  { id: "power_swap_order", label: t`换电订单`, description: t`换电订单展示` },
  { id: "lv_batt", label: t`低压电瓶`, description: t`12V 电瓶状态` },
  { id: "device", label: t`设备状态`, description: t`车载设备在线状态` },
  { id: "charge_order", label: t`充电订单`, description: t`当前充电订单` },
  { id: "remote_operate", label: t`远程操作`, description: t`远程操作状态` },
  { id: "offcar_power_swap", label: t`离车换电`, description: t`离车换电状态` },
  { id: "box", label: t`储物箱`, description: t`前后备箱/储物` },
  { id: "frdg", label: t`冰箱`, description: t`车载冰箱` },
];

export const ORDER_CARDS: CardDef[] = [
  { id: "order_overview", label: t`订单概览`, description: t`总数与分类` },
  { id: "swap_stats", label: t`换电统计`, description: t`花费与完成次数` },
  { id: "top_stations", label: t`常用换电站`, description: t`Top 换电站` },
];

function defaultLayout(defs: CardDef[]): CardLayoutState {
  return { order: defs.map((d) => d.id), hidden: [] };
}

const REMOVED_CARD_IDS = new Set(["doors_toggle", "order_table"]);

function normalizeCardId(id: string): string[] {
  if (REMOVED_CARD_IDS.has(id)) return [];
  if (id === "stock_watch") return ["stock_swap", "stock_drive"];
  return [id];
}

function mergeLayout(defs: CardDef[], saved: Partial<CardLayoutState> | null): CardLayoutState {
  const defaults = defaultLayout(defs);
  if (!saved) return defaults;

  const validIds = new Set(defs.map((d) => d.id));
  const order: string[] = [];
  for (const id of saved.order ?? []) {
    for (const norm of normalizeCardId(id)) {
      if (validIds.has(norm) && !order.includes(norm)) order.push(norm);
    }
  }
  for (const def of defs) {
    if (order.includes(def.id)) continue;
    const afterBattery = order.indexOf("battery");
    if ((def.id === "daily_mileage" || def.id === "recent_journey") && afterBattery >= 0) {
      const insertAt = def.id === "daily_mileage" ? afterBattery + 1 : order.indexOf("daily_mileage") + 1;
      order.splice(insertAt > 0 ? insertAt : afterBattery + 1, 0, def.id);
    } else if (def.id === "home_charger" && order.includes("charging")) {
      order.splice(order.indexOf("charging") + 1, 0, def.id);
    } else {
      order.push(def.id);
    }
  }

  const hidden = [
    ...new Set(
      (saved.hidden ?? [])
        .flatMap(normalizeCardId)
        .filter((id) => validIds.has(id) && order.includes(id)),
    ),
  ];
  return { order, hidden };
}

function readFromLocalStorage(): Partial<Record<CardSection, CardLayoutState>> {
  if (workspaceKey || window.nioAccount) return {};
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    return raw ? (JSON.parse(raw) as Partial<Record<CardSection, CardLayoutState>>) : {};
  } catch {
    return {};
  }
}

function readAll(): Partial<Record<CardSection, CardLayoutState>> {
  if (memoryCache) return memoryCache;
  return readFromLocalStorage();
}

let lastLocalSaveAt = 0;

async function persistCardLayout(data: Record<CardSection, CardLayoutState>): Promise<void> {
  lastLocalSaveAt = Date.now();
  memoryCache = data;
  try {
    if (!workspaceKey && !window.nioAccount) localStorage.setItem(STORAGE_KEY, JSON.stringify(data));
  } catch {
    /* ignore quota / private mode */
  }
  try {
    const res = await localFetch("/api/card-layout", {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(data),
    });
    if (!res.ok) {
      console.warn(t`[card-layout] 服务端保存失败`, res.status);
    }
  } catch (err) {
    console.warn(t`[card-layout] 服务端不可用，已写入 localStorage`, err);
  }
}

function writeAll(data: Record<CardSection, CardLayoutState>): void {
  void persistCardLayout(data);
}

/** 从服务端文件加载布局（桌面端每次端口不同，localStorage 会丢） */
export async function hydrateCardLayout(): Promise<void> {
  const hydrateStartedAt = Date.now();
  try {
    const res = await localFetch(`/api/card-layout?_=${Date.now()}`);
    if (res.ok) {
      const data = (await res.json()) as Partial<Record<CardSection, CardLayoutState>>;
      if (data && typeof data === "object" && !Array.isArray(data)) {
        const hasContent = Boolean(data.vehicle || data.orders || window.nioAccount || workspaceKey);
        if (hasContent && lastLocalSaveAt < hydrateStartedAt) {
          memoryCache = data;
          try {
            if (!workspaceKey && !window.nioAccount) localStorage.setItem(STORAGE_KEY, JSON.stringify(data));
          } catch {
            /* ignore */
          }
        }
      }
    }
  } catch {
    /* 纯 Web 开发无 API 时回退 localStorage */
  }

  if (!memoryCache) {
    memoryCache = readFromLocalStorage();
  }

  window.dispatchEvent(new CustomEvent(CARD_LAYOUT_HYDRATE_EVENT));
}

export function loadCardLayout(section: CardSection, defs: CardDef[]): CardLayoutState {
  const all = readAll();
  return mergeLayout(defs, all[section] ?? null);
}

export function saveCardLayout(section: CardSection, layout: CardLayoutState, defs: CardDef[]): CardLayoutState {
  const merged = mergeLayout(defs, layout);
  const all = readAll();
  all[section] = merged;
  writeAll({
    vehicle: mergeLayout(VEHICLE_CARDS, all.vehicle ?? null),
    orders: mergeLayout(ORDER_CARDS, all.orders ?? null),
  });
  return merged;
}

export function resetCardLayout(section: CardSection): CardLayoutState {
  const layout = defaultLayout(section === "vehicle" ? VEHICLE_CARDS : ORDER_CARDS);
  saveCardLayout(section, layout, section === "vehicle" ? VEHICLE_CARDS : ORDER_CARDS);
  return layout;
}

export function visibleCardIds(layout: CardLayoutState): string[] {
  const hidden = new Set(layout.hidden);
  return layout.order.filter((id) => !hidden.has(id));
}

export function isCardVisible(layout: CardLayoutState, id: string): boolean {
  return layout.order.includes(id) && !layout.hidden.includes(id);
}

export function toggleCardVisibility(layout: CardLayoutState, id: string): CardLayoutState {
  const hidden = new Set(layout.hidden);
  if (hidden.has(id)) {
    hidden.delete(id);
  } else {
    const visibleCount = layout.order.filter((x) => !hidden.has(x)).length;
    if (visibleCount <= 1) return layout;
    hidden.add(id);
  }
  return { ...layout, hidden: [...hidden] };
}

export function reorderCards(layout: CardLayoutState, activeId: string, overId: string): CardLayoutState {
  if (activeId === overId) return layout;
  const order = [...layout.order];
  const from = order.indexOf(activeId);
  const to = order.indexOf(overId);
  if (from < 0 || to < 0) return layout;
  order.splice(from, 1);
  order.splice(to, 0, activeId);
  return { ...layout, order };
}

export function cardLabel(defs: CardDef[], id: string): string {
  return defs.find((d) => d.id === id)?.label ?? id;
}
