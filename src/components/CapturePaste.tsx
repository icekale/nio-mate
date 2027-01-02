import { t } from "../../apps/web/i18n.js";
import { useState } from "react";
import { stockLogin, type StockLogin } from "../lib/capture-request";
import { say } from "../lib/say";

const EXAMPLE = "https://...\nHost: ...\nAuthorization: Bearer ...\nUser-Agent: ...";

/** 贴一段抓包，取出库存要用的登录信息交给外面 */
export function CapturePaste({ onRead }: { onRead: (login: StockLogin) => void }) {
  const [text, setText] = useState("");
  const [result, setResult] = useState<{ done: string } | { problem: string }>();
  const read = () => {
    try {
      const { summary, ...login } = stockLogin(text);
      onRead(login);
      setText("");
      setResult({ done: t`${summary}。已填入下方，点保存后才会生效` });
    } catch (err) {
      setResult({ problem: (err as Error).message });
    }
  };
  return <div className="capture-paste">
    <label className="env-field-span2">{say`粘贴抓包原文${<span className="env-field-hint">{t`把 goodsDetail 的地址和请求头整段贴进来。Chrome 里名称和内容各占一行也可以。会填入 Cookie 和 token。`}</span>}${
      <textarea rows={6} value={text} placeholder={EXAMPLE} onChange={event => setText(event.target.value)} />}`}</label>
    <button type="button" className="btn secondary" disabled={!text.trim()} onClick={read}>{t`解析并填入`}</button>
    {result && ("done" in result ? <p className="save-hint" role="status">{result.done}</p> : <p className="nas-error" role="alert">{result.problem}</p>)}
  </div>;
}
