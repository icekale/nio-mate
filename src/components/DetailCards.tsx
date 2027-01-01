import { pageLabels, type PageId } from "../../apps/web/nav.js";
import type { Group } from "../lib/details";
import { degrees, tyreReadings, type TyreReading } from "../lib/vehicle-display";

function Tyres({ tyres }: { tyres: TyreReading[] }) {
  return <dl className="detail-tyres">
    {tyres.map(({ label, press, temp, warn }) => <div key={label} className={warn ? "warn" : undefined}>
      <dt>{label}</dt>
      <dd><b>{press === null ? "—" : `${press.toFixed(1)} bar`}</b><small>{degrees(temp, "°C")}</small></dd>
    </div>)}
  </dl>;
}

/** 合并后的几张卡片，右上角可以打开对应的页面；`allowed` 是这台设备能打开的 */
export function DetailCards({ groups, tyres, allowed, navigate }: {
  groups: Group[];
  tyres?: Record<string, number>;
  allowed: (page: PageId) => boolean;
  navigate: (page: PageId) => void;
}) {
  return <div className="detail-box"><div className="detail-grid">
    {groups.map(({ id, title, rows, page }) => <section key={id} className="detail-card">
      <header>
        <h2>{title}</h2>
        {page && allowed(page) && <button type="button" className="detail-link" onClick={() => navigate(page)}>{pageLabels[page]}</button>}
      </header>
      {id === "tyres" ? <Tyres tyres={tyreReadings(tyres)} /> : <dl>
        {rows.map(({ label, value, warn, href }) => <div key={label} className={warn ? "warn" : undefined}>
          <dt>{label}</dt><dd>{href ? <a href={href} target="_blank" rel="noreferrer">{value}</a> : value}</dd>
        </div>)}
      </dl>}
    </section>)}
  </div></div>;
}
