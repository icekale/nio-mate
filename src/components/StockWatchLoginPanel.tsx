import { fromServer, t } from "../../apps/web/i18n.js";
import { useState } from "react";
import type { StockLogin } from "../lib/capture-request";
import { workspaceKey } from "../lib/local-api";
import { say } from "../lib/say";
import { formatStockWatchPollSec, STOCK_WATCH_POLL_OPTIONS, stockStatusTone, type StockWatchState } from "../lib/stock-watch";
import { fmtTime } from "../lib/vehicle";
import { CapturePaste } from "./CapturePaste";
import { StatusPill } from "./ui";

const Problem = ({ children }: { children: string }) => <p className="problem" role="alert">{children}</p>;
const configured = (saved?: boolean) => saved ? t`已配置` : t`未配置`;

function Goods({ items }: { items: StockWatchState["items"] }) {
  return <ul className="stock-items">
    {items.map(item => <li key={item.id}>
      <div>
        <h2>{fromServer(item.name)}</h2>
        <p className="muted">{[item.goodsName, item.at > 0 && t`最近检查 ${fmtTime(item.at)}`].filter(Boolean).join(" · ") || t`还没有检查过`}</p>
        {item.error && <p className="nas-error">{fromServer(item.error)}</p>}
      </div>
      {/* 没货很平常，不用红色 */}
      {item.at > 0 && <StatusPill tone={item.status === "out_of_stock" ? "neutral" : stockStatusTone(item.status)}>{fromServer(item.label)}</StatusPill>}
      <a className="btn ghost" href={item.url} target="_blank" rel="noreferrer">{t`打开商品页`}</a>
    </li>)}
  </ul>;
}

/** 登录信息。存着的不会发到页面上，所以输入框总是空的，填了的才改 */
function Login({ stock, onSave }: { stock: StockWatchState | null; onSave: (login: StockLogin) => Promise<boolean> }) {
  const [draft, setDraft] = useState<Required<StockLogin>>({ cookie: "", token: "" });
  const [kept, setKept] = useState<boolean>();
  // 还没有填过的先展开；没有读到时不知道填过没有，不展开
  const missing = !!stock && !stock.cookieConfigured && !stock.tokenConfigured;
  const [opened, setOpened] = useState<boolean>();
  const open = opened ?? missing;
  const login = Object.fromEntries(Object.entries(draft).map(([name, value]) => [name, value.trim()]).filter(([, value]) => value)) as StockLogin;
  const empty = !login.cookie && !login.token;
  const save = async () => {
    setKept(undefined);
    const saved = await onSave(login);
    setKept(saved);
    if (saved) setDraft({ cookie: "", token: "" });
  };
  return <>
    <details className="stock-login" open={open} onToggle={event => { if (event.currentTarget.open !== open) setOpened(event.currentTarget.open); }}>
      <summary>{say`库存登录信息${<small>{t`Cookie ${configured(stock?.cookieConfigured)} · Token ${configured(stock?.tokenConfigured)}`}</small>}`}</summary>
      <p className="muted stock-note">{t`换电券和驾享券共用。留空表示不修改。`}</p>
      <CapturePaste onRead={read => setDraft({ ...draft, ...read })} />
      <label className="stock-watch-auth-field">Cookie
        <textarea rows={3} value={draft.cookie} placeholder={t`粘贴 goodsDetail 请求头里的整段 Cookie`} onChange={event => setDraft({ ...draft, cookie: event.target.value })} /></label>
      <label className="stock-watch-auth-field">Token
        <input type="password" autoComplete="off" value={draft.token} placeholder={t`粘贴 SZCRtoken 的值`} onChange={event => setDraft({ ...draft, token: event.target.value })} /></label>
      <button type="button" className="btn primary" disabled={empty} onClick={() => void save()}>{t`保存登录信息`}</button>
    </details>
    {kept && empty && <p className="save-hint" role="status">{t`已保存。Cookie 和 Token 不会显示在页面上`}</p>}
    {kept === false && <Problem>{t`登录信息没有保存，请再试一次。`}</Problem>}
  </>;
}

/** 库存提醒：换电券和驾享券有没有货、多久看一次、登录信息。三个操作都返回有没有成功 */
export function StockWatchLoginPanel({ stockWatch: stock, onPollSecChange, onSaveAuth, onCheck }: {
  /** 没有读到时为 null */
  stockWatch: StockWatchState | null;
  onPollSecChange: (pollSec: number) => Promise<boolean>;
  onSaveAuth: (login: StockLogin) => Promise<boolean>;
  onCheck: () => Promise<boolean>;
}) {
  const [permission, setPermission] = useState(() => "Notification" in window ? Notification.permission : null);
  const [problem, setProblem] = useState("");
  const [checking, setChecking] = useState(false);
  /** 正在保存的间隔 */
  const [wanted, setWanted] = useState<number | null>(null);
  const pollSec = wanted ?? stock?.pollSec ?? 300, ready = !!(stock?.cookieConfigured || stock?.tokenConfigured);
  const options = STOCK_WATCH_POLL_OPTIONS.some(({ sec }) => sec === pollSec) ? STOCK_WATCH_POLL_OPTIONS
    : [{ sec: pollSec, label: formatStockWatchPollSec(pollSec) }, ...STOCK_WATCH_POLL_OPTIONS];

  const check = async () => {
    setChecking(true);
    setProblem("");
    if (!await onCheck()) setProblem(t`没有检查成功，请稍后再试，或更新下面的登录信息。`);
    setChecking(false);
  };
  const changePoll = async (sec: number) => {
    setWanted(sec);
    setProblem("");
    if (!await onPollSecChange(sec)) setProblem(t`检查间隔没有保存，请再试一次。`);
    setWanted(null);
  };

  return <section className="panel stock-panel">
    {!stock && <Problem>{t`读不到库存状态，稍后会再试。`}</Problem>}
    {!!stock?.items.length && <Goods items={stock.items} />}
    <div className="stock-actions">
      <label>{t`自动检查`}
        <select value={pollSec} disabled={wanted !== null} onChange={event => void changePoll(Number(event.target.value))}>
          {options.map(({ sec, label }) => <option key={sec} value={sec}>{label}</option>)}
        </select>
      </label>
      <button type="button" className="btn" disabled={checking || !ready} onClick={() => void check()}>{checking ? t`检查中…` : t`立即检查`}</button>
      {workspaceKey && permission === "default" && <button type="button" className="btn"
        onClick={async () => setPermission(await Notification.requestPermission())}>{t`开启浏览器通知`}</button>}
    </div>
    {problem && <Problem>{problem}</Problem>}
    <p className="muted stock-note">{stock && !ready ? t`填好下面的登录信息后开始定时检查，重新有货时提醒。` : t`重新有货时提醒。`}{workspaceKey && permission === "granted" && t` 已开启浏览器通知。`}</p>
    <Login stock={stock} onSave={onSaveAuth} />
  </section>;
}
