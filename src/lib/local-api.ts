/** Each embedded page stays bound to the selected vehicle, including after a switch in another tab. */
export const workspaceKey = typeof window !== "undefined" && (location.pathname === "/modules/index.html" || location.pathname === "/react/index.html")
  ? new URLSearchParams(location.search).get("vehicle") : null;

export function localFetch(path: string, init?: RequestInit) {
  if (!workspaceKey) return fetch(path, init);
  const headers = new Headers(init?.headers);
  headers.set("X-Vehicle", workspaceKey);
  return fetch(path, { ...init, headers });
}
