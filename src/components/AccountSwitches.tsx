import { t } from "../../apps/web/i18n.js";
import { useEffect, useState } from "react";
import { may } from "../../apps/web/access.js";
import { fetchEnvConfig, saveVehicleEnv, type CheckinKey } from "../lib/env-config";
import { settingSaver } from "../lib/setting-saver";

/** 「自动任务」页上正在看的账号自己的开关，默认关闭，点一下就保存 */
export function AccountSwitches({ switches }: { switches: [CheckinKey, string][] }) {
  const [saver] = useState(() => settingSaver<CheckinKey>(saveVehicleEnv));
  const [values, setValues] = useState<Partial<Record<CheckinKey, string>> | null>(null);
  const [error, setError] = useState("");
  const admin = may("admin");
  useEffect(() => {
    if (!admin) return;
    fetchEnvConfig().then(({ vehicle }) => { saver.loaded(vehicle); setValues(vehicle); },
      () => setError(t`开关读不出来，请刷新页面再试`));
  }, [admin, saver]);
  const keep = async (key: CheckinKey, on: boolean) => {
    setError("");
    setValues(prev => ({ ...prev, [key]: on ? "1" : "0" }));
    const kept = await saver.keep(key, on ? "1" : "0");
    if (!kept) return;
    setValues(prev => ({ ...prev, [key]: kept.value }));
    if (kept.error !== undefined) setError(t`没有保存：${kept.error}`);
  };
  if (!admin) return null;
  return <>
    <div className="api-form">{switches.map(([key, label]) => <label key={key} className="row checkin-switch">
      <input type="checkbox" role="switch" disabled={!values} checked={values?.[key] === "1"} onChange={e => void keep(key, e.target.checked)} />
      {label}
    </label>)}</div>
    {error && <p className="problem" role="alert">{error}</p>}
  </>;
}
