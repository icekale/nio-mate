import { t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useEffect, useState } from "react";
import type { Brand } from "../../apps/web/nav.js";
import { ask } from "../lib/ask";
import { accountName, BRANDS, carLine, carName, changeEarlier, deleteQuestion, earlierAccounts, type EarlierAccount } from "../lib/earlier-accounts";

const messageOf = (err: unknown) => err instanceof Error ? err.message : t`操作失败，请重试`;

/** 以前退出或移除的账号，记录还在：由主人决定显示还是删除。没有时不显示 */
export function EarlierAccounts({ stamp, page = false, onChange }: { stamp?: unknown; page?: boolean; onChange?: () => void }) {
  const [accounts, setAccounts] = useState<EarlierAccount[] | null>(null);
  const [brands, setBrands] = useState<Record<string, Brand>>({});
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [done, setDone] = useState("");
  useEffect(() => {
    earlierAccounts().then(setAccounts, err => { if (page) setError(messageOf(err)); });
  }, [stamp, page]);
  const change = async (account: EarlierAccount, what: "show" | "delete") => {
    if (what === "delete" && !await ask(deleteQuestion(account), t`删除`)) return;
    setBusy(account.key + what);
    setError("");
    setDone("");
    try {
      setAccounts(await changeEarlier(account.key, what, brands[account.key]));
      onChange?.();
      setDone(what === "delete" ? t`已删除「${accountName(account)}」的记录。` : t`「${accountName(account)}」的记录可以看了，账号写着「已解除绑定」，不会更新。`);
    } catch (err) { setError(messageOf(err)); }
    finally { setBusy(""); }
  };
  if (!accounts?.length && !done && !error) return page && accounts ? <p className="empty-state">{t`没有以前账号的记录。`}</p> : null;
  return <section className={"earlier-accounts" + (page ? "" : " stat-chart")} aria-label={t`以前账号的记录`}>
    {!page && <h2>{t`以前账号的记录`}</h2>}
    {accounts && accounts.length > 0 && <p className="muted">{t`这些账号已经退出或移除，记录还保存在这里，平时不显示。可以重新显示，不用登录；也可以删除。`}</p>}
    <ul>{accounts?.map(account => <li key={account.key}>
      {account.cars.map(car => <p key={car.key}><strong>{carName(car)}</strong><small>{carLine(car)}</small></p>)}
      {!account.cars.length && <p><strong>{accountName(account)}</strong><small>{[account.checkins > 0 && t`${account.checkins} 天签到`, account.orders > 0 && t`${account.orders} 笔订单`].filter(Boolean).join(" · ") || t`只有设置`}</small></p>}
      <div className="row">
        {account.showable && !account.brands.length && <label>{say`品牌 ${<select value={brands[account.key] ?? ""} disabled={!!busy}
          onChange={event => setBrands({ ...brands, [account.key]: event.target.value as Brand })}>
          <option value="" disabled>{t`请选择`}</option>
          {Object.entries(BRANDS).map(([id, label]) => <option key={id} value={id}>{label}</option>)}</select>}`}</label>}
        {account.showable && <button type="button" className="btn" disabled={!!busy || !account.brands.length && !brands[account.key]} aria-label={t`显示记录：${accountName(account)}`}
          onClick={() => void change(account, "show")}>{busy === account.key + "show" ? t`正在显示…` : t`显示记录`}</button>}
        <button type="button" className="btn ghost" disabled={!!busy} aria-label={t`删除记录：${accountName(account)}`}
          onClick={() => void change(account, "delete")}>{busy === account.key + "delete" ? t`正在删除…` : t`删除记录`}</button>
      </div>
    </li>)}</ul>
    {error && <p className="problem" role="alert">{error}</p>}
    {done && <p className="muted" role="status">{done}</p>}
  </section>;
}

/** 网页版从登录页打开，还没有登录时也能用 */
export function EarlierAccountsPage() {
  return <div className="workspace restore-page">
    <header className="section-actions"><h1>{t`以前账号的记录`}</h1><a className="btn ghost" href="/">{t`返回`}</a></header>
    <section className="panel"><EarlierAccounts page /></section>
  </div>;
}
