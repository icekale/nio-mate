import { useState, type FormEvent } from "react";
import { petrolCar, petrolPrice, type FuelSavings as Savings } from "../lib/cost";
import type { FixedCosts } from "../lib/fixed-costs";
import { localFetch } from "../lib/local-api";
import type { FuelPrice, VehicleEntry } from "../lib/statistics";

const money = (value: number) => `¥${value.toLocaleString("zh-CN", { maximumFractionDigits: 0 })}`;
const distance = (km: number) => `${km.toLocaleString("zh-CN", { maximumFractionDigits: 0 })} km`;
const dayName = (day: string) => `${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;

/** 同样的里程开油车要多少油费。对比的车按车型、油价按省份自动取，车主可以改，每辆车分开 */
export function FuelSavings({ vehicle, saved, prices, savings, today, onSaved }: {
  vehicle: VehicleEntry; saved: FixedCosts; prices: FuelPrice; savings: Savings | null; today: string; onSaved: () => Promise<void>;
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
  const missing = [...(used ? [] : ["油耗"]), ...(perLiter === null ? [prices.provinces.length && !prices.province ? "省份" : "油价"] : [])];

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (![next.litersPer100Km, next.pricePerLiter].every(value => value === null || value > 0 && value <= 50)) return setError("油耗和油价要在 0 到 50 之间");
    setBusy(true);
    setError("");
    try {
      const res = await localFetch("/api/fixed-costs", {
        method: "PUT", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ...saved, fuel: Object.values(next).some(value => value !== null) ? next : null }),
      });
      const body = (await res.json().catch(() => ({}))) as { error?: string };
      if (!res.ok) throw new Error(body.error || `保存失败 (${res.status})`);
      await onSaved();
    } catch (err) {
      setError(err instanceof Error ? err.message : "保存失败");
    } finally { setBusy(false); }
  };
  const less = savings ? savings.fuel - savings.energy : 0;

  return <section className="stat-chart cost-review">
    <h2>省下的油费</h2>
    {savings ? <>
      <p className="cost-total"><strong>{money(Math.abs(less))}</strong>
        <span className="stat-note">{less < 0 ? "比开油车多花" : "比开油车少花"}，从 {dayName(savings.from)}的行程算起{savings.cars.length > 1 ? `，${savings.cars.length} 辆车合计` : ""}{savings.left.length ? `，不含${savings.left.map(name => `「${name}」`).join("")}，还不知道它对比的油耗或油价` : ""}</span></p>
      <dl>
        <div><dt>同样里程的油费</dt><dd>{money(savings.fuel)}<small>{distance(savings.km)}</small>{savings.cars.length > 1 && savings.cars.map(car => <small key={car.name}>{car.name} {distance(car.km)}</small>)}</dd></div>
        <div><dt>实际补能花费</dt><dd>{money(savings.energy)}</dd></div>
        {savings.steady && <div><dt>每百公里</dt><dd>{less < 0 ? "多花" : "省"} ¥{(Math.abs(less) / savings.km * 100).toFixed(1)}</dd></div>}
        {savings.rent > 0 && <div><dt>同期电池租金</dt><dd>{money(savings.rent)}<small>没有从省下的钱里扣</small></dd></div>}
      </dl>
      {!savings.steady && <p className="stat-note">里程还少，一两次补能就会让结果变化很大。</p>}
      {savings.unlistedKm > 0 && <p className="stat-note">其中最早的 {distance(savings.unlistedKm)} 只有每天的里程，那时的充电没有记录，花费只含换电，实际省得更少。</p>}
      {savings.missing > 0 && <p className="stat-note">另有 {savings.missing} 次补能没有费用记录，实际省得更少。给地理围栏设置电价后可以自动算出。</p>}
      {savings.leftOut > 0 && <p className="stat-note">另有 {savings.leftOut} 次推算的充电没有算进来，实际省得更少。</p>}
    </> : <p className="stat-note">{!missing.length ? "这段时间没有能比较的行程和补能记录。" : used && !prices.provinces.length
      ? "油价还没有读到，读到后会自动算出，也可以在下面填写。" : `在下面${missing[0] === "省份" ? "选择" : "填写"}${missing.join("和")}，就能算出同样的里程省了多少。`}</p>}
    {missing.length === 0 && <p className="stat-note">{vehicle.name} 对比{fuel?.litersPer100Km || !other ? "你填写的油车" : other.name}，每百公里 {used} 升；{fuel?.pricePerLiter
      ? `油价按你填写的 ¥${perLiter}/升` : `按行程当天${prices.province}的 95 号油价，现在 ¥${perLiter}/升`}。{savings && savings.cars.length > 1 ? "其他车按各自的油耗和油价算，切换到那辆车可以修改。" : ""}</p>}
    <details className="fuel-edit needs-operate" open={missing.length > 0 || undefined}>
      <summary>修改油耗和油价</summary>
      <form className="journey-form" onSubmit={submit}>
        <label>油耗（升/百公里）<input type="text" inputMode="decimal" value={liters} placeholder={other ? `默认 ${other.liters}` : "如 8.5"} onChange={event => setLiters(event.target.value)} /></label>
        <label>油价（元/升）<input type="text" inputMode="decimal" value={price} placeholder="默认按省份" onChange={event => setPrice(event.target.value)} /></label>
        {prices.provinces.length > 0 && <label>省份<select value={province} disabled={!!price.trim()} onChange={event => setProvince(event.target.value)}>
          <option value="">{fuel?.province ? "自动" : prices.province ? `自动（${prices.province}）` : "请选择"}</option>
          {prices.provinces.map(name => <option key={name}>{name}</option>)}
        </select></label>}
        <p className="stat-note wide">留空就自动取。油耗是美国环保署公布的综合油耗，油价来自东方财富网。</p>
        {error && <p className="problem wide" role="alert">{error}</p>}
        {changed && <div className="wide journey-actions"><button className="btn primary" disabled={busy}>{busy ? "保存中…" : "保存"}</button></div>}
      </form>
    </details>
  </section>;
}
