import { t } from "../../apps/web/i18n.js";
import { useEffect, useRef, useState } from "react";
import { AUTH_SLOTS } from "../lib/auth-slots";
import { answered, localFetch, sending, workspaceKey } from "../lib/local-api";
import { importLines, slotProblem, slotToFix, type AuthSlot, type ImportAnswer } from "../lib/quick-auth";

/** 手动导入：选一个 HAR 文件，或者给某个接口贴上新的地址和 Token */
export function QuickAuthPanel({ onDone }: { onDone?: () => void | Promise<void> }) {
  const [slots, setSlots] = useState<AuthSlot[]>(AUTH_SLOTS);
  /** 用户点过的接口；没点过时是最该修的那个 */
  const [picked, setPicked] = useState("");
  const [url, setUrl] = useState("");
  const [token, setToken] = useState("");
  const [fileName, setFileName] = useState("");
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<string[]>([]);
  const [problem, setProblem] = useState("");
  const chooser = useRef<HTMLInputElement>(null);

  const readSlots = async () => {
    const answer = await answered<{ slots: AuthSlot[] }>(await localFetch("/api/auth-slots"), () => t`读不到接口状态`);
    if (answer.slots.length) setSlots(answer.slots);
  };
  useEffect(() => { readSlots().catch(() => setProblem(t`读不到接口状态`)); }, []);

  const send = async (body: object) => {
    setBusy(true);
    setProblem("");
    setDone([]);
    try {
      setDone(importLines(await answered<ImportAnswer>(await localFetch("/api/quick-auth", sending("POST", body)), status => t`更新失败 (${status})`)));
      setUrl("");
      setToken("");
      setFileName("");
      await onDone?.();
      await readSlots();
    } catch (err) {
      setProblem((err as Error).message);
    } finally {
      setBusy(false);
    }
  };
  const readFile = async (input: HTMLInputElement) => {
    const file = input.files?.[0];
    if (!file) return;
    setFileName(file.name);
    const text = await file.text();
    // 清掉以后，同一个文件才能再选一次
    input.value = "";
    await send({ text });
  };

  const slot = slots.find(({ id }) => id === picked) ?? slotToFix(slots), why = slotProblem(slot);
  return <section className="quick-auth-panel">
    <h3>{t`手动导入`}</h3>
    <div className="setting-row">
      <span>{t`从 HAR 文件导入`}<small>{t`可以补上家充记录和行程接口地址`}{fileName && ` · ${fileName}`}</small></span>
      <button type="button" className="btn" disabled={busy} onClick={() => chooser.current?.click()}>{t`选择文件`}</button>
    </div>
    <details className="setting-more">
      <summary>{t`手动填写接口地址`}</summary>
      <p className="muted api-hint">{t`平时不用填。自动读取不到时，把抓到的地址贴在这里。`}{!workspaceKey && t`正在使用蔚来账号登录。手动填写的 Token 只在没有账号登录时使用。`}</p>
      <div className="auth-slot-list" role="tablist" aria-label={t`要更新的接口`}>
        {slots.map(each => {
          const mark = slotProblem(each), active = each === slot;
          return <button key={each.id} type="button" role="tab" aria-selected={active} className={`auth-slot-chip${active ? " active" : ""}${mark ? " failed" : ""}`}
            onClick={() => { setPicked(each.id); setUrl(""); setProblem(""); }}>{each.label}{mark && <span className="auth-slot-mark">{mark}</span>}</button>;
        })}
      </div>
      <form className="auth-slot-form" onSubmit={event => { event.preventDefault(); void send({ slot: slot.id, url, token }); }}>
        <p className="auth-slot-prompt">{why ? `${slot.label} · ${why}` : slot.label}</p>
        <p className="auth-slot-address"><span>{slot.method}</span><code>{slot.address}</code></p>
        <label className="auth-slot-field"><span>{t`完整地址`}</span>
          <textarea rows={3} value={url} disabled={busy} onChange={event => setUrl(event.target.value)}
            placeholder={slot.needsUrl ? t`把抓到的这一条完整 URL 贴在这里` : t`这条不用换地址。只有抓包里顺手复制到了，才贴在这里`} /></label>
        {/* 网页版登录着账号，Token 填了也用不上 */}
        {!workspaceKey && <>
          <label className="auth-slot-field"><span>Bearer Token</span>
            <input type="password" autoComplete="off" value={token} disabled={busy} placeholder={t`贴 Authorization 里 Bearer 后面的内容`} onChange={event => setToken(event.target.value)} /></label>
          <p className="muted api-hint">{slot.needsUrl ? t`签名只属于这一条。Token 六个接口共用，填一次就会一起换。` : t`这条只认 Token。六个接口共用同一个 Bearer。`}</p>
        </>}
        <div className="row quick-auth-actions">
          <button type="submit" className="btn primary" disabled={busy || !(url + token).trim()}>{busy ? t`更新中…` : t`更新并刷新`}</button>
        </div>
      </form>
    </details>
    <input ref={chooser} type="file" accept=".har,application/json" hidden onChange={event => void readFile(event.currentTarget)} />
    {problem && <div className="alert alert-danger" role="alert">{problem}</div>}
    {done.length > 0 && <ul className="quick-auth-result" role="status">{done.map(line => <li key={line}>{line}</li>)}</ul>}
  </section>;
}
