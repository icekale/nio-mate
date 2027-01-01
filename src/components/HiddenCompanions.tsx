import { t } from "../../apps/web/i18n.js";
import { useState } from "react";
import { fetchCompanions, saveCompanion } from "../lib/companions";
import { nameVehicles } from "../lib/statistics";
import { useLoaded } from "./SimpleCharts";

/** 隐藏了的老伙伴，可以重新列在「我的账号」里。没有时不显示 */
export function HiddenCompanions() {
  const [saved, setSaved] = useState(0);
  const { data } = useLoaded(fetchCompanions, saved);
  const [problem, setProblem] = useState("");
  const hidden = nameVehicles(data ?? []).filter(car => car.hidden);
  if (!hidden.length) return null;
  return <fieldset className="paused-cars">
    <legend>{t`隐藏的老伙伴`}</legend>
    {hidden.map(car => <div key={car.key} className="row">
      <span>{car.name}</span>
      <button type="button" className="btn" onClick={() => saveCompanion(car.key, { hidden: false })
        .then(() => { setProblem(""); setSaved(count => count + 1); }, (err: Error) => setProblem(err.message))}>{t`重新显示`}</button>
    </div>)}
    {problem && <p className="problem" role="alert">{problem}</p>}
  </fieldset>;
}
