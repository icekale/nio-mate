import { t } from "../../apps/web/i18n.js";
import type { Level } from "../../apps/web/access.js";
import type { Brand } from "../../apps/web/nav.js";
import { localFetch } from "./local-api";

export interface Visitor {
  id: string;
  name: string;
  level: Level;
  /** 能看到的车和账号的标识 */
  cars: string[];
  accounts: string[];
}

export interface VisitorList {
  visitors: Visitor[];
  cars: { key: string; name: string; account: string }[];
  accounts: { key: string; title: string; brand: Brand }[];
  /** 看板的主人；mine 是不是自己，只有自己能改。旧版服务器没有 */
  owner?: { name: string; mine: boolean };
}

export type VisitorDraft = Omit<Visitor, "id"> & { id: string | null; password: string };

/** note 写给管理员选，own 写给本人看 */
export const LEVELS: { id: Level; label: string; note: string; own: string }[] = [
  { id: "status", label: t`只看车况`, note: t`电量、续航、门窗、胎压和软件版本。没有位置、行程和花费。`, own: t`可以看车况，不含位置、行程和花费。` },
  { id: "all", label: t`查看全部`, note: t`再加上位置、行程、充电换电和花费，不能修改。`, own: t`可以查看全部，不能修改。` },
  { id: "operate", label: t`可操作`, note: t`再加上刷新、签到，修改行程分类、围栏和费用。`, own: t`可以查看和操作。` },
  { id: "admin", label: t`管理员`, note: t`和你一样：能看到所有的车，管理账号、家庭成员和设置。`, own: t`有管理员的全部权限。` },
];

const ROUTE = "/api/visitors";

async function call(path: string, method = "GET", body?: unknown): Promise<VisitorList> {
  const res = await localFetch(path, body === undefined ? { method }
    : { method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
  const answer = (await res.json().catch(() => ({}))) as VisitorList & { error?: string };
  if (!res.ok) throw new Error(answer.error || t`操作失败 (${res.status})`);
  return answer;
}

export const loadVisitors = () => call(ROUTE);
export const removeVisitor = (id: string) => call(`${ROUTE}/${id}`, "DELETE");
export const saveVisitor = ({ id, ...draft }: VisitorDraft) => call(id ? `${ROUTE}/${id}` : ROUTE, id ? "PUT" : "POST", draft);

/** 改主人的名字；password 留空表示不改密码 */
export async function saveOwner(name: string, current: string, password: string): Promise<VisitorList> {
  await call("/api/owner", "PUT", { name, current, password });
  return loadVisitors();
}

/** 一位家庭成员能看到什么，写成一句话 */
export function visitorSummary(visitor: Visitor, { cars, accounts }: VisitorList): string {
  if (visitor.level === "admin") return t`所有的车和账号`;
  const names = (list: { key: string; label: string }[], keys: string[]) =>
    list.filter(item => keys.includes(item.key)).map(item => item.label).join(t`、`);
  const seen = names(cars.map(car => ({ key: car.key, label: car.name })), visitor.cars);
  const shared = names(accounts.map(account => ({ key: account.key, label: account.title })), visitor.accounts);
  return [seen || t`没有可以看的车`, shared && t`${shared} 的积分和福利`].filter(Boolean).join(t`；`);
}
