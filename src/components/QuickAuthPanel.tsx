import { t } from "../../apps/web/i18n.js";
import { localFetch, workspaceKey } from "../lib/local-api";
import { useEffect, useRef, useState } from "react";
import { AUTH_SLOTS } from "../lib/auth-slots";

interface AuthSlotView {
  id: string;
  label: string;
  method: "GET" | "POST";
  address: string;
  needsUrl: boolean;
  ok: boolean | null;
  kind: "sign" | "auth" | "generic" | null;
}

interface QuickAuthResponse {
  ok: boolean;
  error?: string;
  result?: {
    tokenUpdated: boolean;
    updated: string[];
    power: string | null;
    warnings: string[];
  };
  runs?: Record<string, string>;
}

interface Props {
  onDone?: () => void | Promise<void>;
}

const RUN_LABELS: Record<string, string> = { vehicle: t`车况`, change: t`换电订单` };

const EMPTY_SLOTS: AuthSlotView[] = AUTH_SLOTS.map((slot) => ({
  ...slot,
  ok: null,
  kind: null,
}));

function failureLabel(slot: AuthSlotView): string | null {
  if (slot.ok !== false) return null;
  if (slot.kind === "sign") return t`签名失效`;
  if (slot.kind === "auth") return t`登录失效`;
  return t`拉取失败`;
}

function pickSlot(slots: AuthSlotView[]): string {
  const failed = slots.filter((slot) => slot.ok === false);
  return (failed.find((slot) => slot.kind === "sign") ?? failed[0] ?? slots[0])?.id ?? "widget";
}

export function QuickAuthPanel({ onDone }: Props) {
  const [slots, setSlots] = useState<AuthSlotView[]>(EMPTY_SLOTS);
  const [selectedId, setSelectedId] = useState("widget");
  const [url, setUrl] = useState("");
  const [token, setToken] = useState("");
  const [fileName, setFileName] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [lines, setLines] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const fileRef = useRef<HTMLInputElement>(null);
  const picked = useRef(false);

  const loadSlots = async () => {
    const res = await localFetch("/api/auth-slots");
    const body = (await res.json()) as { ok?: boolean; slots?: AuthSlotView[] };
    const next = body.slots ?? [];
    setSlots(next);
    if (!picked.current && next.length > 0) setSelectedId(pickSlot(next));
  };

  useEffect(() => {
    void loadSlots().catch(() => setError(t`读不到接口状态`));
  }, []);

  const selected = slots.find((slot) => slot.id === selectedId) ?? slots[0];
  const failed = failureLabel(selected);

  const submitFields = async () => {
    if (!selected) return;
    setBusy(true);
    setError(null);
    setLines([]);
    try {
      const res = await localFetch("/api/quick-auth", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ slot: selected.id, url, token }),
      });
      const body = (await res.json()) as QuickAuthResponse;
      if (!res.ok || !body.ok || !body.result) {
        setError(body.error ?? t`更新失败 (${res.status})`);
        return;
      }
      const r = body.result;
      const next: string[] = [];
      next.push(r.tokenUpdated ? t`Token 已写入车况、换电和补充接口` : t`Token 未变`);
      if (r.updated.length > 0) next.push(t`地址已更新：${r.updated.join(t`、`)}`);
      for (const [name, status] of Object.entries(body.runs ?? {})) {
        next.push(t`${RUN_LABELS[name] ?? name}：${status === "ok" ? t`已刷新` : t`刷新失败 · ${status}`}`);
      }
      next.push(...r.warnings);
      setLines(next);
      setUrl("");
      setToken("");
      await onDone?.();
      await loadSlots();
    } catch (err) {
      setError(err instanceof Error ? err.message : t`无法连接本地服务`);
    } finally {
      setBusy(false);
    }
  };

  const submitHar = async (payload: string) => {
    setBusy(true);
    setError(null);
    setLines([]);
    try {
      const res = await localFetch("/api/quick-auth", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ text: payload }),
      });
      const body = (await res.json()) as QuickAuthResponse;
      if (!res.ok || !body.ok || !body.result) {
        setError(body.error ?? t`更新失败 (${res.status})`);
        return;
      }
      const r = body.result;
      const next = [
        r.tokenUpdated ? t`Token 已写入车况、换电和补充接口` : t`Token 未变`,
        r.updated.length > 0 ? t`地址已更新：${r.updated.join(t`、`)}` : "",
        r.power ? t`加电：${r.power}` : "",
        ...r.warnings,
      ].filter(Boolean);
      setLines(next);
      setFileName(null);
      await onDone?.();
      await loadSlots();
    } catch (err) {
      setError(err instanceof Error ? err.message : t`无法连接本地服务`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="quick-auth-panel">
      <h3>{t`手动导入`}</h3>
      <div className="setting-row">
        <span>{t`从 HAR 文件导入`}<small>{t`可以补上家充记录和行程接口地址`}{fileName && ` · ${fileName}`}</small></span>
        <button type="button" className="btn" disabled={busy} onClick={() => fileRef.current?.click()}>{t`选择文件`}</button>
      </div>
      <details className="setting-more">
      <summary>{t`手动填写接口地址`}</summary>
      <p className="muted api-hint">{t`平时不用填。自动读取不到时，把抓到的地址贴在这里。`}{!workspaceKey && t`正在使用蔚来账号登录。手动填写的 Token 只在没有账号登录时使用。`}</p>
      <div className="auth-slot-list" role="tablist" aria-label={t`要更新的接口`}>
        {slots.map((slot) => {
          const mark = failureLabel(slot);
          const active = slot.id === selected?.id;
          return (
            <button
              key={slot.id}
              type="button"
              role="tab"
              aria-selected={active}
              className={`auth-slot-chip${active ? " active" : ""}${mark ? " failed" : ""}`}
              onClick={() => {
                picked.current = true;
                setSelectedId(slot.id);
                setUrl("");
                setError(null);
              }}
            >
              {slot.label}
              {mark ? <span className="auth-slot-mark">{mark}</span> : null}
            </button>
          );
        })}
      </div>

      {selected && (
        <form
          className="auth-slot-form"
          onSubmit={(event) => {
            event.preventDefault();
            void submitFields();
          }}
        >
          <p className="auth-slot-prompt">
            {failed ? `${selected.label} · ${failed}` : selected.label}
          </p>
          <p className="auth-slot-address">
            <span>{selected.method}</span>
            <code>{selected.address}</code>
          </p>
          <label className="auth-slot-field">
            <span>{t`完整地址`}</span>
            <textarea
              rows={3}
              value={url}
              disabled={busy}
              placeholder={
                selected.needsUrl
                  ? t`把抓到的这一条完整 URL 贴在这里`
                  : t`这条不用换地址。只有抓包里顺手复制到了，才贴在这里`
              }
              onChange={(event) => setUrl(event.target.value)}
            />
          </label>
          {!workspaceKey && <>
            <label className="auth-slot-field">
              <span>Bearer Token</span>
              <input
                type="password"
                autoComplete="off"
                value={token}
                disabled={busy}
                placeholder={t`贴 Authorization 里 Bearer 后面的内容`}
                onChange={(event) => setToken(event.target.value)}
              />
            </label>
            <p className="muted api-hint">
              {selected.needsUrl
                ? t`签名只属于这一条。Token 六个接口共用，填一次就会一起换。`
                : t`这条只认 Token。六个接口共用同一个 Bearer。`}
            </p>
          </>}
          <div className="row quick-auth-actions">
            <button type="submit" className="btn primary" disabled={busy || (!url.trim() && !token.trim())}>
              {busy ? t`更新中…` : t`更新并刷新`}
            </button>
          </div>
        </form>
      )}
      </details>

      <input
        ref={fileRef}
        type="file"
        accept=".har,application/json"
        hidden
        onChange={(event) => {
          const file = event.target.files?.[0];
          event.target.value = "";
          if (!file) return;
          setFileName(file.name);
          void file.text().then(submitHar);
        }}
      />
      {error && <div className="alert alert-danger">{error}</div>}
      {lines.length > 0 && (
        <ul className="quick-auth-result">
          {lines.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      )}
    </section>
  );
}
