import { t } from "../../apps/web/i18n.js";
import { socText } from "../../apps/web/modules/core.js";
import { useState, type FormEvent } from "react";
import { chargePlan, dueBelow, lowVoltageLow, parkedLong, planTones, standingText, type Dispatch, type DispatchSettings } from "../lib/dispatch";
import { localFetch } from "../lib/local-api";
import type { TrayDashboard } from "../lib/tray-panel";
import { fmtTime } from "../lib/vehicle";
import { LoadNote, useLoaded } from "./SimpleCharts";

async function read<T>(path: string): Promise<T> {
  const res = await localFetch(path);
  const body = (await res.json().catch(() => ({}))) as { ok?: boolean; error?: string };
  if (!res.ok || body.ok === false) throw new Error(body.error && body.error !== "not_found" ? body.error : t`读取失败 (${res.status})`);
  return body as T;
}

async function load() {
  const [{ dispatch }, tray] = await Promise.all([read<{ dispatch: Dispatch }>("/api/dispatch"), read<TrayDashboard>("/api/tray")]);
  return { dispatch, cars: tray.account.cars, readings: tray.cars ?? [], now: Date.now() };
}

type Field = keyof DispatchSettings;

function Settings({ saved, several, onSaved }: { saved: DispatchSettings; several: boolean; onSaved: () => void }) {
  const text = (value: number | null) => value === null ? "" : String(value);
  const [draft, setDraft] = useState(() => ({ homeChargers: text(saved.homeChargers), chargeBelow: text(saved.chargeBelow),
    longParkDays: text(saved.longParkDays), lowVoltageSoc: text(saved.lowVoltageSoc) }));
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState({ error: false, text: "" });
  const field = (name: Field, label: string, min: number, max: number, extra: { required?: boolean; placeholder?: string } = {}) => <label>{label}
    <input type="number" inputMode="numeric" min={min} max={max} step={1} value={draft[name]} {...extra}
      onChange={event => { setDraft({ ...draft, [name]: event.target.value }); setMessage({ error: false, text: "" }); }} /></label>;
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    const number = (value: string) => value.trim() === "" ? null : Number(value);
    try {
      const res = await localFetch("/api/dispatch", { method: "PUT", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ homeChargers: number(draft.homeChargers), chargeBelow: number(draft.chargeBelow),
          longParkDays: Number(draft.longParkDays), lowVoltageSoc: Number(draft.lowVoltageSoc) }) });
      if (!res.ok) throw new Error(((await res.json().catch(() => ({}))) as { error?: string }).error ?? t`保存失败`);
      setMessage({ error: false, text: t`已保存` });
      onSaved();
    } catch (err) {
      setMessage({ error: true, text: err instanceof Error ? err.message : t`保存失败` });
    } finally { setBusy(false); }
  };
  return <section className="stat-chart needs-admin">
    <h2>{t`按自己的情况设置`}</h2>
    <p className="stat-note">{t`对账号里的所有车生效。停得久和电瓶偏低时会提醒，可以在「设置 → 同步与设置 → 提醒」关闭。`}</p>
    <form className="journey-form" onSubmit={event => void submit(event)}>
      {several && field("homeChargers", t`家里能同时充几辆（没有家充填 0）`, 0, 20, { placeholder: t`还没设置` })}
      {several && field("chargeBelow", t`电量低于多少该充（%）`, 1, 100, { placeholder: t`默认 ${dueBelow({ ...saved, chargeBelow: null })}` })}
      {field("longParkDays", t`连续停几天算久`, 1, 365, { required: true })}
      {field("lowVoltageSoc", t`低压电瓶低于多少算偏低（%）`, 1, 100, { required: true })}
      <div className="wide journey-actions"><button className="btn primary" disabled={busy}>{busy ? t`保存中…` : t`保存`}</button>
        {message.text && <span className={message.error ? "problem" : "stat-note"} role={message.error ? "alert" : "status"}>{message.text}</span>}</div>
    </form>
  </section>;
}

export function DispatchPage({ stamp }: { stamp: unknown }) {
  const [version, setVersion] = useState(0);
  const { data, error } = useLoaded(load, stamp, version);
  if (!data) return <LoadNote error={error} />;
  const { dispatch: { settings, cars: standing }, cars, readings, now } = data;
  if (!cars.length) return <div className="statistics">{error && <LoadNote error={error} kept />}<p className="empty-state">{t`登录后，这里会列出所有账号里的车。`}</p></div>;
  const several = cars.length > 1;
  const plan = several ? chargePlan(cars, readings, settings) : [];
  const due = plan.some(row => [t`先充`, t`接着充`, t`该补能`].includes(row.tag));

  return <div className="statistics dispatch">
    {error && <LoadNote error={error} kept />}
    {several && <section className="stat-chart">
      <h2>{settings.homeChargers === 0 ? t`哪辆该补能` : t`今晚先充哪辆`}</h2>
      <p className="stat-note">{t`${settings.homeChargers === 0 ? t`没有家充，` : settings.homeChargers === null ? t`还没设置家里能同时充几辆，先按 1 辆排。` : t`家里能同时充 ${settings.homeChargers} 辆，`}电量低于 ${dueBelow(settings)}% 算该${settings.homeChargers === 0 ? t`补能‖该补能` : t`充‖该充`}。${due ? "" : t`现在没有需要充的车。`}`}</p>
      <ol className="charge-plan">{plan.map(row => <li key={row.id}>
        <b className="plan-tag" data-tone={planTones[row.tag]}>{row.tag}</b>
        <span><strong>{row.name}</strong><small>{row.reason}</small></span>
        <em>{row.soc === null ? "—" : `${socText(row.soc)}%`}</em></li>)}</ol>
    </section>}
    <div className="stat-charts">
      {cars.map(car => {
        const row = standing.find(item => item.id === car.id);
        const battery = row?.lowVoltage;
        const [long, low] = [!!row && parkedLong(row, settings, now), !!row && lowVoltageLow(row, settings)];
        const level = battery && [battery.front === null ? "" : t`前 ${battery.front}%`, battery.rear === null ? "" : t`后 ${battery.rear}%`].filter(Boolean).join(t`，`);
        return <section key={car.id} className="stat-chart">
          <h2>{car.name}</h2>
          {car.paused && <p className="stat-note">{car.unbound ? t`账号已解除绑定，已停止更新，下面是以前的记录。` : car.expired ? t`登录已失效，已停止更新，下面是以前的记录。` : t`已暂停自动读取，下面是暂停前的记录。`}</p>}
          <dl className="standing">
            <div><dt>{t`停放时长`}</dt><dd data-warn={long || undefined}>{!row?.parkedSince ? t`没有停放记录或正在行驶` : standingText(row, now)}
              <small>{long ? t`停得比较久，建议开一开` : row?.parkedSince ? `${fmtTime(row.parkedSince)} ${row.atLeast ? t`开始有记录` : t`停下`}` : ""}</small></dd></div>
            <div><dt>{t`停在哪`}</dt><dd>{row?.parkedSince ? row.place ?? t`还没有地名` : "—"}</dd></div>
            <div><dt>{t`停放期间掉电`}</dt><dd>{row?.parkedSince ? `${row.idleSoc}%` : "—"}</dd></div>
            <div><dt>{t`低压电瓶`}</dt><dd data-warn={low || undefined}>{level ?? t`没有读数`}
              <small>{battery ? t`${low ? t`偏低，` : ""}${fmtTime(battery.at)} 的读数` : t`蔚来没有返回这辆车的数据`}</small></dd></div>
          </dl>
        </section>;
      })}
      <Settings saved={settings} several={several} onSaved={() => setVersion(value => value + 1)} />
    </div>
  </div>;
}
