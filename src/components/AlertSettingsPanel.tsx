import { useEffect, useState } from "react";
import { fetchEnvConfig, saveAlertEnv } from "../lib/env-config";

const KINDS = [
  { id: "low_battery", label: "电量偏低", hint: "默认低于 20% 时提醒" },
  { id: "unlocked", label: "车辆未上锁", hint: "停好后门窗已关但没锁车" },
  { id: "charge_complete", label: "充电完成" },
  { id: "tyre", label: "胎压异常", hint: "车辆上报了胎压才会提醒" },
  { id: "place", label: "到达和离开围栏", hint: "还要在「地理围栏」里为每个地点打开" },
  { id: "milestone", label: "每满 1 万公里" },
  { id: "stock", label: "库存提醒", hint: "只在 Mac 应用发送" },
  { id: "rewards", label: "签到与福利结果", hint: "只推送到 Webhook，地址在「福利 → 积分签到」里填写" },
  { id: "update", label: "NIO Mate 新版本", hint: "每天向 GitHub 查询一次；关闭后只在打开「应用更新」时查询" },
];
const DEFAULT_QUIET = ["23:00", "07:00"];

export function AlertSettingsPanel() {
  const [off, setOff] = useState<string[] | null>(null);
  const [quiet, setQuiet] = useState(false);
  const [[from, to], setHours] = useState(DEFAULT_QUIET);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  useEffect(() => {
    fetchEnvConfig().then(({ alerts }) => {
      const hours = alerts.NIO_ALERT_QUIET.split("-");
      setQuiet(hours.length === 2);
      if (hours.length === 2) setHours(hours);
      setOff(alerts.NIO_ALERT_OFF.split(",").map(kind => kind.trim()).filter(Boolean));
    }, (err: Error) => setError(err.message));
  }, []);

  const save = async () => {
    if (!off) return;
    setBusy(true);
    setMessage("");
    setError("");
    try {
      if (quiet && (!from || !to || from === to)) throw new Error("请填写免打扰的开始和结束时间，两者不能相同");
      await saveAlertEnv({ NIO_ALERT_OFF: off.join(","), NIO_ALERT_QUIET: quiet ? `${from}-${to}` : "" });
      setMessage("提醒设置已保存");
    } catch (err) {
      setError(err instanceof Error ? err.message : "保存失败");
    } finally {
      setBusy(false);
    }
  };

  return <div className="sync-hub-panel-body map-api-embedded">
    <div className="runtime-log-embedded-head"><h3 className="runtime-log-embedded-title">提醒</h3></div>
    <div className="runtime-log-body map-api-body">
      {error && <div className="alert alert-danger" role="alert">{error}</div>}
      {!off && !error && <p className="muted">加载中…</p>}
      {off && <form className="api-form env-config-form" onSubmit={event => { event.preventDefault(); void save(); }}>
        <p className="muted api-hint">Mac 应用发系统通知，填写了通知 Webhook 时也会推送。登录失效后会停止记录，所以始终会提醒，不受下面的设置影响。</p>
        {KINDS.map(kind => <label key={kind.id} className="row checkin-switch">
          <input type="checkbox" role="switch" checked={!off.includes(kind.id)} disabled={busy}
            onChange={event => setOff(event.target.checked ? off.filter(id => id !== kind.id) : [...off, kind.id])} />
          <span>{kind.label}{kind.hint && <small className="env-field-hint">{kind.hint}</small>}</span>
        </label>)}
        <label className="row checkin-switch">
          <input type="checkbox" role="switch" checked={quiet} disabled={busy} onChange={event => setQuiet(event.target.checked)} />
          <span>免打扰时段<small className="env-field-hint">这段时间不提醒，结束后情况还在才提醒；签到与福利结果留到结束后推送</small></span>
        </label>
        {quiet && <div className="row quiet-hours">
          <label>从<input type="time" required value={from} disabled={busy} onChange={event => setHours([event.target.value, to])} /></label>
          <label>到<input type="time" required value={to} disabled={busy} onChange={event => setHours([from, event.target.value])} /></label>
          {from > to && <span className="muted">第二天结束</span>}
        </div>}
        <div className="row"><button type="submit" className="btn secondary" disabled={busy}>{busy ? "保存中…" : "保存提醒设置"}</button></div>
        {message && <p className="save-hint" role="status">{message}</p>}
      </form>}
    </div>
  </div>;
}
