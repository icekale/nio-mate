import { fromServer, t } from "../../apps/web/i18n.js";
import { useEffect, useState } from "react";
import { may } from "../../apps/web/access.js";
import { checkinSaver, type CheckinKey } from "../lib/checkin-settings";
import { fetchEnvConfig, saveVehicleEnv } from "../lib/env-config";
import type { OnvoDaily as Daily, WelfareSnapshot } from "../lib/welfare";
import { localDayKey } from "../lib/date-utils";
import { fmtLogTime } from "../lib/vehicle";

const SWITCHES: [CheckinKey, string][] = [
  ["NIO_ONVO_DAILY_AUTO", t`每天自动刮卡（9 点以后，已过 9 点打开会马上刮），抽到的积分和加电补贴直接领取`],
  ["NIO_ONVO_AUTO_CLAIM", t`自动领取福利中心里可领取的奖励（还没有用真实奖励试过）`],
];

export function dailyLine({ done, streak, cycle, left }: Daily): string {
  const rest = left > 0 ? t`还能刮 ${left} 张` : done ? t`明天再来` : t`现在没有机会`;
  return t`连续 ${streak}/${cycle} 天，满 ${cycle} 天多一次机会 · ${rest}`;
}

/** 乐道 APP 的「每日乐到」：每天刮一张卡，刮了就算签到。开关每个乐道账号各设各的，默认关闭。 */
export function OnvoDaily({ welfare }: { welfare: WelfareSnapshot | null }) {
  const [saver] = useState(() => checkinSaver(saveVehicleEnv));
  const [values, setValues] = useState<Partial<Record<CheckinKey, string>> | null>(null);
  const [error, setError] = useState("");
  const admin = may("admin");
  useEffect(() => {
    if (!admin) return;
    fetchEnvConfig().then(({ vehicle }) => { saver.loaded(vehicle); setValues(vehicle); },
      () => setError(t`开关读不出来，请刷新页面再试`));
  }, [admin, saver]);
  const keep = async (key: CheckinKey, on: boolean) => {
    setError("");
    setValues(prev => ({ ...prev, [key]: on ? "1" : "0" }));
    const kept = await saver.keep(key, on ? "1" : "0");
    if (!kept) return;
    setValues(prev => ({ ...prev, [key]: kept.value }));
    if (kept.error !== undefined) setError(t`没有保存：${kept.error}`);
  };
  const daily = welfare?.daily;
  const refused = welfare?.auto.failedOpens.daily;
  const cards = welfare?.auto.openedBoxes.slice(-5).reverse() ?? [];
  return <section className="task-welfare" aria-label={t`每日乐到`}>
    <header className="task-welfare-head">
      <div>
        <h3>{t`每日乐到`}</h3>
        <p className="muted">{daily ? dailyLine(daily) : t`乐道 APP 里每天一次的刮卡，刮了就算签到`}</p>
      </div>
      {daily && <span className={`task-welfare-badge${daily.done ? " done" : ""}`}>{daily.done ? t`今天已刮` : t`今天还没刮`}</span>}
    </header>
    {admin && <div className="api-form">{SWITCHES.map(([key, label]) => <label key={key} className="row checkin-switch">
      <input type="checkbox" role="switch" disabled={!values} checked={values?.[key] === "1"} onChange={e => void keep(key, e.target.checked)} />
      {label}
    </label>)}</div>}
    {!!refused && localDayKey(refused) === localDayKey() && !daily?.done && <p className="problem">{t`今天自动刮卡没有成功，不再尝试，可以在乐道 APP 的「每日乐到」里刮。`}</p>}
    {error && <p className="problem" role="alert">{error}</p>}
    {cards.length > 0 && <div className="task-welfare-block">
      <h4>{t`最近刮到的`}</h4>
      <ul className="task-welfare-list">
        {cards.map(card => <li key={card.drawingId ?? card.at}>
          <span>{fromServer(card.prize)}</span>
          <small className="muted">{card.received ? t`已领取 · ` : card.prizeType === "none" ? "" : t`请到乐道 APP 领取 · `}{fmtLogTime(card.at)}</small>
        </li>)}
      </ul>
    </div>}
  </section>;
}
