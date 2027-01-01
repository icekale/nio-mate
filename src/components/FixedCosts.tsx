import { locale, t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useState, type FormEvent, type ReactNode } from "react";
import { may } from "../../apps/web/access.js";
import { ask } from "../lib/ask";
import { KIND_NAMES, rentRuns, type FixedCost, type RentRun, type FixedCosts as Costs } from "../lib/fixed-costs";
import { localFetch } from "../lib/local-api";
import { shiftDay } from "../lib/statistics";
import { shanghaiToday } from "../lib/usage";

const PER_NAMES: Record<FixedCost["per"], string> = { month: t`每月`, year: t`每年`, once: t`一次性` };
const USUAL: Record<FixedCost["kind"], FixedCost["per"]> = { battery: "month", insurance: "year", other: "once" };
const EARLIEST = "2014-01-01";
const dayName = (day: string) => t`${day.slice(0, 4)} 年 ${Number(day.slice(5, 7))} 月 ${Number(day.slice(8))} 日`;
const money = (value: number) => `¥${value.toLocaleString(locale, { maximumFractionDigits: 2 })}`;
const title = (cost: FixedCost) => cost.name || KIND_NAMES[cost.kind];
const dates = (cost: FixedCost) => cost.to ? `${dayName(cost.from)} – ${dayName(cost.to)}` : cost.per === "once" ? dayName(cost.from) : t`${dayName(cost.from)}起`;

const billNote = ({ bill, periods }: RentRun) => bill === "expected" ? t`账单还没出，按上一期算`
  : `${periods > 1 ? t`${periods} 期，` : ""}${bill === "wallet" ? t`办了省钱包` : t`蔚来账单`}`;

interface Draft { index: number | null; kind: FixedCost["kind"]; name: string; amount: string; per: FixedCost["per"]; from: string; to: string }

/** 当前车辆的固定支出，按天分摊到成本回顾。电池租金取自蔚来账单，其余由车主填写；填写的租金优先 */
export function FixedCosts({ saved, car, onSaved, several, chart }: {
  saved: Costs; car: string; onSaved: (costs: Costs) => Promise<void>;
  /** 图上是几辆车的合计，这里仍只改正在看的那辆 */
  several: boolean;
  /** 这段时间的金额；没有固定支出时没有 */
  chart: ReactNode;
}) {
  // 还没有填写过时先打开，保存以后不收起
  const [open, setOpen] = useState(!saved.costs.length);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [pickedUp, setPickedUp] = useState(saved.pickedUp ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  // 账单排在填写的后面，不影响序号；保存时服务器会去掉
  const entered = saved.costs.filter(cost => !cost.bill);
  const bills = rentRuns(saved.costs).filter(run => run.from <= shanghaiToday());
  const rows = entered.map((cost, index) => ({ cost, index })).sort((a, b) => b.cost.from.localeCompare(a.cost.from));

  const store = async (next: Costs) => {
    setBusy(true);
    setError("");
    try {
      const res = await localFetch("/api/fixed-costs", { method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify(next) });
      const body = (await res.json().catch(() => ({}))) as { error?: string };
      if (!res.ok) throw new Error(body.error || t`保存失败 (${res.status})`);
      await onSaved(next);
      setDraft(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : t`保存失败`);
    } finally { setBusy(false); }
  };
  const edit = (next: Draft | null) => { setDraft(next); setError(""); };
  const add = (kind: FixedCost["kind"]) => {
    // 保险接着上一期，租金第一段从提车算起
    const last = entered.filter(cost => cost.kind === kind).reduce<FixedCost | null>((a, b) => a && a.from > b.from ? a : b, null);
    // 有账单时，要自己填的多半是办了省钱包之后银行扣的钱
    const billed = kind === "battery" && bills.length ? bills.filter(run => run.bill === "wallet").pop()?.from ?? shanghaiToday() : null;
    const from = last?.to ? shiftDay(last.to, 1) : last ? shanghaiToday() : billed ?? saved.pickedUp ?? shanghaiToday();
    edit({ index: null, kind, name: "", amount: "", per: USUAL[kind], from, to: "" });
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!draft) return;
    const amount = Number(draft.amount);
    if (!(amount > 0 && amount <= 1_000_000)) return setError(t`请填写 0 到 1000000 之间的金额`);
    if (draft.to && draft.to < draft.from) return setError(t`结束日期不能早于开始日期`);
    const cost: FixedCost = { kind: draft.kind, name: draft.name.trim(), amount, per: draft.per, from: draft.from, to: draft.to || null };
    let costs = draft.index === null ? [...entered, cost] : entered.map((old, i) => i === draft.index ? cost : old);
    // 电池租金同一时间只有一份：新的一段开始时，上一段自动到前一天为止
    if (draft.index === null && cost.kind === "battery" && cost.per !== "once") {
      costs = costs.map(old => old !== cost && old.kind === "battery" && old.per !== "once" && old.to === null && old.from < cost.from
        ? { ...old, to: shiftDay(cost.from, -1) } : old);
    }
    void store({ ...saved, costs });
  };
  const change = (field: "name" | "amount" | "from" | "to") => (event: { target: { value: string } }) => setDraft(prev => prev && { ...prev, [field]: event.target.value });
  const running = draft?.index === null && draft.kind === "battery" && draft.per !== "once"
    && entered.find(cost => cost.kind === "battery" && cost.per !== "once" && cost.to === null && cost.from < draft.from);
  const earlier = draft?.index === null && draft.kind === "insurance"
    && entered.find(cost => cost.kind === "insurance" && cost.per !== "once" && cost.to === null && cost.from < draft.from);

  return <section className="stat-chart fixed-costs">
    {chart || <h2>{t`固定支出`}</h2>}
    <details className="fuel-edit" open={open} onToggle={event => setOpen(event.currentTarget.open)}>
    <summary>{may("operate") ? several ? t`查看和修改「${car}」的` : t`查看和修改` : several ? t`查看「${car}」的明细` : t`查看明细`}</summary>
    <p className="stat-note">{t`${car}：按天分摊，计入成本回顾。${bills.length ? t`电池租金来自蔚来账单，每天更新；保险等要自己填写。` : t`租电的车会自动读取蔚来账单里的电池租金，保险等要自己填写。`}`}</p>
    <form className="picked-up needs-operate" onSubmit={event => { event.preventDefault(); void store({ ...saved, pickedUp: pickedUp || null }); }}>
      <label>{say`提车日期 ${<input type="date" value={pickedUp} min={EARLIEST} max={shanghaiToday()} onChange={event => setPickedUp(event.target.value)} />}`}</label>
      {pickedUp !== (saved.pickedUp ?? "") && <button className="btn primary" disabled={busy}>{t`保存日期`}</button>}
    </form>
    {(rows.length > 0 || bills.length > 0) && <ul>{rows.map(({ cost, index }) => <li key={index}>
      <span><strong>{title(cost)}</strong><small>{dates(cost)}</small></span>
      <span className="fixed-amount">{money(cost.amount)}<small>{PER_NAMES[cost.per]}</small></span>
      <span className="journey-actions needs-operate">
        <button type="button" className="btn ghost" disabled={busy} aria-label={t`修改${title(cost)}，${dates(cost)}`}
          onClick={() => edit({ index, kind: cost.kind, name: cost.name, amount: String(cost.amount), per: cost.per, from: cost.from, to: cost.to ?? "" })}>{t`修改`}</button>
        <button type="button" className="btn ghost" disabled={busy} aria-label={t`删除${title(cost)}，${dates(cost)}`} onClick={async () => {
          if (await ask(t`删除“${title(cost)}”（${dates(cost)}）？`, t`删除`)) void store({ ...saved, costs: entered.filter((_, i) => i !== index) });
        }}>{t`删除`}</button></span></li>)}
      {bills.map(run => <li key={run.from}>
        <span><strong>{KIND_NAMES.battery}</strong><small>{dayName(run.from)} – {dayName(run.to)}</small><small>{billNote(run)}</small></span>
        <span className="fixed-amount">{money(run.amount)}<small>{t`每期`}</small></span></li>)}</ul>}
    {bills.some(run => run.bill === "wallet") && <p className="stat-note">{t`办了省钱包的几期，蔚来注明以银行扣款为准。如果银行扣的不是这个数，点“添加电池租金”填写实际金额，填写的日期不再用账单。`}</p>}
    {draft ? <form className="journey-form" onSubmit={submit}>
      <h3 className="wide">{t`${draft.index === null ? t`添加` : t`修改`}${KIND_NAMES[draft.kind]}‖表单标题`}</h3>
      {draft.kind === "other" && <label>{say`名称${<input type="text" required maxLength={40} autoFocus value={draft.name} placeholder={t`如 灵活升级`} onChange={change("name")} />}`}</label>}
      <label>{say`金额（元）${<input type="text" inputMode="decimal" required autoFocus={draft.kind !== "other"} value={draft.amount} onChange={change("amount")} />}`}</label>
      <label>{say`怎么付${<select value={draft.per} onChange={event => setDraft({ ...draft, per: event.target.value as FixedCost["per"] })}>
        {(Object.keys(PER_NAMES) as Array<FixedCost["per"]>).map(per => <option key={per} value={per}>{PER_NAMES[per]}</option>)}</select>}`}</label>
      <label>{say`开始日期${<input type="date" required min={EARLIEST} value={draft.from} onChange={change("from")} />}`}</label>
      <label>{say`结束日期（可不填）${<input type="date" min={draft.from} value={draft.to} onChange={change("to")} />}`}</label>
      <p className="stat-note wide">{draft.per === "once" ? t`填了结束日期，就平摊到这段时间；不填就全部算在开始那天。` : t`不填结束日期表示一直继续，只算到今天。`}
        {draft.kind === "insurance" && (draft.to || draft.per === "year") && t`到期前 30 天和 7 天各提醒一次。`}
        {earlier && t`上一期（${money(earlier.amount)}）没有结束日期，会一直算下去；换成这一期的话，请给它填上结束日期。`}
        {running && t`现在的租金（${money(running.amount)}）会自动到 ${dayName(shiftDay(draft.from, -1))}为止。`}</p>
      {error && <p className="problem wide" role="alert">{error}</p>}
      <div className="wide journey-actions"><button className="btn primary" disabled={busy}>{busy ? t`保存中…` : t`保存`}</button>
        <button type="button" className="btn ghost" disabled={busy} onClick={() => edit(null)}>{t`取消`}</button></div>
    </form> : <>
      {error && <p className="problem" role="alert">{error}</p>}
      <div className="journey-actions needs-operate">{(Object.keys(KIND_NAMES) as Array<FixedCost["kind"]>).map(kind =>
        <button key={kind} type="button" className="btn" disabled={busy} onClick={() => add(kind)}>{t`添加${kind === "other" ? t`其他` : KIND_NAMES[kind]}`}</button>)}</div>
    </>}
    </details>
  </section>;
}
