import { english, t } from "../../apps/web/i18n.js";
import { reach } from "./local-api";

/** 让 AI 软件读记录的密钥 */
export interface Reader {
  on: boolean;
  /** 也给地点、坐标、备注和订单号 */
  places: boolean;
  usedAt: number | null;
  /** 只在刚生成时有，服务器只存散列 */
  key?: string;
  address?: string;
}

async function ask(input?: object): Promise<Reader> {
  const res = await reach("/api/reader", input && { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(input) });
  const body = (await res.json().catch(() => ({}))) as { reader?: Reader; error?: string };
  if (!res.ok || !body.reader) throw new Error(res.status === 404 ? t`服务器的版本较旧，还没有 AI 查询` : body.error || t`操作失败（${res.status}）`);
  return body.reader;
}

export const loadReader = () => ask();
export const makeKey = () => ask({ on: true });
export const turnOffReader = () => ask({ on: false });
export const allowPlaces = (places: boolean) => ask({ places });

export interface Setup { name: string; hint: string; texts: string[] }

/** 几种 AI 软件各自的写法。地址里的 lang 决定表名和说明用什么语言 */
export function setups(address: string, key: string, inEnglish = english): Setup[] {
  const url = inEnglish ? `${address}?lang=en` : address;
  const bearer = `Bearer ${key}`;
  return [
    { name: "Claude Code", hint: t`在终端里运行一次，以后在哪个目录都能用。`, texts: [`claude mcp add --scope user --transport http nio-mate "${url}" --header "Authorization: ${bearer}"`] },
    { name: "Codex", hint: t`加到 ~/.codex/config.toml。`, texts: [`[mcp_servers.nio-mate]\nurl = "${url}"\nhttp_headers = { "Authorization" = "${bearer}" }`] },
    { name: "Cursor", hint: t`加到 ~/.cursor/mcp.json。`, texts: [JSON.stringify({ mcpServers: { "nio-mate": { url, headers: { Authorization: bearer } } } }, null, 2)] },
    { name: t`其他软件`, hint: t`类型选 HTTP（Streamable HTTP），填下面的地址，再加上下面的请求头。`, texts: [url, `Authorization: ${bearer}`] },
  ];
}
