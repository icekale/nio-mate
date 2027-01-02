/** 从抓包软件复制出来的一个请求里，取出地址、登录信息和正文 */
import { t } from "../../apps/web/i18n.js";

export type ParsedCapture = Record<"url" | "token" | "headerToken" | "cookie" | "userAgent" | "mobileinfo" | "body", string>
  & { method: "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" };

const REQUEST = /^(?:(GET|POST|PUT|PATCH|DELETE|HEAD)\s+(\S+)|(https?:\/\/.+))/i;
const HEADER_NAME = /^[a-z][a-z0-9-]{0,39}$/i;

/** 请求头有两种样子：`Name: value` 写在一行，或者像 Chrome 那样名称和内容各占一行。遇到 JSON 就是正文 */
function headersAndBody(lines: string[]) {
  const headers = new Map<string, string>();
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i], next = lines[i + 1];
    if (/^[{[]/.test(line)) return { headers, body: lines.slice(i).join("\n") };
    const colon = line.indexOf(":"), name = line.slice(0, Math.max(colon, 0)).trim();
    if (HEADER_NAME.test(name)) headers.set(name.toLowerCase(), line.slice(colon + 1).trim());
    else if (HEADER_NAME.test(line) && next && !HEADER_NAME.test(next)) {
      headers.set(line.toLowerCase(), next);
      i++;
    }
  }
  return { headers, body: "" };
}

export function parseCapture(text: string): ParsedCapture {
  const lines = text.split(/\r?\n/).map(line => line.trim()).filter(line => line);
  const start = lines.findIndex(line => REQUEST.test(line));
  if (start < 0) throw new Error(t`没有找到 http 开头的请求地址`);
  const [, verb, target, address] = REQUEST.exec(lines[start])!;

  const { headers, body } = headersAndBody(lines.slice(start + 1));
  const header = (name: string) => headers.get(name) ?? "";
  const cookie = header("cookie");
  // 没有写方法时，带正文的当作 POST
  const sends = body || !["", "0"].includes(header("content-length")) || /json/i.test(header("content-type"));
  const method = (verb?.toUpperCase() ?? (sends ? "POST" : "GET")) as ParsedCapture["method"];
  return {
    url: target ?? address,
    method,
    token: header("authorization").replace(/^Bearer\s+/i, "").trim() || (/authorization\s*:\s*bearer\s+(\S+)/i.exec(text)?.[1] ?? ""),
    headerToken: header("token") || (/(?:^|;\s*)SZCRtoken=([^;]+)/i.exec(cookie)?.[1] ?? ""),
    cookie,
    userAgent: header("user-agent"),
    mobileinfo: header("mobileinfo"),
    body: method === "GET" || method === "HEAD" ? "" : body || "{}",
  };
}

/** 这个请求是读什么的，按地址判断 */
const KINDS = [
  ["stock", /vtravel\.link2shops\.com|ypJyActivity|goodsDetail/i],
  ["vehicle", /widget\/info|\/rvs\/vehicle|icar\.nio\.com|app\.nio\.com/i],
  ["change", /gateway-front-external\.nio\.com|serviceOrder|aggr\/orders|\/otd\/car\//i],
] as const;
export const captureKind = (url: string) => KINDS.find(([, address]) => address.test(url))?.[0] ?? "unknown";

/** 地址里 `?` 后面可能有登录信息，不写出来 */
function addressOf(url: string): string {
  try {
    const { host, pathname } = new URL(url);
    return host + pathname;
  } catch {
    return url.split("?")[0];
  }
}

/** 取到了什么，给用户核对；不写出登录信息本身 */
export function captureSummary({ url, method, token, headerToken, cookie, userAgent, mobileinfo, body }: ParsedCapture): string {
  return [
    `${method} ${addressOf(url)}`,
    (token || headerToken) && t`已读取 Token`,
    cookie && t`已读取 Cookie`,
    userAgent && t`已读取 User-Agent`,
    mobileinfo && t`已读取 mobileinfo`,
    body && (body === "{}" ? t`正文 {}` : t`已读取正文`),
  ].filter(part => part).join(" · ");
}

/** 只有填了的才有 */
export interface StockLogin { cookie?: string; token?: string }

/** 从库存页面的请求里取出登录信息；贴的不是这种请求，或者里面没有登录信息时报错 */
export function stockLogin(text: string): StockLogin & { summary: string } {
  const capture = parseCapture(text), { cookie, headerToken: token } = capture;
  if (!["stock", "unknown"].includes(captureKind(capture.url))) throw new Error(t`这不是库存请求，请贴 goodsDetail 的请求`);
  if (!cookie && !token) throw new Error(t`没有找到 Cookie 或 token，请连同请求头一起粘贴`);
  return { ...(cookie && { cookie }), ...(token && { token }), summary: captureSummary(capture) };
}
