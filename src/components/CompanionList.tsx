import { t } from "../../apps/web/i18n.js";
import type { Companion } from "../lib/companions";
import { monthName } from "../lib/companions";
import { CarPicture } from "./CarPicture";

/** 「我的账号」里的老伙伴，点一位就去看它的记录 */
export function CompanionList({ cars, onLook }: { cars: Companion[]; onLook: (car: Companion) => void }) {
  if (!cars.length) return null;
  return <section className="stat-chart companion-list" aria-label={t`老伙伴`}>
    <h2>{t`老伙伴`}</h2>
    <p className="stat-note">{t`已经不在账号里的车，以前的记录都还在。`}</p>
    {cars.map(car => <button key={car.key} type="button" onClick={() => onLook(car)}>
      <CarPicture car={{ name: car.name ?? undefined, model: car.model ?? undefined, image: car.image ?? undefined }} small decorative />
      <span>{car.name ?? t`还没起名字`}</span>
      <small>{monthName(car.firstAt)} – {monthName(car.lastAt)}</small>
    </button>)}
  </section>;
}
