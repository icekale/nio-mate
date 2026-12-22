import { useCallback, useEffect, useState } from "react";
import { fetchRuntimeLog, SLOT_LABELS, type FetchLogSnapshot, type FetchLogSlot } from "../lib/fetch-log";
import { fetchAnalyticsSummary, type AnalyticsSummary } from "../lib/checkin-history";
import { fmtLogTime } from "../lib/vehicle";

interface TaskDef {
  slot: Exclude<FetchLogSlot, "system">;
  title: string;
  hint: string;
}

const TASKS: TaskDef[] = [
  { slot: "vehicle", title: "车辆同步", hint: "车况、行程与充电数据" },
  { slot: "change", title: "订单同步", hint: "服务订单与换电记录" },
  { slot: "checkin", title: "积分签到", hint: "每日自动签到或状态查询" },
  { slot: "stock_watch", title: "库存提醒", hint: "关注车型与库存变化" },
];

function duration(sec: number | null): string {
  if (!sec) return "—";
  if (sec < 60) return `${Math.round(sec)}s`;
  if (sec < 3600) return `${Math.round(sec / 60)} 分钟`;
  if (sec < 86400) return `${(sec / 3600).toFixed(1)} 小时`;
  return `${(sec / 86400).toFixed(1)} 天`;
}

export function TaskPanel({ onOpenLog }: { onOpenLog?: () => void }) {
  const [snapshot, setSnapshot] = useState<FetchLogSnapshot | null>(null);
  const [summary, setSummary] = useState<AnalyticsSummary | null>(null);
  const [error, setError] = useState("");

  const load = useCallback(async () => {
    const [next, stats] = await Promise.all([fetchRuntimeLog(), fetchAnalyticsSummary()]);
    if (!next) setError("无法读取任务状态，请确认后台服务正在运行。");
    else { setError(""); setSnapshot(next); }
    if (stats) setSummary(stats);
  }, []);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => { if (!document.hidden) void load(); }, 4000);
    return () => window.clearInterval(timer);
  }, [load]);

  return <div className="task-panel">
    <div className="task-panel-head">
      <div className="task-summary">
        <span><strong>{summary?.checkinDays ?? 0}</strong> 天签到记录</span>
        <span><strong>{summary?.orders ?? 0}</strong> 条订单</span>
        <span><strong>{summary?.snapshots ?? 0}</strong> 次车况采样</span>
        <span><strong>{summary?.notifications ?? 0}</strong> 条通知</span>
      </div>
      <div className="task-actions">
        <button type="button" className="btn ghost" onClick={() => void load()}>刷新</button>
        {onOpenLog && <button type="button" className="btn secondary" onClick={onOpenLog}>完整运行日志</button>}
      </div>
    </div>
    {error && <p className="problem" role="alert">{error}</p>}
    <div className="task-grid">
      {TASKS.map((task) => {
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
            <div><dt>计划说明</dt><dd>{schedule?.detail || "未安排"}</dd></div>
          </dl>
          <footer className={`task-last ${recent?.level === "error" ? "error" : recent?.level === "success" ? "success" : ""}`}>
            <span>最近状态</span>
            {recent ? <p>{fmtLogTime(recent.at)} · {recent.message}</p> : <p className="muted">暂无记录</p>}
          </footer>
        </section>;
      })}
    </div>
    {snapshot && <p className="muted task-foot">记录来自 {SLOT_LABELS.vehicle} / {SLOT_LABELS.change} / {SLOT_LABELS.checkin} / {SLOT_LABELS.stock_watch} 自动任务，最近更新 {fmtLogTime(snapshot.at)}。</p>}
  </div>;
}
