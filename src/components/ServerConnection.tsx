import { t } from "../../apps/web/i18n.js";
import { useEffect, useState } from "react";
import { reach } from "../lib/local-api";

const ROUTE = "/api/server-connection";

type Answer = { url?: string | null; servers?: string[]; error?: string };

async function ask(route: string, init?: RequestInit): Promise<Answer> {
  const res = await reach(route, init);
  const body = (await res.json().catch(() => ({}))) as Answer;
  if (!res.ok) throw new Error(body.error || t`操作失败（${res.status}）`);
  return body;
}

async function call(method: string, input?: { url: string; password: string }): Promise<string | null> {
  const headers = { "Content-Type": "application/json" };
  return (await ask(ROUTE, { method, headers, body: input && JSON.stringify(input) })).url ?? null;
}

/** Mac 版：改用 NAS 上 Docker 版的数据，这台 Mac 不再自己读取蔚来 */
export function ServerConnection() {
  const [server, setServer] = useState<string | null>();
  const [url, setUrl] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [looking, setLooking] = useState(false);
  const [found, setFound] = useState<string[]>();
  useEffect(() => { call("GET").then(setServer, () => {}); }, []);
  if (server === undefined) return null;

  const run = async (request: () => Promise<string | null>) => {
    setBusy(true);
    setError("");
    try {
      await request();
      // 账号、车辆和所有页面都换成了另一处的数据
      location.reload();
    } catch (err) {
      setError(err instanceof Error ? err.message : t`操作失败，请重试`);
      setBusy(false);
    }
  };
  const look = async () => {
    setLooking(true);
    setError("");
    setFound(undefined);
    try {
      const { servers = [] } = await ask(`${ROUTE}/nearby`);
      setFound(servers);
      if (servers.length === 1) setUrl(servers[0]);
    } catch (err) {
      setError(err instanceof Error ? err.message : t`查找失败，请重试`);
    }
    setLooking(false);
  };
  return <section className="stat-chart server-connection" aria-label={t`连接服务器`}>
    <h2>{t`连接服务器`}</h2>
    {server ? <>
      <p className="muted">{t`已连接 ${server}。车况、行程和提醒都来自这台服务器，这台 Mac 不再读取蔚来。添加账号和解除绑定也作用在服务器上，看哪辆车由这台 Mac 自己选。`}</p>
      <div className="row"><button type="button" className="btn" disabled={busy} onClick={() => void run(() => call("DELETE"))}>{t`断开，改用这台 Mac 自己的数据`}</button></div>
    </> : <form className="server-form" onSubmit={event => { event.preventDefault(); void run(() => call("PUT", { url, password })); }}>
      <p className="muted">{t`如果在 NAS 上运行着 Docker 版，可以让这台 Mac 直接显示它的数据，不再重复读取蔚来。这台 Mac 已有的记录会保留，断开后仍可查看。`}</p>
      <div className="row">
        <span className="nio-login-field"><input type="text" required value={url} disabled={busy} aria-label={t`服务器地址`} placeholder={t`地址，如 192.168.1.10:17861`} autoComplete="off" spellCheck={false} onChange={event => setUrl(event.target.value)} /></span>
        <span className="nio-login-field"><input type="password" required value={password} disabled={busy} aria-label={t`访问密码`} placeholder={t`看板的访问密码`} autoComplete="off" onChange={event => setPassword(event.target.value)} /></span>
        <button type="submit" className="btn primary" disabled={busy}>{busy ? t`正在连接…` : t`连接`}</button>
      </div>
      <div className="row nearby">
        <button type="button" className="btn" disabled={busy || looking} onClick={() => void look()}>{looking ? t`正在查找…` : t`在局域网里查找`}</button>
        {found && found.length > 1 && found.map(server => <button key={server} type="button" className="btn" disabled={busy} aria-pressed={server === url} onClick={() => setUrl(server)}>{server.replace("http://", "")}</button>)}
      </div>
      <p className="muted" role="status">{found && (found.length > 1 ? t`找到多台服务器，请选择一台。`
        : found.length ? t`已找到服务器，请输入访问密码。`
          : t`没有找到。第一次查找时，macOS 会询问能否访问本地网络，允许后请再找一次。也请确认服务器和这台 Mac 在同一个局域网，创建了账户，端口是 17861。`)}</p>
    </form>}
    {error && <p className="nas-error" role="alert">{error}</p>}
  </section>;
}
