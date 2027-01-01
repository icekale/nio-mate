import { t } from "../../apps/web/i18n.js";
import { useEffect, useState } from "react";
import { lookingBack } from "../../apps/web/access.js";
import { importView, type ImportProgress } from "../../apps/web/modules/core.js";
import { getJson } from "../lib/battery";

const AGAIN_MS = 60_000;

/** 导入以前的记录的进度，都读完后不显示；`brief` 只写一句 */
export function ImportCard({ brief }: { brief?: boolean }) {
  const [progress, setProgress] = useState<ImportProgress | null>(null);
  useEffect(() => {
    // 老伙伴不会再有新的记录
    if (lookingBack()) return;
    let timer = 0;
    let current = true;
    // 旧版服务器没有这个接口；读不到时留着上次的
    const load = () => getJson<ImportProgress | null>("/api/import-progress", "progress").catch(() => undefined).then(next => {
      if (!current) return;
      if (next !== undefined) setProgress(next);
      if (next !== null) timer = window.setTimeout(load, AGAIN_MS);
    });
    void load();
    return () => { current = false; clearTimeout(timer); };
  }, []);
  const view = importView(progress);
  if (!view) return null;
  if (brief) return <p className="stat-note" role="status">{t`正在导入以前的记录，${view.left}，这里的数字会继续增加。`}</p>;
  return <section className="import-card" aria-labelledby="import-title">
    <header><h2 id="import-title">{t`正在导入以前的记录`}</h2><span>{view.left}</span></header>
    <p>{view.note}</p>
    <ol>{view.steps.map((step, i) => <li key={step.name}>{step.name}<span>{step.state}</span>
      {i === 3 && view.share !== null && <progress max={1} value={view.share} aria-label={step.name} />}</li>)}</ol>
  </section>;
}
