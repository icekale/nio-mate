import { brandOf, type Brand } from "../../apps/web/nav.js";

/** Each embedded page stays bound to the selected vehicle, including after a switch in another tab. */
export const workspaceKey = typeof window !== "undefined" && (location.pathname === "/modules/index.html" || location.pathname === "/react/index.html")
  ? new URLSearchParams(location.search).get("vehicle") : null;

export function localFetch(path: string, init?: RequestInit) {
  if (!workspaceKey) return fetch(path, init);
  const headers = new Headers(init?.headers);
  headers.set("X-Vehicle", workspaceKey);
  return fetch(path, { ...init, headers });
}

/** 当前登录账号的品牌；未登录或读不到时按蔚来处理。 */
export async function fetchBrand(): Promise<Brand> {
  try {
    const { session } = await (await localFetch("/api/session")).json() as { session?: { brand?: string } };
    return brandOf(session?.brand);
  } catch {
    return "nio";
  }
}
