import { fromServer, t } from "../../apps/web/i18n.js";
import type { FetchLogSnapshot } from "../lib/fetch-log";
import type { FetchMeta } from "../lib/storage";
import { nearTime } from "../lib/vehicle";

/** 车况和订单上次读到没有、下次什么时候读 */
export function SyncStatus({ vehicle, orders, log, stopped, onSync, syncing }: {
  vehicle: FetchMeta | null; orders: FetchMeta | null; log: FetchLogSnapshot | null; stopped: boolean; onSync?: () => void; syncing: boolean;
}) {
  const now = Date.now();
  const item = (name: string, meta: FetchMeta | null, next?: number | null) => {
    const ahead = !stopped && next && next > now ? next : null;
    return <div className={stopped || meta?.ok === false ? "bad" : meta ? undefined : "none"}>
      <strong>{name}</strong>
      <span>{stopped ? t`已停止读取` : !meta ? t`还没有读取` : meta.ok ? t`读取成功` : t`读取失败`}</span>
      {(meta || ahead) && <small>{[meta && nearTime(meta.at), ahead && t`下次 ${nearTime(ahead)}`].filter(Boolean).join(t`，`)}</small>}
      {meta?.error && !stopped && <small>{fromServer(meta.error)}</small>}
    </div>;
  };
  return <section className={"sync-status" + (stopped ? " bad" : "")} aria-label={t`读取状态`}>
    {item(t`车况`, vehicle, log?.schedule.vehicle.nextAt)}
    {item(t`服务订单`, orders, log?.schedule.change.nextAt)}
    {onSync && !stopped && <button type="button" className="btn" disabled={syncing} onClick={onSync}>{syncing ? t`同步中…` : t`同步车况与订单`}</button>}
  </section>;
}
