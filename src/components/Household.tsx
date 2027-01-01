import { t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import { ask } from "../lib/ask";
import { workspaceKey } from "../lib/local-api";
import { LEVELS, loadVisitors, removeVisitor, saveOwner, saveVisitor, visitorSummary, type VisitorDraft, type VisitorList } from "../lib/visitors";

const NOBODY: VisitorDraft = { id: null, name: "", level: "all", cars: [], accounts: [], password: "" };
const toggled = (keys: string[], key: string) => keys.includes(key) ? keys.filter(item => item !== key) : [...keys, key];

/** 主人自己的账户：名字和密码 */
function OwnerCard({ owner, busy, error, leave, onSave }: {
  owner: NonNullable<VisitorList["owner"]>; busy: boolean; error: string; leave: ReactNode; onSave: (name: string, current: string, password: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState(owner.name);
  const [current, setCurrent] = useState("");
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const differs = password !== again;
  if (!owner.mine && !owner.name) return leave && <div className="journey-actions">{leave}</div>;
  if (!owner.mine || !open) return <section className="stat-chart">
    <h2>{owner.mine ? t`NIO Mate 账户` : t`看板的主人`}</h2>
    <p className="owner-name">{owner.name || t`还没有起名字`}</p>
    {owner.mine && <p className="stat-note">{t`打开看板用的账户，只存在你自己的设备上，和车企账号无关。`}</p>}
    {(owner.mine || leave) && <div className="journey-actions">
      {owner.mine && <button type="button" className="btn" disabled={busy} onClick={() => setOpen(true)}>{t`改名字或密码`}</button>}
      {leave}
    </div>}
  </section>;
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!differs) onSave(name, current, password);
  };
  return <form className="stat-chart journey-form visitor-form" onSubmit={submit}>
    <h2>{t`NIO Mate 账户`}</h2>
    <label>{say`名字${<input type="text" required maxLength={20} autoFocus value={name} autoComplete="nickname" onChange={event => setName(event.target.value)} />}`}</label>
    <label>{say`新密码（不改就留空）${<input type="password" minLength={8} value={password} placeholder={t`至少 8 位`} autoComplete="new-password" onChange={event => setPassword(event.target.value)} />}`}</label>
    {password && <>
      <label>{say`再输入一次新密码${<input type="password" required value={again} autoComplete="new-password" onChange={event => setAgain(event.target.value)} />}`}</label>
      <label>{say`当前密码${<input type="password" required value={current} autoComplete="current-password" onChange={event => setCurrent(event.target.value)} />}`}</label>
      <p className="stat-note wide">{t`改密码后，你的其他设备和手机应用要用新密码重新登录。忘记密码时，把部署设置里的 NIO_WEB_PASSWORD 换成一个新的，再重新创建容器。`}</p>
    </>}
    {(error || password && again && differs) && <p className="problem wide" role="alert">{error || t`两次输入的新密码不一样`}</p>}
    <div className="wide journey-actions"><button className="btn primary" disabled={busy || Boolean(password) && differs}>{busy ? t`保存中…` : t`保存`}</button>
      <button type="button" className="btn ghost" disabled={busy} onClick={() => setOpen(false)}>{t`取消`}</button></div>
  </form>;
}

/** 主人的账户，和管理员给别人开的访问：每人一个密码，决定能看哪些车、能做到哪一步。
    stamp 变了就重读可以勾选的车和账号；leave 是退出看板的按钮，读不到时也要在 */
export function Household({ stamp, leave }: { stamp: string; leave: ReactNode }) {
  const [list, setList] = useState<VisitorList | null>(null);
  const [draft, setDraft] = useState<VisitorDraft | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [done, setDone] = useState("");
  const [ownerError, setOwnerError] = useState("");
  const [ownerSaved, setOwnerSaved] = useState(0);
  const run = async (request: () => Promise<VisitorList>, message = "") => {
    setBusy(true);
    setError("");
    setDone("");
    try {
      setList(await request());
      setDraft(null);
      setDone(message);
    } catch (err) {
      setError(err instanceof Error ? err.message : t`操作失败，请重试`);
    } finally { setBusy(false); }
  };
  useEffect(() => {
    loadVisitors().then(setList, err => setError(err instanceof Error ? err.message : t`家庭成员读取失败`));
  }, [stamp]);
  const changeOwner = async (name: string, current: string, password: string) => {
    setBusy(true);
    setOwnerError("");
    try {
      setList(await saveOwner(name, current, password));
      // 首页不再提醒起名字
      if (workspaceKey) parent.postMessage("refresh-state", location.origin);
      setOwnerSaved(count => count + 1);
    } catch (err) {
      setOwnerError(err instanceof Error ? err.message : t`操作失败，请重试`);
    } finally { setBusy(false); }
  };

  const { visitors, cars, accounts } = list ?? { visitors: [], cars: [], accounts: [] };
  const edit = (next: VisitorDraft | null) => { setDraft(next); setError(""); setDone(""); };
  const change = (part: Partial<VisitorDraft>) => setDraft(prev => prev && { ...prev, ...part });
  const several = accounts.length > 1;
  const owner = (key: string) => accounts.find(account => account.key === key)?.title;
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (draft) void run(() => saveVisitor(draft), draft.id && draft.password ? t`已保存。${draft.name} 的设备要用新密码重新登录。` : t`已保存`);
  };

  return <>
    {list?.owner ? <OwnerCard key={ownerSaved} owner={list.owner} busy={busy} error={ownerError} leave={leave} onSave={(...change) => void changeOwner(...change)} />
      : (list || error) && leave && <div className="journey-actions">{leave}</div>}
    {!list && error && <p className="problem" role="alert">{error}</p>}
    {list && <><section className="stat-chart">
      <div className="card-head">
        <h2>{t`家庭成员`}</h2>
        {!draft && <button type="button" className="btn" aria-label={t`添加家庭成员`} onClick={() => edit(NOBODY)}>{t`添加`}</button>}
        <p className="stat-note">{t`每人一个密码，用谁的密码进来，就按谁的权限显示。`}{visitors.length > 0 && t`新加的车和账号，要在这里勾选后他们才看得到。`}</p>
      </div>
      {visitors.length > 0 ? <ul className="visitor-list">{visitors.map(visitor => <li key={visitor.id}>
        <span><strong>{visitor.name}</strong> <b className="plan-tag">{LEVELS.find(level => level.id === visitor.level)!.label}</b>
          <small>{visitorSummary(visitor, list!)}</small></span>
        <span className="journey-actions">
          <button type="button" className="btn ghost" disabled={busy} aria-label={t`修改 ${visitor.name}`} onClick={() => edit({ ...visitor, password: "" })}>{t`修改`}</button>
          <button type="button" className="btn ghost" disabled={busy} aria-label={t`删除 ${visitor.name}`} onClick={async () => {
            if (await ask(t`删除「${visitor.name}」？他的设备会立即退出。`, t`删除`)) void run(() => removeVisitor(visitor.id), t`已删除 ${visitor.name}`);
          }}>{t`删除`}</button></span></li>)}</ul> : <p className="visitor-none">{t`还没有添加，现在只有你自己能登录。`}</p>}
      {!draft && error && <p className="problem" role="alert">{error}</p>}
      {done && <p className="stat-note" role="status">{done}</p>}
      {(visitors.length > 0 || draft) && <p className="stat-note limits">{t`管不到的地方：能打开服务器文件的人可以读到全部数据；Webhook、Telegram 和 Home Assistant 里的内容不区分是谁在看。`}</p>}
    </section>
    {draft && <form className="stat-chart journey-form visitor-form" onSubmit={submit}>
      <h2>{draft.id ? t`修改家庭成员` : t`添加家庭成员`}</h2>
      <label>{say`名字${<input type="text" required maxLength={20} autoFocus value={draft.name} placeholder={t`如 爸爸`} autoComplete="off" onChange={event => change({ name: event.target.value })} />}`}</label>
      <label>{draft.id ? t`新密码（不改就留空）` : t`密码`}<input type="text" required={!draft.id} minLength={6} value={draft.password} placeholder={t`至少 6 位，不能和别人相同`}
        autoComplete="off" autoCapitalize="none" spellCheck={false} onChange={event => change({ password: event.target.value })} /></label>
      <fieldset className="wide"><legend>{t`权限`}</legend>
        {LEVELS.map(level => <label key={level.id}><input type="radio" name="level" checked={draft.level === level.id} onChange={() => change({ level: level.id })} />
          <span>{level.label}<small>{level.note}</small></span></label>)}</fieldset>
      {draft.level !== "admin" && <>
        <fieldset className="wide"><legend>{t`能看哪些车`}</legend>
          {cars.map(car => <label key={car.key}><input type="checkbox" checked={draft.cars.includes(car.key)} onChange={() => change({ cars: toggled(draft.cars, car.key) })} />
            <span>{car.name}{several && <small>{owner(car.account)}</small>}</span></label>)}</fieldset>
        <fieldset className="wide"><legend>{t`能看哪些账号的积分和福利`}</legend>
          <p className="stat-note">{t`签到、福利、盲盒和不属于某辆车的订单。不勾选就都不显示。`}</p>
          {accounts.map(account => <label key={account.key}><input type="checkbox" checked={draft.accounts.includes(account.key)}
            onChange={() => change({ accounts: toggled(draft.accounts, account.key) })} /><span>{account.title}</span></label>)}</fieldset>
      </>}
      {error && <p className="problem wide" role="alert">{error}</p>}
      <div className="wide journey-actions"><button className="btn primary" disabled={busy}>{busy ? t`保存中…` : t`保存`}</button>
        <button type="button" className="btn ghost" disabled={busy} onClick={() => edit(null)}>{t`取消`}</button></div>
    </form>}
    </>}
  </>;
}
