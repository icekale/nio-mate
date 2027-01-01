import { t } from "../../apps/web/i18n.js";
import { carLabel, companionLabel } from "../../apps/web/garage.js";
import type { ChangeResponse, ServiceOrder } from "./change";
import { everyCar, localFetch, shownCar } from "./local-api";
import { fetchMaintenance, type MaintenanceRecord } from "./statistics";
import { fetchChangeData, triggerServerFetchChange } from "./storage";

/** 订单可能属于的车：账号里的，和已经离开账号的 */
export interface OrderCar {
  /** 旧版服务器不写老伙伴的编号，那时是空的 */
  id: string;
  key: string;
  /** 和网页版选车栏上写的一样 */
  name: string;
  /** 属于哪个账号 */
  account: string;
  shown: boolean;
  /** 不在账号里了 */
  former: boolean;
  /** 登录已失效，不能再向蔚来读取 */
  expired: boolean;
}

interface Listed { id?: string; key: string; name: string; model?: string | null; account?: string; selected?: boolean; expired?: boolean }

/** 还没有登录时是空的 */
export async function fetchOrderCars(): Promise<OrderCar[]> {
  const res = await localFetch("/api/session");
  if (!res.ok) throw new Error(t`无法读取车辆 (${res.status})`);
  const { session } = (await res.json()) as { session?: { vehicles?: Listed[]; companions?: Listed[] } | null };
  const cars = session?.vehicles ?? [], companions = session?.companions ?? [];
  const entry = (car: Listed, name: string, former: boolean): OrderCar => ({
    id: car.id ?? "", key: car.key, name, account: car.account ?? "", former, expired: Boolean(car.expired),
    shown: shownCar() ? car.key === shownCar() : Boolean(car.selected),
  });
  return [...cars.map(car => entry(car, carLabel(car, cars), false)), ...companions.map(car => entry(car, companionLabel(car, companions), true))];
}

/** 账号里有几辆车时，选车栏上才有「所有车」，订单才分车看；只有一辆时照旧全部列出 */
export const severalCars = (cars: OrderCar[]) => cars.filter(car => !car.former).length > 1;

const carOf = (order: ServiceOrder) => order.vehicleId?.trim() ?? "";

/** 只留这辆车的订单。没写是哪辆车的，只有这一辆车时才算它的 */
export function ordersOfCar(orders: ServiceOrder[], cars: OrderCar[]): ServiceOrder[] {
  const shown = cars.find(car => car.shown);
  if (!shown?.id) return orders;
  return orders.filter(order => carOf(order) ? carOf(order) === shown.id : cars.length === 1);
}

/** 这笔订单是哪辆车的；没写时为 undefined */
export function orderCarName(order: ServiceOrder, cars: OrderCar[]): string | undefined {
  if (!carOf(order)) return undefined;
  return cars.find(car => car.id === carOf(order))?.name ?? t`不在账号里的车‖订单`;
}

/** 每辆车各有几笔，多的在前；没写是哪辆车的放在最后 */
export function ordersPerCar(orders: ServiceOrder[], cars: OrderCar[]): { counts: Array<[name: string, count: number]>; unnamed: number } {
  const counts = new Map<string, number>();
  let unnamed = 0;
  for (const order of orders) {
    const name = orderCarName(order, cars);
    if (name === undefined) unnamed++;
    else counts.set(name, (counts.get(name) ?? 0) + 1);
  }
  return { counts: [...counts].sort((a, b) => b[1] - a[1]), unnamed };
}

/** 几份订单合成一份，同一笔只留一次：以最近同步的那份为准 */
export function joinOrders(lists: ChangeResponse[]): ChangeResponse | null {
  const [latest, ...rest] = [...lists].sort((a, b) => (b.serviceTime ?? 0) - (a.serviceTime ?? 0));
  if (!latest) return null;
  const orders = new Map(latest.resultData.data.map(order => [String(order.orderNo), order]));
  for (const order of rest.flatMap(list => list.resultData.data)) if (!orders.has(String(order.orderNo))) orders.set(String(order.orderNo), order);
  return { ...latest, resultData: { ...latest.resultData, data: [...orders.values()], total: orders.size } };
}

/** 看所有车时每辆车都问一次：每份是它所在账号的全部订单，老伙伴只有它自己的，服务器按权限去掉不能看的 */
export async function fetchOrders(cars: OrderCar[]): Promise<ChangeResponse | null> {
  if (!everyCar() || !severalCars(cars)) return fetchChangeData();
  const lists = await Promise.all(cars.map(car => fetchChangeData(car.key)));
  return joinOrders(lists.filter(list => list !== null));
}

/** 一次维保和它是哪辆车的；只看一辆车时不写 */
export interface CarMaintenance extends MaintenanceRecord { car?: OrderCar }

export async function fetchCarMaintenance(cars: OrderCar[]): Promise<CarMaintenance[]> {
  if (!everyCar() || !severalCars(cars)) return fetchMaintenance();
  const records = await Promise.all(cars.map(async car => (await fetchMaintenance(car.key)).map(record => ({ ...record, car }))));
  // 没写是哪辆车的维保，每辆车都会列出来
  const seen = new Set<string>();
  return records.flat().filter(record => !seen.has(record.orderNo) && seen.add(record.orderNo)).sort((a, b) => a.day < b.day ? 1 : a.day > b.day ? -1 : 0);
}

/** 订单按账号读取；看所有车时，每个还能登录的账号都读一次 */
export async function refreshOrders(): Promise<void> {
  if (!everyCar()) return triggerServerFetchChange();
  const cars = (await fetchOrderCars()).filter(car => !car.former && !car.expired);
  const accounts = new Map(cars.map(car => [car.account, car.key]));
  // 登录都失效了，由服务器说明原因
  if (!accounts.size) return triggerServerFetchChange();
  // 服务器一次只读一个账号；一个没读到，其余的照样读
  let problem: unknown;
  for (const key of accounts.values()) await triggerServerFetchChange(key).catch(err => { problem ??= err; });
  if (problem) throw problem;
}
