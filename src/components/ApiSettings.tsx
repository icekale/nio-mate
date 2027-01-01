import { t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import type { Brand } from "../../apps/web/nav.js";
import { may } from "../../apps/web/access.js";
import { workspaceKey, type NioExpired } from "../lib/local-api";
import { Fragment, useEffect, useState } from "react";
import type { FetchMeta } from "../lib/storage";
import type { CheckinData } from "../lib/checkin";
import type { CheckinHistoryEntry } from "../lib/checkin-history";
import { checkinSaver, type CheckinKey } from "../lib/checkin-settings";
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
import { CapturePaste } from "./CapturePaste";
import { EnvConfigForm } from "./EnvConfigForm";
import type { StockWatchState } from "../lib/stock-watch";
import { HiddenCompanions } from "./HiddenCompanions";
import { PausedCars } from "./PausedCars";
import { SyncControlBar, type SyncPanelId, type SyncTarget } from "./SyncControlBar";

export type { SyncTarget };

const CHECKIN_TEXTS: CheckinKey[] = ["NIO_GROUP_BOX_LINKS", "NIO_ACTIVITY_IDS", "NIO_MYSTERY_BOX_BLACKBOX"];
/** 名称和一行说明 */
type Switch = [CheckinKey, string, string?];
const DAILY_SWITCHES: Switch[] = [
  ["NIO_CHECKIN_AUTO", t`每天自动签到`, t`蔚来 App 积分签到，并领取日签卡`],
  ["NIO_CHECKIN_RANDOM", t`随机时间签到`, t`每天 09:00–22:00 之间随机选一个时间`],
  ["NIO_RADIO_CHECKIN_AUTO", t`NIO Radio 收听签到`, t`没有积分，只累计连续天数`],
  ["NIO_WELFARE_AUTO_COMPENSATE", t`自动补签昨天`, t`蔚来允许补签时才用，会消耗补签卡`],
];
const REWARD_SWITCHES: Switch[] = [
  ["NIO_WELFARE_AUTO_CLAIM", t`自动领取福利奖励`, t`签到和福利任务里可领取的奖励`],
  ["NIO_WELFARE_AUTO_CLAIM_CENTER", t`自动领取任务中心和社群奖励`, t`只领已经达成、还没领的`],
  ["NIO_WELFARE_AUTO_BROWSE", t`自动完成浏览和分享任务`, t`文章、视频、海报和活动页，只上报，不会真的分享；奖励由上面两个开关领取`],
  ["NIO_WELFARE_AUTO_DAILY", t`自动逛惊喜商城打卡`, t`同时领取日签卡、确认奖励弹窗`],
];
const BOX_SWITCHES: Switch[] = [
  ["NIO_MYSTERY_BOX_AUTO_OPEN", t`自动打开盲盒`, t`福利奖励里的盲盒，设备指纹自动生成`],
  ["NIO_LANDING_BOX_AUTO_OPEN", t`自动打开活动页盲盒`],
  ["NIO_GROUP_BOX_AUTO_RECEIVE", t`自动领取群聊盲盒`, t`按填写的链接领取，再由「自动打开盲盒」打开`],
  ["NIO_ACTIVITY_AUTO_CHECKIN", t`自动活动签到`, t`只签已经报名的活动，每天每场一次`],
];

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
  onTriggerCheckin?: () => Promise<void>;
  stockWatch?: StockWatchState | null;
  onStockWatchPollSecChange?: (pollSec: number) => boolean | Promise<boolean>;
  onCheckStock?: () => Promise<boolean>;
  expired?: NioExpired;
  /** 打开「我的账号」重新登录 */
  onOpenAccount?: () => void;
  onSaveStockWatchAuth?: (auth: { cookie?: string; token?: string }) => boolean | Promise<boolean>;
  onQuickAuthDone?: () => void | Promise<void>;
  initialPanel?: SyncPanelId;
  onPanel?: (panel: SyncPanelId) => void;
  standalone?: boolean;
  brand?: Brand;
}

function metaLine(meta: FetchMeta | null | undefined): string {
  if (!meta) return t`暂无拉取记录`;
  if (meta.ok) return t`拉取成功 · ${fmtTime(meta.at)}`;
  const hint = errorKindHint(meta.errorKind);
  const base = t`拉取失败 · ${meta.error ?? t`未知错误`}`;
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
  onTriggerCheckin,
  stockWatch,
  onStockWatchPollSecChange,
  onCheckStock,
  expired = "",
  onOpenAccount,
  onSaveStockWatchAuth,
  onQuickAuthDone,
  initialPanel = null,
  onPanel,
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
  const [checkin] = useState(() => checkinSaver(saveVehicleEnv));
  const [checkinSaved, setCheckinSaved] = useState<CheckinKey | null>(null);
  const [checkinFailed, setCheckinFailed] = useState<{ key: CheckinKey; error: string } | null>(null);
  const [askCompensate, setAskCompensate] = useState(false);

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
      checkin.loaded(vehicle);
      setVehicleDraft(vehicle);
      setChangeDraft(change);
      syncPollConfig(vehicle, change.NIO_CHANGE_POLL_INTERVAL);
    } catch (err) {
      setConfigError(err instanceof Error ? err.message : t`无法加载配置`);
    } finally {
      setLoadingConfig(false);
    }
  };

  useEffect(() => {
    void loadConfig();
    if (!initialPanel && new URLSearchParams(window.location.search).get("setup") === "1") {
      setActivePanel("vehicle");
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    window.nioAccount?.status().then(setAccount).catch(() => setConfigError(t`无法读取登录状态`));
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
      if (signedIn) {
        await saveVehicleEnv({ ...normalizeVehiclePollEnv(vehicleDraft), NIO_PAUSED_CARS: vehicleDraft.NIO_PAUSED_CARS });
        // 边栏和首页标出暂停的车
        if (workspaceKey) parent.postMessage("refresh-state", location.origin);
        else window.dispatchEvent(new Event("nio-cars"));
      } else {
        await saveVehicleEnv(vehicleDraft);
      }
      setSaveMsgVehicle(activePanel === "checkin" ? t`签到接口已保存` : t`配置已保存，车辆拉取计划已更新`);
      await loadConfig();
    } catch (err) {
      setSaveMsgVehicle(err instanceof Error ? err.message : t`保存失败`);
    } finally {
      setSavingVehicle(false);
    }
  };

  /** 签到页改一项存一项 */
  const keepCheckin = async (key: CheckinKey, value: string) => {
    setCheckinSaved(null);
    setCheckinFailed(null);
    setVehicleDraft(prev => prev && { ...prev, [key]: value });
    const kept = await checkin.keep(key, value);
    if (!kept) return;
    setEnvConfig(prev => prev && { ...prev, vehicle: { ...prev.vehicle, [key]: kept.value } });
    if (kept.error === undefined) return setCheckinSaved(key);
    setCheckinFailed({ key, error: kept.error });
    // 开关变回原来的样子；填的内容留着，改好可以再存
    if (!CHECKIN_TEXTS.includes(key)) setVehicleDraft(prev => prev && { ...prev, [key]: kept.value });
  };

  const handleSaveChange = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!changeDraft) return;
    setSavingChange(true);
    setSaveMsgChange(null);
    try {
      await saveChangeEnv(changeDraft);
      setSaveMsgChange(t`配置已保存，换电拉取计划已更新`);
      await loadConfig();
    } catch (err) {
      setSaveMsgChange(err instanceof Error ? err.message : t`保存失败`);
    } finally {
      setSavingChange(false);
    }
  };

  const signedIn = Boolean(account?.loggedIn || account?.accounts?.length || workspaceKey);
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
      className="btn primary"
      disabled={checkinTesting || savingVehicle || !onTriggerCheckin}
      onClick={() => {
        if (!onTriggerCheckin) return;
        setCheckinTestMsg(null);
        setCheckinTesting(true);
        void onTriggerCheckin()
          .then(() => setCheckinTestMsg(t`今日签到已确认`))
          .catch((err) =>
            setCheckinTestMsg(err instanceof Error ? err.message : t`签到未确认`),
          )
          .finally(() => setCheckinTesting(false));
      }}
    >
      {checkinTesting ? t`签到中…` : t`立即签到`}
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

  const checkinResult = (key: CheckinKey) => checkinFailed?.key === key
    ? <p role="alert" className="nas-error">{t`没有保存：${checkinFailed.error}`}</p>
    : checkinSaved === key && <p role="status" className="save-hint">{t`已保存`}</p>;
  const checkinSwitch = ([key, label, note]: Switch) => {
    const compensate = key === "NIO_WELFARE_AUTO_COMPENSATE";
    return <Fragment key={key}>
      <label className="row checkin-switch">
        <input type="checkbox" role="switch" checked={vehicleDraft?.[key] === "1"}
          disabled={loadingConfig || (key === "NIO_CHECKIN_RANDOM" && vehicleDraft?.NIO_CHECKIN_AUTO !== "1")}
          onChange={e => {
            if (compensate) setAskCompensate(e.target.checked);
            if (!compensate || !e.target.checked) void keepCheckin(key, e.target.checked ? "1" : "0");
          }} />
        <span>{label}{note && <small>{note}</small>}</span>
      </label>
      {/* 保存后马上会检查，点错就用掉一张补签卡。Mac 应用不显示 confirm() 弹窗，所以在页面里问 */}
      {compensate && askCompensate && <div className="row checkin-more">
        <span>{t`打开后，昨天漏签的话会马上用一张补签卡。`}</span>
        <button type="button" className="btn primary" onClick={() => { setAskCompensate(false); void keepCheckin(key, "1"); }}>{t`打开`}</button>
        <button type="button" className="btn ghost" onClick={() => setAskCompensate(false)}>{t`取消`}</button>
      </div>}
      {checkinResult(key)}
      {vehicleDraft?.[key] === "1" && checkinMore(key)}
    </Fragment>;
  };
  const checkinText = (key: CheckinKey) => ({
    value: vehicleDraft?.[key] ?? "",
    disabled: loadingConfig,
    onChange: (e: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) => {
      setCheckinSaved(null);
      handleVehiclePollChange(key, e.target.value);
    },
    onBlur: (e: React.FocusEvent<HTMLInputElement | HTMLTextAreaElement>) => {
      if (e.target.value !== (envConfig?.vehicle[key] ?? "")) void keepCheckin(key, e.target.value);
    },
    // 按回车也保存；群盲盒链接是多行的，回车仍然换行
    onKeyDown: (e: React.KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) => {
      if (e.key === "Enter" && e.currentTarget instanceof HTMLInputElement) e.currentTarget.blur();
    },
  });

  // 后来在手机上签了，或福利检查时看到已签到，这次失败就不用管了
  const checkinUnread = checkinMeta?.ok === false && !checkinData?.checked_in;
  const calendar = checkinHistory?.length ? <CheckinCalendar history={checkinHistory} /> : null;
  /** 开关打开后才用得上的内容 */
  const checkinMore = (key: CheckinKey) => {
    if (key === "NIO_GROUP_BOX_AUTO_RECEIVE") return <div className="checkin-more">
      {!envConfig?.vehicle.NIO_GROUP_BOX_LINKS?.trim() && <p className="checkin-need">{t`还没有填链接，现在什么都不会领。`}</p>}
      {vehicleDraft?.NIO_MYSTERY_BOX_AUTO_OPEN !== "1" && <p className="checkin-need">{t`「自动打开盲盒」没有开，领到的盲盒不会打开。`}</p>}
      <label>{say`群盲盒链接（逗号或换行分隔，可粘贴群聊里复制的盲盒链接）${<textarea rows={3} placeholder="https://app.nio.com/app/community_app_h5/module_10018/lottery_draw/group_chat/receive_detail?group_id=…&mystery_box_instance_id=…&drawing_task_id=…"
          {...checkinText("NIO_GROUP_BOX_LINKS")} />}`}</label>
      {checkinResult("NIO_GROUP_BOX_LINKS")}
    </div>;
    if (key === "NIO_ACTIVITY_AUTO_CHECKIN") return <div className="checkin-more">
      <label>{say`活动集合 id（逗号分隔，不填就自动查找线上活动）${<input type="text" placeholder="138828306735201" {...checkinText("NIO_ACTIVITY_IDS")} />}`}</label>
      {checkinResult("NIO_ACTIVITY_IDS")}
    </div>;
    if (key === "NIO_MYSTERY_BOX_AUTO_OPEN") return <div className="checkin-more">
      <label className="change-poll-select">{say`盲盒渠道${<select value={vehicleDraft?.NIO_MYSTERY_BOX_CHANNEL === "iOS" ? "iOS" : "Android"}
          disabled={loadingConfig}
          onChange={e => void keepCheckin("NIO_MYSTERY_BOX_CHANNEL", e.target.value)}>
          <option value="Android">Android</option>
          <option value="iOS">iOS</option>
        </select>}`}</label>
      {checkinResult("NIO_MYSTERY_BOX_CHANNEL")}
      {workspaceKey && <>
        <label>{say`盲盒 Black-Box（可选，会过期；不填自动生成）${<input type="text" autoComplete="off" spellCheck={false} {...checkinText("NIO_MYSTERY_BOX_BLACKBOX")} />}`}</label>
        {checkinResult("NIO_MYSTERY_BOX_BLACKBOX")}
      </>}
    </div>;
    return null;
  };

  return (
    <section className="panel api-panel sync-hub-panel">
      <SyncControlBar
        standalone={standalone}
        activePanel={activePanel}
        onPanelChange={panel => { setActivePanel(panel); onPanel?.(panel); }}
        vehicleStatus={vehicleStatus}
        changeStatus={changeStatus}
        checkinStatus={checkinStatus}
        vehicleMeta={vehicleMeta}
        changeMeta={changeMeta}
        checkinMeta={checkinMeta}
        stockWatch={stockWatch}
        onStockWatchPollSecChange={onStockWatchPollSecChange}
        onCheckStock={onCheckStock}
        onSaveStockWatchAuth={onSaveStockWatchAuth}
        trayInitialDisplay={envConfig?.general.NIO_TRAY_DISPLAY || "soc,range"}
        brand={account?.brand ?? brand}
        onQuickAuthDone={async () => {
          await loadConfig();
          await onQuickAuthDone?.();
        }}
      />

      {account && signedIn && activePanel === "quick" && (
        <p className="muted">{t`正在使用蔚来账号登录。手动填写的 Token 只在没有账号登录时使用。`}</p>
      )}
      {configError && account?.loggedIn !== false && (
        <div className="alert alert-danger">
          {configError}
        </div>
      )}

      {activePanel === "vehicle" && (
        <div className="sync-hub-panel-body">
          {signedIn && <h3 className="sync-heading">{t`车况同步`}</h3>}
          <p className="muted sync-block-meta">{metaLine(vehicleMeta)}</p>
          {!signedIn && <p className="muted sync-block-meta">{t`页面读取${lastSyncVehicle ? ` · ${fmtTime(lastSyncVehicle)}` : " · —"}`}</p>}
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
                    ? t`也可以只改下面的 URL 和 Token。Widget 请求按 GET 发送。sign 过期后重新粘贴整段抓包。`
                    : t`也可以只改下面的 URL 和 Token。sign 过期后重新粘贴整段抓包。`}
                </p>
                {vehicleUrl && !vehicleUrlHidden && (
                  <p className="muted api-hint">{t`${vehicleUsesWidget ? t`已解析` : t`已解析 field`}：${captureFields}`}</p>
                )}
                {vehicleUrlHidden && (
                  <p className="muted api-hint">{t`已保存的地址与 Token 已脱敏显示；如需修改请在下方重新粘贴抓包。`}</p>
                )}
                {missingCaptureFields.length > 0 && (
                  <div className="alert alert-danger">{t`抓包 URL 缺少关键 field：${missingCaptureFields.join(t`、`)}。请重新复制完整 status 请求，否则对应卡片可能无数据。`}</div>
                )}
              </>}
              <label className="row checkin-switch">{say`${<input type="checkbox" role="switch" checked={vehicleDraft.NIO_DRIVE_TRACKING !== "0"}
                  disabled={loadingConfig || savingVehicle}
                  onChange={e => {
                    setSaveMsgVehicle(null);
                    handleVehiclePollChange("NIO_DRIVE_TRACKING", e.target.checked ? "1" : "0");
                  }} />}记录所有车辆的行程（行驶中每 1 分钟、其他时间每 5 分钟读取一次）`}</label>
              <PausedCars value={vehicleDraft.NIO_PAUSED_CARS} disabled={loadingConfig || savingVehicle} onChange={value => {
                setSaveMsgVehicle(null);
                setVehicleDraft({ ...vehicleDraft, NIO_PAUSED_CARS: value });
              }} />
              <HiddenCompanions />
              <details open={signedIn} className="vehicle-poll-details">
                <summary>{t`刷新间隔（秒）`}</summary>
                <EnvConfigForm
                  fields={VEHICLE_POLL_FIELDS}
                  values={vehicleDraft as unknown as Record<string, string>}
                  onChange={handleVehiclePollChange}
                  disabled={loadingConfig || savingVehicle}
                />
              </details>
              <p className="muted api-hint">{t`驻车、充电和换电时按昼夜间隔同步。系统更新期间每 2 分钟同步一次。 开启「记录所有车辆的行程」后，比上述更长的间隔会被缩短。关闭后只读取当前选中的车，可减少对蔚来接口的请求，但短途行程可能漏记。`}</p>
              <div className="row">
                <button type="submit" className="btn primary" disabled={savingVehicle}>
                  {savingVehicle ? t`保存中…` : t`保存车辆配置`}
                </button>
                <button type="button" className="btn ghost" onClick={() => void loadConfig()}>{t`重新加载`}</button>
              </div>
              {saveMsgVehicle && <p className="save-hint">{saveMsgVehicle}</p>}
            </form>
          )}
        </div>
      )}

      {activePanel === "change" && (
        <div className="sync-hub-panel-body">
          {signedIn && <h3 className="sync-heading">{t`服务订单同步`}</h3>}
          <p className="muted sync-block-meta">{metaLine(changeMeta)}</p>
          {!signedIn && <p className="muted sync-block-meta">{t`页面读取${lastSyncChange ? ` · ${fmtTime(lastSyncChange)}` : " · —"}`}</p>}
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
                    ? t`当前按填写的 URL 原样 POST，只拉一页。粘贴 App「换电订单」列表的 serviceOrder/getTabOrder 抓包可改为翻到底。`
                    : t`按 App「换电订单」列表接口每页 10 条一直翻到最后一页，正文为 {}。只需要 Token 有效。`}
                </p>
              </>}
              <label className="change-poll-select">
                <span>{t`自动刷新`}</span>
                <select
                  value={changeDraft.NIO_CHANGE_POLL_INTERVAL || String(DEFAULT_CHANGE_POLL_SEC)}
                  disabled={loadingConfig || savingChange}
                  onChange={(e) => {
                    const next = { ...changeDraft, NIO_CHANGE_POLL_INTERVAL: e.target.value };
                    setChangeDraft(next);
                    if (vehicleDraft) syncPollConfig(vehicleDraft, e.target.value);
                    void saveChangeEnv(next)
                      .then(() => setSaveMsgChange(t`自动刷新间隔已保存`))
                      .catch((err) =>
                        setSaveMsgChange(err instanceof Error ? err.message : t`保存失败`),
                      );
                  }}
                >
                  {!CHANGE_POLL_OPTIONS.some((o) => String(o.sec) === changeDraft.NIO_CHANGE_POLL_INTERVAL) &&
                    changeDraft.NIO_CHANGE_POLL_INTERVAL && (
                      <option value={changeDraft.NIO_CHANGE_POLL_INTERVAL}>{t`自定义 ${changeDraft.NIO_CHANGE_POLL_INTERVAL} 秒`}</option>
                    )}
                  {CHANGE_POLL_OPTIONS.map((o) => (
                    <option key={o.sec} value={String(o.sec)}>
                      {o.label}
                    </option>
                  ))}
                </select>
                <span className="muted">{t`可在服务订单页手动刷新`}</span>
              </label>
              <div className="row">
                <button type="submit" className="btn primary" disabled={savingChange}>
                  {savingChange ? t`保存中…` : t`保存换电配置`}
                </button>
                <button type="button" className="btn ghost" onClick={() => void loadConfig()}>{t`重新加载`}</button>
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
              <h2 className="sync-heading">{checkinData ? (checkinData.checked_in ? t`今日已签到` : t`今日未签到`) : t`等待查询签到状态`}</h2>
              {!checkinUnread && <p className="muted sync-block-meta">{checkinMeta || !lastSyncCheckin ? metaLine(checkinMeta) : t`上次读取 ${fmtTime(lastSyncCheckin)}`}</p>}
            </div>
            {checkinData && <span>{say`连续 ${<strong>{checkinData.continuous_days}</strong>} 天`}</span>}
            {may("operate") && !checkinData?.checked_in && !expired && checkinNow}
          </div>
          {checkinTestMsg && !(checkinUnread && checkinTestMsg === checkinMeta?.error) && <p role="status" className={checkinTestMsg === t`今日签到已确认` ? "save-hint" : "nas-error"}>{checkinTestMsg}</p>}
          {expired === "other" ? <p className="problem checkin-failed" role="alert">
            <span>{t`蔚来登录已失效，重新登录后才会继续签到。`}</span>
            {onOpenAccount && <button type="button" className="btn" onClick={onOpenAccount}>{t`重新登录`}</button>}
          </p> : !expired && checkinUnread && <p className="problem checkin-failed" role="alert">
            <span>{t`${fmtTime(checkinMeta.at)} 没有读到签到状态：${checkinMeta.error ?? t`未知错误`}`}{checkinData && <small>{t`当前显示最近一次确认的签到记录。`}</small>}</span>
          </p>}
          {vehicleDraft ? (
            <form className="api-form env-config-form checkin-columns" onSubmit={signedIn ? e => e.preventDefault() : handleSaveVehicle}>
              <div>
              {calendar}
              <fieldset className="checkin-group">
                <legend>{t`签到`}</legend>
                {DAILY_SWITCHES.map(checkinSwitch)}
                <p className="muted api-hint">
                  {workspaceKey ? t`按北京时间执行。` : t`按本机时间执行。`}
                  {vehicleDraft.NIO_CHECKIN_RANDOM === "1" && vehicleDraft.NIO_CHECKIN_AUTO === "1"
                    ? t`每天在 09:00–22:00 之间取一个随机时刻，当天内重启不变；过了该时刻仍未签到会立即补签。`
                    : t`默认每天 09:00；9 点后启动会补签，关闭自动签到后只查询状态。`}
                </p>
              </fieldset>
              </div>
              <div>
              <fieldset className="checkin-group">
                <legend>{t`领奖与任务`}</legend>
                {REWARD_SWITCHES.map(checkinSwitch)}
              </fieldset>
              <fieldset className="checkin-group">
                <legend>{t`盲盒与活动`}</legend>
                {BOX_SWITCHES.map(checkinSwitch)}
              </fieldset>
              </div>
              <p className="muted api-hint">{t`改动会自动保存。`}{t`签到成功、连续失败和登录失效可以推送到手机，在「设置 → 同步与设置 → 提醒」里填写推送地址。`}</p>
              {!signedIn && <details>
                <summary className="muted">{t`手动配置签到接口`}</summary>
                <EnvConfigForm
                  fields={CHECKIN_API_FIELDS}
                  values={vehicleDraft}
                  onChange={(key, value) => setVehicleDraft({ ...vehicleDraft, [key]: value })}
                  disabled={loadingConfig || savingVehicle}
                />
                <div className="row">
                  <button type="submit" className="btn primary" disabled={savingVehicle || loadingConfig}>
                    {savingVehicle ? t`保存中…` : t`保存签到接口`}
                  </button>
                  <button type="button" className="btn ghost" onClick={() => void loadConfig()}>{t`重新加载`}</button>
                </div>
                {saveMsgVehicle && <p role="status" className="save-hint">{saveMsgVehicle}</p>}
              </details>}
            </form>
          ) : calendar}
        </div>
      )}
    </section>
  );
}
