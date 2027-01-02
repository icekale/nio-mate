import { t } from "../../apps/web/i18n.js";
import type { Block } from "../lib/rvs-normalize";
import { useEscape } from "./ui";

/** 一份原始数据，照 JSON 写出来，可以复制 */
export function RawDataDialog({ title, data, onClose }: { title: string; data: Block; onClose: () => void }) {
  const json = JSON.stringify(data, null, 2);
  useEscape(onClose);
  return <div className="card-rvs-overlay" role="presentation" onClick={onClose}>
    <div className="card-rvs-dialog" role="dialog" aria-modal="true" aria-labelledby="card-rvs-title" onClick={event => event.stopPropagation()}>
      <header className="card-rvs-head">
        <h3 id="card-rvs-title">{title}</h3>
        <div className="card-rvs-actions">
          <button type="button" className="btn ghost btn-sm" onClick={() => void navigator.clipboard.writeText(json)}>{t`复制 JSON`}</button>
          <button type="button" className="card-tool-btn" aria-label={t`关闭`} onClick={onClose}>×</button>
        </div>
      </header>
      <pre className="card-rvs-pre">{json}</pre>
    </div>
  </div>;
}
