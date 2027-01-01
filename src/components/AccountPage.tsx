import { t } from "../../apps/web/i18n.js";
import { useCallback, useEffect, useState } from "react";
import { reaches } from "../../apps/web/access.js";
import type { Companion } from "../lib/companions";
import type { AccountStatus } from "../lib/nio-account";
import { LEVELS } from "../lib/visitors";
import { webAccount } from "../lib/web-account";
import { CompanionList } from "./CompanionList";
import { EarlierAccounts } from "./EarlierAccounts";
import { Household } from "./Household";
import { NioAccountPanel } from "./NioAccountPanel";
import { ServerConnection } from "./ServerConnection";

/** 安卓应用在外壳里提供的 */
const phone = () => (parent as Window & { nioApp?: { changeServer?: () => void } }).nioApp;

/** 网页版：离开看板，或让安卓应用换一台服务器。没有可做的就是 null */
function leaveButton(guarded: boolean) {
  const app = phone();
  if (app) return app.changeServer ? <button type="button" className="btn" onClick={() => app.changeServer!()}>{t`更换服务器`}</button> : null;
  if (!guarded) return null;
  return <button type="button" className="btn" onClick={async () => {
    await fetch("/auth/logout", { method: "POST" }).catch(() => {});
    parent.location.reload();
  }}>{t`退出看板`}</button>;
}

/** 「我的账号」：车企账号和它们的车，自己的账户和家庭成员；两端都是这一页。网页版够宽时分两栏 */
export function AccountPage({ stamp, onLook }: { stamp?: unknown; onLook: (car: Companion) => void }) {
  const [status, setStatus] = useState<AccountStatus | null>(null);
  const [error, setError] = useState("");
  const mac = Boolean(window.nioAccount);
  const load = useCallback(() => (window.nioAccount ?? webAccount).status().then(next => { setStatus(next); setError(""); }, () => setError(t`无法读取登录状态`)), []);
  useEffect(() => {
    void load();
    const timer = setInterval(() => { if (!document.hidden) void load(); }, 15_000);
    return () => clearInterval(timer);
  }, [load, stamp]);
  /** 边栏、顶栏和首页也跟着更新 */
  const changed = (next: AccountStatus) => {
    setStatus(next);
    if (mac) window.dispatchEvent(new Event("nio-cars"));
  };
  // 服务器连不上时读不到账号，这时也要能断开
  if (!status) return error ? <div className="statistics account-page"><p className="problem" role="alert">{error}</p>{mac && <ServerConnection />}</div> : <p className="muted" role="status">{t`正在读取…`}</p>;

  const access = status.access;
  const level = access?.level ?? "admin";
  const guarded = access?.protected ?? false;
  const leave = mac ? null : leaveButton(guarded);
  const companions = <CompanionList cars={(status.companions ?? []).filter(car => !car.hidden)} onLook={onLook} />;
  if (!reaches(level, "admin")) return <div className="statistics account-page">
    <section className="stat-chart">
      <h2>{access?.name || t`家庭成员`}</h2>
      <p className="stat-note">{t`${LEVELS.find(item => item.id === level)!.own}看哪些车、能做什么由管理员设置。`}</p>
      {leave && <div className="journey-actions">{leave}</div>}
    </section>
    {companions}
    {mac && <ServerConnection />}
  </div>;

  const accounts = status.accounts ?? [];
  // 账号或车有变化时才重读下面几块，免得正在填的内容被换掉
  const listed = JSON.stringify([accounts.map(item => [item.key, item.title, item.unbound]), status.cars.map(car => [car.id, car.name])]);
  return <div className="statistics account-page">
    <div className="account-cards">
      <NioAccountPanel status={status} onChange={changed} />
      {companions}
      <EarlierAccounts stamp={listed} onChange={() => {
        void load();
        if (!mac) parent.postMessage("refresh-state", location.origin);
      }} />
    </div>
    <div className="account-cards">
      {!mac && access?.owner === "missing" && <section className="stat-chart">
        <h2>{t`NIO Mate 账户`}</h2>
        <p className="stat-note">{t`还没有创建，只能在这台机器上看。设置密码后，手机和其他设备才能连接，也才能添加家庭成员。`}</p>
        <div className="journey-actions"><a className="btn primary" href="/auth/create" target="_top">{t`给看板设置密码`}</a></div>
      </section>}
      {guarded ? <Household stamp={listed} leave={leave} /> : leave && <div className="journey-actions">{leave}</div>}
      {mac && <ServerConnection />}
    </div>
  </div>;
}
