import { fromServer, t } from "../../apps/web/i18n.js";
import { accountLines, leaveQuestion, type AccountInfo } from "../../apps/web/accounts.js";
import type { Brand } from "../../apps/web/nav.js";
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { ask } from "../lib/ask";
import type { AccountStatus, NioCaptcha, NioLoginMode } from "../lib/nio-account";
import { fmtTime } from "../lib/vehicle";
import { webAccount } from "../lib/web-account";
import { BrandPicture, CarPicture } from "./CarPicture";

interface Props {
  status: AccountStatus;
  onChange: (status: AccountStatus) => void;
}

const BRANDS: Record<Brand, string> = { nio: t`蔚来`, onvo: t`乐道`, firefly: t`萤火虫` };
const CAPTCHA_SCRIPT = "https://cstaticdun.126.net/load.min.js";
const CAPTCHA_ID = "7dbe434c7764491daa9aea89c26f4836";

declare global {
  interface Window {
    initNECaptcha?: (options: Record<string, unknown>, onload?: () => void, onerror?: (err: unknown) => void) => void;
  }
}

function loadCaptchaScript(): Promise<void> {
  if (typeof window.initNECaptcha === "function") return Promise.resolve();
  const existing = document.querySelector<HTMLScriptElement>(`script[data-nio-captcha="1"]`);
  if (existing) {
    return new Promise((resolve, reject) => {
      existing.addEventListener("load", () => resolve(), { once: true });
      existing.addEventListener("error", () => reject(new Error(t`验证码组件加载失败`)), { once: true });
    });
  }
  return new Promise((resolve, reject) => {
    const script = document.createElement("script");
    script.src = `${CAPTCHA_SCRIPT}?t=${Math.floor(Date.now() / 60000)}`;
    script.async = true;
    script.dataset.nioCaptcha = "1";
    // 留着没有用的，再点时等的还是这一个；要先登录的无线网会给出别的内容
    const fail = () => { script.remove(); reject(new Error(t`验证码组件加载失败，请检查网络`)); };
    script.onload = () => typeof window.initNECaptcha === "function" ? resolve() : fail();
    script.onerror = fail;
    document.head.appendChild(script);
  });
}

function CaptchaDialog({ captchaId, onDone, onClose }: {
  captchaId: string;
  onDone: (ticket: string) => void;
  onClose: () => void;
}) {
  const [error, setError] = useState("");
  const boxRef = useRef<HTMLDivElement>(null);
  const doneRef = useRef(onDone);
  doneRef.current = onDone;

  useEffect(() => {
    let disposed = false;
    loadCaptchaScript().then(() => {
      if (disposed || !boxRef.current || typeof window.initNECaptcha !== "function") return;
      window.initNECaptcha({
        captchaId,
        element: "#nio-panel-captcha",
        mode: "embed",
        width: "auto",
        maxWidth: "320px",
        protocol: "https",
        lang: "zh-CN",
        onVerify: (value: { validate?: string } | null, data?: { validate?: string }) => {
          const ticket = value?.validate ?? data?.validate;
          if (ticket) doneRef.current(ticket);
        },
        onError: (err: unknown) => setError(err instanceof Error ? err.message : t`安全验证失败，请重试`),
      }, () => {}, () => setError(t`验证码组件初始化失败，请稍后重试`));
    }).catch(err => {
      if (!disposed) setError(err instanceof Error ? err.message : t`验证码组件加载失败`);
    });
    return () => { disposed = true; };
  }, [captchaId]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => { if (event.key === "Escape") onClose(); };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  return <div className="nio-captcha-backdrop" role="dialog" aria-modal="true" aria-label={t`安全验证`} onClick={onClose}>
    <div className="nio-captcha-card" onClick={event => event.stopPropagation()}>
      <div className="nio-captcha-head">
        <h4>{t`安全验证`}</h4>
        <button type="button" className="nio-captcha-close" aria-label={t`关闭`} onClick={onClose}>×</button>
      </div>
      <div id="nio-panel-captcha" ref={boxRef} className="nio-captcha-body" />
      {error && <p className="nas-error">{error}</p>}
    </div>
  </div>;
}

/** Mac 版添加账号、重新登录时的弹窗，后面仍是原来的页面；网页版的在外壳里 */
function LoginDialog({ title, note, checking, onClose, children }: {
  title: string; note: string; checking: boolean; onClose: () => void; children: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => { ref.current?.showModal(); }, []);
  // 安全验证开着时，Esc 只关掉它
  return <dialog ref={ref} className="login-dialog" aria-labelledby="login-dialog-title" onClose={onClose}
    onCancel={event => { if (checking) event.preventDefault(); }}>
    <h2 id="login-dialog-title">{title}</h2>
    <p className="stat-note">{note}</p>
    {children}
    <button type="button" className="nio-captcha-close" aria-label={t`关闭`} onClick={() => ref.current?.close()}>×</button>
  </dialog>;
}

/** 车企账号：每个账号的登录状态和它的车，在这里添加、重新登录、改名和解除绑定 */
export function NioAccountPanel({ status, onChange }: Props) {
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [mode, setMode] = useState<NioLoginMode>("sms");
  const [mobile, setMobile] = useState("");
  const [code, setCode] = useState("");
  const [password, setPassword] = useState("");
  const [notice, setNotice] = useState("");
  const [countdown, setCountdown] = useState(0);
  const [captcha, setCaptcha] = useState<{ id: string; forMobile: string } | null>(null);
  /** 网页版没有，登录在外壳的登录页里做 */
  const app = window.nioAccount;
  const account = app ?? webAccount;
  /** 没选时不显示表单：同一个手机号在每个品牌都能登录，选错了读到的是别的车 */
  const [brand, setBrand] = useState<Brand>();
  /** 正在登录的账号；new 是再加一个 */
  const [signing, setSigning] = useState<AccountInfo | "new" | null>(null);
  const again = signing === "new" ? null : signing;
  /** 正在改名的账号 */
  const [renaming, setRenaming] = useState<{ key: string; name: string } | null>(null);

  useEffect(() => {
    if (countdown <= 0) return;
    const timer = window.setInterval(() => setCountdown(value => (value <= 1 ? 0 : value - 1)), 1000);
    return () => window.clearInterval(timer);
  }, [countdown]);

  const cleanError = (err: unknown) => {
    const message = err instanceof Error ? err.message : t`账号操作失败`;
    return message.replace(/^Error invoking remote method .*?: Error: /, "");
  };

  const run = async (label: string, request: () => Promise<AccountStatus>) => {
    setBusy(label);
    setError("");
    try {
      onChange(await request());
      return true;
    } catch (err) {
      setError(cleanError(err));
      return false;
    } finally {
      setBusy("");
    }
  };

  const sendCode = useCallback(async (captchaValue?: NioCaptcha) => {
    if (!app || !brand) return;
    if (!/^1\d{10}$/.test(mobile.replace(/\s/g, ""))) {
      setError(t`请输入正确的 11 位手机号`);
      return;
    }
    setBusy(t`正在发送验证码…`);
    setError("");
    try {
      const result = await app.sendLoginCode({ brand, mobile: mobile.replace(/\s/g, ""), countryCode: "86", captcha: captchaValue });
      if (result.ok) {
        setNotice(t`验证码已发送，请查收短信`);
        setCountdown(60);
        return;
      }
      if (result.requireCaptcha) {
        setNotice("");
        setCaptcha({ id: result.captchaId || CAPTCHA_ID, forMobile: mobile.replace(/\s/g, "") });
        return;
      }
      setError(fromServer(result.message) || t`获取验证码失败`);
    } catch (err) {
      setError(cleanError(err));
    } finally {
      setBusy("");
    }
  }, [app, brand, mobile]);

  const submit = async () => {
    if (!app || !brand) return;
    const cleanMobile = mobile.replace(/\s/g, "");
    if (!/^1\d{10}$/.test(cleanMobile)) { setError(t`请输入正确的 11 位手机号`); return; }
    if (mode === "sms" && !/^\d{4,8}$/.test(code.trim())) { setError(t`请输入短信验证码`); return; }
    if (mode === "password" && !password) { setError(t`请输入密码`); return; }
    const done = await run(t`正在登录…`, () => app.nativeLogin({
      brand, account: again?.key, mode, mobile: cleanMobile, countryCode: "86",
      code: code.trim(), password: password,
    }));
    setCode("");
    setPassword("");
    if (done) close();
  };
  const chooseBrand = (next?: Brand) => {
    setBrand(next);
    // 乐道和萤火虫的网页登录只有短信验证码
    if (next !== "nio") setMode("sms");
    setError("");
    setNotice("");
  };
  const close = () => {
    setSigning(null);
    chooseBrand();
  };

  const signIn = (which: AccountInfo | "new") => {
    if (!app) return parent.postMessage({ login: which === "new" ? "" : which.key }, location.origin);
    chooseBrand(which === "new" ? undefined : which.brand);
    setMobile("");
    setSigning(which);
  };
  const accounts = status.accounts ?? [];
  const forget = async (item: AccountInfo) => {
    const label = item.unbound ? t`从列表移除` : t`解除绑定`;
    if (await ask(leaveQuestion(item), label)) void run(t`正在${label}…`, () => account.logout(item.key, item.unbound));
  };
  // 连接的服务器版本较旧时没有账号列表
  const older = !accounts.length && status.loggedIn;
  /** 第一次登录，表单直接在页面上 */
  const first = Boolean(app) && !accounts.length && !older;

  const form = <>
    <form className="nio-login-form" onSubmit={event => { event.preventDefault(); void submit(); }}>
      {!again && <div className="nio-login-tabs" role="radiogroup" aria-label={t`品牌`}>
        {(Object.keys(BRANDS) as Brand[]).map(id => <button key={id} type="button" role="radio" aria-checked={brand === id}
          className={brand === id ? "active" : ""} onClick={() => chooseBrand(id)}>{BRANDS[id]}</button>)}
      </div>}
      {brand === "nio" && <div className="nio-login-tabs" role="tablist" aria-label={t`登录方式`}>
        <button type="button" role="tab" aria-selected={mode === "sms"} className={mode === "sms" ? "active" : ""}
          onClick={() => { setMode("sms"); setError(""); setNotice(""); }}>{t`验证码登录`}</button>
        <button type="button" role="tab" aria-selected={mode === "password"} className={mode === "password" ? "active" : ""}
          onClick={() => { setMode("password"); setError(""); setNotice(""); }}>{t`密码登录`}</button>
      </div>}
      {brand && <>
        <div className="nio-login-field">
          <span className="nio-login-prefix">+86</span>
          <input type="tel" inputMode="numeric" autoComplete="tel" value={mobile} maxLength={11}
            placeholder={t`请输入手机号`} disabled={!!busy}
            onChange={event => setMobile(event.target.value.replace(/\D/g, "").slice(0, 11))} />
        </div>
        {mode === "sms" ? (
          <div className="nio-login-field">
            <input type="text" inputMode="numeric" autoComplete="one-time-code" value={code} maxLength={6}
              placeholder={t`请输入短信验证码`} disabled={!!busy}
              onChange={event => setCode(event.target.value.replace(/\D/g, "").slice(0, 6))} />
            <button type="button" className="nio-code-button" disabled={!!busy || countdown > 0}
              onClick={() => void sendCode()}>
              {countdown > 0 ? t`${countdown}s 后重发` : t`获取验证码`}
            </button>
          </div>
        ) : (
          <div className="nio-login-field">
            <input type="password" autoComplete="current-password" value={ password }
              placeholder={t`请输入登录密码`} disabled={!!busy}
              onChange={event => setPassword(event.target.value)} />
          </div>
        )}
        <div className="nio-login-actions">
          <button type="submit" className="btn primary" disabled={!!busy}>
            {busy ? busy : mode === "sms" ? t`登录` : t`密码登录‖按钮`}
          </button>
          {!again && <button type="button" className="btn-link" disabled={!!busy}
            onClick={() => void run(t`等待登录…`, app!.login).then(done => { if (done) close(); })}>{t`在单独的窗口里登录`}</button>}
        </div>
      </>}
    </form>
    <div role="status" aria-live="polite">
      {notice && <p className="muted">{notice}</p>}
      {error && <p className="nas-error">{error}</p>}
    </div>
    {captcha && (
      <CaptchaDialog
        captchaId={captcha.id}
        onDone={ticket => {
          const value = { id: captcha.id, ticket, type: "netease" };
          setCaptcha(null);
          if (captcha.forMobile === mobile.replace(/\s/g, "")) void sendCode(value);
        }}
        onClose={() => setCaptcha(null)}
      />
    )}
  </>;

  return (
    <section className="stat-chart nio-account" aria-label={t`车企账号`}>
      {first && !signing && <BrandPicture brand={brand} />}
      <div className="card-head">
        <h2>{first ? t`登录账号` : t`车企账号`}</h2>
        {!first && <button type="button" className="btn" disabled={!!busy} onClick={() => signIn("new")}>{t`添加账号`}</button>}
        <p className="stat-note">{!first ? t`家人的账号、别的品牌都可以加进来。新车没有出现时，点「检查登录和车辆」。`
          : brand ? t`用手机号和短信验证码登录，蔚来账号也可以用密码。` : t`先选车的品牌，再用手机号登录。`}</p>
      </div>

      {accounts.length > 0 && <ul className="account-list">
        {accounts.map(item => {
          const ended = item.result === "reauth";
          const cars = status.cars.filter(car => car.account === item.key);
          return <li key={item.key}>
            <div>
              {renaming?.key === item.key ? <form className="row" onSubmit={event => {
                event.preventDefault();
                void run(t`正在保存…`, () => account.rename(item.key, renaming.name)).then(done => { if (done) setRenaming(null); });
              }}>
                <input type="text" aria-label={t`账号名字`} placeholder={t`例如“家人”，留空则显示品牌`} maxLength={20} autoFocus value={renaming.name}
                  onChange={event => setRenaming({ key: item.key, name: event.target.value })} />
                <button type="submit" className="btn" disabled={!!busy}>{t`保存`}</button>
                <button type="button" className="btn ghost" onClick={() => setRenaming(null)}>{t`取消`}</button>
              </form> : <h3>{item.title}<small>{[item.name ? BRANDS[item.brand] : "", !cars.length && item.cars ? t`${item.cars} 辆车` : ""].filter(Boolean).join(" · ")}</small></h3>}
              {accountLines(item, fmtTime).map((line, i) => <p key={line} className="account-state" data-state={i ? undefined : item.unbound ? "off" : ended ? "ended" : "on"}>{line}</p>)}
            </div>
            <div className="row">
              {ended ? <button type="button" className={item.unbound ? "btn" : "btn primary"} disabled={!!busy} aria-label={t`重新登录：${item.title}`} onClick={() => signIn(item)}>{t`重新登录`}</button>
                : <button type="button" className="btn" disabled={!!busy} aria-label={t`检查登录和车辆：${item.title}`} onClick={() => void run(t`正在检查登录状态…`, () => account.refresh(item.key))}>{t`检查登录和车辆`}</button>}
              <button type="button" className="btn ghost" disabled={!!busy} aria-label={t`改名：${item.title}`} onClick={() => setRenaming({ key: item.key, name: item.name ?? "" })}>{t`改名`}</button>
              <button type="button" className="btn ghost" disabled={!!busy} aria-label={(item.unbound ? t`从列表移除：` : t`解除绑定：`) + item.title} onClick={() => void forget(item)}>{item.unbound ? t`从列表移除` : t`解除绑定`}</button>
            </div>
            {cars.length > 0 && <ul className="account-cars">{cars.map(car => <li key={car.id}>
              <CarPicture car={car} decorative /><span>{car.name}</span>
              {car.paused && !car.expired && <small>{t`已暂停记录`}</small>}</li>)}</ul>}
          </li>;
        })}
      </ul>}
      {older && <div className="row">
        <button type="button" className="btn" disabled={!!busy} onClick={() => void run(t`正在检查登录状态…`, () => account.refresh())}>{t`检查登录`}</button>
        <button type="button" className="btn" disabled={!!busy} onClick={() => void run(t`正在查询车辆…`, () => account.vehicles())}>{t`重新读取车辆`}</button>
        <button type="button" className="btn ghost" disabled={!!busy} onClick={() => void run(t`正在退出…`, () => account.logout())}>{t`退出登录`}</button>
      </div>}

      {signing ? <LoginDialog key={again?.key ?? "new"} title={again ? t`重新登录「${again.title}」` : t`添加账号`} checking={Boolean(captcha)} onClose={close}
        note={again ? t`用这个账号原来的手机号。换成别的手机号不会保存，也不会多出一个账号。` : t`每个品牌要分别登录，手机号可以相同。`}>{form}</LoginDialog> : first && form}

      <div role="status" aria-live="polite">
        {busy && !signing && !first && <p className="muted">{busy}</p>}
        {!accounts.length && status.message && <p>{fromServer(status.message)}</p>}
        {status.vehicleError && <p>{fromServer(status.vehicleError)}</p>}
        {error && !signing && !first && <p className="nas-error">{error}</p>}
      </div>
    </section>
  );
}
