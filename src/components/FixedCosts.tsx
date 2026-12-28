import { useState, type FormEvent } from "react";
import { KIND_NAMES, type FixedCost, type FixedCosts as Costs } from "../lib/fixed-costs";
import { localFetch } from "../lib/local-api";
import { shiftDay } from "../lib/statistics";
import { shanghaiToday } from "../lib/usage";

const PER_NAMES: Record<FixedCost["per"], string> = { month: "每月", year: "每年", once: "一次性" };
const USUAL: Record<FixedCost["kind"], FixedCost["per"]> = { battery: "month", insurance: "year", other: "once" };
const EARLIEST = "2014-01-01";
const dayName = (day: string) => `${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;
const money = (value: number) => `¥${value.toLocaleString("zh-CN", { maximumFractionDigits: 2 })}`;
const title = (cost: FixedCost) => cost.name || KIND_NAMES[cost.kind];
const dates = (cost: FixedCost) => cost.to ? `${dayName(cost.from)} – ${dayName(cost.to)}` : cost.per === "once" ? dayName(cost.from) : `${dayName(cost.from)}起`;

interface Draft { index: number | null; kind: FixedCost["kind"]; name: string; amount: string; per: FixedCost["per"]; from: string; to: string }

/** 当前车辆的固定支出。订单里没有这些金额，由车主填写，按天分摊到成本回顾 */
export function FixedCosts({ saved, car, onSaved }: { saved: Costs; car: string; onSaved: () => Promise<void> }) {
  const [draft, setDraft] = useState<Draft | null>(null);
  const [pickedUp, setPickedUp] = useState(saved.pickedUp ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const rows = saved.costs.map((cost, index) => ({ cost, index })).sort((a, b) => b.cost.from.localeCompare(a.cost.from));

  const store = async (next: Costs) => {
    setBusy(true);
    setError("");
    try {
      const res = await localFetch("/api/fixed-costs", { method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify(next) });
      const body = (await res.json().catch(() => ({}))) as { error?: string };
      if (!res.ok) throw new Error(body.error || `保存失败 (${res.status})`);
      await onSaved();
      setDraft(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : "保存失败");
    } finally { setBusy(false); }
  };
  const open = (next: Draft | null) => { setDraft(next); setError(""); };
  const add = (kind: FixedCost["kind"]) => {
    // 保险接着上一期，租金第一段从提车算起
    const last = saved.costs.filter(cost => cost.kind === kind).reduce<FixedCost | null>((a, b) => a && a.from > b.from ? a : b, null);
    const from = last?.to ? shiftDay(last.to, 1) : last ? shanghaiToday() : saved.pickedUp ?? shanghaiToday();
    open({ index: null, kind, name: "", amount: "", per: USUAL[kind], from, to: "" });
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!draft) return;
    const amount = Number(draft.amount);
    if (!(amount > 0 && amount <= 1_000_000)) return setError("请填写 0 到 1000000 之间的金额");
    if (draft.to && draft.to < draft.from) return setError("结束日期不能早于开始日期");
    const cost: FixedCost = { kind: draft.kind, name: draft.name.trim(), amount, per: draft.per, from: draft.from, to: draft.to || null };
    let costs = draft.index === null ? [...saved.costs, cost] : saved.costs.map((old, i) => i === draft.index ? cost : old);
    // 电池租金同一时间只有一份：新的一段开始时，上一段自动到前一天为止
    if (draft.index === null && cost.kind === "battery" && cost.per !== "once") {
      costs = costs.map(old => old !== cost && old.kind === "battery" && old.per !== "once" && old.to === null && old.from < cost.from
        ? { ...old, to: shiftDay(cost.from, -1) } : old);
    }
    void store({ ...saved, costs });
  };
  const change = (field: "name" | "amount" | "from" | "to") => (event: { target: { value: string } }) => setDraft(prev => prev && { ...prev, [field]: event.target.value });
  const running = draft?.index === null && draft.kind === "battery" && draft.per !== "once"
    && saved.costs.find(cost => cost.kind === "battery" && cost.per !== "once" && cost.to === null && cost.from < draft.from);

  return <section className="stat-chart fixed-costs">
    <h2>固定支出</h2>
    <p className="stat-note">{car}：电池租金、保险等。订单里没有这些金额，填写后按天分摊，计入成本回顾。</p>
    <form className="picked-up" onSubmit={event => { event.preventDefault(); void store({ ...saved, pickedUp: pickedUp || null }); }}>
      <label>提车日期 <input type="date" value={pickedUp} min={EARLIEST} max={shanghaiToday()} onChange={event => setPickedUp(event.target.value)} /></label>
      {pickedUp !== (saved.pickedUp ?? "") && <button className="btn primary" disabled={busy}>保存日期</button>}
    </form>
    {rows.length > 0 && <ul>{rows.map(({ cost, index }) => <li key={index}>
      <span><strong>{title(cost)}</strong><small>{dates(cost)}</small></span>
      <span className="fixed-amount">{money(cost.amount)}<small>{PER_NAMES[cost.per]}</small></span>
      <span className="journey-actions">
        <button type="button" className="btn ghost" disabled={busy} aria-label={`修改${title(cost)}，${dates(cost)}`}
          onClick={() => open({ index, kind: cost.kind, name: cost.name, amount: String(cost.amount), per: cost.per, from: cost.from, to: cost.to ?? "" })}>修改</button>
        <button type="button" className="btn ghost" disabled={busy} aria-label={`删除${title(cost)}，${dates(cost)}`} onClick={() => {
          if (confirm(`删除“${title(cost)}”（${dates(cost)}）？`)) void store({ ...saved, costs: saved.costs.filter((_, i) => i !== index) });
        }}>删除</button></span></li>)}</ul>}
    {draft ? <form className="journey-form" onSubmit={submit}>
      <h3 className="wide">{draft.index === null ? "添加" : "修改"}{KIND_NAMES[draft.kind]}</h3>
      {draft.kind === "other" && <label>名称<input type="text" required maxLength={40} autoFocus value={draft.name} placeholder="如 灵活升级" onChange={change("name")} /></label>}
      <label>金额（元）<input type="text" inputMode="decimal" required autoFocus={draft.kind !== "other"} value={draft.amount} onChange={change("amount")} /></label>
      <label>怎么付<select value={draft.per} onChange={event => setDraft({ ...draft, per: event.target.value as FixedCost["per"] })}>
        {(Object.keys(PER_NAMES) as Array<FixedCost["per"]>).map(per => <option key={per} value={per}>{PER_NAMES[per]}</option>)}</select></label>
      <label>开始日期<input type="date" required min={EARLIEST} value={draft.from} onChange={change("from")} /></label>
      <label>结束日期（可不填）<input type="date" min={draft.from} value={draft.to} onChange={change("to")} /></label>
      <p className="stat-note wide">{draft.per === "once" ? "填了结束日期，就平摊到这段时间；不填就全部算在开始那天。" : "不填结束日期表示一直继续，只算到今天。"}
        {running && `现在的租金（${money(running.amount)}）会自动到 ${dayName(shiftDay(draft.from, -1))}为止。`}</p>
      {error && <p className="problem wide" role="alert">{error}</p>}
      <div className="wide journey-actions"><button className="btn primary" disabled={busy}>{busy ? "保存中…" : "保存"}</button>
        <button type="button" className="btn ghost" disabled={busy} onClick={() => open(null)}>取消</button></div>
    </form> : <>
      {error && <p className="problem" role="alert">{error}</p>}
      <div className="journey-actions">{(Object.keys(KIND_NAMES) as Array<FixedCost["kind"]>).map(kind =>
        <button key={kind} type="button" className="btn" disabled={busy} onClick={() => add(kind)}>添加{kind === "other" ? "其他" : KIND_NAMES[kind]}</button>)}</div>
    </>}
  </section>;
}
