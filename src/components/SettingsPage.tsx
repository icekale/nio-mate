import { t } from "../../apps/web/i18n.js";
import { may } from "../../apps/web/access.js";
import type { Brand } from "../../apps/web/nav.js";
import { useCallback, useEffect, useRef, useState } from "react";
import { fetchEnvConfig, type EnvConfigResponse } from "../lib/env-config";
import type { FetchLogSnapshot } from "../lib/fetch-log";
import { fetchSettingsOwner, partLabels, readBriefs, settingsParts, type Brief, type SettingsOwner, type SettingsPart } from "../lib/settings-page";
import type { FetchMeta } from "../lib/storage";
import { AdvancedPanel } from "./AdvancedPanel";
import { ALERT_KINDS, AlertSettingsPanel } from "./AlertSettingsPanel";
import { BackupPanel } from "./BackupPanel";
import { HomeAssistantPanel } from "./HomeAssistantPanel";
import { LookPanel } from "./LookPanel";
import { RadioSettings } from "./RadioSettings";
import { ReaderPanel } from "./ReaderPanel";
import { ReadingPanel } from "./ReadingPanel";
import { SyncRuntimeLogPanel } from "./SyncRuntimeLogPanel";
import { SyncStatus } from "./SyncStatus";
import { TrayDisplaySettings } from "./TrayDisplaySettings";

/** 一项改动保存好了，或没有保存的原因 */
export type Tell = (problem?: string) => void;

interface Props {
  /** 打开着哪一项；没有选时，宽屏显示第一项，手机先列出每一项 */
  part: SettingsPart | null;
  onPart: (part: SettingsPart | null) => void;
  brand: Brand;
  vehicleMeta: FetchMeta | null;
  orderMeta: FetchMeta | null;
  log: FetchLogSnapshot | null;
  /** 网页版才有：Mac 应用的刷新在工具栏上 */
  onSync?: () => void;
  syncing?: boolean;
  /** 导入或手动填写以后，车况和订单要重新读 */
  onImported?: () => void | Promise<void>;
  onSaved?: () => void;
}

const narrow = () => matchMedia("(max-width: 780px)").matches;

export function SettingsPage({ part, onPart, brand, vehicleMeta, orderMeta, log, onSync, syncing = false, onImported, onSaved }: Props) {
  const mac = Boolean(window.nioAccount);
  const [owner, setOwner] = useState<SettingsOwner | null>(null);
  const [env, setEnv] = useState<EnvConfigResponse | null>(null);
  const [problem, setProblem] = useState("");
  const [briefs, setBriefs] = useState<Partial<Record<SettingsPart, Brief>>>({});
  const [note, setNote] = useState<{ problem?: string } | null>(null);
  const timer = useRef(0);

  useEffect(() => {
    // 开关和间隔对所有人生效，只有管理员能看和改
    if (!may("admin") || !owner?.signedIn) return;
    let current = true;
    // 换一项时重读，上一项刚改的也在里面
    setEnv(null);
    fetchEnvConfig().then(next => { if (current) { setEnv(next); setProblem(""); } },
      err => { if (current) setProblem(err instanceof Error ? err.message : t`无法加载配置`); });
    return () => { current = false; };
  }, [part, owner?.signedIn]);
  useEffect(() => {
    if (!may("admin")) return;
    let current = true;
    // 读不到是谁时按主人显示，没有权限的由服务器拒绝
    fetchSettingsOwner().catch(() => ({ family: false, signedIn: true, stopped: false, cars: 0 })).then(next => { if (current) setOwner(next); });
    return () => { current = false; };
  }, [vehicleMeta]);
  useEffect(() => {
    if (part || !owner || !env || !narrow()) return;
    let current = true;
    void readBriefs(owner, env, log, ALERT_KINDS).then(next => { if (current) setBriefs(next); });
    return () => { current = false; };
  }, [part, owner, env, log]);

  const tell: Tell = useCallback(next => {
    clearTimeout(timer.current);
    setNote({ problem: next });
    // 没有保存的原因一直写着
    if (!next) timer.current = window.setTimeout(() => setNote(null), 2500);
    onSaved?.();
  }, [onSaved]);
  useEffect(() => () => clearTimeout(timer.current), []);
  useEffect(() => setNote(null), [part]);

  if (!may("admin")) return <section className="panel settings-page visitor"><div className="settings-body"><LookPanel /></div></section>;

  const family = owner?.family ?? false;
  const groups = settingsParts({ mac, family });
  const shown = part && groups.flat().includes(part) ? part : "reading";
  const label = partLabels[shown];
  const needsEnv = ["reading", "alerts", "tray", "more"].includes(shown);
  return <div className={"settings" + (part ? " chosen" : "")}>
    <SyncStatus vehicle={vehicleMeta} orders={orderMeta} log={log} stopped={owner?.stopped ?? false} onSync={onSync} syncing={syncing} />
    <section className="panel settings-page">
      <nav className="settings-menu" aria-label={t`设置`}>
        {groups.map(group => <div key={group[0]}>{group.map(id => <button key={id} type="button" aria-current={id === shown ? "page" : undefined} onClick={() => onPart(id)}>
          <span>{partLabels[id]}</span>
          {briefs[id]?.text && <small className={briefs[id].bad ? "bad" : undefined}>{briefs[id].text}</small>}
        </button>)}</div>)}
      </nav>
      <div className="settings-body" key={shown}>
        <button type="button" className="settings-back" onClick={() => onPart(null)}>{t`同步与设置`}</button>
        <header>
          <h2>{label}</h2>
          <span className={note?.problem ? "nas-error" : "save-hint"} role={note?.problem ? "alert" : "status"}>{note && (note.problem ? t`没有保存：${note.problem}` : t`已保存`)}</span>
        </header>
        {needsEnv && problem && <p className="problem" role="alert">{problem}</p>}
        {owner && !owner.signedIn && needsEnv ? <p className="muted">{t`登录车企账号后才能设置。`}</p>
          : !owner || (needsEnv && !env) ? !problem && <p className="muted" role="status">{t`正在读取…`}</p>
          : shown === "reading" ? <ReadingPanel env={env!} tell={tell} />
          : shown === "alerts" ? <AlertSettingsPanel saved={env!.alerts} tell={tell} />
          : shown === "backup" ? <BackupPanel family={family} />
          : shown === "look" ? <LookPanel cards />
          : shown === "home" ? <HomeAssistantPanel family={family} />
          : shown === "ai" ? <ReaderPanel />
          : shown === "log" ? <SyncRuntimeLogPanel />
          : shown === "more" ? <AdvancedPanel env={env!} tell={tell} onImported={onImported} />
          : <><TrayDisplaySettings initialDisplay={env!.general.NIO_TRAY_DISPLAY || "soc,range"} tell={tell} />{brand === "nio" && <RadioSettings />}</>}
      </div>
    </section>
  </div>;
}
