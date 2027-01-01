import { fromServer, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { workspaceKey } from "../lib/local-api";
import { useState } from "react";
import { fmtTime } from "../lib/vehicle";
import { CapturePaste } from "./CapturePaste";
import { StatusPill } from "./ui";
import {
  formatStockWatchPollSec,
  STOCK_WATCH_POLL_OPTIONS,
  stockStatusTone,
  type StockWatchState,
} from "../lib/stock-watch";

interface Props {
  stockWatch?: StockWatchState | null;
  /** 保存成功没有 */
  onPollSecChange?: (pollSec: number) => boolean | Promise<boolean>;
  onSaveAuth?: (auth: { cookie?: string; token?: string }) => boolean | Promise<boolean>;
  onCheck?: () => Promise<boolean>;
}

export function StockWatchLoginPanel({ stockWatch, onPollSecChange, onSaveAuth, onCheck }: Props) {
  const [permission, setPermission] = useState(() => "Notification" in window ? Notification.permission : null);
  const [cookieDraft, setCookieDraft] = useState("");
  const [tokenDraft, setTokenDraft] = useState("");
  const [saved, setSaved] = useState<boolean | null>(null);
  const [checking, setChecking] = useState(false);
  const [checkFailed, setCheckFailed] = useState(false);
  /** 正在保存的间隔 */
  const [wanted, setWanted] = useState<number | null>(null);
  const [pollFailed, setPollFailed] = useState(false);
  const [opened, setOpened] = useState<boolean | null>(null);
  /** 没有读到时不知道填过没有，先不展开 */
  const missing = Boolean(stockWatch && !stockWatch.cookieConfigured && !stockWatch.tokenConfigured);
  const configured = Boolean(stockWatch?.cookieConfigured || stockWatch?.tokenConfigured);
  const pollSec = wanted ?? stockWatch?.pollSec ?? 300;

  const changePoll = async (sec: number) => {
    setWanted(sec);
    setPollFailed(false);
    const kept = await onPollSecChange?.(sec);
    setWanted(null);
    setPollFailed(!kept);
  };
  const check = async () => {
    setChecking(true);
    setCheckFailed(false);
    setCheckFailed(!await onCheck?.());
    setChecking(false);
  };
  const save = async () => {
    setSaved(null);
    const kept = Boolean(await onSaveAuth?.({
      ...(cookieDraft.trim() ? { cookie: cookieDraft.trim() } : {}),
      ...(tokenDraft.trim() ? { token: tokenDraft.trim() } : {}),
    }));
    setSaved(kept);
    if (!kept) return;
    setCookieDraft("");
    setTokenDraft("");
  };

  return (
    <div className="sync-hub-panel-body stock-panel">
      {stockWatch === null && <p className="problem" role="alert">{t`读不到库存状态，稍后会再试。`}</p>}
      {stockWatch?.items.length ? <ul className="stock-items">
        {stockWatch.items.map(item => <li key={item.id}>
          <div>
            <h2>{fromServer(item.name)}</h2>
            <p className="muted">{[item.goodsName, item.at ? t`最近检查 ${fmtTime(item.at)}` : ""].filter(Boolean).join(" · ") || t`还没有检查过`}</p>
            {item.error && <p className="nas-error">{fromServer(item.error)}</p>}
          </div>
          {item.at > 0 && <StatusPill tone={item.status === "out_of_stock" ? "neutral" : stockStatusTone(item.status)}>{fromServer(item.label)}</StatusPill>}
          <a className="btn ghost" href={item.url} target="_blank" rel="noreferrer">{t`打开商品页`}</a>
        </li>)}
      </ul> : null}
      <div className="stock-actions">
        <label>{t`自动检查`}
          <select value={pollSec} disabled={wanted !== null} onChange={e => void changePoll(Number(e.target.value))}>
            {!STOCK_WATCH_POLL_OPTIONS.some(({ sec }) => sec === pollSec) && <option value={pollSec}>{formatStockWatchPollSec(pollSec)}</option>}
            {STOCK_WATCH_POLL_OPTIONS.map(({ sec, label }) => <option key={sec} value={sec}>{label}</option>)}
          </select>
        </label>
        {onCheck && <button type="button" className="btn" disabled={checking || !configured} onClick={() => void check()}>{checking ? t`检查中…` : t`立即检查`}</button>}
        {workspaceKey && permission === "default" && <button type="button" className="btn"
          onClick={async () => setPermission(await Notification.requestPermission())}>{t`开启浏览器通知`}</button>}
      </div>
      {checkFailed && <p className="problem" role="alert">{t`没有检查成功，请稍后再试，或更新下面的登录信息。`}</p>}
      {pollFailed && <p className="problem" role="alert">{t`检查间隔没有保存，请再试一次。`}</p>}
      <p className="muted stock-note">{!missing ? t`重新有货时提醒。` : t`填好下面的登录信息后开始定时检查，重新有货时提醒。`}{workspaceKey && permission === "granted" && t` 已开启浏览器通知。`}</p>

      <details className="stock-login" open={opened ?? missing} onToggle={e => { if (e.currentTarget.open !== (opened ?? missing)) setOpened(e.currentTarget.open); }}>
        <summary>{say`库存登录信息${<small>{t`Cookie ${stockWatch?.cookieConfigured ? t`已配置` : t`未配置`} · Token ${stockWatch?.tokenConfigured ? t`已配置` : t`未配置`}`}</small>}`}</summary>
        <p className="muted stock-note">{t`换电券和驾享券共用。留空表示不修改。`}</p>
        <CapturePaste
          expected="stock"
          onApply={(parsed) => {
            if (parsed.cookie) setCookieDraft(parsed.cookie);
            if (parsed.headerToken) setTokenDraft(parsed.headerToken);
          }}
        />
        <label className="stock-watch-auth-field">
          Cookie
          <textarea rows={3} value={cookieDraft} placeholder={t`粘贴 goodsDetail 请求头里的整段 Cookie`} onChange={(e) => setCookieDraft(e.target.value)} />
        </label>
        <label className="stock-watch-auth-field">
          Token
          <input type="password" value={tokenDraft} placeholder={t`粘贴 SZCRtoken 的值`} autoComplete="off" onChange={(e) => setTokenDraft(e.target.value)} />
        </label>
        <button type="button" className="btn primary" disabled={!cookieDraft.trim() && !tokenDraft.trim()} onClick={() => void save()}>{t`保存登录信息`}</button>
      </details>
      {saved === true && !cookieDraft && !tokenDraft && <p className="save-hint" role="status">{t`已保存。Cookie 和 Token 不会显示在页面上`}</p>}
      {saved === false && <p className="problem" role="alert">{t`登录信息没有保存，请再试一次。`}</p>}
    </div>
  );
}
