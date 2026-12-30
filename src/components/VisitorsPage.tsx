import { useEffect, useState, type FormEvent } from "react";
import { ask } from "../lib/ask";
import { LEVELS, loadVisitors, removeVisitor, saveVisitor, visitorSummary, type VisitorDraft, type VisitorList } from "../lib/visitors";

const NOBODY: VisitorDraft = { id: null, name: "", level: "all", cars: [], accounts: [], password: "" };
const toggled = (keys: string[], key: string) => keys.includes(key) ? keys.filter(item => item !== key) : [...keys, key];

/** 管理员给别人开的访问：每人一个密码，决定能看哪些车、能做到哪一步 */
export function VisitorsPage() {
  const [list, setList] = useState<VisitorList | null>(null);
  const [draft, setDraft] = useState<VisitorDraft | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [done, setDone] = useState("");
  const run = async (request: () => Promise<VisitorList>, message = "") => {
    setBusy(true);
    setError("");
    setDone("");
    try {
      setList(await request());
      setDraft(null);
      setDone(message);
    } catch (err) {
      setError(err instanceof Error ? err.message : "操作失败，请重试");
    } finally { setBusy(false); }
  };
  useEffect(() => { void run(loadVisitors); }, []);

  if (!list) return error ? <p className="problem" role="alert">{error}</p> : <p className="muted" role="status">正在读取…</p>;
  const { visitors, cars, accounts } = list;
  const edit = (next: VisitorDraft | null) => { setDraft(next); setError(""); setDone(""); };
  const change = (part: Partial<VisitorDraft>) => setDraft(prev => prev && { ...prev, ...part });
  const several = accounts.length > 1;
  const owner = (key: string) => accounts.find(account => account.key === key)?.title;
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (draft) void run(() => saveVisitor(draft), draft.id && draft.password ? `已保存。${draft.name} 的设备要用新密码重新登录。` : "已保存");
  };

  return <div className="statistics visitors">
    <section className="stat-chart">
      <h2>谁能看</h2>
      <p className="stat-note">给家人或朋友单独的密码。登录页只问密码，用哪个密码进来，就按哪个人的权限显示。新加的车和账号，要在这里勾选后访客才看得到。</p>
      {visitors.length > 0 ? <ul className="visitor-list">{visitors.map(visitor => <li key={visitor.id}>
        <span><strong>{visitor.name}</strong> <b className="plan-tag">{LEVELS.find(level => level.id === visitor.level)!.label}</b>
          <small>{visitorSummary(visitor, list)}</small></span>
        <span className="journey-actions">
          <button type="button" className="btn ghost" disabled={busy} aria-label={`修改 ${visitor.name}`} onClick={() => edit({ ...visitor, password: "" })}>修改</button>
          <button type="button" className="btn ghost" disabled={busy} aria-label={`删除 ${visitor.name}`} onClick={async () => {
            if (await ask(`删除访客「${visitor.name}」？他的设备会立即退出。`, "删除")) void run(() => removeVisitor(visitor.id), `已删除 ${visitor.name}`);
          }}>删除</button></span></li>)}</ul> : <p className="visitor-none">还没有访客，现在只有管理员能登录。</p>}
      {!draft && <div className="journey-actions"><button type="button" className="btn primary" onClick={() => edit(NOBODY)}>添加访客</button></div>}
      {!draft && error && <p className="problem" role="alert">{error}</p>}
      {done && <p className="stat-note" role="status">{done}</p>}
    </section>
    {draft && <form className="stat-chart journey-form visitor-form" onSubmit={submit}>
      <h2>{draft.id ? "修改访客" : "添加访客"}</h2>
      <label>名字<input type="text" required maxLength={20} autoFocus value={draft.name} placeholder="如 爸爸" autoComplete="off" onChange={event => change({ name: event.target.value })} /></label>
      <label>{draft.id ? "新密码（不改就留空）" : "密码"}<input type="text" required={!draft.id} minLength={6} value={draft.password} placeholder="至少 6 位，不能和别人相同"
        autoComplete="off" autoCapitalize="none" spellCheck={false} onChange={event => change({ password: event.target.value })} /></label>
      <fieldset className="wide"><legend>权限</legend>
        {LEVELS.map(level => <label key={level.id}><input type="radio" name="level" checked={draft.level === level.id} onChange={() => change({ level: level.id })} />
          <span>{level.label}<small>{level.note}</small></span></label>)}</fieldset>
      {draft.level !== "admin" && <>
        <fieldset className="wide"><legend>能看哪些车</legend>
          {cars.map(car => <label key={car.key}><input type="checkbox" checked={draft.cars.includes(car.key)} onChange={() => change({ cars: toggled(draft.cars, car.key) })} />
            <span>{car.name}{several && <small>{owner(car.account)}</small>}</span></label>)}</fieldset>
        <fieldset className="wide"><legend>能看哪些账号的积分和福利</legend>
          <p className="stat-note">签到、福利、盲盒和不属于某辆车的订单。不勾选就都不显示。</p>
          {accounts.map(account => <label key={account.key}><input type="checkbox" checked={draft.accounts.includes(account.key)}
            onChange={() => change({ accounts: toggled(draft.accounts, account.key) })} /><span>{account.title}</span></label>)}</fieldset>
      </>}
      {error && <p className="problem wide" role="alert">{error}</p>}
      <div className="wide journey-actions"><button className="btn primary" disabled={busy}>{busy ? "保存中…" : "保存"}</button>
        <button type="button" className="btn ghost" disabled={busy} onClick={() => edit(null)}>取消</button></div>
    </form>}
    <p className="stat-note">管不到的地方：能打开服务器文件的人可以读到全部数据；Webhook、Telegram 和 Home Assistant 里的内容不区分访客。</p>
  </div>;
}
