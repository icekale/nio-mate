import { t } from "../../apps/web/i18n.js";
import { useEffect, useState } from "react";

interface Car { id: string; name: string }

/** 每辆车一个开关；`value` 是暂停的车辆 id，逗号分隔。没有登录时不显示 */
export function PausedCars({ value, disabled, onChange }: { value: string; disabled: boolean; onChange: (value: string) => void }) {
  const [cars, setCars] = useState<Car[]>([]);
  useEffect(() => {
    let current = true;
    fetch("/api/session").then(res => res.json())
      .then((body: { session?: { vehicles?: Car[] } | null }) => { if (current) setCars(body.session?.vehicles ?? []); })
      .catch(() => { /* 读不到车辆时不显示开关，其他设置照常使用 */ });
    return () => { current = false; };
  }, []);
  if (!cars.length) return null;
  const paused = value.split(",").map(id => id.trim()).filter(Boolean);
  return <fieldset className="paused-cars">
    <legend>{t`自动读取的车辆`}</legend>
    {cars.map((car, i) => <label key={car.id} className="row checkin-switch">
      <input type="checkbox" role="switch" checked={!paused.includes(car.id)} disabled={disabled}
        onChange={event => onChange((event.target.checked ? paused.filter(id => id !== car.id) : [...paused, car.id]).join(","))} />
      <span>{car.name}{cars.filter(other => other.name === car.name).length > 1 ? ` · ${i + 1}` : ""}
        {paused.includes(car.id) && <small className="env-field-hint">{t`已暂停，不再自动读取`}</small>}</span>
    </label>)}
    <p className="muted api-hint">{t`暂时不用的车可以关闭，已有记录都会保留。暂停期间的行程、充电和提醒不会记录，恢复后也不会补上；换电订单照常同步。手动刷新仍会读取一次。`}</p>
  </fieldset>;
}
