import { fromServer, locale, t } from "../../apps/web/i18n.js";
import { may } from "../../apps/web/access.js";
import type { Brand } from "../../apps/web/nav.js";
import { useCallback, useEffect, useState } from "react";
import { fetchRuntimeLog, type FetchLogSnapshot, type FetchLogSlot } from "../lib/fetch-log";
import { fetchAnalyticsSummary, type AnalyticsSummary } from "../lib/checkin-history";
import { fetchWelfareSnapshot, refreshWelfareSnapshot, type WelfareSnapshot } from "../lib/welfare";
import { fmtTime } from "../lib/vehicle";
import { otherBoxes, rewardRows, type RewardRow } from "../lib/reward-rows";
import { AccountSwitches } from "./AccountSwitches";
import { FireflySeason } from "./FireflySeason";
import { OnvoDaily } from "./OnvoDaily";
import { RewardList, type RewardItem } from "./RewardList";
import type { WelfareMedal } from "../lib/welfare";

function nearestMedal(medals: WelfareMedal[]): WelfareMedal | null {
  const pending = medals
    .filter((medal) => medal.remainDays !== null && medal.remainDays > 0)
    .sort((a, b) => (a.remainDays ?? 0) - (b.remainDays ?? 0));
  return pending[0] ?? null;
}

interface TaskDef {
  slot: Exclude<FetchLogSlot, "system">;
  title: string;
}

const TASKS: TaskDef[] = [
  { slot: "vehicle", title: t`车辆同步` },
  { slot: "change", title: t`订单同步` },
  { slot: "checkin", title: t`积分签到` },
  { slot: "welfare", title: t`福利任务` },
  { slot: "stock_watch", title: t`库存提醒` },
];
/** 乐道的签到就是每日刮卡，萤火虫只有签到；两家都没有库存提醒 */
const tasksOf = (brand: Brand): TaskDef[] => brand === "nio" ? TASKS
  : [...TASKS.slice(0, 2), { slot: "welfare", title: brand === "onvo" ? t`乐道福利` : t`萤火虫签到` }];

const SHOWN_TASKS = 8;

function rowItem(row: RewardRow, ready = false): RewardItem {
  return { key: row.key, title: row.title, side: row.reward, notes: [
    row.source, !ready && row.status, !ready && row.total !== null && `${row.finished ?? 0}/${row.total}`,
    row.until && (ready ? t`${fmtTime(row.until)} 前领取` : t`${fmtTime(row.until)} 截止`),
  ] };
}

export function TaskPanel({ brand = "nio", onOpenLog, onOpenSwitches }: { brand?: Brand; onOpenLog?: () => void; onOpenSwitches?: () => void }) {
  const nio = brand === "nio", onvo = brand === "onvo", firefly = brand === "firefly";
  const [snapshot, setSnapshot] = useState<FetchLogSnapshot | null>(null);
  const [summary, setSummary] = useState<AnalyticsSummary | null>(null);
  const [showAll, setShowAll] = useState(false);
  const [welfare, setWelfare] = useState<WelfareSnapshot | null>(null);
  const [error, setError] = useState("");
  const [refreshing, setRefreshing] = useState(false);
  const [refreshMsg, setRefreshMsg] = useState<string | null>(null);

  const load = useCallback(async () => {
    const [next, stats, welfareSnap] = await Promise.all([
      fetchRuntimeLog(true),
      fetchAnalyticsSummary(),
      fetchWelfareSnapshot().catch((err: Error) => err),
    ]);
    if (next) setSnapshot(next);
    // 只分享了账号、没有分享车的访客没有运行记录
    setError(welfareSnap instanceof Error ? t`${welfareSnap.message}，稍后会再试。` : !next && may("admin") ? t`读不到任务状态，稍后会再试。` : "");
    if (stats) setSummary(stats);
    if (welfareSnap && !(welfareSnap instanceof Error)) setWelfare(welfareSnap);
  }, []);

  useEffect(() => {
    void load();
    // 点「刷新」时另外会读；切回来时也读一次
    const look = () => { if (!document.hidden) void load(); };
    const timer = window.setInterval(look, 20_000);
    document.addEventListener("visibilitychange", look);
    return () => { window.clearInterval(timer); document.removeEventListener("visibilitychange", look); };
  }, [load]);

  const handleRefresh = async () => {
    if (refreshing) return;
    setRefreshing(true);
    setRefreshMsg(null);
    try {
      await refreshWelfareSnapshot();
      setRefreshMsg(t`福利状态已刷新`);
    } catch (err) {
      setRefreshMsg(err instanceof Error ? err.message : t`福利检查失败`);
    } finally {
      await load();
      setRefreshing(false);
    }
  };

  const checkin = welfare?.checkin;
  const exchangeCard = welfare?.exchangeCard;
  const credit = welfare?.center?.credit ?? null;
  const medal = nearestMedal(welfare?.center?.medals ?? []);
  const { ready, open } = welfare ? rewardRows(welfare) : { ready: [], open: [] };
  const shown = showAll ? open : open.slice(0, SHOWN_TASKS);
  const prizes: RewardItem[] = welfare && nio ? [
    ...otherBoxes(welfare).map(box => ({ key: `box-${box.planId}`, title: fromServer(box.reward || box.title),
      notes: [fromServer(box.title), box.recordStatus === 1 ? t`已发放` : t`待领取`] })),
    ...welfare.auto.openedBoxes.slice(-5).reverse().map((box, index) => ({ key: `opened-${box.planId}-${box.at}-${index}`, title: fromServer(box.prize),
      notes: [box.received ? t`已发放` : box.prizeType === "mall" || box.prizeType === "car_mall" ? t`需在 App 填写地址` : t`未发放`, box.at > 0 && fmtTime(box.at)] })),
  ] : [];
  return <div className="task-panel">
    {error && <p className="problem" role="alert">{error}</p>}
    {onvo && <OnvoDaily welfare={welfare} />}
    <section className="reward-card" aria-label={firefly ? t`每日签到` : t`福利中心`}>
      <header className="reward-head">
        <div>
          <h2>{firefly ? t`每日签到` : t`福利中心`}{checkin && <span className={`reward-badge${checkin.checkedIn ? " done" : ""}`}>{checkin.checkedIn ? t`今日已签到` : t`今日未签到`}</span>}</h2>
          <p className="muted">
            {welfare?.at ? t`最近检查 ${fmtTime(welfare.at)}` : !nio ? t`登录后自动读取` : t`登录后自动检查签到、积分任务与可领奖励`}
            {onvo && t`。领取任务和做任务请在乐道 APP 里操作`}
          </p>
        </div>
        <div className="reward-actions">
          {onOpenSwitches && <button type="button" className="btn ghost" onClick={onOpenSwitches}>{t`领奖设置`}</button>}
          <button type="button" className="btn needs-operate" onClick={() => void handleRefresh()} disabled={refreshing}>{refreshing ? t`检查中…` : t`刷新`}</button>
        </div>
        {refreshMsg && <p className="muted" role="status">{refreshMsg}</p>}
      </header>
      {welfare?.error && <p className="problem" role="alert">{welfare.error}</p>}
      {(checkin || credit !== null) && <dl className="reward-stats">
        {credit !== null && <div><dt>{t`积分余额`}</dt><dd>{credit}</dd></div>}
        {checkin && <div><dt>{t`连续签到`}</dt><dd>{t`${checkin.continuousDays} 天`}</dd></div>}
        {checkin && <div><dt>{t`累计签到`}</dt><dd>{t`${checkin.accumulateDays} 天`}</dd></div>}
        {exchangeCard && <div><dt>{t`兑换卡`}</dt><dd>{t`${exchangeCard.total} 张‖兑换卡`}</dd><dd className="muted">{t`普通 ${exchangeCard.normal} · 特殊 ${exchangeCard.special}`}</dd></div>}
      </dl>}
      {firefly && <AccountSwitches switches={[["NIO_FIREFLY_CHECKIN_AUTO", t`每天自动签到（9 点以后，已过 9 点打开会马上签）`]]} />}
      {ready.length > 0 && <div className="reward-block ready">
        <h3>{t`可领取`}<span>{ready.length}</span></h3>
        <RewardList items={ready.map(row => rowItem(row, true))} />
      </div>}
      {welfare && !firefly && <div className="reward-block">
        <h3>{t`未完成的任务`}{open.length > 0 && <span>{open.length}</span>}</h3>
        {open.length ? <RewardList items={shown.map(row => rowItem(row))} /> : <p className="muted">{t`现在没有。`}</p>}
        {open.length > SHOWN_TASKS && <button type="button" className="detail-link" aria-expanded={showAll} onClick={() => setShowAll(!showAll)}>{showAll ? t`收起` : t`显示全部 ${open.length} 个任务`}</button>}
      </div>}
      {prizes.length > 0 && <div className="reward-block">
        <h3>{t`盲盒和奖品`}</h3>
        <RewardList items={prizes} />
      </div>}
      {welfare?.finished?.length ? <div className="reward-block">
        <h3>{t`最近结束的任务`}</h3>
        <RewardList items={welfare.finished.slice(0, 8).map(task => ({ key: task.recordId ?? task.id, title: fromServer(task.title), side: fromServer(task.reward),
          notes: [task.statusLabel, task.finishedAt && t`${new Date(task.finishedAt).toLocaleDateString(locale)} 完成`] }))} />
      </div> : null}
      {(medal || checkin?.canCompensate || welfare?.auto.lastAction) && <p className="muted reward-foot">{[
        checkin?.canCompensate && (firefly ? t`有漏签可以在萤火虫 APP 里补签` : t`有漏签可以补签`),
        medal && t`最近勋章：${medal.awardName || medal.name}（还差 ${medal.remainDays} 天）`,
        welfare?.auto.lastAction && t`最近自动动作：${welfare.auto.lastAction}${welfare.auto.lastActionAt ? ` · ${fmtTime(welfare.auto.lastActionAt)}` : ""}`,
      ].filter(Boolean).join(" · ")}</p>}
    </section>
    {firefly && <FireflySeason welfare={welfare} />}

    {(snapshot || onOpenLog) && <section className="reward-card" aria-label={t`同步状态`}>
      <header className="reward-head">
        <div><h2>{t`同步状态`}</h2></div>
        {onOpenLog && <div className="reward-actions"><button type="button" className="btn ghost" onClick={onOpenLog}>{t`完整运行日志`}</button></div>}
      </header>
      {snapshot && <ul className="sync-rows">
        {tasksOf(brand).map(({ slot, title }) => {
          const schedule = snapshot.schedule[slot];
          const recent = snapshot.logs.find(entry => entry.slot === slot);
          const plan = !nio && slot === "welfare" ? t`每 30 分钟读取一次` : fromServer(schedule?.detail);
          return <li key={slot}>
            <h3>{title}</h3>
            <p className={recent?.level === "error" ? "error" : undefined}>{recent ? `${fmtTime(recent.at)} · ${fromServer(recent.message)}` : t`暂无记录`}{plan && <small>{plan}</small>}</p>
            <span className="muted">{snapshot.running[slot] ? t`运行中` : schedule?.nextAt ? t`下次 ${fmtTime(schedule.nextAt)}` : t`未安排`}</span>
          </li>;
        })}
      </ul>}
      {summary && <p className="muted reward-foot">{[
        nio && t`${summary.checkedInDays} 天签到记录`, t`${summary.orders} 条订单`, t`${summary.snapshots} 次车况采样`, t`${summary.notifications} 条通知`,
      ].filter(Boolean).join(" · ")}</p>}
    </section>}
  </div>;
}
