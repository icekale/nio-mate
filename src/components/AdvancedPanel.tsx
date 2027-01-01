import { t } from "../../apps/web/i18n.js";
import { useState, type FormEvent } from "react";
import { MAP_API_FIELDS, saveMapEnv, type EnvConfigResponse } from "../lib/env-config";
import { lookUpAddress } from "../lib/geocode-cache";
import { settingSaver } from "../lib/setting-saver";
import { EnvConfigForm } from "./EnvConfigForm";
import { QuickAuthPanel } from "./QuickAuthPanel";
import type { Tell } from "./SettingsPage";
import { StorageFiles } from "./StorageFiles";

const KEY = "NIO_AMAP_WEB_SERVICE_KEY";

function MapSettings({ env, tell }: { env: EnvConfigResponse; tell: Tell }) {
  const [names, setNames] = useState(env.map.NIO_PLACE_NAMES);
  const [key, setKey] = useState(env.map[KEY]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [saver] = useState(() => {
    const made = settingSaver<"NIO_PLACE_NAMES">(saveMapEnv);
    made.loaded(env.map);
    return made;
  });
  const save = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError("");
    try {
      await saveMapEnv({ [KEY]: key });
      // 用公开地点（济南市人民政府）试查一次，确认 Key 可用
      const problem = key.trim() ? await lookUpAddress(36.651, 117.12).then(() => "", (err: Error) => err.message) : "";
      if (problem) setError(t`已保存，但试查失败：${problem}`);
      else tell();
    } catch (err) {
      setError(err instanceof Error ? err.message : t`保存失败`);
    } finally {
      setBusy(false);
    }
  };
  return <section>
    <h3>{t`地名、海拔和气温`}</h3>
    <label className="setting-row">
      <span>{t`自动查询`}<small>{t`用来显示停车地点和换电站的位置、行程的海拔和以前行程的气温`}</small></span>
      <input type="checkbox" role="switch" checked={names !== "0"} onChange={async event => {
        const value = event.target.checked ? "1" : "0";
        setNames(value);
        const kept = await saver.keep("NIO_PLACE_NAMES", value);
        if (kept) { setNames(kept.value); tell(kept.error); }
      }} />
    </label>
    <details className="setting-more">
      <summary>{t`会发送哪些内容`}</summary>
      <p className="muted api-hint">{t`停车坐标会发送给地名服务，围栏内和行驶途中的不发送；换电站只把站名发送给蔚来充电地图；海拔在本机计算，只下载途经地区的地形数据，每块约 100 公里见方，不发送路线；气温向 Open-Meteo 查询，只发送约 10 公里精度的起终点位置和月份。`}</p>
    </details>
    <form className="api-form" onSubmit={event => void save(event)}>
      <p className="muted api-hint">{t`地图和查询地名都不需要 Key：底图来自高德，地名默认向 OpenStreetMap 查询。如果已有高德开放平台的「Web 服务」 Key，可以填到下面，改用高德查询地名。`}</p>
      <EnvConfigForm fields={MAP_API_FIELDS} values={{ [KEY]: key }} onChange={(_, value) => setKey(value)} disabled={busy} />
      {error && <p className="problem" role="alert">{error}</p>}
      <div className="row"><button type="submit" className="btn primary" disabled={busy}>{busy ? t`保存中…` : t`保存 Key`}</button></div>
    </form>
  </section>;
}

/** 查问题时才用的：地名服务、手动导入、文件在哪里 */
export function AdvancedPanel({ env, tell, onImported }: { env: EnvConfigResponse; tell: Tell; onImported?: () => void | Promise<void> }) {
  return <div className="settings-cols">
    <MapSettings env={env} tell={tell} />
    <div><QuickAuthPanel onDone={onImported} /><StorageFiles /></div>
  </div>;
}
