import { locale, t } from "../../apps/web/i18n.js";
import type { Brand } from "../../apps/web/nav.js";
import { shanghaiToday } from "./usage";
import { reach } from "./local-api";

export const BRANDS: Record<Brand, string> = { nio: t`蔚来`, onvo: t`乐道`, firefly: t`萤火虫` };

export interface EarlierCar {
  key: string;
  /** 开始记下名字和品牌之前的车没有这些 */
  name: string | null;
  model: string | null;
  brand: Brand | null;
  /** 最后一次读取时已经离开那个账号 */
  left: boolean;
  /** 现在在另一个账号里，由那个账号接着记录 */
  elsewhere: boolean;
  trips: number;
  firstAt: number;
  lastAt: number;
}

/** 不在列表里、记录还在的账号 */
export interface EarlierAccount {
  key: string;
  brands: Brand[];
  cars: EarlierCar[];
  checkins: number;
  orders: number;
  /** 同一个人还有别的品牌的账号在列表里，签到和不属于某辆车的订单留给它 */
  shared: boolean;
  showable: boolean;
}

/** 服务器版本较旧，或打开看板的不是主人时没有 */
export async function earlierAccounts(): Promise<EarlierAccount[]> {
  const res = await reach("/api/earlier-accounts");
  if (res.status === 403 || res.status === 404) return [];
  return read(res);
}

/** 显示一个账号的记录或删除它，返回剩下的 */
export async function changeEarlier(key: string, change: "show" | "delete", brand?: Brand): Promise<EarlierAccount[]> {
  const rest = await read(await reach("/api/earlier-accounts/" + key, {
    method: change === "show" ? "POST" : "DELETE", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ brand }),
  }));
  // Mac 应用的边栏跟着更新
  window.dispatchEvent(new Event("nio-cars"));
  return rest;
}

async function read(res: Response): Promise<EarlierAccount[]> {
  const body = (await res.json().catch(() => ({}))) as { accounts?: EarlierAccount[]; error?: string };
  if (!res.ok || !body.accounts) throw new Error(body.error || t`操作失败 (${res.status})`);
  return body.accounts;
}

export const carName = (car: EarlierCar) => car.name ?? t`不知道名字的车`;

export function accountName({ cars, brands }: EarlierAccount): string {
  if (cars.length) return cars.map(carName).join(t`、`);
  return brands.length ? t`${brands.map(brand => BRANDS[brand]).join(t`、`)}账号` : t`没有车的账号`;
}

/** 一辆车留下了什么 */
export function carLine(car: EarlierCar): string {
  const brand = car.brand && BRANDS[car.brand];
  const from = shanghaiToday(car.firstAt), to = shanghaiToday(car.lastAt);
  return [brand, car.trips > 0 && t`${car.trips.toLocaleString(locale)} 次行程`, from === to ? to : t`${from} 到 ${to}`,
    car.elsewhere && t`现在在另一个账号里`].filter(Boolean).join(" · ");
}

export function deleteQuestion(account: EarlierAccount): string {
  const { cars, shared, showable } = account;
  const what = [cars.length && t`行程、充电换电、订单、车况、设置和照片`, !shared && t`签到记录`].filter(Boolean).join(t`，以及`);
  return t`删除「${accountName(account)}」的全部记录？${what}都会从这里删除，不能恢复。${(showable ? t`想留一份，先点「显示记录」，再到「设置 → 同步与设置 → 备份与导出」逐辆导出。` : "")}以前做好的备份里仍然有，不想保留要另外删除。`;
}
