import { t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useEffect, useState } from "react";
import { fetchEnvConfig, MQTT_FIELDS, saveMqttEnv, type MqttEnv } from "../lib/env-config";
import { EnvConfigForm } from "./EnvConfigForm";

export function MqttSettingsPanel() {
  const [draft, setDraft] = useState<MqttEnv | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  useEffect(() => {
    fetchEnvConfig().then(config => setDraft(config.mqtt), (err: Error) => setError(err.message));
  }, []);

  const save = async () => {
    if (!draft) return;
    setBusy(true);
    setMessage("");
    setError("");
    try {
      const { NIO_MQTT_ENABLED, NIO_MQTT_URL, NIO_MQTT_USERNAME, NIO_MQTT_PASSWORD } = draft;
      if (NIO_MQTT_ENABLED === "1" && !NIO_MQTT_URL.trim()) throw new Error(t`请填写服务器地址`);
      await saveMqttEnv({ NIO_MQTT_ENABLED: NIO_MQTT_ENABLED === "1" ? "1" : "0", NIO_MQTT_URL: NIO_MQTT_URL.trim(), NIO_MQTT_USERNAME, NIO_MQTT_PASSWORD });
      setMessage(NIO_MQTT_ENABLED === "1" ? t`已保存，几秒后开始发布` : t`已保存，MQTT 已关闭`);
    } catch (err) {
      setError(err instanceof Error ? err.message : t`保存失败`);
    } finally {
      setBusy(false);
    }
  };

  return <div className="sync-hub-panel-body map-api-embedded">
    <div className="runtime-log-embedded-head"><h3 className="runtime-log-embedded-title">MQTT</h3></div>
    <div className="runtime-log-body map-api-body">
      {error && <div className="alert alert-danger" role="alert">{error}</div>}
      {!draft && !error && <p className="muted">{t`加载中…`}</p>}
      {draft && <form className="api-form env-config-form" onSubmit={event => { event.preventDefault(); void save(); }}>
        <p className="muted api-hint">{t`把账号里每辆车的状态、行程、补能和到达离开发布到你自己的 MQTT 服务器。Home Assistant 连接同一台服务器后会自动出现车辆，不用手工配置。发布的内容包含车辆位置。`}</p>
        <label className="row checkin-switch">{say`${<input type="checkbox" role="switch" checked={draft.NIO_MQTT_ENABLED === "1"} disabled={busy}
            onChange={event => setDraft({ ...draft, NIO_MQTT_ENABLED: event.target.checked ? "1" : "0" })} />}发布到 MQTT`}</label>
        <EnvConfigForm fields={MQTT_FIELDS} values={draft} disabled={busy} onChange={(key, value) => setDraft({ ...draft, [key]: value })} />
        <div className="row"><button type="submit" className="btn primary" disabled={busy}>{busy ? t`保存中…` : t`保存 MQTT 设置`}</button></div>
        {message && <p className="save-hint" role="status">{message}</p>}
      </form>}
    </div>
  </div>;
}
