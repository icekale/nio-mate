import { fromServer, t } from "../../apps/web/i18n.js";
import type { CheckinKey } from "../lib/checkin-settings";
import type { OnvoDaily as Daily, WelfareSnapshot } from "../lib/welfare";
import { localDayKey } from "../lib/date-utils";
import { fmtTime } from "../lib/vehicle";
import { AccountSwitches } from "./AccountSwitches";
import { RewardList } from "./RewardList";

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
  const daily = welfare?.daily;
  const refused = welfare?.auto.failedOpens.daily;
  const cards = welfare?.auto.openedBoxes.slice(-5).reverse() ?? [];
  return <section className="reward-card" aria-label={t`每日乐到`}>
    <header className="reward-head">
      <div>
        <h2>{t`每日乐到`}{daily && <span className={`reward-badge${daily.done ? " done" : ""}`}>{daily.done ? t`今天已刮` : t`今天还没刮`}</span>}</h2>
        <p className="muted">{daily ? dailyLine(daily) : t`乐道 APP 里每天一次的刮卡，刮了就算签到`}</p>
      </div>
    </header>
    <AccountSwitches switches={SWITCHES} />
    {!!refused && localDayKey(refused) === localDayKey() && !daily?.done && <p className="problem">{t`今天自动刮卡没有成功，不再尝试，可以在乐道 APP 的「每日乐到」里刮。`}</p>}
    {cards.length > 0 && <div className="reward-block">
      <h3>{t`最近刮到的`}</h3>
      <RewardList items={cards.map(card => ({ key: card.drawingId ?? String(card.at), title: fromServer(card.prize),
        notes: [card.received ? t`已领取` : card.prizeType !== "none" && t`请到乐道 APP 领取`, fmtTime(card.at)] }))} />
    </div>}
  </section>;
}
