import { t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useState } from "react";
import { isMaskedConfigValue } from "../lib/config-mask";
import { saveAlertEnv, sendMonthlyReport, type AlertEnv, type MonthlyReportResult } from "../lib/env-config";
import { settingSaver } from "../lib/setting-saver";
import type { Tell } from "./SettingsPage";

interface Kind { id: string; label: string; hint?: string }
const GROUPS: { title: string; kinds: Kind[] }[] = [
  { title: t`车况`, kinds: [
    { id: "low_battery", label: t`电量偏低`, hint: t`默认低于 20% 时提醒` },
    { id: "unlocked", label: t`车辆未上锁`, hint: t`停好、车门都关上后，连续约 5 分钟没锁车` },
    { id: "charge_complete", label: t`充电完成` },
    { id: "tyre", label: t`胎压异常`, hint: t`车辆上报了胎压才会提醒` },
    { id: "warning", label: t`车辆报警`, hint: t`车机上出现新的报警时提醒，没有解除的每天再提醒一次` },
    { id: "guard", label: t`守卫模式告警`, hint: t`只有次数，录像要在蔚来 APP 里看` },
    { id: "low_voltage", label: t`低压电瓶偏低`, hint: t`默认低于 60%，在「车辆调度」里改；一直偏低时每周提醒一次。有的车没有读数` },
    { id: "parked", label: t`车停了很久`, hint: t`连续停满 7 天提醒一次，之后每满 7 天再提醒；天数在「车辆调度」里改` },
  ] },
  { title: t`用车`, kinds: [
    { id: "place", label: t`到达和离开围栏`, hint: t`还要在「地理围栏」里为每个地点打开` },
    { id: "free_swap", label: t`免费换电`, hint: t`长途中电量低于 40% 时提醒还剩几次；没用完的在到期前 3 天再提醒一次` },
    { id: "streak", label: t`NOP+ 打卡`, hint: t`已经连续 2 天以上、今天开了车还没用时，傍晚提醒一次` },
    { id: "milestone", label: t`每满 1 万公里` },
    { id: "insurance", label: t`保险快到期`, hint: t`还剩 30 天和 7 天时各提醒一次，要先在「统计总览」的固定支出里填写保险` },
    { id: "monthly", label: t`每月用车月报`, hint: t`每月 1 日上午 9 点后发送上个月的里程、补能和花费` },
  ] },
  { title: t`福利`, kinds: [
    { id: "rewards", label: t`签到与福利结果`, hint: t`只推送到手机，Mac 应用不弹通知` },
    { id: "stock", label: t`库存提醒`, hint: t`重新有货时提醒，在 Mac 和手机应用里通知，不推送到 Webhook 和 Telegram` },
  ] },
  { title: t`系统`, kinds: [
    { id: "backup", label: t`自动备份没有成功`, hint: t`连续一天不成功时提醒，之后每周一次` },
    { id: "update", label: t`NIO Mate 新版本`, hint: t`每天向 NIO Mate 主页和 GitHub 查询一次；关闭后只在打开「应用更新」时查询` },
  ] },
];
export const ALERT_KINDS = GROUPS.flatMap(group => group.kinds.map(kind => kind.id));
const DEFAULT_QUIET = ["23:00", "07:00"];
const PUSH = [
  { key: "NIO_NOTIFY_WEBHOOK", label: t`Webhook 地址`, hint: t`飞书、企业微信、钉钉的群机器人，或任意接收 JSON 的地址` },
  { key: "NIO_TELEGRAM_BOT_TOKEN", label: "Telegram Bot Token", hint: t`在 Telegram 里找 @BotFather 新建机器人后得到` },
  { key: "NIO_TELEGRAM_CHAT_ID", label: "Telegram Chat ID", hint: t`先给新机器人发一条消息；自己的数字 ID 可以向 @userinfobot 查询` },
] as const;
type Push = Pick<AlertEnv, (typeof PUSH)[number]["key"]>;
type Key = "NIO_ALERT_OFF" | "NIO_ALERT_QUIET" | "NIO_LANG";

function checkPush(push: Push) {
  const hook = push.NIO_NOTIFY_WEBHOOK.trim();
  if (hook && !isMaskedConfigValue(hook) && !/^https?:\/\/\S+$/.test(hook)) throw new Error(t`Webhook 地址要以 http:// 或 https:// 开头`);
  if (!push.NIO_TELEGRAM_BOT_TOKEN.trim() !== !push.NIO_TELEGRAM_CHAT_ID.trim()) throw new Error(t`Telegram 的 Bot Token 和 Chat ID 要一起填写`);
}

/** 推送地址填错了会收不到，所以仍然用按钮保存，还能当场试一次 */
function PushForm({ saved, onSaved, tell }: { saved: Push; onSaved: (push: Push) => void; tell: Tell }) {
  const [push, setPush] = useState(saved);
  const [tried, setTried] = useState<MonthlyReportResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const save = async (tryOut: boolean) => {
    setBusy(true);
    setError("");
    setTried(null);
    try {
      checkPush(push);
      await saveAlertEnv(push);
      onSaved(push);
      if (tryOut) setTried(await sendMonthlyReport());
      else tell();
    } catch (err) {
      setError(err instanceof Error ? err.message : t`保存失败`);
    } finally {
      setBusy(false);
    }
  };
  return <form className="api-form" onSubmit={event => { event.preventDefault(); void save(false); }}>
    <p className="muted api-hint">{t`填哪个就推送到哪个，都填就都推送。推送内容会经过对应的服务；月报只有车名和数字，围栏提醒带有围栏名称。`}</p>
    {PUSH.map(field => <label key={field.key}>{field.label}<span className="env-field-hint">{field.hint}</span>
      <input type={field.key === "NIO_TELEGRAM_BOT_TOKEN" ? "password" : "text"} autoComplete="off" spellCheck={false} value={push[field.key]} disabled={busy}
        onFocus={event => isMaskedConfigValue(event.target.value) && event.target.select()}
        onChange={event => setPush({ ...push, [field.key]: event.target.value })} />
    </label>)}
    {error && <p className="problem" role="alert">{error}</p>}
    <div className="row">
      <button type="submit" className="btn primary" disabled={busy}>{busy ? t`请稍候…` : t`保存推送地址`}</button>
      <button type="button" className="btn" disabled={busy} onClick={() => void save(true)}>{t`保存并发一份月报试试`}</button>
    </div>
    {tried && <div className="report-tried" role="status">
      {tried.sent.length > 0 && <p className="save-hint">{t`已发送到 ${tried.sent.join(t`、`)}`}</p>}
      {tried.failed.map(({ name, error }) => <p key={name} className="alert alert-danger">{t`没有发到 ${name}：${error}`}</p>)}
      <pre>{tried.report.title}{"\n"}{tried.report.body}</pre>
    </div>}
  </form>;
}

export function AlertSettingsPanel({ saved, tell }: { saved: AlertEnv; tell: Tell }) {
  const [alerts, setAlerts] = useState(saved);
  const [hours, setHours] = useState(() => {
    const parts = saved.NIO_ALERT_QUIET.split("-");
    return parts.length === 2 ? parts : DEFAULT_QUIET;
  });
  const [saver] = useState(() => {
    const made = settingSaver<Key>(saveAlertEnv);
    made.loaded(saved);
    return made;
  });

  const keep = async (key: Key, value: string) => {
    setAlerts(prev => ({ ...prev, [key]: value }));
    const kept = await saver.keep(key, value);
    if (!kept) return;
    setAlerts(prev => ({ ...prev, [key]: kept.value }));
    tell(kept.error);
  };
  const off = alerts.NIO_ALERT_OFF.split(",").map(kind => kind.trim()).filter(Boolean);
  const quiet = alerts.NIO_ALERT_QUIET !== "";
  const [from, to] = hours;
  const keepHours = () => {
    if (!from || !to || from === to) return tell(t`请填写免打扰的开始和结束时间，两者不能相同`);
    if (`${from}-${to}` !== alerts.NIO_ALERT_QUIET) void keep("NIO_ALERT_QUIET", `${from}-${to}`);
  };
  const webhook = Boolean(alerts.NIO_NOTIFY_WEBHOOK.trim()), telegram = Boolean(alerts.NIO_TELEGRAM_CHAT_ID.trim());
  const group = ({ title, kinds }: (typeof GROUPS)[number]) => <section key={title}>
    <h3>{title}</h3>
    {kinds.map(kind => <label key={kind.id} className="setting-row">
      <span>{kind.label}{kind.hint && <small>{kind.hint}</small>}</span>
      <input type="checkbox" role="switch" checked={!off.includes(kind.id)}
        onChange={event => void keep("NIO_ALERT_OFF", (event.target.checked ? off.filter(id => id !== kind.id) : [...off, kind.id]).join(","))} />
    </label>)}
  </section>;

  return <>
    <div className="settings-cols">
      <section>
        <h3>{t`推送到手机`}</h3>
        <details className="setting-fold" open={!webhook && !telegram && !window.nioAccount}>
          <summary className="setting-row"><span>{webhook && telegram ? t`Webhook 和 Telegram 都已填写` : webhook ? t`Webhook 已填写` : telegram ? t`Telegram 已填写` : t`还没有填写推送地址`}
            <small>{window.nioAccount ? t`这台 Mac 另外会发系统通知` : t`安卓应用会自己发系统通知，不用填也能收到`}</small></span><b>{webhook || telegram ? t`修改` : t`填写`}</b></summary>
          <PushForm saved={alerts} tell={tell} onSaved={push => setAlerts(prev => ({ ...prev, ...push }))} />
        </details>
      </section>
      <section>
        <h3>{t`时间和语言`}</h3>
        <label className="setting-row">
          <span>{t`免打扰`}<small>{t`这段时间不提醒，结束后情况还在才提醒；签到与福利结果留到结束后推送`}</small></span>
          <input type="checkbox" role="switch" checked={quiet} onChange={event => void keep("NIO_ALERT_QUIET", event.target.checked ? (from && to && from !== to ? hours : DEFAULT_QUIET).join("-") : "")} />
        </label>
        {quiet && <div className="setting-row quiet-hours">
          <label>{say`从${<input type="time" required value={from} onChange={event => setHours([event.target.value, to])} onBlur={keepHours} />}`}</label>
          <label>{say`到${<input type="time" required value={to} onChange={event => setHours([from, event.target.value])} onBlur={keepHours} />}`}</label>
          {from > to && <span className="muted">{t`第二天结束`}</span>}
        </div>}
        {alerts.NIO_LANG !== undefined && <label className="setting-row">
          <span>{t`提醒用什么语言`}<small>{t`提醒、推送、月报和 Home Assistant 里的名称，对所有设备一样`}</small></span>
          <select value={alerts.NIO_LANG} onChange={event => void keep("NIO_LANG", event.target.value)}>
            <option value="">{window.nioAccount ? t`跟随系统` : t`默认（中文）`}</option>
            <option value="zh">中文</option>
            <option value="en">English</option>
          </select></label>}
      </section>
    </div>
    <div className="settings-cols">
      <div>{[GROUPS[0]!, GROUPS[2]!].map(group)}</div>
      <div>{[GROUPS[1]!, GROUPS[3]!].map(group)}</div>
    </div>
    <p className="muted api-hint">{t`登录失效后会停止记录，所以始终会提醒，不能关闭。`}</p>
  </>;
}
