import { t } from "../../apps/web/i18n.js";
import { may } from "../../apps/web/access.js";
import { Fragment, useEffect, useState } from "react";
import type { CheckinData } from "../lib/checkin";
import type { CheckinHistoryEntry } from "../lib/checkin-history";
import { CHECKIN_API_FIELDS, fetchEnvConfig, saveVehicleEnv, type CheckinKey, type VehicleEnv } from "../lib/env-config";
import { workspaceKey, type NioExpired } from "../lib/local-api";
import type { AccountStatus } from "../lib/nio-account";
import { errorKindHint } from "../lib/nio-api-errors";
import { say } from "../lib/say";
import { settingSaver } from "../lib/setting-saver";
import type { FetchMeta } from "../lib/storage";
import { fmtTime } from "../lib/vehicle";
import { CheckinCalendar } from "./CheckinCalendar";
import { EnvConfigForm } from "./EnvConfigForm";

const CHECKIN_TEXTS: CheckinKey[] = ["NIO_GROUP_BOX_LINKS", "NIO_ACTIVITY_IDS", "NIO_MYSTERY_BOX_BLACKBOX"];
/** 名称和一行说明 */
type Switch = [CheckinKey, string, string?];
const DAILY_SWITCHES: Switch[] = [
  ["NIO_CHECKIN_AUTO", t`每天自动签到`, t`蔚来 App 积分签到，补领没送达的日签卡并标记为看过`],
  ["NIO_CHECKIN_RANDOM", t`随机时间签到`, t`每天 09:00–22:00 之间随机选一个时间`],
  ["NIO_RADIO_CHECKIN_AUTO", t`NIO Radio 收听签到`, t`没有积分，只累计连续天数`],
  ["NIO_WELFARE_AUTO_COMPENSATE", t`自动补签昨天`, t`蔚来允许补签时才用，会消耗补签卡`],
];
const REWARD_SWITCHES: Switch[] = [
  ["NIO_WELFARE_AUTO_CLAIM", t`自动领取福利奖励`, t`签到和福利任务里可领取的奖励`],
  ["NIO_WELFARE_AUTO_CLAIM_CENTER", t`自动领取任务中心和社群奖励`, t`只领已经达成、还没领的`],
  ["NIO_WELFARE_AUTO_BROWSE", t`自动完成浏览和分享任务`, t`文章、视频、海报和活动页，只上报，不会真的分享；奖励由上面两个开关领取`],
  ["NIO_WELFARE_AUTO_DAILY", t`自动逛惊喜商城打卡`, t`同时补领没送达的日签卡、确认奖励弹窗`],
];
const BOX_SWITCHES: Switch[] = [
  ["NIO_MYSTERY_BOX_AUTO_OPEN", t`自动打开盲盒`, t`福利奖励里的盲盒，设备指纹自动生成`],
  ["NIO_LANDING_BOX_AUTO_OPEN", t`自动打开活动页盲盒`],
  ["NIO_GROUP_BOX_AUTO_RECEIVE", t`自动领取群聊盲盒`, t`按填写的链接领取，再由「自动打开盲盒」打开`],
  ["NIO_ACTIVITY_AUTO_CHECKIN", t`自动活动签到`, t`只签已经报名的活动，每天每场一次`],
];

/** 上次读签到状态的结果 */
function lastRead(meta: FetchMeta | null): string {
  if (!meta) return t`暂无拉取记录`;
  if (meta.ok) return t`拉取成功 · ${fmtTime(meta.at)}`;
  return [t`拉取失败 · ${meta.error ?? t`未知错误`}`, errorKindHint(meta.errorKind)].filter(Boolean).join(" · ");
}

const reason = (err: unknown, otherwise: string) => err instanceof Error ? err.message : otherwise;

/** 马上签到，签完写明结果。`known` 是页面上已经写着的错误，不重复 */
function useCheckinNow(submit: () => Promise<void>, known: string) {
  const [state, setState] = useState<"busy" | "done" | { error: string }>();
  const press = async () => {
    setState("busy");
    setState(await submit().then(() => "done" as const, (err: unknown) => ({ error: reason(err, t`签到未确认`) })));
  };
  return {
    button: <button type="button" className="btn primary" disabled={state === "busy"} onClick={() => void press()}>{state === "busy" ? t`签到中…` : t`立即签到`}</button>,
    result: state === "done" ? <p role="status" className="save-hint">{t`今日签到已确认`}</p>
      : typeof state === "object" && !(known && state.error.endsWith(known)) && <p role="status" className="nas-error">{state.error}</p>,
  };
}

/** 没有登录账号时，自己填签到接口 */
function ByHand({ values, onChange, onReload }: { values: VehicleEnv; onChange: (values: VehicleEnv) => void; onReload: () => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const save = async () => {
    setBusy(true);
    try {
      await saveVehicleEnv(values);
      await onReload();
      setMessage(t`签到接口已保存`);
    } catch (err) {
      // 没有存上时不重读，填的还留着
      setMessage(reason(err, t`保存失败`));
    }
    setBusy(false);
  };
  return <details>
    <summary className="muted">{t`手动配置签到接口`}</summary>
    <EnvConfigForm fields={CHECKIN_API_FIELDS} values={values} disabled={busy} onChange={(key, value) => onChange({ ...values, [key]: value })} />
    <div className="row">
      <button type="button" className="btn primary" disabled={busy} onClick={() => void save()}>{busy ? t`保存中…` : t`保存签到接口`}</button>
      <button type="button" className="btn ghost" onClick={() => void onReload()}>{t`重新加载`}</button>
    </div>
    {message && <p role="status" className="save-hint">{message}</p>}
  </details>;
}

/** 积分签到：今天签了没有、签到日历，和自动签到、领奖、开盲盒的开关 */
export function CheckinPanel({ checkinMeta, checkinData, checkinHistory, onTriggerCheckin, expired, onOpenAccount }: {
  checkinMeta: FetchMeta | null;
  checkinData: CheckinData | null;
  checkinHistory: CheckinHistoryEntry[];
  onTriggerCheckin: () => Promise<void>;
  expired: NioExpired;
  /** 打开「我的账号」重新登录 */
  onOpenAccount?: () => void;
}) {
  const [account, setAccount] = useState<AccountStatus | null>(null);
  /** 服务器上存着的，和页面上正在改的 */
  const [saved, setSaved] = useState<VehicleEnv | null>(null);
  const [vehicleDraft, setVehicleDraft] = useState<VehicleEnv | null>(null);
  const [configError, setConfigError] = useState("");
  const [checkin] = useState(() => settingSaver<CheckinKey>(saveVehicleEnv));
  const [checkinSaved, setCheckinSaved] = useState<CheckinKey | null>(null);
  const [checkinFailed, setCheckinFailed] = useState<{ key: CheckinKey; error: string } | null>(null);
  const [askCompensate, setAskCompensate] = useState(false);
  // 后来在手机上签了，或福利检查时看到已签到，这次失败就不用管了
  const checkinUnread = checkinMeta?.ok === false && !checkinData?.checked_in;
  const now = useCheckinNow(onTriggerCheckin, checkinUnread ? checkinMeta.error ?? "" : "");

  const loadConfig = async () => {
    // 开关对所有人生效，只有管理员能看和改
    if (!may("admin")) return;
    try {
      const { vehicle } = await fetchEnvConfig();
      checkin.loaded(vehicle);
      setSaved(vehicle);
      setVehicleDraft(vehicle);
      setConfigError("");
    } catch (err) {
      setConfigError(reason(err, t`无法加载配置`));
    }
  };
  useEffect(() => {
    void loadConfig();
    window.nioAccount?.status().then(setAccount, () => setConfigError(t`无法读取登录状态`));
  }, []);
  const signedIn = Boolean(account?.loggedIn || account?.accounts?.length || workspaceKey);

  /** 签到页改一项存一项 */
  const keepCheckin = async (key: CheckinKey, value: string) => {
    setCheckinSaved(null);
    setCheckinFailed(null);
    setVehicleDraft(prev => prev && { ...prev, [key]: value });
    const kept = await checkin.keep(key, value);
    if (!kept) return;
    setSaved(prev => prev && { ...prev, [key]: kept.value });
    if (kept.error === undefined) return setCheckinSaved(key);
    setCheckinFailed({ key, error: kept.error });
    // 开关变回原来的样子；填的内容留着，改好可以再存
    if (!CHECKIN_TEXTS.includes(key)) setVehicleDraft(prev => prev && { ...prev, [key]: kept.value });
  };

  const checkinResult = (key: CheckinKey) => checkinFailed?.key === key
    ? <p role="alert" className="nas-error">{t`没有保存：${checkinFailed.error}`}</p>
    : checkinSaved === key && <p role="status" className="save-hint">{t`已保存`}</p>;
  const checkinSwitch = ([key, label, note]: Switch) => {
    const compensate = key === "NIO_WELFARE_AUTO_COMPENSATE";
    return <Fragment key={key}>
      <label className="row checkin-switch">
        <input type="checkbox" role="switch" checked={vehicleDraft?.[key] === "1"}
          disabled={key === "NIO_CHECKIN_RANDOM" && vehicleDraft?.NIO_CHECKIN_AUTO !== "1"}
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
    onChange: (e: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) => {
      setCheckinSaved(null);
      setVehicleDraft(prev => prev && { ...prev, [key]: e.target.value });
    },
    onBlur: (e: React.FocusEvent<HTMLInputElement | HTMLTextAreaElement>) => {
      if (e.target.value !== (saved?.[key] ?? "")) void keepCheckin(key, e.target.value);
    },
    // 按回车也保存；群盲盒链接是多行的，回车仍然换行
    onKeyDown: (e: React.KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) => {
      if (e.key === "Enter" && e.currentTarget instanceof HTMLInputElement) e.currentTarget.blur();
    },
  });

  const calendar = checkinHistory.length ? <CheckinCalendar history={checkinHistory} /> : null;
  /** 开关打开后才用得上的内容 */
  const checkinMore = (key: CheckinKey) => {
    if (key === "NIO_GROUP_BOX_AUTO_RECEIVE") return <div className="checkin-more">
      {!saved?.NIO_GROUP_BOX_LINKS?.trim() && <p className="checkin-need">{t`还没有填链接，现在什么都不会领。`}</p>}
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

  return <section className="panel checkin-panel">
    {configError && account?.loggedIn !== false && <div className="alert alert-danger" role="alert">{configError}</div>}
    <div className="checkin-summary">
      <div>
        <h2 className="sync-heading">{!checkinData ? t`等待查询签到状态` : checkinData.checked_in ? t`今日已签到` : t`今日未签到`}</h2>
        {!checkinUnread && <p className="muted sync-block-meta">{lastRead(checkinMeta)}</p>}
      </div>
      {checkinData && <span>{say`连续 ${<strong>{checkinData.continuous_days}</strong>} 天`}</span>}
      {may("operate") && !checkinData?.checked_in && !expired && now.button}
    </div>
    {now.result}
    {expired === "other" ? <p className="problem checkin-failed" role="alert">
      <span>{t`蔚来登录已失效，重新登录后才会继续签到。`}</span>
      {onOpenAccount && <button type="button" className="btn" onClick={onOpenAccount}>{t`重新登录`}</button>}
    </p> : !expired && checkinUnread && <p className="problem checkin-failed" role="alert">
      <span>{t`${fmtTime(checkinMeta.at)} 没有读到签到状态：${checkinMeta.error ?? t`未知错误`}`}{checkinData && <small>{t`当前显示最近一次确认的签到记录。`}</small>}</span>
    </p>}
    {!vehicleDraft ? calendar : <div className="api-form env-config-form checkin-columns">
      <div>
        {calendar}
        <fieldset className="checkin-group">
          <legend>{t`签到`}</legend>
          {DAILY_SWITCHES.map(checkinSwitch)}
          <p className="muted api-hint">{workspaceKey ? t`按北京时间执行。` : t`按本机时间执行。`}{vehicleDraft.NIO_CHECKIN_RANDOM === "1" && vehicleDraft.NIO_CHECKIN_AUTO === "1"
            ? t`每天在 09:00–22:00 之间取一个随机时刻，当天内重启不变；过了该时刻仍未签到会立即补签。`
            : t`默认每天 09:00；9 点后启动会补签，关闭自动签到后只查询状态。`}</p>
        </fieldset>
      </div>
      <div>
        <fieldset className="checkin-group"><legend>{t`领奖与任务`}</legend>{REWARD_SWITCHES.map(checkinSwitch)}</fieldset>
        <fieldset className="checkin-group"><legend>{t`盲盒与活动`}</legend>{BOX_SWITCHES.map(checkinSwitch)}</fieldset>
      </div>
      <p className="muted api-hint">{t`改动会自动保存。`}{t`签到成功、连续失败和登录失效可以推送到手机，在「设置 → 同步与设置 → 提醒」里填写推送地址。`}</p>
      {!signedIn && <ByHand values={vehicleDraft} onChange={setVehicleDraft} onReload={loadConfig} />}
    </div>}
  </section>;
}
