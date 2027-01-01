import { may } from "../../apps/web/access.js";
import { useCallback, useEffect, useState } from "react";
import { fetchRuntimeLog, SLOT_LABELS, type FetchLogSnapshot, type FetchLogSlot } from "../lib/fetch-log";
import { fetchAnalyticsSummary, fetchCheckinHistory, type AnalyticsSummary, type CheckinHistoryEntry } from "../lib/checkin-history";
import { fetchWelfareSnapshot, refreshWelfareSnapshot, type WelfareSnapshot } from "../lib/welfare";
import { fmtLogTime, fmtTime } from "../lib/vehicle";
import { CheckinCalendar } from "./CheckinCalendar";
import { OnvoDaily } from "./OnvoDaily";
import type { WelfareMedal } from "../lib/welfare";

const CENTER_STATE_LABELS: Record<string, string> = {
  todo: "未开始",
  in_progress: "进行中",
  claimable: "可领取",
  claimed: "已领取",
  expired: "已结束",
};

function nearestMedal(medals: WelfareMedal[]): WelfareMedal | null {
  const pending = medals
    .filter((medal) => medal.remainDays !== null && medal.remainDays > 0)
    .sort((a, b) => (a.remainDays ?? 0) - (b.remainDays ?? 0));
  return pending[0] ?? null;
}

interface TaskDef {
  slot: Exclude<FetchLogSlot, "system">;
  title: string;
  hint: string;
}

const TASKS: TaskDef[] = [
  { slot: "vehicle", title: "车辆同步", hint: "车况、行程与充电数据" },
  { slot: "change", title: "订单同步", hint: "服务订单与换电记录" },
  { slot: "checkin", title: "积分签到", hint: "每日自动签到或状态查询" },
  { slot: "welfare", title: "福利任务", hint: "签到日历、积分任务与可领奖励" },
  { slot: "stock_watch", title: "库存提醒", hint: "关注车型与库存变化" },
];
/** 乐道的签到就是每日刮卡，没有库存提醒 */
const ONVO_TASKS: TaskDef[] = [
  ...TASKS.slice(0, 2),
  { slot: "welfare", title: "乐道福利", hint: "每日刮卡、福利任务与可领奖励" },
];

function duration(sec: number | null): string {
  if (!sec) return "—";
  if (sec < 60) return `${Math.round(sec)}s`;
  if (sec < 3600) return `${Math.round(sec / 60)} 分钟`;
  if (sec < 86400) return `${(sec / 3600).toFixed(1)} 小时`;
  return `${(sec / 86400).toFixed(1)} 天`;
}

export function TaskPanel({ onvo = false, onOpenLog }: { onvo?: boolean; onOpenLog?: () => void }) {
  const [snapshot, setSnapshot] = useState<FetchLogSnapshot | null>(null);
  const [summary, setSummary] = useState<AnalyticsSummary | null>(null);
  const [checkinHistory, setCheckinHistory] = useState<CheckinHistoryEntry[]>([]);
  const [welfare, setWelfare] = useState<WelfareSnapshot | null>(null);
  const [error, setError] = useState("");
  const [refreshing, setRefreshing] = useState(false);
  const [refreshMsg, setRefreshMsg] = useState<string | null>(null);

  const load = useCallback(async () => {
    const [next, stats, history, welfareSnap] = await Promise.all([
      fetchRuntimeLog(true),
      fetchAnalyticsSummary(),
      // 同一个人的蔚来签到记录和乐道存在一起
      onvo ? [] : fetchCheckinHistory(),
      fetchWelfareSnapshot().catch((err: Error) => err),
    ]);
    if (next) setSnapshot(next);
    // 只分享了账号、没有分享车的访客没有运行记录
    setError(welfareSnap instanceof Error ? `${welfareSnap.message}。下面是上次读到的内容` : !next && may("admin") ? "读不到任务状态，稍后会再试。" : "");
    if (stats) setSummary(stats);
    // 没有读到时也是空的，留着上次的
    if (history.length) setCheckinHistory(history);
    if (welfareSnap && !(welfareSnap instanceof Error)) setWelfare(welfareSnap);
  }, [onvo]);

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
      setRefreshMsg("福利状态已刷新");
    } catch (err) {
      setRefreshMsg(err instanceof Error ? err.message : "福利检查失败");
    } finally {
      await load();
      setRefreshing(false);
    }
  };

  const checkin = welfare?.checkin;
  const exchangeCard = welfare?.exchangeCard;
  const undoneBenefits = (welfare?.benefitTasks ?? []).filter((task) => task.stepStatus === 0 || task.stepStatus === 1);
  return <div className="task-panel">
    <div className="task-panel-head">
      <div className="task-summary">
        {!onvo && <span><strong>{summary?.checkedInDays ?? 0}</strong> 天签到记录</span>}
        <span><strong>{summary?.orders ?? 0}</strong> 条订单</span>
        <span><strong>{summary?.snapshots ?? 0}</strong> 次车况采样</span>
        <span><strong>{summary?.notifications ?? 0}</strong> 条通知</span>
      </div>
      <div className="task-actions">
        <button type="button" className="btn ghost needs-operate" onClick={() => void handleRefresh()} disabled={refreshing}>
          {refreshing ? "检查中…" : "刷新"}
        </button>
        {onOpenLog && <button type="button" className="btn secondary" onClick={onOpenLog}>完整运行日志</button>}
      </div>
    </div>
    {error && <p className="problem" role="alert">{error}</p>}
    {refreshMsg && <p className="muted task-refresh-msg" role="status">{refreshMsg}</p>}
    <div className="task-grid">
      {(onvo ? ONVO_TASKS : TASKS).map((task) => {
        const schedule = snapshot?.schedule[task.slot];
        const running = snapshot?.running[task.slot];
        const recent = snapshot?.logs.find((entry) => entry.slot === task.slot);
        return <section key={task.slot} className={`task-card${running ? " running" : ""}`}>
          <header>
            <div>
              <h3>{task.title}</h3>
              <p className="muted">{task.hint}</p>
            </div>
            <span className={`task-state${running ? " running" : ""}`}>{running ? "运行中" : "等待中"}</span>
          </header>
          <dl className="task-meta">
            <div><dt>下次执行</dt><dd>{schedule?.nextAt ? fmtLogTime(schedule.nextAt) : "—"}</dd></div>
            <div><dt>执行间隔</dt><dd>{duration(schedule?.intervalSec ?? null)}</dd></div>
            <div><dt>计划说明</dt><dd>{(onvo && task.slot === "welfare" ? "每 30 分钟读取一次" : schedule?.detail) || "未安排"}</dd></div>
          </dl>
          <footer className={`task-last ${recent?.level === "error" ? "error" : recent?.level === "success" ? "success" : ""}`}>
            <span>最近状态</span>
            {recent ? <p>{fmtLogTime(recent.at)} · {recent.message}</p> : <p className="muted">暂无记录</p>}
          </footer>
        </section>;
      })}
    </div>

    {onvo && <OnvoDaily welfare={welfare} />}
    <section className="task-welfare" aria-label="福利中心">
      <header className="task-welfare-head">
        <div>
          <h3>福利中心</h3>
          <p className="muted">
            {welfare?.at ? `最近检查 ${fmtTime(welfare.at)}` : onvo ? "登录后自动读取" : "登录后自动检查签到、积分任务与可领奖励"}
            {onvo && "。领取任务和做任务请在乐道 APP 里操作"}
          </p>
        </div>
        {checkin && <span className={`task-welfare-badge${checkin.checkedIn ? " done" : ""}`}>
          {checkin.checkedIn ? "今日已签到" : "今日未签到"}
        </span>}
      </header>
      {welfare?.error && <p className="problem task-welfare-error" role="alert">{welfare.error}</p>}
      {checkin && <dl className="task-welfare-stats">
        <div><dt>连续签到</dt><dd>{checkin.continuousDays} 天</dd></div>
        <div><dt>累计签到</dt><dd>{checkin.accumulateDays} 天</dd></div>
        <div><dt>可补签</dt><dd>{checkin.canCompensate ? "是" : "否"}</dd></div>
        <div><dt>可领奖励</dt><dd>{welfare?.claimable.length ?? 0} 项</dd></div>
        <div><dt>兑换卡</dt><dd>{exchangeCard ? `${exchangeCard.total} 张（普通 ${exchangeCard.normal} / 特殊 ${exchangeCard.special}）` : "—"}</dd></div>
      </dl>}
      {checkinHistory.length > 0 && <CheckinCalendar history={checkinHistory} />}
      {welfare?.claimable.length ? <div className="task-welfare-block">
        <h4>可领取奖励</h4>
        <ul className="task-welfare-list">
          {welfare.claimable.map((task) => <li key={task.recordId ?? task.id} className="claimable">
            <span>{task.reward || task.title}</span>
            <small className="muted">{task.title}</small>
          </li>)}
        </ul>
      </div> : null}
      {welfare?.tasks.length ? <div className="task-welfare-block">
        <h4>进行中的任务</h4>
        <ul className="task-welfare-list">
          {welfare.tasks.map((task) => <li key={task.id}>
            <span>{task.title}{task.reward ? ` · ${task.reward}` : ""}</span>
            <small className="muted">
              {task.statusLabel}
              {task.progress && task.progress.total != null
                ? ` · ${task.progress.finished ?? 0}/${task.progress.total}`
                : ""}
            </small>
          </li>)}
        </ul>
      </div> : null}
      {welfare?.squareTasks?.length ? <div className="task-welfare-block">
        <h4>福利广场任务</h4>
        <ul className="task-welfare-list">
          {welfare.squareTasks.map((task) => <li key={"sq-" + task.id}>
            <span>{task.title}</span>
            <small className="muted">
              {task.progress && task.progress.total != null ? `${task.progress.finished ?? 0}/${task.progress.total} · ` : ""}
              {task.statusLabel}
            </small>
          </li>)}
        </ul>
      </div> : null}
      {undoneBenefits.length ? <div className="task-welfare-block">
        <h4>福利中心任务（进行中）</h4>
        <ul className="task-welfare-list">
          {undoneBenefits.slice(0, 10).map((task, index) => <li key={`benefit-${task.recordId ?? task.id}-${index}`}>
            <span>{task.title}{task.reward ? " · " + task.reward : ""}</span>
            <small className="muted">{task.statusLabel}</small>
          </li>)}
        </ul>
      </div> : null}
      {onvo && welfare && !welfare.tasks.length && <div className="task-welfare-block">
        <h4>进行中的任务</h4>
        <p className="muted">现在没有。</p>
      </div>}
      {welfare?.finished?.length ? <div className="task-welfare-block">
        <h4>最近结束的任务</h4>
        <ul className="task-welfare-list">
          {welfare.finished.slice(0, 8).map((task) => <li key={task.recordId ?? task.id}>
            <span>{task.title}{task.reward ? ` · ${task.reward}` : ""}</span>
            <small className="muted">{task.statusLabel}{task.finishedAt ? ` · ${new Date(task.finishedAt).toLocaleDateString("zh-CN")} 完成` : ""}</small>
          </li>)}
        </ul>
      </div> : null}
      {welfare?.boxes.length ? <div className="task-welfare-block">
        <h4>盲盒</h4>
        <ul className="task-welfare-list">
          {welfare.boxes.map((box) => <li key={box.planId}>
            <span>{box.reward || box.title}</span>
            <small className="muted">{box.title} · {box.recordStatus === 1 ? "已发放" : "待领取"}</small>
          </li>)}
        </ul>
      </div> : null}
      {!onvo && welfare?.auto.openedBoxes.length ? <div className="task-welfare-block">
        <h4>最近开出的奖品</h4>
        <ul className="task-welfare-list">
          {welfare.auto.openedBoxes.slice(-5).reverse().map((box, index) => <li key={`${box.planId}-${box.at}-${index}`}>
            <span>{box.prize}</span>
            <small className="muted">
              {box.received ? "已发放" : box.prizeType === "mall" || box.prizeType === "car_mall" ? "需在 App 填写地址" : "未发放"}
              {box.at ? ` · ${fmtLogTime(box.at)}` : ""}
            </small>
          </li>)}
        </ul>
      </div> : null}
      {welfare?.center && (welfare.center.credit !== null || welfare.center.tasks.length > 0) ? <div className="task-welfare-block">
        <h4>任务中心</h4>
        <dl className="task-welfare-stats">
          <div><dt>积分余额</dt><dd>{welfare.center.credit ?? "—"}</dd></div>
          <div><dt>任务</dt><dd>{welfare.center.tasks.length} 个</dd></div>
          <div><dt>可领取</dt><dd>{welfare.center.tasks.filter((task) => task.state === "claimable").length} 项</dd></div>
          <div><dt>进行中</dt><dd>{welfare.center.tasks.filter((task) => task.state === "in_progress").length} 项</dd></div>
        </dl>
        {nearestMedal(welfare.center.medals) && <p className="muted">
          最近勋章：{nearestMedal(welfare.center.medals)!.awardName || nearestMedal(welfare.center.medals)!.name}
          （还差 {nearestMedal(welfare.center.medals)!.remainDays} 天）
        </p>}
        <ul className="task-welfare-list">
          {welfare.center.tasks
            .filter((task) => task.state === "claimable" || task.state === "in_progress" || task.state === "todo")
            .slice(0, 8)
            .map((task) => <li key={`${task.source}-${task.id}`}>
              <span>{task.title}{task.award ? ` · ${task.award}` : ""}</span>
              <small className="muted">
                {task.source} · {CENTER_STATE_LABELS[task.state]}
                {task.total ? ` · ${task.finished ?? 0}/${task.total}` : ""}
                {task.endAt ? ` · ${fmtTime(task.endAt)} 截止` : ""}
              </small>
            </li>)}
        </ul>
      </div> : null}
      {welfare?.auto.lastAction && <p className="muted task-welfare-action">
        最近自动动作：{welfare.auto.lastAction}
        {welfare.auto.lastActionAt ? ` · ${fmtLogTime(welfare.auto.lastActionAt)}` : ""}
      </p>}
    </section>

    {snapshot && <p className="muted task-foot">记录来自 {(onvo ? ONVO_TASKS : TASKS).map((task) => SLOT_LABELS[task.slot]).join(" / ")} 自动任务，最近更新 {fmtLogTime(snapshot.at)}。</p>}
  </div>;
}
