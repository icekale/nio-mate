import { t } from "../../apps/web/i18n.js";
import type { Access } from "../../apps/web/access.js";
import type { AccountInfo } from "../../apps/web/accounts.js";
import type { Brand } from "../../apps/web/nav.js";
import type { Companion } from "./companions";
import type { AccountBridge, AccountStatus, NioCar } from "./nio-account";
import { reach } from "./local-api";

interface SessionState {
  phase: string;
  notice?: string;
  accounts?: AccountInfo[];
  access?: Access;
  session?: {
    result: string; unbound?: boolean; expiresAt?: number | null; checkedAt?: number | null; brand?: Brand;
    vehicles: (NioCar & { selected?: boolean })[]; companions?: Companion[]; nioAccount?: string | null;
  } | null;
}

async function read(): Promise<SessionState> {
  const res = await reach("/api/session");
  if (!res.ok) throw new Error(t`服务连接失败，请重试`);
  return res.json() as Promise<SessionState>;
}

/** 和 Mac 应用的 bridge.rs 给出同样的内容 */
function statusOf({ session, accounts, access, notice }: SessionState): AccountStatus {
  return {
    loggedIn: Boolean(session) && session!.result !== "reauth", unbound: session?.unbound,
    expiresAt: session?.expiresAt ?? null, lastRenewedAt: session?.checkedAt ?? null, message: notice ?? "",
    cars: session?.vehicles ?? [], companions: session?.companions, vehicleId: session?.vehicles.find(car => car.selected)?.id ?? null,
    vehicleError: "", brand: session?.brand, accounts, nio: Boolean(session?.nioAccount), access,
  };
}

const refusals: Record<number, string> = { 403: t`你没有这项权限，请联系管理员`, 409: t`其他操作正在进行，请稍后重试` };

/** 发出请求，等服务器做完再回答 */
async function act(path: string, account?: string, body?: unknown): Promise<AccountStatus> {
  const headers: Record<string, string> = { "X-Dash": "1", ...(account && { "X-Account": account }) };
  const res = await reach(`/api/${path}`, { method: "POST", headers, body: body ? JSON.stringify(body) : undefined });
  if (!res.ok) throw new Error(refusals[res.status] ?? t`操作失败，请重试`);
  let state = await read();
  for (const end = Date.now() + 150_000; state.phase !== "idle"; state = await read()) {
    if (Date.now() > end) throw new Error(t`操作超时，请稍后重试`);
    await new Promise(resolve => setTimeout(resolve, 400));
  }
  // 顶栏和首页也跟着更新
  parent.postMessage("refresh-state", location.origin);
  // 改名不清掉以前的提示
  if (state.notice && path !== "account-name") throw new Error(state.notice);
  return statusOf(state);
}

/** 网页版的账号操作，写法和 Mac 应用的 window.nioAccount 一致；登录在外壳的登录页里做 */
export const webAccount: Pick<AccountBridge, "status" | "refresh" | "vehicles" | "logout" | "rename"> = {
  status: async () => statusOf(await read()),
  refresh: account => act("renew", account),
  vehicles: () => act("verify"),
  logout: (account, forget) => act("logout", account, { forget: Boolean(forget) }),
  rename: (account, name) => act("account-name", account, { name }),
};
