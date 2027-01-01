import { t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useCallback, useEffect, useState } from "react";
import {
  fetchEnvConfig,
  MAP_API_FIELDS,
  saveMapEnv,
  type MapEnv,
} from "../lib/env-config";
import { lookUpAddress } from "../lib/geocode-cache";
import { EnvConfigForm } from "./EnvConfigForm";

export function MapApiSettingsPanel() {
  const [draft, setDraft] = useState<MapEnv | null>(null);
  const [configPath, setConfigPath] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saveMsg, setSaveMsg] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const cfg = await fetchEnvConfig();
      setDraft(cfg.map);
      setConfigPath(cfg.path ?? null);
    } catch (err) {
      setError(err instanceof Error ? err.message : t`无法加载地图配置`);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!draft) return;
    setSaving(true);
    setSaveMsg(null);
    setError(null);
    try {
      await saveMapEnv(draft);
      const problem = draft.NIO_AMAP_WEB_SERVICE_KEY.trim()
        // 用公开地点（济南市人民政府）试查一次，确认 Key 可用
        ? await lookUpAddress(36.651, 117.12).then(() => "", (err: Error) => err.message) : "";
      await load();
      if (problem) setError(t`已保存，但试查失败：${problem}`);
      else setSaveMsg(t`地图 API 已保存`);
    } catch (err) {
      setError(err instanceof Error ? err.message : t`保存失败`);
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="sync-hub-panel-body map-api-embedded">
      <div className="runtime-log-embedded-head">
        <h3 className="runtime-log-embedded-title">{t`地图 API`}</h3>
        <button type="button" className="btn ghost btn-sm" onClick={() => void load()}>{t`重新加载`}</button>
      </div>

      <div className="runtime-log-body map-api-body">
        {loading && !draft && <p className="muted">{t`加载中…`}</p>}
        {error && <div className="alert alert-danger">{error}</div>}

        {draft && (
          <form className="api-form env-config-form" onSubmit={(e) => void handleSubmit(e)}>
            {configPath && <p className="muted api-hint">{t`写入配置文件：${configPath}`}</p>}
            <p className="muted api-hint">{t`地图和查询地名都不需要 Key：底图来自高德，地名默认向 OpenStreetMap 查询。如果已有高德开放平台的「Web 服务」 Key，可以填到下面，改用高德查询地名。`}</p>
            <EnvConfigForm
              fields={MAP_API_FIELDS}
              values={draft as unknown as Record<string, string>}
              onChange={(key, value) =>
                setDraft((prev) => (prev ? { ...prev, [key]: value } : prev))
              }
              disabled={loading || saving}
            />
            <label className="row checkin-switch">{say`${<input type="checkbox" role="switch" checked={draft.NIO_PLACE_NAMES !== "0"} disabled={loading || saving}
                onChange={(e) => setDraft({ ...draft, NIO_PLACE_NAMES: e.target.checked ? "1" : "0" })} />}自动查询停车地点的地名、换电站的位置、行程的海拔和以前行程的气温（停车坐标会发送给上面的地名服务，围栏内和行驶途中的不发送；换电站只把站名发送给蔚来充电地图；海拔在本机计算，只下载途经地区的地形数据，每块约 100 公里见方，不发送路线；气温向 Open-Meteo 查询，只发送约 10 公里精度的起终点位置和月份）`}</label>
            <div className="row">
              <button type="submit" className="btn primary" disabled={saving}>
                {saving ? t`保存中…` : t`保存地图 API`}
              </button>
            </div>
            {saveMsg && <p className="save-hint">{saveMsg}</p>}
          </form>
        )}
      </div>
    </div>
  );
}
