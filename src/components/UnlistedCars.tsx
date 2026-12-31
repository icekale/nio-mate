import { useState } from "react";
import { ownLevel, reaches } from "../../apps/web/access.js";
import { saveCompanion } from "../lib/companions";
import { chargeText, periodTotal, type VehicleEntry } from "../lib/statistics";

const number = (value: number) => value.toLocaleString("zh-CN", { maximumFractionDigits: 0 });
const month = (day: string) => day.slice(0, 7).replace("-", "/");

/** 有哪些记录，好让车主认出是哪辆车 */
function about({ statistics }: VehicleEntry): string {
  const total = periodTotal(statistics, "");
  const [first, last] = [statistics.days[0], statistics.days.at(-1)].map(row => row && month(row.day));
  return [
    total.swapCount > 0 && `换电 ${number(total.swapCount)} 次`, total.chargeCount > 0 && `充电 ${chargeText(total)}`,
    total.driveDistanceKm > 0 ? `${number(total.driveDistanceKm)} km` : "没有行程", first && (first === last ? first : `${first} – ${last}`),
  ].filter(Boolean).join("，");
}

/** 不在账号里、但有记录的车，可以不计入合计。没有时不显示 */
export function UnlistedCars({ cars, onSaved }: { cars: VehicleEntry[]; onSaved: () => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  if (!cars.length) return null;
  const save = async (key: string, leftOut: boolean) => {
    setBusy(true);
    setProblem("");
    try {
      await saveCompanion(key, { leftOut });
      await onSaved();
    } catch (err) {
      setProblem(err instanceof Error ? err.message : "保存失败");
    } finally { setBusy(false); }
  };
  return <section className="unlisted-cars" aria-label="不在账号里的车">
    <p className="stat-note">下面的车不在账号里，但有它的记录：可能是以前的车，也可能用你的账号给别人的车换过电。</p>
    {cars.map(car => <div key={car.key ?? car.name}>
      <span><b>{car.name}</b><small>{about(car)}{car.leftOut && "，没有计入合计"}</small></span>
      {car.key && reaches(ownLevel(), "operate") && <button type="button" className="btn" disabled={busy} aria-label={`${car.name}：${car.leftOut ? "计入合计" : "不计入合计"}`}
        onClick={() => void save(car.key!, !car.leftOut)}>{car.leftOut ? "计入合计" : "不计入合计"}</button>}
    </div>)}
    {problem && <p className="problem" role="alert">{problem}</p>}
  </section>;
}
