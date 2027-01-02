import { t } from "../../apps/web/i18n.js";
import { useEffect, useState } from "react";

/** 页面数据：`stamps` 变化时重新读取，读取期间保留旧内容 */
export function useLoaded<T>(load: () => Promise<T>, ...stamps: unknown[]): { data: T | null; error: string } {
  const [state, setState] = useState<{ data: T | null; error: string }>({ data: null, error: "" });
  useEffect(() => {
    let current = true;
    load().then(data => { if (current) setState({ data, error: "" }); })
      .catch((err: unknown) => { if (current) setState(prev => ({ ...prev, error: err instanceof Error ? err.message : t`读取失败` })); });
    return () => { current = false; };
    // `load` 每次渲染都是新函数，只跟随 stamps
  }, stamps);
  return state;
}

/** 还没有内容时占着页面；已经有内容的只提示一句，页面上选好的、填了一半的都留着 */
export function LoadNote({ error, kept }: { error: string; kept?: boolean }) {
  if (error) return <p className="problem" role="alert">{error}{kept && t`。下面是上次读到的内容`}</p>;
  return kept ? null : <p className="muted" role="status">{t`正在读取…`}</p>;
}

/** 横条列表；`share` 为条长占比（0–1），`now` 为现在所在的一档，其余的颜色变浅 */
export function Bars({ rows }: { rows: Array<{ label: string; value: string; share: number; tone?: string; now?: boolean }> }) {
  return <ul className="bar-list">
    {rows.map(row => <li key={row.label} aria-current={row.now || undefined}><span>{row.label}</span><i><b className={row.tone} style={{ width: `${Math.max(0, Math.min(1, row.share)) * 100}%` }} /></i><small>{row.value}</small></li>)}
  </ul>;
}

/** 24 小时分布 */
export function HourChart({ hours, label }: { hours: number[]; label: string }) {
  const most = Math.max(1, ...hours);
  const peak = hours.indexOf(Math.max(...hours));
  return <div className="hour-chart" role="img" aria-label={t`${label}，${peak} 点最多，共 ${hours[peak]} 次`}>
    {hours.map((count, hour) => <i key={hour} style={{ height: `${count / most * 100}%` }} title={t`${hour} 点：${count} 次`} />)}
    {[0, 6, 12, 18, 23].map(hour => <span key={hour} style={{ gridColumn: hour + 1 }}>{hour}</span>)}
  </div>;
}
