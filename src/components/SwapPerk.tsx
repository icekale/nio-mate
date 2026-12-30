import { useState, type FormEvent } from "react";
import { localFetch } from "../lib/local-api";
import { perkReview, type PerkUse, type Swap, type SwapPerk as Perk } from "../lib/swap-archive";
import { shanghaiToday } from "../lib/usage";

const money = (value: number) => `¥${value.toLocaleString("zh-CN", { maximumFractionDigits: 0 })}`;
const dayName = (day: string) => `${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;

type Kind = "year" | "month" | "unlimited" | "none";

/** 免费换电还剩几次，每天从蔚来读取；蔚来没有按次数列出权益的车，由车主填写 */
export function SwapPerk({ perk, swaps, onSaved }: { perk: PerkUse | null; swaps: Swap[]; onSaved: () => void }) {
  const [kind, setKind] = useState<Kind>(perk ? perk.count === null ? "unlimited" : perk.per : "year");
  const [count, setCount] = useState(String(perk?.count ?? ""));
  const [from, setFrom] = useState(perk?.from ?? "");
  const [highwayOnly, setHighwayOnly] = useState(perk?.highwayOnly ?? true);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const limited = kind === "year" || kind === "month";
    const next: Perk | null = kind === "none" ? null
      : { count: limited ? Number(count) : null, per: kind === "month" ? "month" : "year", from: kind === "year" ? from : null, highwayOnly };
    setBusy(true);
    setProblem("");
    try {
      const res = await localFetch("/api/swap-archive", { method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ perk: next }) });
      if (!res.ok) throw new Error(((await res.json().catch(() => ({}))) as { error?: string }).error ?? "保存失败");
      setOpen(false);
      onSaved();
    } catch (err) {
      setProblem(err instanceof Error ? err.message : "保存失败");
    } finally { setBusy(false); }
  };

  const review = perk && perkReview(swaps, perk);
  return <section className="stat-chart">
    <h2>免费次数</h2>
    {perk && review ? <>
      <dl className="stat-tiles plain">
        <div><dt>还剩</dt><dd>{perk.left === null ? "不限" : `${perk.left} 次`}</dd>
          {perk.count !== null && <dd className="stat-note">{perk.name ? "一共" : perk.per === "year" ? "每年" : "每月"} {perk.count} 次{perk.last && `，${dayName(perk.last)}到期`}</dd>}</div>
        <div><dt>{perk.count === null ? "用过" : perk.name ? "这一期用了" : perk.per === "year" ? "这一年用了" : "这个月用了"}</dt><dd>{perk.used} 次</dd>
          {review.saved > 0 && <dd className="stat-note">省了 {money(review.saved)}</dd>}</div>
        {review.city.count > 0 && <div><dt>在市区站花了</dt><dd>{money(review.city.cost)}</dd><dd className="stat-note">{review.city.count} 次，不在服务区的站不能免费</dd></div>}
      </dl>
      {review.early.length > 0 && <p className="stat-note">有 {review.early.length} 次电还剩一半以上就用了免费次数：{review.early
        .map(swap => `${dayName(shanghaiToday(swap.startAt)).slice(7)}剩 ${Math.round(swap.reading!.before.soc)}%，省 ${money(swap.saved!)}`).join("；")}。平均一次能省 {money(review.saved / review.free)}，次数留到电量低时用更划算。</p>}
      {perk.name && <p className="stat-note">来自蔚来 APP 的「{perk.name}」，每天更新。用免费次数充电也会算进去。</p>}
    </> : <p className="stat-note">蔚来没有列出这辆车的免费次数。如果你有免费换电权益，可以自己填写，就能看到还剩几次，长途中电量低于 40% 时也会提醒你。</p>}
    {!perk?.name && <details className="fuel-edit needs-operate" open={open} onToggle={event => setOpen(event.currentTarget.open)}>
      <summary>{perk ? "修改权益" : "填写权益"}</summary>
      <form className="journey-form" onSubmit={event => void submit(event)}>
        <label>免费换电<select value={kind} disabled={busy} onChange={event => setKind(event.target.value as Kind)}>
          <option value="year">按年给次数</option><option value="month">按月给次数</option><option value="unlimited">不限次数</option>
          {perk && <option value="none">没有免费权益</option>}</select></label>
        {(kind === "year" || kind === "month") && <label>{kind === "year" ? "每年几次" : "每月几次（按自然月）"}
          <input type="number" inputMode="numeric" required min={1} max={999} value={count} disabled={busy} onChange={event => setCount(event.target.value)} /></label>}
        {kind === "year" && <label>每年从哪天算起（通常是提车日）
          <input type="date" required min="2014-01-01" value={from} disabled={busy} onChange={event => setFrom(event.target.value)} /></label>}
        {kind !== "none" && <label>哪里能用<select value={highwayOnly ? "highway" : "all"} disabled={busy} onChange={event => setHighwayOnly(event.target.value === "highway")}>
          <option value="highway">只有高速站</option><option value="all">所有换电站</option></select></label>}
        <div className="wide journey-actions"><button className="btn primary" disabled={busy}>{busy ? "保存中…" : "保存"}</button>
          {problem && <span className="problem" role="alert">{problem}</span>}</div>
      </form>
    </details>}
  </section>;
}
