import { t } from "../../apps/web/i18n.js";
import { say } from "../lib/say";
import { useCallback, useEffect, useState, type FormEvent } from "react";
import { ask } from "../lib/ask";
import {
  backUpNow, draftOf, listBackups, loadAutoBackup, PLACES, restoreFrom, savePlace, setBackupPassword, targetState, turnOff,
  type AutoBackup, type BackupFile, type BackupTarget, type PlaceDraft, type PlaceKind,
} from "../lib/auto-backup";
import { formatFileSize } from "../lib/storage-files";
import { fmtTime } from "../lib/vehicle";

const KINDS: PlaceKind[] = ["folder", "webdav", "s3"];
const kindsOf = (state: AutoBackup) => KINDS.filter(kind => state[kind]);
const messageOf = (err: unknown) => err instanceof Error ? err.message : t`操作失败，请重试`;

/** 备份或恢复进行时每秒看一次；恢复时服务会重启，中间连不上是正常的 */
function useAutoBackup() {
  const [state, setState] = useState<AutoBackup | null>(null);
  const [error, setError] = useState("");
  const running = state?.running;
  const read = useCallback((quiet: boolean) =>
    loadAutoBackup().then(next => { setState(next); setError(""); }, err => { if (!quiet) setError(messageOf(err)); }), []);
  useEffect(() => { void read(false); }, [read]);
  useEffect(() => {
    if (!running) return;
    const timer = window.setInterval(() => void read(true), 1000);
    return () => clearInterval(timer);
  }, [running, read]);
  return { state, setState, error };
}

function PlaceFields({ place, app, saved, disabled, onChange }: {
  place: PlaceDraft; app: AutoBackup["app"]; saved: boolean; disabled: boolean; onChange: (place: PlaceDraft) => void;
}) {
  const input = (key: "path" | "url" | "region" | "user" | "password", placeholder = "") =>
    <input type={key === "password" ? "password" : "text"} value={place[key]} disabled={disabled} placeholder={placeholder}
      autoComplete={key === "password" ? "new-password" : "off"} autoCapitalize="none" spellCheck={false}
      onChange={event => onChange({ ...place, [key]: event.target.value })} />;
  if (place.kind === "folder") return <div className="env-form-grid">
    <label className="env-field-span2">{say`目录${<span className="env-field-hint">{app === "mac" ? t`移动硬盘或已连接的 NAS 目录，如 /Volumes/备份盘/nio-mate。不要和数据放在同一块硬盘上。`
        : t`容器里的目录，如 /backup。要先把 NAS 上另一块硬盘的目录挂载进容器，做法见配置说明的“自动备份”。`}</span>}${input("path", app === "mac" ? t`/Volumes/备份盘/nio-mate` : "/backup")}`}</label>
  </div>;
  if (place.kind === "s3") return <div className="env-form-grid">
    <label className="env-field-span2">{say`存储桶地址${<span className="env-field-hint">{t`阿里云 OSS、腾讯云 COS、Cloudflare R2、MinIO 等。要带桶名：阿里云、腾讯云写在域名里，R2、MinIO 写在最后，如 http://192.168.1.2:9000/桶名。桶要先建好，并设为私有。`}</span>}${input("url", t`https://桶名.oss-cn-hangzhou.aliyuncs.com`)}`}</label>
    <label>{say`AccessKey ID${input("user")}`}</label>
    <label>{say`AccessKey Secret${input("password", saved ? t`已保存，不改就留空` : "")}`}</label>
    <label>{say`区域${input("region", t`一般留空，提示不对时再填`)}`}</label>
  </div>;
  return <div className="env-form-grid">
    <label className="env-field-span2">{say`地址${<span className="env-field-hint">{t`带上文件夹，没有会自动新建。坚果云填 https://dav.jianguoyun.com/dav/nio-mate`}</span>}${input("url", "https://dav.jianguoyun.com/dav/nio-mate")}`}</label>
    <label>{say`账号${input("user")}`}</label>
    <label>{say`密码${input("password", saved ? t`已保存，不改就留空` : t`坚果云要用应用密码`)}`}</label>
  </div>;
}

function PlaceForm({ kind, saved, state, onState }: { kind: PlaceKind; saved: BackupTarget; state: AutoBackup; onState: (state: AutoBackup) => void }) {
  const [draft, setDraft] = useState(() => draftOf(kind, saved));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const run = async (request: () => Promise<AutoBackup>) => {
    setBusy(true);
    setError("");
    try {
      onState(await request());
      setDraft(prev => ({ ...prev, password: "" }));
    } catch (err) { setError(messageOf(err)); } finally { setBusy(false); }
  };
  const shown = targetState(saved, state.running);
  return <form className="api-form auto-backup-place" onSubmit={event => { event.preventDefault(); void run(() => savePlace(draft)); }}>
    <h4>{kind === "folder" ? t`备份到目录` : kind === "s3" ? t`备份到 S3 对象存储` : t`备份到 WebDAV`}</h4>
    <p className={shown.bad ? "problem" : "muted api-hint"} role="status">{shown.text}</p>
    <PlaceFields place={draft} app={state.app} saved={Boolean(saved.url)} disabled={busy} onChange={setDraft} />
    {error && <p className="problem" role="alert">{error}</p>}
    <div className="row">
      <button type="submit" className="btn primary" disabled={busy || !!state.running}>{busy ? t`正在检查…` : saved.on ? t`保存并备份` : t`开启并备份`}</button>
      {saved.on && <button type="button" className="btn ghost" disabled={busy} onClick={() => void run(() => turnOff(kind))}>{t`关闭‖备份`}</button>}
    </div>
  </form>;
}

function PasswordForm({ state, onState }: { state: AutoBackup; onState: (state: AutoBackup) => void }) {
  const [open, setOpen] = useState(!state.hasPassword);
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  if (!open) return <div className="row auto-backup-password"><span>{t`备份密码已设置`}</span>
    <button type="button" className="btn ghost" onClick={() => setOpen(true)}>{t`更换`}</button></div>;
  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (password !== again) return setError(t`两次输入的密码不同`);
    setBusy(true);
    setError("");
    try {
      onState(await setBackupPassword(password));
      setPassword("");
      setAgain("");
      setOpen(false);
    } catch (err) { setError(messageOf(err)); } finally { setBusy(false); }
  };
  return <form className="api-form" onSubmit={save}>
    <h4>{state.hasPassword ? t`更换备份密码` : t`先设置备份密码`}</h4>
    <p className="muted api-hint">{say`备份里有登录信息和行车轨迹，上传前会用这个密码加密。请把密码记在别处：忘记以后，谁都打不开这些备份。${state.hasPassword && t`更换只影响以后的备份，以前的仍用当时的密码。`}`}</p>
    <div className="env-form-grid">
      <label>{say`备份密码${<input type="password" required minLength={8} value={password} placeholder={t`至少 8 位`} autoComplete="new-password" disabled={busy} onChange={event => setPassword(event.target.value)} />}`}</label>
      <label>{say`再输入一次${<input type="password" required value={again} autoComplete="new-password" disabled={busy} onChange={event => setAgain(event.target.value)} />}`}</label>
    </div>
    {error && <p className="problem" role="alert">{error}</p>}
    <div className="row"><button type="submit" className="btn primary" disabled={busy}>{busy ? t`保存中…` : t`保存密码`}</button>
      {state.hasPassword && <button type="button" className="btn ghost" disabled={busy} onClick={() => setOpen(false)}>{t`取消`}</button>}</div>
  </form>;
}

function Restore({ state, onState }: { state: AutoBackup; onState: (state: AutoBackup) => void }) {
  const [place, setPlace] = useState(() => {
    const kind = (["webdav", "s3", "folder"] as const).find(kind => state[kind]?.url || state[kind]?.path) ?? "webdav";
    return draftOf(kind, state[kind]);
  });
  const [files, setFiles] = useState<BackupFile[] | null>(null);
  const [chosen, setChosen] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const change = (next: PlaceDraft) => { setPlace(next); setFiles(null); setError(""); };
  const restoring = state.running === "restore";
  const [before] = useState(state.restored?.at);
  useEffect(() => {
    // 账号、车辆和所有页面都换成了备份里的
    if (state.restored && state.restored.at !== before) (window.top ?? window).location.assign("/");
  }, [state.restored, before]);

  const look = async () => {
    setBusy(true);
    setError("");
    try {
      const found = await listBackups(place);
      setFiles(found);
      setChosen(found[0]?.name ?? "");
    } catch (err) { setError(messageOf(err)); } finally { setBusy(false); }
  };
  const restore = async () => {
    if (!await ask(t`恢复会用备份替换这里的全部账号、车辆、记录和设置，备份之后的新记录不会保留。现在的数据会移到数据目录的 before-restore，保留到下次恢复。`, t`恢复`)) return;
    setBusy(true);
    setError("");
    try { onState(await restoreFrom(place, chosen, password)); }
    catch (err) { setError(messageOf(err)); }
    finally { setBusy(false); }
  };
  const locked = busy || !!state.running;
  return <form className="api-form" onSubmit={event => { event.preventDefault(); void (files?.length ? restore() : look()); }}>
    <div className="look-options" role="radiogroup" aria-label={t`备份在哪里`}>
      {kindsOf(state).map(kind => <button key={kind} type="button" role="radio" aria-checked={place.kind === kind} disabled={locked}
        className={`look-option${place.kind === kind ? " active" : ""}`} onClick={() => change(draftOf(kind, state[kind]))}>{PLACES[kind]}</button>)}
    </div>
    <PlaceFields place={place} app={state.app} saved={Boolean(state[place.kind]?.url)} disabled={locked} onChange={change} />
    {files?.length === 0 && <p className="muted api-hint" role="status">{t`这里没有备份。`}</p>}
    {!!files?.length && <div className="env-form-grid">
      <label>{say`选择备份${<select value={chosen} disabled={locked} onChange={event => setChosen(event.target.value)}>
        {files.map(file => <option key={file.name} value={file.name}>{file.at ? fmtTime(file.at) : file.name} · {formatFileSize(file.size)}{file.own ? "" : t` · 其他设备`}</option>)}
      </select>}`}</label>
      <label>{say`备份密码${<input type="password" value={password} disabled={locked} autoComplete="off" required={!state.hasPassword}
        placeholder={state.hasPassword ? t`和现在的相同就留空` : t`备份时设置的密码`} onChange={event => setPassword(event.target.value)} />}`}</label>
    </div>}
    {(error || state.restoreError) && !restoring && <p className="problem" role="alert">{error || state.restoreError}</p>}
    {restoring && <p className="muted api-hint" role="status">{t`正在恢复，完成后会自动重启并重新打开页面…`}</p>}
    <div className="row"><button type="submit" className={"btn" + (files?.length ? " primary" : "")} disabled={locked}>
      {restoring ? t`正在恢复…` : files?.length ? t`恢复这份备份` : busy ? t`正在查找…` : t`查找备份`}</button></div>
  </form>;
}

export function AutoBackupPanel() {
  const { state, setState, error } = useAutoBackup();
  const [failed, setFailed] = useState("");
  const on = !!state && KINDS.some(kind => state[kind]?.on);
  return <section className="auto-backup">
    <div className="settings-head"><h3>{t`自动备份`}</h3>
      {on && <button type="button" className="btn" disabled={!!state.running} onClick={() => {
        setFailed("");
        backUpNow().then(setState, err => setFailed(messageOf(err)));
      }}>{state.running === "backup" ? t`正在备份…` : t`立即备份`}</button>}</div>
    {(error || failed) && <p className="problem" role="alert">{error || failed}</p>}
    {!state && !error && <p className="muted">{t`加载中…`}</p>}
    {state && <>
      <p className="muted api-hint">{t`每天凌晨 4 点备份一次，关机错过的开机后补上。包含所有账号、车辆、记录和设置，每个位置保留最近 ${state.keep} 份。几个位置可以同时开。`}</p>
      {state.restored && <p className="muted api-hint">{t`这里的数据恢复自 ${fmtTime(state.restored.from)} 的备份。`}</p>}
      <PasswordForm state={state} onState={setState} />
      {state.hasPassword && kindsOf(state).map(kind => <PlaceForm key={kind} kind={kind} saved={state[kind]!} state={state} onState={setState} />)}
      <details className="auto-backup-restore"><summary>{t`从备份恢复`}</summary><Restore state={state} onState={setState} /></details>
    </>}
  </section>;
}

/** 新装好、还没有登录时用，从登录页打开 */
export function RestorePage() {
  const { state, setState, error } = useAutoBackup();
  return <div className="workspace restore-page">
    <header className="section-actions"><h1>{t`从备份恢复`}</h1><a className="btn ghost" href="/">{t`返回登录`}</a></header>
    {error && <p className="problem" role="alert">{error}</p>}
    {state && <section className="panel auto-backup">
      <p className="muted api-hint">{t`选择以前的自动备份存放的位置。恢复后账号、车辆、记录和设置都会回来，不用重新登录，并继续备份到同一个位置。原来的设备如果还在运行，请先停掉，以免两边重复签到。`}</p>
      <Restore state={state} onState={setState} />
    </section>}
  </div>;
}
