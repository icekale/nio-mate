import type { Brand } from "../../apps/web/nav.js";
import { may } from "../../apps/web/access.js";
import { workspaceKey } from "../lib/local-api";
import { useEffect, useState } from "react";
import type { FetchMeta } from "../lib/storage";
import type { CheckinData } from "../lib/checkin";
import type { CheckinHistoryEntry } from "../lib/checkin-history";
import { CheckinCalendar } from "./CheckinCalendar";
import {
  CHECKIN_API_FIELDS,
  CHANGE_API_FIELDS,
  fetchEnvConfig,
  saveChangeEnv,
  saveVehicleEnv,
  VEHICLE_API_FIELDS,
  VEHICLE_POLL_FIELDS,
  type ChangeEnv,
  type EnvConfigResponse,
  type VehicleEnv,
} from "../lib/env-config";
import { isMaskedConfigValue } from "../lib/config-mask";
import { errorKindHint } from "../lib/nio-api-errors";
import { captureFieldSummary, isWidgetVehicleUrl, missingCriticalFields } from "../lib/rvs-capture";
import { fmtTime } from "../lib/vehicle";
import {
  CHANGE_POLL_OPTIONS,
  DEFAULT_CHANGE_POLL_SEC,
  isVehiclePollKey,
  normalizeVehiclePollEnv,
  parsePollSec,
  type VehiclePollEnv,
} from "../lib/poll-schedule";
import {
  isChangeApiConfigured,
  isCheckinApiConfigured,
  isVehicleApiConfigured,
  resolveApiStatus,
  resolveCheckinApiStatus,
} from "../lib/api-status";
import type { AccountStatus } from "../lib/nio-account";
import { NioAccountPanel } from "./NioAccountPanel";
import { CapturePaste } from "./CapturePaste";
import { EnvConfigForm } from "./EnvConfigForm";
import type { StockWatchState } from "../lib/stock-watch";
import { PausedCars } from "./PausedCars";
import { SyncControlBar, type SyncPanelId, type SyncTarget } from "./SyncControlBar";

export type { SyncTarget };

interface ApiSettingsProps {
  lastSyncVehicle: number | null;
  lastSyncChange: number | null;
  lastSyncCheckin?: number | null;
  vehicleMeta: FetchMeta | null;
  changeMeta: FetchMeta | null;
  checkinMeta?: FetchMeta | null;
  checkinData?: CheckinData | null;
  checkinHistory?: CheckinHistoryEntry[];
  errorVehicle: string | null;
  errorChange: string | null;
  onPollConfigLoaded?: (vehicleEnv: VehiclePollEnv, changeSec: number) => void;
  onOpenCheckin?: () => void;
  onTriggerCheckin?: () => Promise<void>;
  stockWatch?: StockWatchState | null;
  onStockWatchPollSecChange?: (pollSec: number) => void | Promise<void>;
  onSaveStockWatchAuth?: (auth: { cookie?: string; token?: string }) => boolean | Promise<boolean>;
  onQuickAuthDone?: () => void | Promise<void>;
  initialPanel?: SyncPanelId;
  standalone?: boolean;
  brand?: Brand;
}

function metaLine(meta: FetchMeta | null | undefined): string {
  if (!meta) return "暂无拉取记录";
  if (meta.ok) return `拉取成功 · ${fmtTime(meta.at)}`;
  const hint = errorKindHint(meta.errorKind);
  const base = `拉取失败 · ${meta.error ?? "未知错误"}`;
  return hint ? `${base} · ${hint}` : base;
}

export function ApiSettings({
  lastSyncVehicle,
  lastSyncChange,
  lastSyncCheckin,
  vehicleMeta,
  changeMeta,
  checkinMeta,
  checkinData,
  checkinHistory,
  errorVehicle,
  errorChange,
  onPollConfigLoaded,
  onOpenCheckin,
  onTriggerCheckin,
  stockWatch,
  onStockWatchPollSecChange,
  onSaveStockWatchAuth,
  onQuickAuthDone,
  initialPanel = null,
  standalone = false,
  brand = "nio",
}: ApiSettingsProps) {
  const [account, setAccount] = useState<AccountStatus | null>(null);
  const [envConfig, setEnvConfig] = useState<EnvConfigResponse | null>(null);
  const [checkinTesting, setCheckinTesting] = useState(false);
  const [checkinTestMsg, setCheckinTestMsg] = useState<string | null>(null);
  const [vehicleDraft, setVehicleDraft] = useState<VehicleEnv | null>(null);
  const [changeDraft, setChangeDraft] = useState<ChangeEnv | null>(null);
  const [activePanel, setActivePanel] = useState<SyncPanelId>(initialPanel);
  const [loadingConfig, setLoadingConfig] = useState(false);
  const [savingVehicle, setSavingVehicle] = useState(false);
  const [savingChange, setSavingChange] = useState(false);
  const [saveMsgVehicle, setSaveMsgVehicle] = useState<string | null>(null);
  const [saveMsgChange, setSaveMsgChange] = useState<string | null>(null);
  const [configError, setConfigError] = useState<string | null>(null);

  const syncPollConfig = (vehicle: VehicleEnv, changeInterval: string) => {
    onPollConfigLoaded?.(
      normalizeVehiclePollEnv(vehicle),
      parsePollSec(changeInterval, DEFAULT_CHANGE_POLL_SEC),
    );
  };

  const loadConfig = async () => {
    // 开关和间隔对所有人生效，只有管理员能看和改
    if (!may("admin")) return;
    setLoadingConfig(true);
    setConfigError(null);
    try {
      const cfg = await fetchEnvConfig();
      setEnvConfig(cfg);
      const vehicle: VehicleEnv = {
        ...cfg.vehicle,
        ...normalizeVehiclePollEnv(cfg.vehicle),
      };
      const change = {
        ...cfg.change,
        NIO_CHANGE_POLL_INTERVAL:
          cfg.change.NIO_CHANGE_POLL_INTERVAL ||
          String(DEFAULT_CHANGE_POLL_SEC),
      };
      setVehicleDraft(vehicle);
      setChangeDraft(change);
      syncPollConfig(vehicle, change.NIO_CHANGE_POLL_INTERVAL);
    } catch (err) {
      setConfigError(err instanceof Error ? err.message : "无法加载配置");
    } finally {
      setLoadingConfig(false);
    }
  };

  useEffect(() => {
    void loadConfig();
    if (!initialPanel && new URLSearchParams(window.location.search).get("setup") === "1") {
      setActivePanel(window.nioAccount ? "account" : "vehicle");
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (!window.nioAccount) return;
    const load = () => window.nioAccount?.status().then(setAccount).catch(() => setConfigError("无法读取登录状态"));
    void load();
    if (activePanel !== "account") return;
    const timer = setInterval(load, 15_000);
    return () => clearInterval(timer);
  }, [activePanel]);

  const handleSaveVehicle = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!vehicleDraft) return;
    setSavingVehicle(true);
    setSaveMsgVehicle(null);
    try {
      syncPollConfig(
        vehicleDraft,
        changeDraft?.NIO_CHANGE_POLL_INTERVAL ?? String(DEFAULT_CHANGE_POLL_SEC),
      );
      if (signedIn && activePanel === "checkin") {
        await saveVehicleEnv({
          NIO_CHECKIN_AUTO: vehicleDraft.NIO_CHECKIN_AUTO,
          NIO_CHECKIN_RANDOM: vehicleDraft.NIO_CHECKIN_RANDOM,
          NIO_WELFARE_AUTO_COMPENSATE: vehicleDraft.NIO_WELFARE_AUTO_COMPENSATE,
          NIO_WELFARE_AUTO_CLAIM: vehicleDraft.NIO_WELFARE_AUTO_CLAIM,
          NIO_MYSTERY_BOX_AUTO_OPEN: vehicleDraft.NIO_MYSTERY_BOX_AUTO_OPEN,
          NIO_MYSTERY_BOX_CHANNEL: vehicleDraft.NIO_MYSTERY_BOX_CHANNEL,
          NIO_MYSTERY_BOX_BLACKBOX: vehicleDraft.NIO_MYSTERY_BOX_BLACKBOX,
          NIO_RADIO_CHECKIN_AUTO: vehicleDraft.NIO_RADIO_CHECKIN_AUTO,
          NIO_WELFARE_AUTO_CLAIM_CENTER: vehicleDraft.NIO_WELFARE_AUTO_CLAIM_CENTER,
          NIO_WELFARE_AUTO_BROWSE: vehicleDraft.NIO_WELFARE_AUTO_BROWSE,
          NIO_LANDING_BOX_AUTO_OPEN: vehicleDraft.NIO_LANDING_BOX_AUTO_OPEN,
          NIO_GROUP_BOX_AUTO_RECEIVE: vehicleDraft.NIO_GROUP_BOX_AUTO_RECEIVE,
          NIO_GROUP_BOX_LINKS: vehicleDraft.NIO_GROUP_BOX_LINKS,
          NIO_ACTIVITY_AUTO_CHECKIN: vehicleDraft.NIO_ACTIVITY_AUTO_CHECKIN,
          NIO_ACTIVITY_IDS: vehicleDraft.NIO_ACTIVITY_IDS,
        });
      } else if (signedIn) {
        await saveVehicleEnv({ ...normalizeVehiclePollEnv(vehicleDraft), NIO_PAUSED_CARS: vehicleDraft.NIO_PAUSED_CARS });
        // 边栏和首页标出暂停的车
        if (workspaceKey) parent.postMessage("refresh-state", location.origin);
        else window.dispatchEvent(new Event("nio-cars"));
      } else {
        await saveVehicleEnv(vehicleDraft);
      }
      setSaveMsgVehicle(activePanel === "checkin" ? "签到配置已保存" : "配置已保存，车辆拉取计划已更新");
      await loadConfig();
    } catch (err) {
      setSaveMsgVehicle(err instanceof Error ? err.message : "保存失败");
    } finally {
      setSavingVehicle(false);
    }
  };

  const handleSaveChange = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!changeDraft) return;
    setSavingChange(true);
    setSaveMsgChange(null);
    try {
      await saveChangeEnv(changeDraft);
      setSaveMsgChange("配置已保存，换电拉取计划已更新");
      await loadConfig();
    } catch (err) {
      setSaveMsgChange(err instanceof Error ? err.message : "保存失败");
    } finally {
      setSavingChange(false);
    }
  };

  const signedIn = Boolean(account?.loggedIn || workspaceKey);
  const vehicleStatus = resolveApiStatus(
    vehicleMeta,
    Boolean(account?.vehicleId || workspaceKey) || isVehicleApiConfigured(vehicleDraft),
  );
  const changeStatus = resolveApiStatus(
    changeMeta,
    signedIn || isChangeApiConfigured(changeDraft),
  );
  const checkinStatus = resolveCheckinApiStatus(
    checkinMeta,
    signedIn || isCheckinApiConfigured(vehicleDraft),
    checkinData,
  );

  const vehicleUrl = vehicleDraft?.NIO_VEHICLE_API_URL?.trim() ?? "";
  // 已保存的地址会被 /api/config 脱敏，不能再按 URL 解析出 field 提示
  const vehicleUrlHidden = isMaskedConfigValue(vehicleUrl);
  const vehicleUsesWidget = vehicleUrl && !vehicleUrlHidden ? isWidgetVehicleUrl(vehicleUrl) : false;
  const missingCaptureFields = vehicleUrl && !vehicleUrlHidden ? missingCriticalFields(vehicleUrl) : [];
  const captureFields = vehicleUrl && !vehicleUrlHidden ? captureFieldSummary(vehicleUrl) : "";

  const checkinNow = (
    <button
      type="button"
      className="btn secondary"
      disabled={checkinData?.checked_in || checkinTesting || savingVehicle || !onTriggerCheckin}
      onClick={() => {
        if (!onTriggerCheckin) return;
        setCheckinTestMsg(null);
        setCheckinTesting(true);
        void onTriggerCheckin()
          .then(() => setCheckinTestMsg("今日签到已确认"))
          .catch((err) =>
            setCheckinTestMsg(err instanceof Error ? err.message : "签到未确认"),
          )
          .finally(() => setCheckinTesting(false));
      }}
    >
      {checkinTesting ? "签到中…" : checkinData?.checked_in ? "已签到" : "立即签到"}
    </button>
  );

  const handleVehiclePollChange = (key: string, value: string) => {
    setVehicleDraft((prev) => {
      if (!prev) return prev;
      const next = { ...prev, [key]: value };
      if (isVehiclePollKey(key)) {
        syncPollConfig(next, changeDraft?.NIO_CHANGE_POLL_INTERVAL ?? String(DEFAULT_CHANGE_POLL_SEC));
      }
      return next;
    });
  };

  return (
    <section className="panel api-panel sync-hub-panel">
      <SyncControlBar
        standalone={standalone}
        activePanel={activePanel}
        onPanelChange={setActivePanel}
        vehicleStatus={vehicleStatus}
        changeStatus={changeStatus}
        checkinStatus={checkinStatus}
        vehicleMeta={vehicleMeta}
        changeMeta={changeMeta}
        checkinMeta={checkinMeta}
        stockWatch={stockWatch}
        onStockWatchPollSecChange={onStockWatchPollSecChange}
        onSaveStockWatchAuth={onSaveStockWatchAuth}
        trayInitialDisplay={envConfig?.general.NIO_TRAY_DISPLAY || "soc,range"}
        brand={account?.brand ?? brand}
        onQuickAuthDone={async () => {
          await loadConfig();
          await onQuickAuthDone?.();
        }}
      />

      {activePanel === "account" && (
        <NioAccountPanel
          status={account}
          autoCheckin={envConfig?.vehicle.NIO_CHECKIN_AUTO === "1"}
          onChange={setAccount}
          onCheckin={onOpenCheckin ?? (() => setActivePanel("checkin"))}
        />
      )}
      {account?.loggedIn && activePanel === "quick" && (
        <p className="muted">正在使用蔚来账号登录。手动填写的 Token 在退出登录后生效。</p>
      )}
      {configError && account?.loggedIn !== false && (
        <div className="alert alert-danger">
          {configError}
          <br />
          <span className="muted">本地开发请先运行: npm run serve:api</span>
        </div>
      )}

      {activePanel === "vehicle" && (
        <div className="sync-hub-panel-body">
          {signedIn && <h3 className="sync-heading">车况同步</h3>}
          <p className="muted sync-block-meta">{metaLine(vehicleMeta)}</p>
          {!signedIn && <p className="muted sync-block-meta">
            页面读取{lastSyncVehicle ? ` · ${fmtTime(lastSyncVehicle)}` : " · —"}
          </p>}
          {errorVehicle && <div className="alert alert-danger">{errorVehicle}</div>}
          {vehicleDraft && (
            <form className="api-form env-config-form" onSubmit={handleSaveVehicle}>
              {!signedIn && <>
                <CapturePaste
                  expected="vehicle"
                  disabled={loadingConfig || savingVehicle}
                  onApply={(parsed) =>
                    setVehicleDraft((prev) =>
                      prev
                        ? {
                            ...prev,
                            NIO_VEHICLE_API_URL: parsed.url,
                            NIO_VEHICLE_ACCESS_TOKEN: parsed.token,
                            NIO_VEHICLE_USER_AGENT: parsed.userAgent,
                            NIO_VEHICLE_API_METHOD: parsed.method,
                          }
                        : prev,
                    )
                  }
                />
                <EnvConfigForm
                  fields={VEHICLE_API_FIELDS}
                  values={vehicleDraft as unknown as Record<string, string>}
                  onChange={(key, value) =>
                    setVehicleDraft((prev) => (prev ? { ...prev, [key]: value } : prev))
                  }
                  disabled={loadingConfig || savingVehicle}
                />
                <p className="muted api-hint">
                  {vehicleUsesWidget
                    ? "也可以只改下面的 URL 和 Token。Widget 请求按 GET 发送。sign 过期后重新粘贴整段抓包。"
                    : "也可以只改下面的 URL 和 Token。sign 过期后重新粘贴整段抓包。"}
                </p>
                {vehicleUrl && !vehicleUrlHidden && (
                  <p className="muted api-hint">
                    {vehicleUsesWidget ? "已解析" : "已解析 field"}：{captureFields}
                  </p>
                )}
                {vehicleUrlHidden && (
                  <p className="muted api-hint">已保存的地址与 Token 已脱敏显示；如需修改请在下方重新粘贴抓包。</p>
                )}
                {missingCaptureFields.length > 0 && (
                  <div className="alert alert-danger">
                    抓包 URL 缺少关键 field：{missingCaptureFields.join("、")}。请重新复制完整 status 请求，否则对应卡片可能无数据。
                  </div>
                )}
              </>}
              <label className="row checkin-switch">
                <input type="checkbox" role="switch" checked={vehicleDraft.NIO_DRIVE_TRACKING !== "0"}
                  disabled={loadingConfig || savingVehicle}
                  onChange={e => {
                    setSaveMsgVehicle(null);
                    handleVehiclePollChange("NIO_DRIVE_TRACKING", e.target.checked ? "1" : "0");
                  }} />
                记录所有车辆的行程（行驶中每 1 分钟、其他时间每 5 分钟读取一次）
              </label>
              <PausedCars value={vehicleDraft.NIO_PAUSED_CARS} disabled={loadingConfig || savingVehicle} onChange={value => {
                setSaveMsgVehicle(null);
                setVehicleDraft({ ...vehicleDraft, NIO_PAUSED_CARS: value });
              }} />
              <details open={signedIn} className="vehicle-poll-details">
                <summary>刷新间隔（秒）</summary>
                <EnvConfigForm
                  fields={VEHICLE_POLL_FIELDS}
                  values={vehicleDraft as unknown as Record<string, string>}
                  onChange={handleVehiclePollChange}
                  disabled={loadingConfig || savingVehicle}
                />
              </details>
              <p className="muted api-hint">
                驻车、充电和换电时按昼夜间隔同步。系统更新期间每 2 分钟同步一次。
                开启「记录所有车辆的行程」后，比上述更长的间隔会被缩短。关闭后只读取当前选中的车，可减少对蔚来接口的请求，但短途行程可能漏记。
              </p>
              <div className="row">
                <button type="submit" className="btn primary" disabled={savingVehicle}>
                  {savingVehicle ? "保存中…" : "保存车辆配置"}
                </button>
                <button type="button" className="btn ghost" onClick={() => void loadConfig()}>
                  重新加载
                </button>
              </div>
              {saveMsgVehicle && <p className="save-hint">{saveMsgVehicle}</p>}
            </form>
          )}
        </div>
      )}

      {activePanel === "change" && (
        <div className="sync-hub-panel-body">
          {signedIn && <h3 className="sync-heading">服务订单同步</h3>}
          <p className="muted sync-block-meta">{metaLine(changeMeta)}</p>
          {!signedIn && <p className="muted sync-block-meta">
            页面读取{lastSyncChange ? ` · ${fmtTime(lastSyncChange)}` : " · —"}
          </p>}
          {errorChange && <div className="alert alert-danger">{errorChange}</div>}
          {changeDraft && (
            <form className="api-form env-config-form" onSubmit={handleSaveChange}>
              {!signedIn && <>
                <CapturePaste
                  expected="change"
                  disabled={loadingConfig || savingChange}
                  onApply={(parsed) =>
                    setChangeDraft((prev) =>
                      prev
                        ? {
                            ...prev,
                            NIO_CHANGE_API_URL: parsed.url,
                            NIO_CHANGE_ACCESS_TOKEN: parsed.token,
                            NIO_CHANGE_USER_AGENT: parsed.userAgent,
                            NIO_CHANGE_MOBILEINFO: parsed.mobileinfo,
                            NIO_CHANGE_API_METHOD: parsed.method,
                            NIO_CHANGE_API_BODY: parsed.body || "{}",
                            NIO_CHANGE_API_MODE: parsed.url.includes("/serviceOrder/getTabOrder")
                              ? "cursor"
                              : "raw",
                          }
                        : prev,
                    )
                  }
                />
                <EnvConfigForm
                  fields={CHANGE_API_FIELDS}
                  values={changeDraft as unknown as Record<string, string>}
                  onChange={(key, value) =>
                    setChangeDraft((prev) => (prev ? { ...prev, [key]: value } : prev))
                  }
                  disabled={loadingConfig || savingChange}
                />
                <p className="muted api-hint">
                  {changeDraft.NIO_CHANGE_API_MODE === "raw" || changeDraft.NIO_CHANGE_API_MODE === "params"
                    ? "当前按填写的 URL 原样 POST，只拉一页。粘贴 App「换电订单」列表的 serviceOrder/getTabOrder 抓包可改为翻到底。"
                    : "按 App「换电订单」列表接口每页 10 条一直翻到最后一页，正文为 {}。只需要 Token 有效。"}
                </p>
              </>}
              <label className="change-poll-select">
                <span>自动刷新</span>
                <select
                  value={changeDraft.NIO_CHANGE_POLL_INTERVAL || String(DEFAULT_CHANGE_POLL_SEC)}
                  disabled={loadingConfig || savingChange}
                  onChange={(e) => {
                    const next = { ...changeDraft, NIO_CHANGE_POLL_INTERVAL: e.target.value };
                    setChangeDraft(next);
                    if (vehicleDraft) syncPollConfig(vehicleDraft, e.target.value);
                    void saveChangeEnv(next)
                      .then(() => setSaveMsgChange("自动刷新间隔已保存"))
                      .catch((err) =>
                        setSaveMsgChange(err instanceof Error ? err.message : "保存失败"),
                      );
                  }}
                >
                  {!CHANGE_POLL_OPTIONS.some((o) => String(o.sec) === changeDraft.NIO_CHANGE_POLL_INTERVAL) &&
                    changeDraft.NIO_CHANGE_POLL_INTERVAL && (
                      <option value={changeDraft.NIO_CHANGE_POLL_INTERVAL}>
                        自定义 {changeDraft.NIO_CHANGE_POLL_INTERVAL} 秒
                      </option>
                    )}
                  {CHANGE_POLL_OPTIONS.map((o) => (
                    <option key={o.sec} value={String(o.sec)}>
                      {o.label}
                    </option>
                  ))}
                </select>
                <span className="muted">可在服务订单页手动刷新</span>
              </label>
              <div className="row">
                <button type="submit" className="btn primary" disabled={savingChange}>
                  {savingChange ? "保存中…" : "保存换电配置"}
                </button>
                <button type="button" className="btn ghost" onClick={() => void loadConfig()}>
                  重新加载
                </button>
              </div>
              {saveMsgChange && <p className="save-hint">{saveMsgChange}</p>}
            </form>
          )}
        </div>
      )}

      {activePanel === "checkin" && (
        <div className="sync-hub-panel-body">
          <div className="checkin-summary">
            <div>
              <h3 className="sync-heading">{checkinData ? (checkinData.checked_in ? "今日已签到" : "今日未签到") : "等待查询签到状态"}</h3>
              <p className="muted sync-block-meta">{checkinMeta || !lastSyncCheckin ? metaLine(checkinMeta) : "上次读取 " + fmtTime(lastSyncCheckin)}</p>
            </div>
            {checkinData && <span>连续 <strong>{checkinData.continuous_days}</strong> 天</span>}
          </div>
          {checkinMeta?.ok === false && checkinData && <p className="muted">当前显示最近一次确认的签到记录。</p>}
          {checkinHistory && checkinHistory.length > 0 && <CheckinCalendar history={checkinHistory} />}
          {vehicleDraft && (
            <form className="api-form env-config-form" onSubmit={handleSaveVehicle}>
              <label className="row checkin-switch">
                <input type="checkbox" role="switch" checked={vehicleDraft.NIO_CHECKIN_AUTO === "1"}
                  disabled={loadingConfig || savingVehicle}
                  onChange={e => {
                    setSaveMsgVehicle(null);
                    setVehicleDraft({ ...vehicleDraft, NIO_CHECKIN_AUTO: e.target.checked ? "1" : "0" });
                  }} />
                每天自动完成蔚来 App 积分签到
              </label>
              <label className="row checkin-switch">
                <input type="checkbox" role="switch" checked={vehicleDraft.NIO_CHECKIN_RANDOM === "1"}
                  disabled={loadingConfig || savingVehicle || vehicleDraft.NIO_CHECKIN_AUTO !== "1"}
                  onChange={e => {
                    setSaveMsgVehicle(null);
                    setVehicleDraft({ ...vehicleDraft, NIO_CHECKIN_RANDOM: e.target.checked ? "1" : "0" });
                  }} />
                每天随机时间签到（09:00–22:00）
              </label>
              <label className="row checkin-switch">
                <input type="checkbox" role="switch" checked={vehicleDraft.NIO_RADIO_CHECKIN_AUTO === "1"}
                  disabled={loadingConfig || savingVehicle}
                  onChange={e => {
                    setSaveMsgVehicle(null);
                    setVehicleDraft({ ...vehicleDraft, NIO_RADIO_CHECKIN_AUTO: e.target.checked ? "1" : "0" });
                  }} />
                每天自动完成 NIO Radio 收听签到（接口不校验收听时长；签到本身无积分，只累计连续天数）
              </label>
              <label className="row checkin-switch">
                <input type="checkbox" role="switch" checked={vehicleDraft.NIO_WELFARE_AUTO_COMPENSATE === "1"}
                  disabled={loadingConfig || savingVehicle}
                  onChange={e => {
                    setSaveMsgVehicle(null);
                    setVehicleDraft({ ...vehicleDraft, NIO_WELFARE_AUTO_COMPENSATE: e.target.checked ? "1" : "0" });
                  }} />
                自动补签昨天（仅官方标记可补签时执行，会消耗补签卡）
              </label>
              <label className="row checkin-switch">
                <input type="checkbox" role="switch" checked={vehicleDraft.NIO_WELFARE_AUTO_CLAIM === "1"}
                  disabled={loadingConfig || savingVehicle}
                  onChange={e => {
                    setSaveMsgVehicle(null);
                    setVehicleDraft({ ...vehicleDraft, NIO_WELFARE_AUTO_CLAIM: e.target.checked ? "1" : "0" });
                  }} />
                自动领取已达成福利奖励（仅领取“可领取”记录）
              </label>
              <label className="row checkin-switch">
                <input type="checkbox" role="switch" checked={vehicleDraft.NIO_WELFARE_AUTO_CLAIM_CENTER === "1"}
                  disabled={loadingConfig || savingVehicle}
                  onChange={e => {
                    setSaveMsgVehicle(null);
                    setVehicleDraft({ ...vehicleDraft, NIO_WELFARE_AUTO_CLAIM_CENTER: e.target.checked ? "1" : "0" });
                  }} />
                自动领取任务中心与社群奖励（仅“已达成未领取”的记录）
              </label>
              <label className="row checkin-switch">
                <input type="checkbox" role="switch" checked={vehicleDraft.NIO_WELFARE_AUTO_BROWSE === "1"}
                  disabled={loadingConfig || savingVehicle}
                  onChange={e => {
                    setSaveMsgVehicle(null);
                    setVehicleDraft({ ...vehicleDraft, NIO_WELFARE_AUTO_BROWSE: e.target.checked ? "1" : "0" });
                  }} />
                自动完成浏览类任务（按官方规则等待后上报浏览，奖励由上面的领奖开关领取）
              </label>
              <label className="row checkin-switch">
                <input type="checkbox" role="switch" checked={vehicleDraft.NIO_LANDING_BOX_AUTO_OPEN === "1"}
                  disabled={loadingConfig || savingVehicle}
                  onChange={e => {
                    setSaveMsgVehicle(null);
                    setVehicleDraft({ ...vehicleDraft, NIO_LANDING_BOX_AUTO_OPEN: e.target.checked ? "1" : "0" });
                  }} />
                自动打开活动落地页盲盒
              </label>
              <label className="row checkin-switch">
                <input type="checkbox" role="switch" checked={vehicleDraft.NIO_GROUP_BOX_AUTO_RECEIVE === "1"}
                  disabled={loadingConfig || savingVehicle}
                  onChange={e => {
                    setSaveMsgVehicle(null);
                    setVehicleDraft({ ...vehicleDraft, NIO_GROUP_BOX_AUTO_RECEIVE: e.target.checked ? "1" : "0" });
                  }} />
                自动领取群聊盲盒（领取后交给自动开盒）
              </label>
              <label className="row checkin-switch">
                <input type="checkbox" role="switch" checked={vehicleDraft.NIO_ACTIVITY_AUTO_CHECKIN === "1"}
                  disabled={loadingConfig || savingVehicle}
                  onChange={e => {
                    setSaveMsgVehicle(null);
                    setVehicleDraft({ ...vehicleDraft, NIO_ACTIVITY_AUTO_CHECKIN: e.target.checked ? "1" : "0" });
                  }} />
                自动活动签到（仅已报名活动，每天每场一次）
              </label>
              <details>
                <summary className="muted">群盲盒链接与活动 id</summary>
                <label>群盲盒链接（逗号或换行分隔，可粘贴群聊里复制的盲盒链接）
                  <textarea rows={3} placeholder="https://app.nio.com/app/community_app_h5/module_10018/lottery_draw/group_chat/receive_detail?group_id=…&mystery_box_instance_id=…&drawing_task_id=…"
                    value={vehicleDraft.NIO_GROUP_BOX_LINKS}
                    disabled={loadingConfig || savingVehicle}
                    onChange={e => {
                      setSaveMsgVehicle(null);
                      setVehicleDraft({ ...vehicleDraft, NIO_GROUP_BOX_LINKS: e.target.value });
                    }} />
                </label>
                <label>活动集合 id（逗号分隔，用于自动签到）
                  <input type="text" placeholder="138828306735201"
                    value={vehicleDraft.NIO_ACTIVITY_IDS}
                    disabled={loadingConfig || savingVehicle}
                    onChange={e => {
                      setSaveMsgVehicle(null);
                      setVehicleDraft({ ...vehicleDraft, NIO_ACTIVITY_IDS: e.target.value });
                    }} />
                </label>
              </details>
              <label className="row checkin-switch">
                <input type="checkbox" role="switch" checked={vehicleDraft.NIO_MYSTERY_BOX_AUTO_OPEN === "1"}
                  disabled={loadingConfig || savingVehicle}
                  onChange={e => {
                    setSaveMsgVehicle(null);
                    setVehicleDraft({ ...vehicleDraft, NIO_MYSTERY_BOX_AUTO_OPEN: e.target.checked ? "1" : "0" });
                  }} />
                自动打开盲盒（福利奖励里的盲盒，自动生成设备指纹）
              </label>
              {workspaceKey && vehicleDraft.NIO_MYSTERY_BOX_AUTO_OPEN === "1" && (
                <label>盲盒 Black-Box（可选，会过期；不填自动生成）
                  <input type="text" autoComplete="off" spellCheck={false}
                    value={vehicleDraft.NIO_MYSTERY_BOX_BLACKBOX ?? ""}
                    disabled={loadingConfig || savingVehicle}
                    onChange={e => {
                      setSaveMsgVehicle(null);
                      setVehicleDraft({ ...vehicleDraft, NIO_MYSTERY_BOX_BLACKBOX: e.target.value });
                    }} />
                </label>
              )}
              {vehicleDraft.NIO_MYSTERY_BOX_AUTO_OPEN === "1" && (
                <label className="row checkin-switch">
                  盲盒渠道
                  <select value={vehicleDraft.NIO_MYSTERY_BOX_CHANNEL === "iOS" ? "iOS" : "Android"}
                    disabled={loadingConfig || savingVehicle}
                    onChange={e => {
                      setSaveMsgVehicle(null);
                      setVehicleDraft({ ...vehicleDraft, NIO_MYSTERY_BOX_CHANNEL: e.target.value });
                    }}>
                    <option value="Android">Android</option>
                    <option value="iOS">iOS</option>
                  </select>
                </label>
              )}
              <p className="muted api-hint">
                {workspaceKey ? "按北京时间执行。" : "按本机时间执行。"}
                {vehicleDraft.NIO_CHECKIN_RANDOM === "1" && vehicleDraft.NIO_CHECKIN_AUTO === "1"
                  ? "每天在 09:00–22:00 之间取一个随机时刻，当天内重启不变；过了该时刻仍未签到会立即补签。"
                  : "默认每天 09:00；9 点后启动会补签，关闭自动签到后只查询状态。"}
              </p>
              <p className="muted api-hint">签到成功、连续失败和登录失效可以推送到手机，在「设置 → 同步与设置 → 提醒」里填写推送地址。</p>
              {!signedIn && <details>
                <summary className="muted">手动配置签到接口</summary>
                <EnvConfigForm
                  fields={CHECKIN_API_FIELDS}
                  values={vehicleDraft}
                  onChange={(key, value) => setVehicleDraft({ ...vehicleDraft, [key]: value })}
                  disabled={loadingConfig || savingVehicle}
                />
              </details>}
              <div className="row">
                <button type="submit" className="btn primary" disabled={savingVehicle || loadingConfig}>
                  {savingVehicle ? "保存中…" : "保存签到配置"}
                </button>
                {checkinNow}
                {!signedIn && <button type="button" className="btn ghost" onClick={() => void loadConfig()}>重新加载</button>}
              </div>
              {saveMsgVehicle && <p role="status" className="save-hint">{saveMsgVehicle}</p>}
            </form>
          )}
          {!may("admin") && may("operate") && <div className="row">{checkinNow}</div>}
          {checkinTestMsg && <p role="status" className={checkinTestMsg === "今日签到已确认" ? "save-hint" : "nas-error"}>{checkinTestMsg}</p>}
        </div>
      )}
    </section>
  );
}
