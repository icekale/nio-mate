import { t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import type { ReactNode } from "react";
import { may } from "../../apps/web/access.js";
import { socText } from "../../apps/web/modules/core.js";
import { carFacts, stateLine } from "../../apps/web/car-status.js";
import { workspaceKey } from "../lib/local-api";
import type { NioCar } from "../lib/nio-account";
import { fmtTime, type VehicleResponse } from "../lib/vehicle";
import { useVehiclePhotos } from "../lib/vehicle-photos";
import { CarPicture } from "./CarPicture";
import { OwnPhotos } from "./OwnPhotos";

export type HeroAction = "vehicle" | "change" | "token" | "log" | "settings";

const HERO_ACTIONS: Array<{ id: HeroAction; label: string; icon: ReactNode }> = [
  {
    id: "vehicle",
    label: t`刷新车辆`,
    icon: <path d="M20 12a8 8 0 1 1-2.34-5.66M20 4v5h-5" />,
  },
  { id: "change", label: t`刷新换电`, icon: <path d="M4 7h13l-3-3M20 17H7l3 3" /> },
  {
    id: "token",
    label: window.nioAccount || workspaceKey ? t`我的账号` : t`导入与授权`,
    icon: (
      <>
        <circle cx="8" cy="15" r="4" />
        <path d="M11 12l9-9M17 6l3 3" />
      </>
    ),
  },
  { id: "log", label: t`运行日志`, icon: <path d="M5 5h14M5 10h14M5 15h9M5 20h6" /> },
  {
    id: "settings",
    label: t`数据同步`,
    icon: (
      <>
        <path d="M4 7h10M18 7h2M4 17h4M12 17h8" />
        <circle cx="16" cy="7" r="2" />
        <circle cx="10" cy="17" r="2" />
      </>
    ),
  },
];

export function Actions({ busy, onAction }: { busy?: string | null; onAction: (action: HeroAction) => void }) {
  // 网页版和 Mac 应用的标题旁边已经有刷新车况的按钮
  const shown = HERO_ACTIONS.filter(({ id }) => may(id === "vehicle" || id === "change" ? "operate" : "admin") && (id !== "vehicle" || (!window.nioAccount && !workspaceKey)));
  return shown.length > 0 && <div className="hero-actions">
    {shown.map(({ id, label, icon }) => <button key={id} type="button" className={`hero-action${id === "vehicle" ? " primary" : ""}`}
      disabled={(id === "vehicle" || id === "change") && !!busy} onClick={() => onAction(id)}>
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.9} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">{icon}</svg>
      {busy === id ? "…" : label}
    </button>)}
  </div>;
}

/** 电量、续航和车的图片，下面一排写六项车况。只有不登录账号的独立页面（App.tsx）还用，其他地方是概览 */
export function VehicleHero({ data, car, busy, onAction }: {
  data: VehicleResponse;
  car?: Partial<NioCar>;
  busy?: string | null;
  /** 有它时在最下面列出几个按钮，紧凑视图用 */
  onAction?: (action: HeroAction) => void;
}) {
  const photos = useVehiclePhotos();
  const { soc, remaining_range: range, remaining_actual_range: actual, sample_time: sampled } = data.data.status.soc_status;
  const known = (km: number | undefined) => typeof km === "number" && Number.isFinite(km);
  return <section className="vehicle-hero">
    <div className="hero-top">
      <div className="hero-readings">
        <p className="hero-soc"><b>{socText(soc)}</b><small>%</small></p>
        <p className="hero-range">
          {known(range) && <span>{say`${<strong>{range}</strong>} km 标准续航`}</span>}
          {known(actual) && <span>{say`${<strong>{actual}</strong>} km 实际续航`}</span>}
        </p>
        <div className="hero-bar" aria-hidden="true"><i style={{ width: `${Math.max(0, Math.min(100, soc || 0))}%` }} /></div>
        <p className="hero-state">
          <span>{stateLine(data)}</span>
          {sampled > 0 && <span>{t`采样于 ${fmtTime(sampled)}`}</span>}
        </p>
      </div>
      <div className="hero-picture">
        {photos && Object.values(photos).some(Boolean) ? <OwnPhotos photos={photos} /> : <CarPicture car={car} />}
      </div>
    </div>
    <dl className="hero-facts">
      {carFacts(data).map(({ label, value, warn }) => <div key={label} className={warn ? "warn" : undefined}><dt>{label}</dt><dd>{value}</dd></div>)}
    </dl>
    {onAction && <Actions busy={busy} onAction={onAction} />}
  </section>;
}
