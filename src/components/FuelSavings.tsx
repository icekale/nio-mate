import { locale, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useState, type FormEvent } from "react";
import { petrolCar, petrolPrice, type FuelSavings as Savings } from "../lib/cost";
import type { FixedCosts } from "../lib/fixed-costs";
import { localFetch } from "../lib/local-api";
import type { FuelPrice, VehicleEntry } from "../lib/statistics";

const money = (value: number) => `¥${value.toLocaleString(locale, { maximumFractionDigits: 0 })}`;
const distance = (km: number) => `${km.toLocaleString(locale, { maximumFractionDigits: 0 })} km`;
const dayName = (day: string) => t`${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;

/** 同样的里程开油车要多少油费。对比的车按车型、油价按省份自动取，车主可以改，每辆车分开 */
export function FuelSavings({ vehicle, saved, prices, savings, today, onSaved }: {
  vehicle: VehicleEntry; saved: FixedCosts; prices: FuelPrice; savings: Savings | null; today: string; onSaved: (costs: FixedCosts) => Promise<void>;
}) {
  const { fuel } = saved;
  const [liters, setLiters] = useState(String(fuel?.litersPer100Km ?? ""));
  const [price, setPrice] = useState(String(fuel?.pricePerLiter ?? ""));
  const [province, setProvince] = useState(fuel?.province ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const entered = (text: string) => text.trim() ? Number(text) : null;
  const next = { litersPer100Km: entered(liters), pricePerLiter: entered(price), province: province || null };
  const changed = next.litersPer100Km !== (fuel?.litersPer100Km ?? null) || next.pricePerLiter !== (fuel?.pricePerLiter ?? null)
    || next.province !== (fuel?.province ?? null);

  const other = petrolCar(vehicle);
  const used = fuel?.litersPer100Km ?? other?.liters;
  const perLiter = petrolPrice(vehicle.statistics, today);
  const missing = [...(used ? [] : [t`油耗`]), ...(perLiter === null ? [prices.provinces.length && !prices.province ? t`省份` : t`油价`] : [])];

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (![next.litersPer100Km, next.pricePerLiter].every(value => value === null || value > 0 && value <= 50)) return setError(t`油耗和油价要在 0 到 50 之间`);
    setBusy(true);
    setError("");
    const costs = { ...saved, fuel: Object.values(next).some(value => value !== null) ? next : null };
    try {
      const res = await localFetch("/api/fixed-costs", {
        method: "PUT", headers: { "Content-Type": "application/json" },
        body: JSON.stringify(costs),
      });
      const body = (await res.json().catch(() => ({}))) as { error?: string };
      if (!res.ok) throw new Error(body.error || t`保存失败 (${res.status})`);
      await onSaved(costs);
    } catch (err) {
      setError(err instanceof Error ? err.message : t`保存失败`);
    } finally { setBusy(false); }
  };
  const less = savings ? savings.fuel - savings.energy : 0;

  return <section className="stat-chart cost-review">
    <h2>{t`省下的油费`}</h2>
    {savings ? <>
      <p className="cost-total"><strong>{money(Math.abs(less))}</strong>
        <span className="stat-note">{t`${less < 0 ? t`比开油车多花` : t`比开油车少花`}，从 ${dayName(savings.from)}的行程算起${savings.cars.length > 1 ? t`，${savings.cars.length} 辆车合计` : ""}${savings.left.length ? t`，不含${savings.left.map(name => t`「${name}」`).join("")}，还不知道它对比的油耗或油价` : ""}`}</span></p>
      <dl>
        <div><dt>{t`同样里程的油费`}</dt><dd>{money(savings.fuel)}<small>{distance(savings.km)}</small>{savings.cars.length > 1 && savings.cars.map(car => <small key={car.name}>{car.name} {distance(car.km)}</small>)}</dd></div>
        <div><dt>{t`实际补能花费`}</dt><dd>{money(savings.energy)}</dd></div>
        {savings.steady && <div><dt>{t`每百公里`}</dt><dd>{less < 0 ? t`多花` : t`省`} ¥{(Math.abs(less) / savings.km * 100).toFixed(1)}</dd></div>}
        {savings.rent > 0 && <div><dt>{t`同期电池租金`}</dt><dd>{money(savings.rent)}<small>{t`没有从省下的钱里扣`}</small></dd></div>}
      </dl>
      {!savings.steady && <p className="stat-note">{t`里程还少，一两次补能就会让结果变化很大。`}</p>}
      {savings.unlistedKm > 0 && <p className="stat-note">{t`其中最早的 ${distance(savings.unlistedKm)} 只有每天的里程，那时的充电没有记录，花费只含换电，实际省得更少。`}</p>}
      {savings.missing > 0 && <p className="stat-note">{t`有些补能没有费用记录，实际省得更少。给地理围栏设置电价后可以自动算出。`}</p>}
    </> : <p className="stat-note">{!missing.length ? t`这段时间没有能比较的行程和补能记录。` : used && !prices.provinces.length
      ? t`油价还没有读到，读到后会自动算出，也可以在下面填写。` : t`在下面${missing[0] === t`省份` ? t`选择` : t`填写`}${missing.join(t`和`)}，就能算出同样的里程省了多少。`}</p>}
    {missing.length === 0 && <p className="stat-note">{t`${vehicle.name} 对比${fuel?.litersPer100Km || !other ? t`你填写的油车` : other.name}，每百公里 ${used} 升；${fuel?.pricePerLiter
      ? t`油价按你填写的 ¥${perLiter}/升` : t`按行程当天${prices.province}的 95 号油价，现在 ¥${perLiter}/升`}。${savings && savings.cars.length > 1 ? t`其他车按各自的油耗和油价算，切换到那辆车可以修改。` : ""}`}</p>}
    <details className="fuel-edit needs-operate" open={missing.length > 0 || undefined}>
      <summary>{t`修改油耗和油价`}</summary>
      <form className="journey-form" onSubmit={submit}>
        <label>{say`油耗（升/百公里）${<input type="text" inputMode="decimal" value={liters} placeholder={other ? t`默认 ${other.liters}` : t`如 8.5`} onChange={event => setLiters(event.target.value)} />}`}</label>
        <label>{say`油价（元/升）${<input type="text" inputMode="decimal" value={price} placeholder={t`默认按省份`} onChange={event => setPrice(event.target.value)} />}`}</label>
        {prices.provinces.length > 0 && <label>{say`省份${<select value={province} disabled={!!price.trim()} onChange={event => setProvince(event.target.value)}>
          <option value="">{fuel?.province ? t`自动` : prices.province ? t`自动（${prices.province}）` : t`请选择`}</option>
          {prices.provinces.map(name => <option key={name}>{name}</option>)}
        </select>}`}</label>}
        <p className="stat-note wide">{t`留空就自动取。油耗是美国环保署公布的综合油耗，油价来自东方财富网。`}</p>
        {error && <p className="problem wide" role="alert">{error}</p>}
        {changed && <div className="wide journey-actions"><button className="btn primary" disabled={busy}>{busy ? t`保存中…` : t`保存`}</button></div>}
      </form>
    </details>
  </section>;
}
