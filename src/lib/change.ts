import { fromServer, locale, t } from "../../apps/web/i18n.js";
import { dateWriter } from "./date-utils";

/** 蔚来的一笔服务订单，只列出页面用到的 */
export interface ServiceOrder {
  orderNo: string;
  orderType: string;
  orderName: string;
  orderStatus: string;
  orderStatusName: string;
  createTime: number;
  vinCode?: string;
  vehicleId?: string;
  /** 原价 */
  priceCash?: string;
  payDesc?: string;
  /** 用了权益 */
  isRight?: boolean;
  /** 实付和抵扣的方式，少付了才有；由服务器从订单详情补上 */
  payment?: { paid: number; coveredBy: string | null };
  resourceAddress?: string;
  pickUpName?: string;
  returnName?: string;
  address?: string;
  extendInfo?: Record<string, unknown>;
}

export interface ChangeResponse {
  resultCode: string;
  resultDesc: string;
  resultData: {
    data: ServiceOrder[];
    total: number | null;
    hasMore: boolean;
    lastCursorCreateTime?: number;
    lastCursorId?: number;
  };
  serviceTime?: number;
}

/** 订单没有写名称时用 */
const TYPE_NAMES: Record<string, string> = {
  pe_shaman: t`充电`,
  pe_shaman_change: t`换电`,
  service_pe_discharge: t`放电`,
  battery_flexible_upgrade: t`灵活升级`,
  nsom_so_maintenance: t`一键维保`,
  nsom_so_chauffeur: t`驾享服务`,
  chauffeur_vehicle_delivery: t`一键送车`,
  so_case_accident: t`事故报案`,
};
export const orderTypeLabel = ({ orderName, orderType }: ServiceOrder) => fromServer(orderName) || TYPE_NAMES[orderType] || orderType;

/** 订单状态有编号也有文字，不同服务用的编号不一样，两个都看；先看有没有完成 */
const STATES: { tone: "success" | "danger" | "warning"; codes: string[]; words: RegExp }[] = [
  { tone: "success", codes: ["100", "1000"], words: /完成|已支付/ },
  { tone: "danger", codes: ["255", "900"], words: /取消|终止/ },
  { tone: "warning", codes: ["30"], words: /进行|等待/ },
];
export const orderStatusTone = ({ orderStatus, orderStatusName }: ServiceOrder) =>
  STATES.find(({ codes, words }) => codes.includes(orderStatus) || words.test(orderStatusName ?? ""))?.tone ?? "neutral";

const money = new Intl.NumberFormat(locale, { minimumFractionDigits: 2, maximumFractionDigits: 2 });
export const fmtMoney = (yuan: number) => `¥${money.format(yuan)}`;
export const fmtSwapDate = dateWriter({ year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" });

/* ---------- 地点 ---------- */

export const shortStationName = (name: string) => name.replace(/^\s*蔚来换电站|蔚来换电站\s*$/g, "").trim();

type Extend = {
  batteryCapLevel?: unknown;
  targetBatteryCapLevel?: unknown;
  dealer_info?: { dealer_name?: string; dealer_address?: string };
  expected_service_location?: { poi_name?: string; poi_address?: string };
  order_finish_info?: { finish_time?: number };
};
const extendOf = (order: ServiceOrder) => (order.extendInfo ?? {}) as Extend;

export function orderLocation(order: ServiceOrder): string {
  const { dealer_info: dealer, expected_service_location: wanted } = extendOf(order);
  const stations = order.resourceAddress ? [order.resourceAddress] : [order.pickUpName, order.returnName].filter(name => name);
  return stations.map(name => shortStationName(name!)).join(" → ")
    || order.address || dealer?.dealer_name || wanted?.poi_name || wanted?.poi_address || "—";
}

/* ---------- 花费 ---------- */

type Fee = { name: string; amount: number };
function feesOf({ extendInfo }: ServiceOrder): Fee[] {
  const fees = extendInfo?.paymentInfo;
  return Array.isArray(fees) ? fees.filter(fee => fee && typeof fee === "object" && "amount" in fee) : [];
}

/** 原价；订单上没有时是各项费用的合计 */
function priceOf(order: ServiceOrder): number {
  const written = Number.parseFloat(order.priceCash ?? "");
  return written > 0 ? written : feesOf(order).reduce((sum, fee) => sum + (fee.amount ?? 0), 0);
}

export function orderAmount(order: ServiceOrder): string {
  const price = priceOf(order);
  if (order.payment) return t`${order.payment.paid > 0 ? fmtMoney(order.payment.paid) : t`免费`}（原价 ${fmtMoney(price)}）`;
  if (order.payDesc) return fromServer(order.payDesc);
  if (price > 0) return fmtMoney(price);
  return feesOf(order).map(fee => `${fromServer(fee.name)} ¥${fee.amount}`).join(t`；`) || "—";
}

/* ---------- 一笔订单的详情 ---------- */

export function orderDetailLines(order: ServiceOrder): { label: string; value: string }[] {
  const { batteryCapLevel: before, targetBatteryCapLevel: after, dealer_info: dealer, order_finish_info: finish } = extendOf(order);
  const line = (label: string, value: string | 0 | false | null | undefined) => value ? [{ label, value }] : [];
  // welcome_message 不显示：服务完成或取消后，蔚来写的仍是「正在匹配专员接单」
  return [
    ...line(t`订单号`, order.orderNo),
    ...line("VIN", order.vinCode),
    ...line(t`抵扣方式`, order.payment?.coveredBy),
    ...feesOf(order).flatMap(fee => line(t`费用明细`, `${fee.name} · ¥${fee.amount}`)),
    ...line(t`电池规格`, before != null && after != null && `${before} → ${after}`),
    ...line(t`服务中心`, dealer?.dealer_address && `${dealer.dealer_name ?? ""} ${dealer.dealer_address}`.trim()),
    ...line(t`完成时间`, finish?.finish_time && fmtSwapDate(finish.finish_time * 1000)),
  ];
}

/* ---------- 查找和合计 ---------- */

const orderYear = (order: ServiceOrder) => new Date(order.createTime).getFullYear();
/** 有订单的年份，新的在前 */
export const orderYears = (orders: ServiceOrder[]): number[] => [...new Set(orders.map(orderYear))].sort((a, b) => b - a);

/** 按年份和写的字找订单，几个词都要对得上；`year` 为 0 时不限 */
export function findOrders(orders: ServiceOrder[], year: number, text: string): ServiceOrder[] {
  const words = text.toLowerCase().split(/\s+/);
  return orders.filter(order => {
    if (year && orderYear(order) !== year) return false;
    const about = [orderLocation(order), orderTypeLabel(order), fromServer(order.orderStatusName ?? ""), orderAmount(order), order.orderNo].join("\n").toLowerCase();
    return words.every(word => about.includes(word));
  });
}

/** 灵活升级按日租还是按月租，只能从价钱看：日租最多 399 元 */
const DAY_RENT_MAX = 399;

export function analyzeServiceOrders({ resultData }: ChangeResponse) {
  const orders = [...resultData.data].sort((a, b) => b.createTime - a.createTime);
  const types = new Map<string, { type: string; label: string; count: number }>();
  for (const order of orders) {
    const known = types.get(order.orderType);
    if (known) known.count++;
    else types.set(order.orderType, { type: order.orderType, label: orderTypeLabel(order), count: 1 });
  }
  const upgrades = orders.filter(order => order.orderType === "battery_flexible_upgrade");
  const rents = upgrades.filter(order => orderStatusTone(order) === "success").map(priceOf);
  const byDay = rents.filter(rent => rent <= DAY_RENT_MAX).length;
  return {
    orders,
    total: orders.length,
    lastOrderTime: orders[0]?.createTime ?? null,
    byType: [...types.values()].sort((a, b) => b.count - a.count),
    upgradeCount: upgrades.length,
    upgradeCompleted: rents.length,
    upgradeDayCount: byDay,
    upgradeMonthCount: rents.length - byDay,
    upgradeSpent: rents.reduce((sum, rent) => sum + rent, 0),
  };
}
export type ServiceSummary = ReturnType<typeof analyzeServiceOrders>;
