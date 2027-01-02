import { t } from "../../apps/web/i18n.js";
import { taskAccounts, type AccountInfo } from "../../apps/web/accounts.js";
import type { Access } from "../../apps/web/access.js";
import { brandOf, type Brand } from "../../apps/web/nav.js";

/** Each embedded page stays bound to the selected vehicle, including after a switch in another tab. */
export const workspaceKey = typeof window !== "undefined" && (location.pathname === "/modules/index.html" || location.pathname === "/react/index.html")
  ? new URLSearchParams(location.search).get("vehicle") : null;

/** Mac 应用的主窗口正在看的老伙伴 */
let companionKey = "";
export const lookAtCompanion = (key: string) => { companionKey = key; };
export const shownCompanion = () => workspaceKey ?? companionKey;
/** Mac 应用的主窗口显示的车。菜单栏随时能换车，这时页面上还是上一辆的内容，所以每个请求都写明是哪辆 */
let carKey = "";
export const showCar = (key: string) => { carKey = key; };
/** 选车栏选了「所有车」，而且这一页能把几辆车合在一起看 */
let every = workspaceKey !== null && new URLSearchParams(location.search).get("cars") === "all";
export const showEveryCar = (value: boolean) => { every = value; };
export const everyCar = () => every;
/** 页面上的内容属于哪辆车；没有车时是空的，由服务决定 */
export const shownCar = () => shownCompanion() || carKey;

const ACCOUNT = "nio-rewards-account";
/** 福利页面正在看的账号；没选过时跟着当前车辆 */
export function readRewardsAccount(): string {
  try { return localStorage.getItem(ACCOUNT) ?? ""; } catch { return ""; }
}
export function keepRewardsAccount(key: string) {
  try { localStorage.setItem(ACCOUNT, key); } catch { /* 这次打开仍然生效 */ }
}
let rewardsAccount = "";
/** 之后读取和操作的签到、福利都是这个账号的 */
export const askRewardsOf = (key: string) => { rewardsAccount = key; };
export const rewardsNamed = () => rewardsAccount !== "";
const isReward = (path: string) => /^\/(api\/(checkin-history|fetch-checkin|fetch-log|welfare|analytics|config)|data\/(checkin|last-fetch-checkin|welfare))\b/.test(path);

export function localFetch(path: string, init?: RequestInit) {
  const headers = new Headers(init?.headers);
  if (shownCar() && !headers.has("X-Vehicle")) headers.set("X-Vehicle", shownCar());
  if (rewardsAccount && isReward(path) && !headers.has("X-Account")) headers.set("X-Account", rewardsAccount);
  return reach(path, { ...init, headers });
}

/** 读另一辆车的，不是页面正在显示的 */
export const ofCar = (key?: string): RequestInit | undefined => key === undefined ? undefined : { headers: { "X-Vehicle": key } };

/** 浏览器的原因是英文，还因浏览器而不同，统一写成中文 */
export const reach = (path: string, init?: RequestInit) => fetch(path, init).catch((err: unknown) => {
  if (err instanceof DOMException) throw err;
  throw new Error(t`连不上服务器，请检查网络或稍后再试`);
});

/** 读回答里写着 `ok` 的接口。没有成功时报服务器写的原因；没写原因，或者回的不是 JSON（比如代理的错误页），用 `failed` 这句 */
export async function answered<T>(response: Response, failed: (status: number) => string): Promise<T> {
  const body = await response.json().catch(() => null) as { ok?: boolean; error?: string } | null;
  if (!response.ok || !body?.ok) throw new Error(body?.error ?? failed(response.status));
  return body as T;
}

/** 以 JSON 提交 */
export const sending = (method: "PUT" | "POST", body: unknown): RequestInit =>
  ({ method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });

/** 当前车辆的品牌；未登录或读不到时按蔚来处理。 */
export async function fetchBrand(): Promise<Brand> {
  try {
    type Car = { key: string; brand?: string };
    const { session } = await (await localFetch("/api/session")).json() as { session?: { brand?: string; vehicles?: Car[]; companions?: Car[] } };
    // 正在看的可能是另一个品牌的老伙伴
    const car = [...session?.vehicles ?? [], ...session?.companions ?? []].find(({ key }) => key === shownCar());
    return brandOf(car?.brand ?? session?.brand);
  } catch {
    return "nio";
  }
}

/** 这台设备用谁的身份登录；读不到时为 undefined */
export async function fetchAccess(): Promise<Access | undefined> {
  try {
    return (await (await localFetch("/api/session")).json() as { access?: Access }).access;
  } catch {
    return undefined;
  }
}

/** 蔚来账号的登录都失效了：shown 正在看的就是它，页面上方已经写着；other 正在看别的品牌的车 */
export type NioExpired = "" | "shown" | "other";

/** 登录着的、有签到或福利任务的账号，当前显示的排在最前；签到只有蔚来有。连接的服务器版本较旧时没有。
 *  读不到时报错：当作没有的话，看的和改的就换成默认的账号了。 */
export async function fetchRewardAccounts(page: "checkin" | "tasks"): Promise<{ accounts: AccountInfo[]; expired: NioExpired }> {
  const res = await localFetch("/api/session");
  if (!res.ok) throw new Error(t`无法读取账号 (${res.status})`);
  const { accounts = [], session } = await res.json() as { accounts?: AccountInfo[]; session?: { nioAccount?: string | null; result?: string } };
  const nio = accounts.filter(account => account.brand === "nio" && account.shared !== false && !account.unbound);
  const ended = nio.length > 0 && nio.every(({ result }) => result === "reauth");
  const expired = !ended ? "" : session?.result === "reauth" ? "shown" : "other";
  const working = taskAccounts(accounts).filter(account => page === "tasks" || account.brand === "nio")
    .sort((a, b) => Number(b.key === session?.nioAccount) - Number(a.key === session?.nioAccount));
  return { accounts: working, expired };
}
