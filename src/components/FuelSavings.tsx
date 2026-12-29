import { useState, type FormEvent } from "react";
import type { FuelSavings as Savings } from "../lib/cost";
import type { FixedCosts } from "../lib/fixed-costs";
import { localFetch } from "../lib/local-api";

const money = (value: number) => `¥${value.toLocaleString("zh-CN", { maximumFractionDigits: 0 })}`;
const dayName = (day: string) => `${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;

/** 同样的里程开油车要多少油费。对比哪种油车、油价多少由车主填写，每辆车分开 */
export function FuelSavings({ saved, savings, car, cars, onSaved }: {
  saved: FixedCosts; savings: Savings | null; car: string; cars: number; onSaved: () => Promise<void>;
}) {
  const [liters, setLiters] = useState(String(saved.fuel?.litersPer100Km ?? ""));
  const [price, setPrice] = useState(String(saved.fuel?.pricePerLiter ?? ""));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const same = (text: string, value?: number) => text.trim() ? Number(text) === value : value === undefined;
  const changed = !same(liters, saved.fuel?.litersPer100Km) || !same(price, saved.fuel?.pricePerLiter);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const empty = !liters.trim() && !price.trim();
    const fuel = { litersPer100Km: Number(liters), pricePerLiter: Number(price) };
    if (!empty && !Object.values(fuel).every(value => value > 0 && value <= 50)) return setError("油耗和油价都要填，在 0 到 50 之间");
    setBusy(true);
    setError("");
    try {
      const res = await localFetch("/api/fixed-costs", {
        method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ ...saved, fuel: empty ? null : fuel }),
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
        <span className="stat-note">{less < 0 ? "比开油车多花" : "比开油车少花"}，从 {dayName(savings.from)}的行程算起{cars > savings.cars ? `，只含填写过的 ${savings.cars} 辆车` : ""}</span></p>
      <dl>
        <div><dt>同样里程的油费</dt><dd>{money(savings.fuel)}<small>{savings.km.toLocaleString("zh-CN", { maximumFractionDigits: 0 })} km</small></dd></div>
        <div><dt>实际补能花费</dt><dd>{money(savings.energy)}</dd></div>
        {savings.steady && <div><dt>每百公里</dt><dd>{less < 0 ? "多花" : "省"} ¥{(Math.abs(less) / savings.km * 100).toFixed(1)}</dd></div>}
        {savings.rent > 0 && <div><dt>同期电池租金</dt><dd>{money(savings.rent)}<small>没有从省下的钱里扣</small></dd></div>}
      </dl>
      {!savings.steady && <p className="stat-note">里程还少，一两次补能就会让结果变化很大。</p>}
      {savings.missing > 0 && <p className="stat-note">另有 {savings.missing} 次补能没有费用记录，实际省得更少。给地理围栏设置电价后可以自动算出。</p>}
    </> : <p className="stat-note">{saved.fuel ? "这段时间还没有行程。" : "填写一辆同级油车的油耗和油价，就能算出同样的里程省了多少。"}</p>}
    <form className="journey-form" onSubmit={submit}>
      <h3 className="wide">{car} 对比的油车</h3>
      <label>油耗（升/百公里）<input type="text" inputMode="decimal" value={liters} placeholder="如 8.5" onChange={event => setLiters(event.target.value)} /></label>
      <label>油价（元/升）<input type="text" inputMode="decimal" value={price} placeholder="如 7.6" onChange={event => setPrice(event.target.value)} /></label>
      {error && <p className="problem wide" role="alert">{error}</p>}
      {changed && <div className="wide journey-actions"><button className="btn primary" disabled={busy}>{busy ? "保存中…" : "保存"}</button></div>}
    </form>
  </section>;
}
