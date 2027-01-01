import { chooseLanguage, languages, readLanguage, t, type LanguageChoice } from "../../apps/web/i18n.js";
import { may } from "../../apps/web/access.js";
import type { Brand } from "../../apps/web/nav.js";
import { chooseSkin, readChoice, skins } from "../../apps/web/skin.js";
import { fetchAccess, workspaceKey } from "../lib/local-api";
import { useEffect, useRef, useState } from "react";
import type { ApiConfigStatus } from "../lib/api-status";
import type { FetchMeta } from "../lib/storage";
import { ApiStatusBadge } from "./ApiStatusBadge";
import { CardLayoutSettings } from "./CardLayoutSettings";
import { AlertSettingsPanel } from "./AlertSettingsPanel";
import { AutoBackupPanel } from "./AutoBackupPanel";
import { MapApiSettingsPanel } from "./MapApiSettingsPanel";
import { MqttSettingsPanel } from "./MqttSettingsPanel";
import { QuickAuthPanel } from "./QuickAuthPanel";
import { RadioSettings } from "./RadioSettings";
import { HomeAssistantPanel } from "./HomeAssistantPanel";
import { ReaderPanel } from "./ReaderPanel";
import { StorageFilesPanel, useStorageFiles } from "./StorageFilesPanel";
import { StockWatchLoginPanel } from "./StockWatchLoginPanel";
import { SyncRuntimeLogPanel } from "./SyncRuntimeLogPanel";
import type { StockWatchState } from "../lib/stock-watch";
import { TrayDisplaySettings, trayDisplayMeta } from "./TrayDisplaySettings";
import { applyUiLook, readUiLook, type UiLook } from "../lib/ui-look";
import {
  PHOTO_ANGLES,
  deleteVehiclePhoto,
  photoUrl,
  uploadVehiclePhoto,
  useVehiclePhotos,
  type PhotoAngle,
} from "../lib/vehicle-photos";

export type SyncPanelId =
  | "files"
  | "backup"
  | "reader"
  | "home"
  | "tray"
  | "cards"
  | "look"
  | "vehicle"
  | "change"
  | "checkin"
  | "stock"
  | "log"
  | "map"
  | "mqtt"
  | "alerts"
  | "quick"
  | null;

export type SyncTarget = "vehicle" | "change" | "all";

interface SyncControlBarProps {
  standalone?: boolean;
  activePanel: SyncPanelId;
  onPanelChange: (id: SyncPanelId) => void;
  vehicleStatus: ApiConfigStatus;
  changeStatus: ApiConfigStatus;
  checkinStatus: ApiConfigStatus;
  vehicleMeta: FetchMeta | null;
  changeMeta: FetchMeta | null;
  checkinMeta?: FetchMeta | null;
  stockWatch?: StockWatchState | null;
  onStockWatchPollSecChange?: (pollSec: number) => boolean | Promise<boolean>;
  onCheckStock?: () => Promise<boolean>;
  onSaveStockWatchAuth?: (auth: { cookie?: string; token?: string }) => boolean | Promise<boolean>;
  trayInitialDisplay: string;
  onTraySaved?: () => void;
  onQuickAuthDone?: () => void | Promise<void>;
  brand?: Brand;
}

export function SyncControlBar({
  standalone,
  activePanel,
  onPanelChange,
  vehicleStatus,
  changeStatus,
  checkinStatus,
  vehicleMeta,
  changeMeta,
  checkinMeta,
  stockWatch,
  onStockWatchPollSecChange,
  onCheckStock,
  onSaveStockWatchAuth,
  trayInitialDisplay,
  onTraySaved,
  onQuickAuthDone,
  brand = "nio",
}: SyncControlBarProps) {
  const files = useStorageFiles(activePanel === "files");
  // 备份里有全部账号的登录，AI 查询和 Home Assistant 的密钥一直有效，家庭成员里的管理员也不能用
  const [family, setFamily] = useState(false);
  useEffect(() => {
    if (!standalone && may("admin")) void fetchAccess().then(access => setFamily(Boolean(access?.name)));
  }, [standalone]);

  const bar = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const node = bar.current;
    if (node && node.scrollWidth > node.clientWidth) {
      node.querySelector(".active")?.scrollIntoView({ block: "nearest", inline: "center" });
    }
  }, [activePanel]);
  const toggle = (id: SyncPanelId) => onPanelChange(activePanel === id && !window.nioAccount && !workspaceKey ? null : id);

  const filesMeta = files.loading
    ? t`读取中…`
    : files.snapshot
      ? t`${files.existsCount}/${files.totalCount} 个文件`
      : t`本地配置与数据`;

  return (
    <div className={`sync-hub${activePanel ? " sync-hub-open" : ""}`}>
      {!standalone && may("admin") && <div ref={bar} className="sync-hub-bar">
        <h2 className="sync-hub-title">{t`数据同步`}</h2>
        <span className="sync-hub-divider" aria-hidden="true" />

        <div className="sync-hub-group" aria-label={t`工具`}>
          <button
            type="button"
            className={`sync-hub-chip sync-hub-action${activePanel === "log" ? " active" : ""}`}
            onClick={() => toggle("log")}
          >{t`运行日志`}</button>
          <button
            type="button"
            className={`sync-hub-chip sync-hub-action${activePanel === "map" ? " active" : ""}`}
            onClick={() => toggle("map")}
          >{t`地图 API`}</button>
          <button
            type="button"
            className={`sync-hub-chip sync-hub-action${activePanel === "mqtt" ? " active" : ""}`}
            onClick={() => toggle("mqtt")}
          >
            MQTT
          </button>
        </div>

        <span className="sync-hub-divider" aria-hidden="true" />

        <div className="sync-hub-group" role="tablist" aria-label={t`本地设置`}>
          <button
            type="button"
            role="tab"
            aria-selected={activePanel === "alerts"}
            className={`sync-hub-chip${activePanel === "alerts" ? " active" : ""}`}
            onClick={() => toggle("alerts")}
          >{t`提醒`}</button>
          <button
            type="button"
            role="tab"
            aria-selected={activePanel === "files"}
            title={filesMeta}
            className={`sync-hub-chip${activePanel === "files" ? " active" : ""}`}
            onClick={() => toggle("files")}
          >{t`本地文件`}</button>
          {!family && <button
            type="button"
            role="tab"
            aria-selected={activePanel === "backup"}
            className={`sync-hub-chip${activePanel === "backup" ? " active" : ""}`}
            onClick={() => toggle("backup")}
          >{t`自动备份`}</button>}
          {!family && <button
            type="button"
            role="tab"
            aria-selected={activePanel === "reader"}
            className={`sync-hub-chip${activePanel === "reader" ? " active" : ""}`}
            onClick={() => toggle("reader")}
          >{t`AI 查询`}</button>}
          {!family && <button
            type="button"
            role="tab"
            aria-selected={activePanel === "home"}
            className={`sync-hub-chip${activePanel === "home" ? " active" : ""}`}
            onClick={() => toggle("home")}
          >Home Assistant</button>}
          {window.nioAccount && (
            <button
              type="button"
              role="tab"
              aria-selected={activePanel === "tray"}
              title={trayDisplayMeta(trayInitialDisplay)}
              className={`sync-hub-chip${activePanel === "tray" ? " active" : ""}`}
              onClick={() => toggle("tray")}
            >{t`菜单栏显示`}</button>
          )}
          <button
            type="button"
            role="tab"
            aria-selected={activePanel === "cards"}
            className={`sync-hub-chip${activePanel === "cards" ? " active" : ""}`}
            onClick={() => toggle("cards")}
          >{t`卡片管理`}</button>
          <button
            type="button"
            role="tab"
            aria-selected={activePanel === "look"}
            className={`sync-hub-chip${activePanel === "look" ? " active" : ""}`}
            onClick={() => toggle("look")}
          >{t`外观与照片`}</button>
        </div>

        <span className="sync-hub-divider" aria-hidden="true" />

        <div className="sync-hub-group" role="tablist" aria-label={t`API 配置`}>
          <button
            type="button"
            role="tab"
            aria-selected={activePanel === "quick"}
            className={`sync-hub-chip sync-hub-action${activePanel === "quick" ? " active" : ""}`}
            onClick={() => toggle("quick")}
          >{t`导入与授权`}</button>
          <button
            type="button"
            role="tab"
            aria-selected={activePanel === "vehicle"}
            className={`sync-hub-chip sync-hub-chip-status${activePanel === "vehicle" ? " active" : ""}`}
            onClick={() => toggle("vehicle")}
          >
            <span>{t`车辆 API`}</span>
            <ApiStatusBadge status={vehicleStatus} meta={vehicleMeta} />
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={activePanel === "change"}
            className={`sync-hub-chip sync-hub-chip-status${activePanel === "change" ? " active" : ""}`}
            onClick={() => toggle("change")}
          >
            <span>{t`换电 API`}</span>
            <ApiStatusBadge status={changeStatus} meta={changeMeta} />
          </button>
          {/* 登录后的签到和库存提醒在「福利」里 */}
          {brand === "nio" && !window.nioAccount && !workspaceKey && <><button
            type="button"
            role="tab"
            aria-selected={activePanel === "checkin"}
            className={`sync-hub-chip sync-hub-chip-status${activePanel === "checkin" ? " active" : ""}`}
            onClick={() => toggle("checkin")}
          >
            <span>{t`积分签到`}</span>
            <ApiStatusBadge status={checkinStatus} meta={checkinMeta} />
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={activePanel === "stock"}
            className={`sync-hub-chip${activePanel === "stock" ? " active" : ""}`}
            onClick={() => toggle("stock")}
          >{t`库存提醒`}</button></>}
        </div>
      </div>}

      {activePanel === "stock" && (
        <StockWatchLoginPanel
          stockWatch={stockWatch}
          onPollSecChange={onStockWatchPollSecChange}
          onSaveAuth={onSaveStockWatchAuth}
          onCheck={onCheckStock}
        />
      )}
      {activePanel === "quick" && <QuickAuthPanel onDone={onQuickAuthDone} />}
      {activePanel === "log" && <SyncRuntimeLogPanel />}
      {activePanel === "map" && <MapApiSettingsPanel />}
      {activePanel === "mqtt" && <MqttSettingsPanel />}
      {activePanel === "alerts" && <AlertSettingsPanel />}
      {activePanel === "backup" && <AutoBackupPanel />}
      {activePanel === "reader" && <ReaderPanel />}
      {activePanel === "home" && <HomeAssistantPanel onMqtt={() => onPanelChange("mqtt")} />}
      {activePanel === "files" && (
        <StorageFilesPanel
          embedded
          snapshot={files.snapshot}
          error={files.error}
          loading={files.loading}
          onReload={files.reload}
        />
      )}
      {activePanel === "tray" && (
        <TrayDisplaySettings
          key={trayInitialDisplay}
          embedded
          initialDisplay={trayInitialDisplay}
          onSaved={onTraySaved}
        />
      )}
      {activePanel === "tray" && window.nioAccount && brand === "nio" && <RadioSettings />}
      {activePanel === "cards" && <CardLayoutSettings embedded />}
      {activePanel === "look" && <LookSettings />}
    </div>
  );
}

function LookSettings() {
  const [look, setLook] = useState<UiLook>(() => readUiLook());
  const choose = (next: UiLook) => {
    setLook(next);
    applyUiLook(next);
  };
  const [skin, setSkin] = useState(readChoice);
  return (
    <div className="sync-hub-panel-body">
      <label className="language-choice">{t`语言`}
        <select value={readLanguage()} onChange={event => chooseLanguage(event.target.value as LanguageChoice)}>
          {languages.map(({ id, label }) => <option key={id} value={id}>{id === "auto" ? t`跟随系统` : label}</option>)}
        </select>
      </label>
      <p className="muted">{t`只改这台设备上的界面。提醒和推送用什么语言，在「提醒」里选。`}</p>
      <fieldset className="skin-options">
        <legend>{t`皮肤`}</legend>
        {skins.map(({ id, label }) => (
          <label key={id}>
            <input type="radio" name="skin" checked={skin === id} onChange={() => { setSkin(id); chooseSkin(id); }} />
            <span className={`skin-preview skin-${id}`} aria-hidden="true"><i /><i /><i /></span>
            {label}
          </label>
        ))}
      </fieldset>
      <p className="muted">{t`选择概览页「全部车况」的显示方式。经典列表直接列出全部卡片；紧凑视图支持分类筛选，点按卡片可展开。`}</p>
      <div className="look-options" role="radiogroup" aria-label={t`界面`}>
        {(
          [
            ["classic", t`经典列表`],
            ["new", t`概要`],
            ["adjust", t`紧凑视图`],
          ] as const
        ).map(([id, label]) => (
          <button
            key={id}
            type="button"
            role="radio"
            aria-checked={look === id}
            className={`look-option${look === id ? " active" : ""}`}
            onClick={() => choose(id)}
          >
            {label}
          </button>
        ))}
      </div>
      <VehiclePhotoSettings />
    </div>
  );
}

function VehiclePhotoSettings() {
  const photos = useVehiclePhotos();
  const [busy, setBusy] = useState<PhotoAngle | null>(null);
  const [error, setError] = useState<string | null>(null);

  const run = async (angle: PhotoAngle, job: () => Promise<unknown>) => {
    setBusy(angle);
    setError(null);
    try {
      await job();
    } catch (err) {
      setError(err instanceof Error ? err.message : t`保存失败`);
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="photo-settings needs-operate">
      <p className="photo-settings-title">{t`车辆照片`}</p>
      <p className="muted">{t`照片保存在当前车辆的数据目录，在车辆概览里代替蔚来的图片；有几个角度时可以左右拖动切换。`}</p>
      <div className="photo-slots">
        {PHOTO_ANGLES.map((angle) => {
          const version = photos?.[angle.id] ?? null;
          return (
            <div key={angle.id} className={`photo-slot${version ? " has" : ""}`}>
              <div className="photo-slot-thumb">
                {version ? <img src={photoUrl(angle.id, version)} alt={angle.label} /> : <span>{t`未选择`}</span>}
              </div>
              <span className="photo-slot-label">{angle.label}</span>
              <div className="photo-slot-actions">
                <label className="btn ghost">
                  {busy === angle.id ? "…" : version ? t`更换` : t`选择`}
                  <input
                    type="file"
                    accept="image/png,image/jpeg,image/webp"
                    hidden
                    disabled={busy !== null}
                    onChange={(event) => {
                      const file = event.currentTarget.files?.[0];
                      event.currentTarget.value = "";
                      if (file) void run(angle.id, () => uploadVehiclePhoto(angle.id, file));
                    }}
                  />
                </label>
                {version && (
                  <button
                    type="button"
                    className="btn ghost"
                    disabled={busy !== null}
                    onClick={() => void run(angle.id, () => deleteVehiclePhoto(angle.id))}
                  >{t`移除`}</button>
                )}
              </div>
            </div>
          );
        })}
      </div>
      {error && <p className="nas-error">{error}</p>}
    </div>
  );
}
