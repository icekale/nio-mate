import { t } from "../../apps/web/i18n.js";
import { useEffect, useState } from "react";
import { fetchEnvConfig, MQTT_FIELDS, saveMqttEnv, type MqttEnv } from "../lib/env-config";
import { EnvConfigForm } from "./EnvConfigForm";

/** `direct` 是上面还有直接接入可选；`saved` 是服务器上存着的开关，不是页面上还没保存的 */
export function MqttSettings({ direct, saved, onSaved }: { direct: boolean; saved: boolean; onSaved: (on: boolean) => void }) {
  const [draft, setDraft] = useState<MqttEnv | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  useEffect(() => {
    fetchEnvConfig().then(({ mqtt }) => { setDraft(mqtt); onSaved(mqtt.NIO_MQTT_ENABLED === "1"); }, (err: Error) => setError(err.message));
  }, []);
  const edit = (change: Partial<MqttEnv>) => { setMessage(""); setDraft(now => now && { ...now, ...change }); };
  const on = draft?.NIO_MQTT_ENABLED === "1";

  const save = async () => {
    if (!draft) return;
    setBusy(true);
    setMessage("");
    setError("");
    try {
      const { NIO_MQTT_URL, NIO_MQTT_USERNAME, NIO_MQTT_PASSWORD } = draft;
      if (on && !NIO_MQTT_URL.trim()) throw new Error(t`请填写服务器地址`);
      await saveMqttEnv({ NIO_MQTT_ENABLED: on ? "1" : "0", NIO_MQTT_URL: NIO_MQTT_URL.trim(), NIO_MQTT_USERNAME, NIO_MQTT_PASSWORD });
      onSaved(on);
      setMessage(on ? t`已保存，几秒后开始发布` : t`已保存，MQTT 已关闭`);
    } catch (err) {
      setError(err instanceof Error ? err.message : t`保存失败`);
    } finally {
      setBusy(false);
    }
  };

  return <section className="home-way">
    <h4>{t`通过 MQTT 接入`}</h4>
    <p className="muted api-hint">{t`把账号里每辆车的状态、行程、补能和到达离开发布到你自己的 MQTT 服务器。Home Assistant 连接同一台服务器后会自动出现车辆，其他支持 MQTT 的软件也能读。发布的内容包含车辆位置。`}</p>
    {direct && <p className="muted api-hint">{t`已经直接接入 Home Assistant 的，不用再开这个。`}</p>}
    {error && <p className="problem" role="alert">{error}</p>}
    {!draft && !error && <p className="muted">{t`加载中…`}</p>}
    {draft && <form className="home-mqtt" onSubmit={event => { event.preventDefault(); void save(); }}>
      <label className="row checkin-switch">
        <input type="checkbox" role="switch" checked={on} disabled={busy} onChange={event => edit({ NIO_MQTT_ENABLED: event.target.checked ? "1" : "0" })} />
        <span>{t`发布到 MQTT`}</span>
      </label>
      {on && <EnvConfigForm fields={MQTT_FIELDS} values={draft} disabled={busy} onChange={(key, value) => edit({ [key]: value })} />}
      {(on || saved) && <div className="row"><button type="submit" className="btn primary" disabled={busy}>{busy ? t`保存中…` : t`保存 MQTT 设置`}</button></div>}
      {message && <p className="save-hint" role="status">{message}</p>}
    </form>}
  </section>;
}
