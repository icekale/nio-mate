import { useEffect, useState } from "react";
import { isMaskedConfigValue } from "../lib/config-mask";
import { fetchEnvConfig, saveAlertEnv, sendMonthlyReport, type AlertEnv, type MonthlyReportResult } from "../lib/env-config";

const KINDS = [
  { id: "low_battery", label: "电量偏低", hint: "默认低于 20% 时提醒" },
  { id: "unlocked", label: "车辆未上锁", hint: "停好后门窗已关但没锁车" },
  { id: "charge_complete", label: "充电完成" },
  { id: "tyre", label: "胎压异常", hint: "车辆上报了胎压才会提醒" },
  { id: "warning", label: "车辆报警", hint: "车机上出现新的报警时提醒，没有解除的每天再提醒一次" },
  { id: "guard", label: "守卫模式告警", hint: "只有次数，录像要在蔚来 APP 里看" },
  { id: "parked", label: "车停了很久", hint: "连续停满 7 天提醒一次，之后每满 7 天再提醒；天数在「车辆调度」里改" },
  { id: "low_voltage", label: "低压电瓶偏低", hint: "默认低于 60%，在「车辆调度」里改；一直偏低时每周提醒一次。有的车没有读数" },
  { id: "insurance", label: "保险快到期", hint: "还剩 30 天和 7 天时各提醒一次，要先在「统计总览」的固定支出里填写保险" },
  { id: "place", label: "到达和离开围栏", hint: "还要在「地理围栏」里为每个地点打开" },
  { id: "milestone", label: "每满 1 万公里" },
  { id: "streak", label: "NOP+ 打卡", hint: "已经连续 2 天以上、今天开了车还没用时，傍晚提醒一次" },
  { id: "free_swap", label: "免费换电", hint: "长途中电量低于 40% 时提醒还剩几次" },
  { id: "stock", label: "库存提醒", hint: "重新有货时提醒，在 Mac 和手机应用里通知，不推送到下面的 Webhook 和 Telegram" },
  { id: "monthly", label: "每月用车月报", hint: "每月 1 日上午 9 点后发送上个月的里程、补能和花费" },
  { id: "rewards", label: "签到与福利结果", hint: "只推送到手机，Mac 应用不弹通知" },
  { id: "backup", label: "自动备份没有成功", hint: "连续一天不成功时提醒，之后每周一次" },
  { id: "update", label: "NIO Mate 新版本", hint: "每天向 GitHub 查询一次；关闭后只在打开「应用更新」时查询" },
];
const DEFAULT_QUIET = ["23:00", "07:00"];
const PUSH = [
  { key: "NIO_NOTIFY_WEBHOOK", label: "Webhook 地址", hint: "飞书、企业微信、钉钉的群机器人，或任意接收 JSON 的地址" },
  { key: "NIO_TELEGRAM_BOT_TOKEN", label: "Telegram Bot Token", hint: "在 Telegram 里找 @BotFather 新建机器人后得到" },
  { key: "NIO_TELEGRAM_CHAT_ID", label: "Telegram Chat ID", hint: "先给新机器人发一条消息；自己的数字 ID 可以向 @userinfobot 查询" },
] as const;
type Push = Omit<AlertEnv, "NIO_ALERT_OFF" | "NIO_ALERT_QUIET">;

function checkPush(push: Push) {
  const hook = push.NIO_NOTIFY_WEBHOOK.trim();
  if (hook && !isMaskedConfigValue(hook) && !/^https?:\/\/\S+$/.test(hook)) throw new Error("Webhook 地址要以 http:// 或 https:// 开头");
  if (!push.NIO_TELEGRAM_BOT_TOKEN.trim() !== !push.NIO_TELEGRAM_CHAT_ID.trim()) throw new Error("Telegram 的 Bot Token 和 Chat ID 要一起填写");
}

export function AlertSettingsPanel() {
  const [off, setOff] = useState<string[] | null>(null);
  const [quiet, setQuiet] = useState(false);
  const [[from, to], setHours] = useState(DEFAULT_QUIET);
  const [push, setPush] = useState<Push>({ NIO_NOTIFY_WEBHOOK: "", NIO_TELEGRAM_BOT_TOKEN: "", NIO_TELEGRAM_CHAT_ID: "" });
  const [tried, setTried] = useState<MonthlyReportResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  useEffect(() => {
    fetchEnvConfig().then(({ alerts }) => {
      const hours = alerts.NIO_ALERT_QUIET.split("-");
      setQuiet(hours.length === 2);
      if (hours.length === 2) setHours(hours);
      setPush({ NIO_NOTIFY_WEBHOOK: alerts.NIO_NOTIFY_WEBHOOK, NIO_TELEGRAM_BOT_TOKEN: alerts.NIO_TELEGRAM_BOT_TOKEN, NIO_TELEGRAM_CHAT_ID: alerts.NIO_TELEGRAM_CHAT_ID });
      setOff(alerts.NIO_ALERT_OFF.split(",").map(kind => kind.trim()).filter(Boolean));
    }, (err: Error) => setError(err.message));
  }, []);

  const save = async (tryOut = false) => {
    if (!off) return;
    setBusy(true);
    setMessage("");
    setError("");
    setTried(null);
    try {
      if (quiet && (!from || !to || from === to)) throw new Error("请填写免打扰的开始和结束时间，两者不能相同");
      checkPush(push);
      await saveAlertEnv({ NIO_ALERT_OFF: off.join(","), NIO_ALERT_QUIET: quiet ? `${from}-${to}` : "", ...push });
      if (tryOut) setTried(await sendMonthlyReport());
      else setMessage("提醒设置已保存");
    } catch (err) {
      setError(err instanceof Error ? err.message : "保存失败");
    } finally {
      setBusy(false);
    }
  };

  return <div className="sync-hub-panel-body map-api-embedded">
    <div className="runtime-log-embedded-head"><h3 className="runtime-log-embedded-title">提醒</h3></div>
    <div className="runtime-log-body map-api-body">
      {error && <div className="alert alert-danger" role="alert">{error}</div>}
      {!off && !error && <p className="muted">加载中…</p>}
      {off && <form className="api-form env-config-form" onSubmit={event => { event.preventDefault(); void save(); }}>
        <p className="muted api-hint">Mac 应用发系统通知；填写了下面的推送地址时，也会推送到手机。登录失效后会停止记录，所以始终会提醒，不受下面的设置影响。</p>
        {KINDS.map(kind => <label key={kind.id} className="row checkin-switch">
          <input type="checkbox" role="switch" checked={!off.includes(kind.id)} disabled={busy}
            onChange={event => setOff(event.target.checked ? off.filter(id => id !== kind.id) : [...off, kind.id])} />
          <span>{kind.label}{kind.hint && <small className="env-field-hint">{kind.hint}</small>}</span>
        </label>)}
        <label className="row checkin-switch">
          <input type="checkbox" role="switch" checked={quiet} disabled={busy} onChange={event => setQuiet(event.target.checked)} />
          <span>免打扰时段<small className="env-field-hint">这段时间不提醒，结束后情况还在才提醒；签到与福利结果留到结束后推送</small></span>
        </label>
        {quiet && <div className="row quiet-hours">
          <label>从<input type="time" required value={from} disabled={busy} onChange={event => setHours([event.target.value, to])} /></label>
          <label>到<input type="time" required value={to} disabled={busy} onChange={event => setHours([from, event.target.value])} /></label>
          {from > to && <span className="muted">第二天结束</span>}
        </div>}
        <h4>推送到手机</h4>
        <p className="muted api-hint">填哪个就推送到哪个，都填就都推送。推送内容会经过对应的服务；月报只有车名和数字，围栏提醒带有围栏名称。</p>
        {PUSH.map(field => <label key={field.key}>{field.label}<span className="env-field-hint">{field.hint}</span>
          <input type={field.key === "NIO_TELEGRAM_BOT_TOKEN" ? "password" : "text"} autoComplete="off" spellCheck={false} value={push[field.key]} disabled={busy}
            onFocus={event => isMaskedConfigValue(event.target.value) && event.target.select()}
            onChange={event => setPush({ ...push, [field.key]: event.target.value })} />
        </label>)}
        <div className="row">
          <button type="submit" className="btn primary" disabled={busy}>{busy ? "请稍候…" : "保存提醒设置"}</button>
          <button type="button" className="btn secondary" disabled={busy} onClick={() => void save(true)}>保存并发一份月报试试</button>
        </div>
        {tried && <div className="report-tried" role="status">
          {tried.sent.length > 0 && <p className="save-hint">已发送到 {tried.sent.join("、")}</p>}
          {tried.failed.map(({ name, error }) => <p key={name} className="alert alert-danger">没有发到 {name}：{error}</p>)}
          <pre>{tried.report.title}{"\n"}{tried.report.body}</pre>
        </div>}
        {message && <p className="save-hint" role="status">{message}</p>}
      </form>}
    </div>
  </div>;
}
