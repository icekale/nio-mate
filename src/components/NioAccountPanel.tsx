import connectionImage from "../../apps/web/cars/ES6.webp";
import { useState } from "react";
import type { AccountStatus } from "../lib/nio-account";
import { fmtTime } from "../lib/vehicle";

interface Props {
  status: AccountStatus | null;
  autoCheckin: boolean;
  onChange: (status: AccountStatus) => void;
  onCheckin: () => void;
}

export function NioAccountPanel({ status, autoCheckin, onChange, onCheckin }: Props) {
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const account = window.nioAccount;
  if (!account) return null;

  const run = async (label: string, request: () => Promise<AccountStatus>) => {
    setBusy(label);
    setError("");
    try {
      onChange(await request());
    } catch (err) {
      const message = err instanceof Error ? err.message : "账号操作失败";
      setError(message.replace(/^Error invoking remote method .*?: Error: /, ""));
    } finally {
      setBusy("");
    }
  };
  const expired = status?.expiresAt && status.expiresAt <= Date.now();
  return (
    <div className="sync-hub-panel-body nio-account">
      {status && !status.loggedIn && <img className="connect-art" alt="蔚来 ES6 车型示意图" src={connectionImage} />}
      <div className="nio-account-head">
        <div>
          <h3>{!status?.loggedIn ? "登录蔚来账号" : expired ? "会话已到期" : "蔚来官网会话"}</h3>
          {status?.loggedIn ? (
            <p className="muted">
              {status.expiresAt ? `到期时间 ${fmtTime(status.expiresAt)}` : "官网未提供到期时间"}
              {status.lastRenewedAt && ` · 最近续期 ${fmtTime(status.lastRenewedAt)}`}
              {" · 应用运行时自动尝试续期"}
            </p>
          ) : (
            <p className="muted">在蔚来官网窗口点右上角的账号图标，用短信验证码或密码登录，完成后自动返回看板。</p>
          )}
          {autoCheckin && <p className="muted">已开启每日积分签到，09:00 后登录会自动补签。</p>}
        </div>
        <div className="row">
          <button type="button" className="btn primary" disabled={!!busy} onClick={() => void run("等待官网登录…", account.login)}>
            {status?.loggedIn ? "重新登录" : "打开蔚来官网登录"}
          </button>
          {status?.loggedIn && <>
            <button type="button" className="btn" disabled={!!busy} onClick={() => void run("正在检查官网会话…", account.refresh)}>立即续期</button>
            <button type="button" className="btn ghost" disabled={!!busy} onClick={() => void run("正在退出…", account.logout)}>退出登录</button>
          </>}
        </div>
      </div>
      {status?.loggedIn && (
        <div className="row">
          {status.cars.length > 0 && <label className="change-poll-select">
            车辆
            <select value={status.vehicleId ?? ""} disabled={!!busy}
              onChange={e => void run("正在切换车辆…", () => account.select(e.target.value))}>
              <option value="" disabled>选择车辆</option>
              {status.cars.map(car => <option key={car.id} value={car.id}>{car.name} · {car.id.slice(-5)}</option>)}
            </select>
          </label>}
          <button type="button" className="btn" disabled={!!busy} onClick={() => void run("正在查询车辆…", account.vehicles)}>重新读取车辆</button>
          <button type="button" className="btn ghost" disabled={!!busy} onClick={onCheckin}>每日积分签到</button>
        </div>
      )}
      <div role="status" aria-live="polite">
        {busy && <p className="muted">{busy}</p>}
        {status?.message && <p>{status.message}</p>}
        {status?.vehicleError && <p>{status.vehicleError}</p>}
        {error && <p className="nas-error">{error}</p>}
      </div>
    </div>
  );
}
