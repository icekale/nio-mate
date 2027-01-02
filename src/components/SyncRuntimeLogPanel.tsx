import { fromServer, t } from "../../apps/web/i18n.js";
import { useCallback, useEffect, useMemo, useState } from "react";
import {
  extractRawResponse, fetchRuntimeLog, formatApiRequest, formatLogDetailRows, formatRawJson, logMessageBody, resolveEntryDetail, SLOT_LABELS,
  type FetchLogEntry, type FetchLogSnapshot,
} from "../lib/fetch-log";
import { changePollLabel } from "../lib/poll-schedule";
import type { Block } from "../lib/rvs-normalize";
import { say } from "../lib/say";
import { fmtLogTime, nearTime } from "../lib/vehicle";

const TASKS = ["vehicle", "change", "checkin", "welfare", "stock_watch"] as const;

/** 每个任务下次什么时候读 */
const NextReads = ({ schedule, running }: FetchLogSnapshot) => <ul className="next-reads">
  {TASKS.map(task => {
    const { nextAt, intervalSec, detail } = schedule[task];
    return <li key={task}><strong>{SLOT_LABELS[task]}</strong> {running[task] ? t`拉取中…` : nextAt ? nearTime(nextAt) : t`没有安排`}
      {!!intervalSec && <small>{changePollLabel(intervalSec)}</small>}
      {detail && <small>{fromServer(detail)}</small>}</li>;
  })}
</ul>;

function Detail({ detail }: { detail: Block }) {
  const request = formatApiRequest(detail), raw = formatRawJson(extractRawResponse(detail)), paired = detail.pairedMessage as string | undefined;
  return <div className="runtime-log-detail-panel">
    {paired && <p className="runtime-log-detail-note muted">{t`关联记录：${paired}`}</p>}
    {request && <details className="runtime-log-detail-request"><summary>{t`API 请求`}</summary><pre className="runtime-log-api-request">{request}</pre></details>}
    <details className="runtime-log-detail-summary">
      <summary>{t`拉取详情`}</summary>
      <dl className="runtime-log-detail-dl">
        {formatLogDetailRows(detail).map(({ label, value }) => <div key={label} className="runtime-log-detail-row"><dt>{label}</dt><dd>{value}</dd></div>)}
      </dl>
    </details>
    {raw ? <details className="runtime-log-detail-raw"><summary>{t`完整 API 响应`}</summary><pre>{raw}</pre></details>
      : !!detail.rawDropped && <p className="runtime-log-detail-note muted">{t`完整的 API 响应只保留每种任务最近的 5 次。`}</p>}
  </div>;
}

/** 一条日志；`detail` 为 null 的点不开 */
function Entry({ entry: { at, slot, level, message }, detail, open, onToggle }: { entry: FetchLogEntry; detail: Block | null; open: boolean; onToggle: () => void }) {
  return <li className={`runtime-log-item runtime-log-${level}${detail ? " runtime-log-item-clickable" : ""}${open ? " runtime-log-item-expanded" : ""}`}>
    <button type="button" className="runtime-log-item-btn" disabled={!detail} aria-expanded={open} onClick={onToggle}>
      <span className="runtime-log-time">{fmtLogTime(at)}</span>
      <span className="runtime-log-slot">[{SLOT_LABELS[slot] ?? slot}]</span>
      <span className="runtime-log-msg">{logMessageBody(slot, message)}</span>
      {detail && <span className="runtime-log-chevron" aria-hidden="true" />}
    </button>
    {open && detail && <Detail detail={detail} />}
  </li>;
}

/** 运行日志。开着时每 15 秒看一次有没有新的 */
export function SyncRuntimeLogPanel() {
  /** 读到过的留着，这次没有读到时仍然显示 */
  const [log, setLog] = useState<FetchLogSnapshot>();
  const [failed, setFailed] = useState(false);
  const [opened, setOpened] = useState("");
  const read = useCallback(async () => {
    if (document.hidden) return;
    const next = await fetchRuntimeLog();
    setFailed(!next);
    if (next) setLog(next);
  }, []);
  useEffect(() => {
    void read();
    const timer = setInterval(read, 15_000);
    document.addEventListener("visibilitychange", read);
    return () => { clearInterval(timer); document.removeEventListener("visibilitychange", read); };
  }, [read]);
  const rows = useMemo(() => log?.logs.map((entry, i) => ({ entry, detail: resolveEntryDetail(entry, log.logs, i, log.running) })), [log]);

  return <div className="runtime-log-embedded"><div className="runtime-log-body">
    {!log && !failed && <p className="muted">{t`加载中…`}</p>}
    {failed && <div className="alert alert-danger">{t`读不到运行日志，稍后会再试`}</div>}
    {log && rows && <>
      <section><h3>{t`下次读取`}</h3><NextReads {...log} /></section>
      <section className="runtime-log-list-wrap">
        <h3>{say`最近记录${<span className="runtime-log-count muted">{t`${log.logCount ?? rows.length} / ${log.logLimit ?? 500} 条`}</span>}`}</h3>
        <p className="runtime-log-hint muted">{t`点击记录展开详情`}</p>
        <div className="runtime-log-list-scroll runtime-log-list-scroll-embedded">
          {rows.length ? <ul className="runtime-log-list">{rows.map(({ entry, detail }) => <Entry key={entry.id} entry={entry} detail={detail}
            open={opened === entry.id} onToggle={() => setOpened(opened === entry.id ? "" : entry.id)} />)}</ul> : <p className="muted">{t`暂无日志，等待首次定时拉取…`}</p>}
        </div>
      </section>
    </>}
  </div></div>;
}
