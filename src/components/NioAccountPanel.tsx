import { accountLines, leaveQuestion, type AccountInfo } from "../../apps/web/accounts.js";
import { brandOf, type Brand } from "../../apps/web/nav.js";
import connectionImage from "../../apps/web/cars/ES6.webp";
import { useCallback, useEffect, useRef, useState } from "react";
import { ask } from "../lib/ask";
import type { AccountStatus, NioCaptcha, NioLoginMode } from "../lib/nio-account";
import { fmtTime } from "../lib/vehicle";

interface Props {
  status: AccountStatus | null;
  autoCheckin: boolean;
  onChange: (status: AccountStatus) => void;
  onCheckin: () => void;
}

const BRANDS: Record<Brand, string> = { nio: "蔚来", onvo: "乐道", firefly: "萤火虫" };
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
      existing.addEventListener("error", () => reject(new Error("验证码组件加载失败")), { once: true });
    });
  }
  return new Promise((resolve, reject) => {
    const script = document.createElement("script");
    script.src = `${CAPTCHA_SCRIPT}?t=${Math.floor(Date.now() / 60000)}`;
    script.async = true;
    script.dataset.nioCaptcha = "1";
    script.onload = () => resolve();
    script.onerror = () => reject(new Error("验证码组件加载失败，请检查网络"));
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
        onError: (err: unknown) => setError(err instanceof Error ? err.message : "安全验证失败，请重试"),
      }, () => {}, () => setError("验证码组件初始化失败，请稍后重试"));
    }).catch(err => {
      if (!disposed) setError(err instanceof Error ? err.message : "验证码组件加载失败");
    });
    return () => { disposed = true; };
  }, [captchaId]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => { if (event.key === "Escape") onClose(); };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  return <div className="nio-captcha-backdrop" role="dialog" aria-modal="true" aria-label="安全验证" onClick={onClose}>
    <div className="nio-captcha-card" onClick={event => event.stopPropagation()}>
      <div className="nio-captcha-head">
        <h4>安全验证</h4>
        <button type="button" className="nio-captcha-close" aria-label="关闭" onClick={onClose}>×</button>
      </div>
      <div id="nio-panel-captcha" ref={boxRef} className="nio-captcha-body" />
      {error && <p className="nas-error">{error}</p>}
    </div>
  </div>;
}

export function NioAccountPanel({ status, autoCheckin, onChange, onCheckin }: Props) {
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [mode, setMode] = useState<NioLoginMode>("sms");
  const [mobile, setMobile] = useState("");
  const [code, setCode] = useState("");
  const [password, setPassword] = useState("");
  const [notice, setNotice] = useState("");
  const [countdown, setCountdown] = useState(0);
  const [captcha, setCaptcha] = useState<{ id: string; forMobile: string } | null>(null);
  const account = window.nioAccount;
  const nio = status?.nio ?? brandOf(status?.brand) === "nio";
  const [brand, setBrand] = useState<Brand>("nio");
  /** 已登录时再加一个账号，或让失效的账号重新登录 */
  const [adding, setAdding] = useState(false);
  /** 正在改名的账号 */
  const [renaming, setRenaming] = useState<{ key: string; name: string } | null>(null);

  useEffect(() => {
    if (countdown <= 0) return;
    const timer = window.setInterval(() => setCountdown(value => (value <= 1 ? 0 : value - 1)), 1000);
    return () => window.clearInterval(timer);
  }, [countdown]);

  const cleanError = (err: unknown) => {
    const message = err instanceof Error ? err.message : "账号操作失败";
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
    if (!account) return;
    if (!/^1\d{10}$/.test(mobile.replace(/\s/g, ""))) {
      setError("请输入正确的 11 位手机号");
      return;
    }
    setBusy("正在发送验证码…");
    setError("");
    try {
      const result = await account.sendLoginCode({ brand, mobile: mobile.replace(/\s/g, ""), countryCode: "86", captcha: captchaValue });
      if (result.ok) {
        setNotice("验证码已发送，请查收短信");
        setCountdown(60);
        return;
      }
      if (result.requireCaptcha) {
        setNotice("");
        setCaptcha({ id: result.captchaId || CAPTCHA_ID, forMobile: mobile.replace(/\s/g, "") });
        return;
      }
      setError(result.message || "获取验证码失败");
    } catch (err) {
      setError(cleanError(err));
    } finally {
      setBusy("");
    }
  }, [account, brand, mobile]);

  const submit = async () => {
    if (!account) return;
    const cleanMobile = mobile.replace(/\s/g, "");
    if (!/^1\d{10}$/.test(cleanMobile)) { setError("请输入正确的 11 位手机号"); return; }
    if (mode === "sms" && !/^\d{4,8}$/.test(code.trim())) { setError("请输入短信验证码"); return; }
    if (mode === "password" && !password) { setError("请输入密码"); return; }
    const done = await run("正在登录…", () => account.nativeLogin({
      brand, mode, mobile: cleanMobile, countryCode: "86",
      code: code.trim(), password: password,
    }));
    setCode("");
    setPassword("");
    if (done) setAdding(false);
  };
  const chooseBrand = (next: Brand) => {
    setBrand(next);
    // 乐道和萤火虫的网页登录只有短信验证码
    if (next !== "nio") setMode("sms");
    setError("");
    setNotice("");
  };

  if (!account) return null;
  const accounts = status?.accounts ?? [];
  // 正在看的车登录失效了，别的账号还能用时，仍然可以管理账号
  const loggedIn = Boolean(status?.loggedIn) || accounts.some(item => item.result !== "reauth");
  const forget = async (item: AccountInfo) => {
    const label = item.unbound ? "从列表移除" : "解除绑定";
    if (await ask(leaveQuestion(item), label)) void run(`正在${label}…`, () => account.logout(item.key, item.unbound));
  };
  const form = !loggedIn || adding;

  return (
    <div className="sync-hub-panel-body nio-account">
      {status && !loggedIn && !accounts.length && <img className="connect-art" alt="蔚来 ES6 车型示意图" src={connectionImage} />}
      <div className="nio-account-head">
        <div>
          <h3>{adding ? "添加账号" : loggedIn ? "我的账号" : accounts.every(item => item.unbound) ? "登录账号" : "请重新登录"}</h3>
          {form ? <p className="muted">{adding ? "每个品牌要分别登录，手机号可以相同。" : brand === "nio" ? "使用手机号和短信验证码，或使用密码直接登录。" : "使用手机号和短信验证码登录。"}</p>
            : autoCheckin && nio && <p className="muted">已开启每日积分签到，09:00 后登录会自动补签。</p>}
        </div>
        {loggedIn && <button type="button" className={adding ? "btn ghost" : "btn"} disabled={!!busy}
          onClick={() => { setAdding(!adding); setError(""); setNotice(""); }}>{adding ? "返回" : "添加账号"}</button>}
      </div>

      {!adding && accounts.length > 0 && <ul className="account-list">
        {accounts.map(item => {
          const again = item.result === "reauth";
          return <li key={item.key}>
            {renaming?.key === item.key ? <form className="row" onSubmit={event => {
              event.preventDefault();
              void run("正在保存…", () => account.rename(item.key, renaming.name)).then(done => { if (done) setRenaming(null); });
            }}>
              <input type="text" aria-label="账号名字" placeholder="例如“家人”，留空则显示品牌" maxLength={20} autoFocus value={renaming.name}
                onChange={event => setRenaming({ key: item.key, name: event.target.value })} />
              <button type="submit" className="btn" disabled={!!busy}>保存</button>
              <button type="button" className="btn ghost" onClick={() => setRenaming(null)}>取消</button>
            </form> : <h4>{item.title}<small>{[item.name ? BRANDS[item.brand] : "", item.cars ? `${item.cars} 辆车` : ""].filter(Boolean).join(" · ")}</small></h4>}
            {accountLines(item, fmtTime).map(line => <p key={line} className={again && !item.unbound ? "nas-error" : "muted"}>{line}</p>)}
            <div className="row">
              {again ? <button type="button" className="btn" disabled={!!busy} onClick={() => { chooseBrand(item.brand); setAdding(loggedIn); }}>重新登录</button>
                : <button type="button" className="btn" disabled={!!busy} onClick={() => void run("正在检查登录状态…", () => account.refresh(item.key))}>检查登录</button>}
              <button type="button" className="btn ghost" disabled={!!busy} onClick={() => setRenaming({ key: item.key, name: item.name ?? "" })}>改名</button>
              <button type="button" className="btn ghost" disabled={!!busy} onClick={() => void forget(item)}>{item.unbound ? "从列表移除" : "解除绑定"}</button>
            </div>
          </li>;
        })}
      </ul>}
      {loggedIn && !accounts.length && <div className="row">
        <button type="button" className="btn" disabled={!!busy} onClick={() => void run("正在检查登录状态…", () => account.refresh())}>检查登录</button>
        <button type="button" className="btn ghost" disabled={!!busy} onClick={() => void run("正在退出…", () => account.logout())}>退出登录</button>
      </div>}

      {form && (
        <form className="nio-login-form" onSubmit={event => { event.preventDefault(); void submit(); }}>
          <div className="nio-login-tabs" role="radiogroup" aria-label="品牌">
            {(Object.keys(BRANDS) as Brand[]).map(id => <button key={id} type="button" role="radio" aria-checked={brand === id}
              className={brand === id ? "active" : ""} onClick={() => chooseBrand(id)}>{BRANDS[id]}</button>)}
          </div>
          {brand === "nio" && <div className="nio-login-tabs" role="tablist" aria-label="登录方式">
            <button type="button" role="tab" aria-selected={mode === "sms"} className={mode === "sms" ? "active" : ""}
              onClick={() => { setMode("sms"); setError(""); setNotice(""); }}>验证码登录</button>
            <button type="button" role="tab" aria-selected={mode === "password"} className={mode === "password" ? "active" : ""}
              onClick={() => { setMode("password"); setError(""); setNotice(""); }}>密码登录</button>
          </div>}
          <div className="nio-login-field">
            <span className="nio-login-prefix">+86</span>
            <input type="tel" inputMode="numeric" autoComplete="tel" value={mobile} maxLength={11}
              placeholder="请输入手机号" disabled={!!busy}
              onChange={event => setMobile(event.target.value.replace(/\D/g, "").slice(0, 11))} />
          </div>
          {mode === "sms" ? (
            <div className="nio-login-field">
              <input type="text" inputMode="numeric" autoComplete="one-time-code" value={code} maxLength={6}
                placeholder="请输入短信验证码" disabled={!!busy}
                onChange={event => setCode(event.target.value.replace(/\D/g, "").slice(0, 6))} />
              <button type="button" className="nio-code-button" disabled={!!busy || countdown > 0}
                onClick={() => void sendCode()}>
                {countdown > 0 ? `${countdown}s 后重发` : "获取验证码"}
              </button>
            </div>
          ) : (
            <div className="nio-login-field">
              <input type="password" autoComplete="current-password" value={ password }
                placeholder="请输入登录密码" disabled={!!busy}
                onChange={event => setPassword(event.target.value)} />
            </div>
          )}
          <div className="nio-login-actions">
            <button type="submit" className="btn primary" disabled={!!busy}>
              {busy ? busy : mode === "sms" ? "登录" : "密码登录"}
            </button>
            <button type="button" className="btn-link" disabled={!!busy}
              onClick={() => void run("等待登录…", account.login)}>在单独的窗口里登录</button>
          </div>
        </form>
      )}

      {loggedIn && !adding && (
        <div className="row">
          {status!.cars.length > 0 && <label className="change-poll-select">
            车辆
            <select value={status!.vehicleId ?? ""} disabled={!!busy}
              onChange={e => void run("正在切换车辆…", () => account.select(e.target.value))}>
              <option value="" disabled>选择车辆</option>
              {status!.cars.map(car => <option key={car.id} value={car.id}>{car.name} · {car.id.slice(-5)}</option>)}
            </select>
          </label>}
          <button type="button" className="btn" disabled={!!busy} onClick={() => void run("正在查询车辆…", account.vehicles)}>重新读取车辆</button>
          {nio && <button type="button" className="btn ghost" disabled={!!busy} onClick={onCheckin}>每日积分签到</button>}
        </div>
      )}

      <div role="status" aria-live="polite">
        {notice && form && <p className="muted">{notice}</p>}
        {status?.message && <p>{status.message}</p>}
        {status?.vehicleError && <p>{status.vehicleError}</p>}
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
    </div>
  );
}
