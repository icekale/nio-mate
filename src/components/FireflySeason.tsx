import { fromServer, t } from "../../apps/web/i18n.js";
import type { WelfareSnapshot } from "../lib/welfare";
import { fmtTime } from "../lib/vehicle";
import { AccountSwitches } from "./AccountSwitches";
import { RewardList } from "./RewardList";

/** 萤火虫 APP 的「萤光计划」：做任务攒萤光值，在 APP 里换扭蛋。没有进行中的赛季时不显示 */
export function FireflySeason({ welfare }: { welfare: WelfareSnapshot | null }) {
  const season = welfare?.season;
  if (!season) return null;
  return <section className="reward-card" aria-label={t`萤光赛季`}>
    <header className="reward-head">
      <div>
        <h2>{t`萤光赛季`}{season.name && <span className="reward-badge done">{fromServer(season.name)}</span>}</h2>
        <p className="muted">{[season.endsAt && t`${fmtTime(season.endsAt)} 结束`, t`萤光值在萤火虫 APP 里兑换，赛季结束后清零`].filter(Boolean).join(" · ")}</p>
      </div>
    </header>
    {season.joined ? <>
      <dl className="reward-stats"><div><dt>{t`萤光值`}</dt><dd>{season.points}</dd></div></dl>
      <AccountSwitches switches={[["NIO_FIREFLY_BROWSE_AUTO", t`每天自动完成浏览任务（9 点以后）。会用你的账号上报看过的文章和商品，不会点赞、转发或兑换`]]} />
      <div className="reward-block">
        <h3>{t`赛季任务`}{season.tasks.length > 0 && <span>{season.tasks.length}</span>}</h3>
        {season.tasks.length ? <RewardList items={season.tasks.map(task => ({
          key: task.id, title: fromServer(task.title), side: task.points > 0 && t`${task.points} 萤光值`,
          notes: [fromServer(task.detail), task.finished >= task.total ? t`已完成` : !task.open ? t`现在不能做` : task.total > 1 && `${task.finished}/${task.total}`],
        }))} /> : <p className="muted">{t`现在没有。`}</p>}
        <p className="muted">{t`这里只列出萤火虫给这个账号的任务，每个账号可能不一样。`}</p>
      </div>
    </> : <p className="muted">{t`还没有参加。在萤火虫 APP「我的」里开启赛季后，这里会显示任务和萤光值。`}</p>}
  </section>;
}
