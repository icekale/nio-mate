import { t } from "../../apps/web/i18n.js";
import { useEffect, useRef, useState } from "react";
import { ask } from "../lib/ask";
import { assistantKey, setups, type KeyRoute, type Reader } from "../lib/reader";
import { fmtTime } from "../lib/vehicle";

const messageOf = (err: unknown) => err instanceof Error ? err.message : t`操作失败，请重试`;

/** 家里的地址没有 https，浏览器不给剪贴板接口，这时选中再复制 */
async function copy(node: HTMLElement): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(node.innerText);
    return true;
  } catch {
    getSelection()?.selectAllChildren(node);
    return document.execCommand("copy");
  }
}

export function Copied({ text }: { text: string }) {
  const node = useRef<HTMLPreElement>(null);
  const [done, setDone] = useState<boolean | null>(null);
  useEffect(() => {
    if (done === null) return;
    const timer = window.setTimeout(() => setDone(null), 3000);
    return () => clearTimeout(timer);
  }, [done]);
  return <div className="reader-text">
    <pre ref={node}>{text}</pre>
    <button type="button" className="btn ghost" onClick={() => { if (node.current) void copy(node.current).then(setDone); }}>
      {done === null ? t`复制` : done ? t`已复制` : t`请手动复制`}</button>
  </div>;
}

function NewKey({ address, secret }: { address: string; secret: string }) {
  const all = setups(address, secret);
  const [name, setName] = useState(all[0]!.name);
  const shown = all.find(item => item.name === name) ?? all[0]!;
  return <section className="reader-new">
    <p className="reader-once" role="status">{t`密钥已生成，只显示这一次，请现在就填到 AI 软件里。`}</p>
    <div className="look-options" role="radiogroup" aria-label={t`用哪个 AI 软件`}>
      {all.map(item => <button key={item.name} type="button" role="radio" aria-checked={item === shown}
        className={`look-option${item === shown ? " active" : ""}`} onClick={() => setName(item.name)}>{item.name}</button>)}
    </div>
    <p className="muted api-hint">{shown.hint}</p>
    {shown.texts.map(text => <Copied key={text} text={text} />)}
    <p className="muted api-hint">{t`AI 软件所在的电脑要能打开这个地址，网页版的 AI 打不开家里的地址。`}</p>
  </section>;
}

/** 一把密钥的状态和改动；`question` 是改之前要问的 */
export function useKey(route: KeyRoute) {
  const [reader, setReader] = useState<Reader | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => { route.load().then(setReader, err => setError(messageOf(err))); }, [route]);
  const change = async (request: () => Promise<Reader>, question?: string, action = "") => {
    if (question && !await ask(question, action)) return;
    setBusy(true);
    setError("");
    try { setReader(await request()); }
    catch (err) { setError(messageOf(err)); }
    finally { setBusy(false); }
  };
  // 刚生成的密钥还要留在页面上
  const places = (on: boolean) => change(async () => ({ ...await route.allowPlaces(on), key: reader?.key, address: reader?.address }));
  return { reader, error, busy, change, places };
}

export function ReaderPanel() {
  const { reader, error, busy, change, places } = useKey(assistantKey);
  return <div className="sync-hub-panel-body reader">
    <div className="runtime-log-embedded-head"><h3 className="runtime-log-embedded-title">{t`AI 查询`}</h3></div>
    <p className="muted api-hint">{t`让支持 MCP 的 AI 软件（如 Claude Code、Codex、Cursor）读你的用车记录，用平常的话提问，例如“这个冬天的电耗比去年高多少”“今年换电花了多少钱”。只能读，不能改记录，也不能控制车。`}</p>
    <p className="muted api-hint">{t`AI 读到的内容会发给它的服务商，包括每次行程的时间、里程和花费。`}</p>
    {error && <p className="problem" role="alert">{error}</p>}
    {!reader && !error && <p className="muted">{t`加载中…`}</p>}
    {reader && !reader.on && <div className="row">
      <button type="button" className="btn primary" disabled={busy} onClick={() => void change(assistantKey.make)}>{t`生成密钥并开启`}</button></div>}
    {reader?.on && <>
      {reader.key && reader.address ? <NewKey key={reader.key} address={reader.address} secret={reader.key} />
        : <p role="status">{reader.usedAt ? t`已开启，最近一次使用是 ${fmtTime(reader.usedAt)}` : t`已开启，还没有用过`}</p>}
      <label className="row checkin-switch">
        <input type="checkbox" role="switch" checked={reader.places} disabled={busy}
          onChange={event => void places(event.target.checked)} />
        <span>{t`也允许读取地点`}<small className="env-field-hint">{t`包括起点、终点、坐标、围栏、旅途、备注和订单号。关着时 AI 看不到这些。`}</small></span>
      </label>
      <div className="row">
        <button type="button" className="btn" disabled={busy}
          onClick={() => void change(assistantKey.make, t`换了以后，原来的密钥马上不能用，要在 AI 软件里改成新的。`, t`换一个`)}>{t`换一个密钥`}</button>
        <button type="button" className="btn" disabled={busy}
          onClick={() => void change(assistantKey.turnOff, t`关闭后，现在的密钥马上不能用。以后再开启会生成新的。`, t`关闭`)}>{t`关闭‖AI 查询`}</button>
      </div>
    </>}
  </div>;
}
