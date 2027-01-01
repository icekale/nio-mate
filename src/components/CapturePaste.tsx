import { t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useState } from "react";
import { captureKind, captureSummary, parseCapture, type ParsedCapture } from "../lib/capture-request";

interface Props {
  disabled?: boolean;
  onApply: (parsed: ParsedCapture) => void;
}

export function CapturePaste({ disabled, onApply }: Props) {
  const [text, setText] = useState("");
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const apply = () => {
    setError(null);
    setMessage(null);
    try {
      const parsed = parseCapture(text);
      const kind = captureKind(parsed.url);
      if (kind !== "unknown" && kind !== "stock") {
        setError(t`这不是库存请求，请贴 goodsDetail 的请求`);
        return;
      }
      if (!parsed.cookie && !parsed.headerToken) {
        setError(t`没有找到 Cookie 或 token，请连同请求头一起粘贴`);
        return;
      }
      onApply(parsed);
      setText("");
      setMessage(t`${captureSummary(parsed)}。已填入下方，点保存后才会生效`);
    } catch (err) {
      setError(err instanceof Error ? err.message : t`无法解析这段抓包`);
    }
  };

  return (
    <div className="capture-paste">
      <label className="env-field-span2">{say`粘贴抓包原文${<span className="env-field-hint">{t`把 goodsDetail 的地址和请求头整段贴进来。Chrome 里名称和内容各占一行也可以。会填入 Cookie 和 token。`}</span>}${<textarea
          rows={6}
          value={text}
          disabled={disabled}
          placeholder={"https://...\nHost: ...\nAuthorization: Bearer ...\nUser-Agent: ..."}
          onChange={(e) => setText(e.target.value)}
        />}`}</label>
      <button type="button" className="btn secondary" disabled={disabled || !text.trim()} onClick={apply}>{t`解析并填入`}</button>
      {message && <p className="save-hint">{message}</p>}
      {error && <p className="nas-error">{error}</p>}
    </div>
  );
}
