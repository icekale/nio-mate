import { t } from "../../apps/web/i18n.js";
import { useEffect, type ReactNode } from "react";
import { IconEyeOff, IconJson } from "./icons";

function Tool({ label, className = "", icon, onClick }: { label: string; className?: string; icon: ReactNode; onClick: () => void }) {
  return <button type="button" className={`card-tool-btn ${className}`.trim()} title={label} aria-label={label} onClick={onClick}>{icon}</button>;
}

/** 卡片右上角能做的事；`handle` 是拖动用的手柄 */
export interface CardTools { handle?: ReactNode; onHide?: () => void; onShowRvs?: () => void }

/** 车况和订单卡片的外框 */
export function DashCard({ icon, title, badge, extra, tools: { handle, onHide, onShowRvs } = {}, children }: {
  icon: ReactNode;
  title: string;
  /** 右上角的状态 */
  badge?: ReactNode;
  /** 写在状态前面的一句 */
  extra?: ReactNode;
  tools?: CardTools;
  children: ReactNode;
}) {
  return <section className="dash-card">
    <header className="dash-card-head">
      <div className="dash-card-title"><span className="dash-card-icon">{icon}</span><h2>{title}</h2></div>
      <div className="dash-card-head-right">
        <div className="card-tools">
          {onShowRvs && <Tool label={t`查看 RVS 原始数据`} icon={<IconJson />} onClick={onShowRvs} />}
          {onHide && <Tool label={t`隐藏此卡片`} className="needs-operate" icon={<IconEyeOff />} onClick={onHide} />}
          {handle}
        </div>
        {extra}
        {badge}
      </div>
    </header>
    <div className="dash-card-body">{children}</div>
  </section>;
}

export function RowItem({ label, value }: { label: string; value: ReactNode }) {
  return <div className="row-item"><span className="row-item-label">{label}</span><span className="row-item-value">{value}</span></div>;
}

export type PillTone = "neutral" | "dark" | "success" | "warning" | "danger";
export function StatusPill({ tone = "neutral", children }: { tone?: PillTone; children: ReactNode }) {
  return <span className={`status-pill status-pill-${tone}`}>{children}</span>;
}

/** 弹出的框打开着时，按 Esc 关掉 */
export function useEscape(onClose: () => void, open = true) {
  useEffect(() => {
    if (!open) return;
    const onKey = ({ key }: KeyboardEvent) => { if (key === "Escape") onClose(); };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose, open]);
}
