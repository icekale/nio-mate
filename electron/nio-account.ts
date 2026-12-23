import fs from "node:fs";
import path from "node:path";
import { BrowserWindow, ipcMain, session, type Cookie } from "electron";
import { writeFileAtomic } from "../scripts/atomic-write.js";
import { discoverVehicles } from "../scripts/nio-desktop-api.js";
import { NioSession, parseWebLogin, setDesktopSession, type SavedLogin, type WebLogin } from "../scripts/nio-session.js";
import { appendFetchLog } from "../scripts/fetch-log.js";
import type { AccountStatus } from "../src/lib/nio-account.js";
import { decryptLocal, encryptLocal, isLegacySessionPayload, loadOrCreateLocalKey } from "../scripts/local-crypto.js";
import type { NioCaptcha, NioCodeResult, NioNativeLoginInput } from "../src/lib/nio-account.js";
import { getLoginBlackbox } from "../scripts/mystery-box-blackbox.js";
import { loginWithPassword, loginWithSms, requestLoginCode } from "../scripts/nio-login.js";

const SITE = "https://www.nio.cn/";
const COOKIE = "nio-account-info";

function readLogin(cookie: Cookie) {
  if (cookie.name !== COOKIE || !["nio.cn", "www.nio.cn"].includes(cookie.domain?.replace(/^\./, "") ?? "")) return null;
  return parseWebLogin(cookie.value, cookie.expirationDate);
}

/** 由官网处理手机号、验证码和人机验证。只在这个独立分区中等待官网更新登录态。 */
function visitSite(isolated: Electron.Session, prior?: WebLogin): Promise<WebLogin | null> {
  const interactive = !prior;
  const win = new BrowserWindow({
    width: 1200, height: 825, show: interactive, title: "蔚来官网登录 · www.nio.cn",
    webPreferences: {
      session: isolated, sandbox: true, contextIsolation: true, nodeIntegration: false,
      backgroundThrottling: false,
    },
  });
  win.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
  const guard = (event: Electron.Event, target: string) => {
    const url = new URL(target);
    if (url.protocol !== "https:" || !/(^|\.)nio\.(cn|com)$/.test(url.hostname)) event.preventDefault();
  };
  win.webContents.on("will-navigate", guard);
  win.webContents.on("will-redirect", guard);
  return new Promise((resolve, reject) => {
    let settled = false;
    let settleTimer: ReturnType<typeof setTimeout> | undefined;
    const deadline = setTimeout(() => finish(null, "官网响应超时，请稍后重试"), interactive ? 5 * 60_000 : 30_000);
    function finish(login: WebLogin | null, error?: string) {
      if (settled) return;
      settled = true;
      clearTimeout(deadline);
      clearTimeout(settleTimer);
      isolated.cookies.off("changed", onCookie);
      if (!win.isDestroyed()) win.destroy();
      if (error) reject(new Error(error));
      else resolve(login);
    }
    function onCookie(_event: Electron.Event, cookie: Cookie, _cause: string, removed: boolean) {
      if (removed) return;
      const login = readLogin(cookie);
      if (!login || (login.expiresAt && login.expiresAt <= Date.now())) return;
      if (login.token === prior?.token && login.expiresAt === prior.expiresAt) return;
      finish(login);
    }
    isolated.cookies.on("changed", onCookie);
    win.once("closed", () => finish(null));
    win.webContents.on("did-navigate", (_event, _url, status) => {
      if (status >= 400) finish(null, `蔚来官网暂时无法访问（HTTP ${status}）`);
    });
    void win.loadURL(SITE).then(() => {
      if (interactive || settled) return;
      // 网站可能在首屏加载之后才完成异步会话续期。
      settleTimer = setTimeout(() => {
        void isolated.cookies.get({ url: SITE, name: COOKIE }).then(cookies => {
          finish(cookies.map(readLogin).find(Boolean) ?? null);
        }).catch(() => finish(null, "读取官网会话失败"));
      }, 8000);
    }).catch(() => finish(null, "无法打开蔚来官网，请检查网络连接"));
  });
}

interface Options {
  userData: string;
  owner: () => BrowserWindow | null;
  origin: () => string;
  beforeSwitch: () => Promise<void>;
  onChanged: (selection?: AccountStatus) => void;
}

export function installAccount(opts: Options) {
  const file = path.join(opts.userData, "nio-session.enc");
  // 轮流使用两个独立的官网会话。只有新账号完成验证后才替换旧会话。
  const partitions = ["persist:nio-plus-account", "persist:nio-plus-alternate"].map(name => {
    const isolated = session.fromPartition(name);
    isolated.setPermissionRequestHandler((_contents, _permission, callback) => callback(false));
    isolated.on("will-download", event => event.preventDefault());
    return isolated;
  });
  const clearSite = async (isolated: Electron.Session) => {
    await isolated.clearStorageData();
    await isolated.cookies.flushStore();
  };
  let interacting = false;
  const account = new NioSession(async prior => {
    const isolated = partitions[prior.partition ?? 0];
    const login = await visitSite(isolated, prior);
    if (login) await isolated.cookies.flushStore();
    return login;
  }, login => {
    if (!login) {
      fs.rmSync(file, { force: true });
      return;
    }
    const key = loadOrCreateLocalKey(opts.userData);
    writeFileAtomic(file, encryptLocal(JSON.stringify(login), key));
  });
  if (fs.existsSync(file)) {
    try {
      const payload = fs.readFileSync(file, "utf8");
      const key = loadOrCreateLocalKey(opts.userData);
      const data = decryptLocal(payload, key);
      if (data) {
        account.restore(JSON.parse(data) as SavedLogin);
      } else if (isLegacySessionPayload(payload)) {
        // 旧版钥匙串密文无法离线解密，保留文件并提示重新登录一次。
        account.vehicleError = "旧版会话已停用，请重新登录蔚来账号（只会进行一次）";
      } else {
        account.vehicleError = "读取已保存的会话失败，请重新登录";
      }
    } catch {
      account.vehicleError = "读取已保存的会话失败，请重新登录";
    }
  }
  setDesktopSession(account);

  async function loadCars(target: NioSession) {
    let cars;
    try {
      cars = await discoverVehicles(target);
    } catch {
      target.vehicleError = "读取车辆列表失败，请检查网络及账号车辆权限后重试。签到和订单可单独使用。";
      return;
    }
    if (target === account) await opts.beforeSwitch();
    target.setCars(cars);
  }

  function deviceIdentity(): { deviceId: string; terminal: string } {
    const file = path.join(opts.userData, "login-device.json");
    try {
      const saved = JSON.parse(fs.readFileSync(file, "utf8")) as { deviceId?: string; terminal?: string };
      if (saved.deviceId && saved.terminal) return { deviceId: saved.deviceId, terminal: saved.terminal };
    } catch { /* 首次生成 */ }
    const segment = (len: number) => Array.from({ length: len }, () => "abcdefghijklmnopqrstuvwxyz0123456789"[Math.floor(Math.random() * 36)]).join("");
    const identity = { deviceId: `${segment(4)}-${segment(23)}`, terminal: JSON.stringify({ name: "otherH5", model: "other" }) };
    try { writeFileAtomic(file, JSON.stringify(identity)); } catch { /* 仅本次使用 */ }
    return identity;
  }

  async function seedSiteCookie(isolated: Electron.Session, login: WebLogin & { tokenType?: string }) {
    const value = encodeURIComponent(JSON.stringify({
      token: login.token, token_type: login.tokenType ?? "Bearer", type: "login", brand: "nio",
      avatar: "", nike_name: "", account_id: login.userId,
    }));
    const expirationDate = login.expiresAt ? Math.floor(login.expiresAt / 1000) : Math.floor(Date.now() / 1000) + 604800;
    await isolated.cookies.set({
      url: "https://www.nio.cn/", domain: ".nio.cn", path: "/", name: "nio-account-info", value,
      expirationDate, secure: true, sameSite: "lax",
    });
  }

  async function commitLogin(previous: SavedLogin | null, login: WebLogin, partition: 0 | 1, seed?: (isolated: Electron.Session) => Promise<void>) {
    const isolated = partitions[partition];
    try {
      if (seed) await seed(isolated);
      const staged = new NioSession(async () => null, () => {});
      staged.restore(previous);
      staged.connect({ ...login, partition });
      await loadCars(staged);
      await account.renewing;
      await opts.beforeSwitch();
      account.commit(staged.login);
      account.vehicleError = staged.vehicleError;
    } finally {
      if (account.login?.partition !== partition) await clearSite(isolated);
    }
    if (previous) await clearSite(partitions[previous.partition ?? 0]);
  }

  async function signIn(previous: SavedLogin | null) {
    const partition = previous && !previous.partition ? 1 : 0;
    const isolated = partitions[partition];
    await clearSite(isolated);
    const login = await visitSite(isolated);
    if (!login) throw new Error("已取消登录");
    await isolated.cookies.flushStore();
    await commitLogin(previous, login, partition);
  }

  async function sendLoginCode(input: { mobile: string; countryCode?: string; captcha?: NioCaptcha }): Promise<NioCodeResult> {
    return requestLoginCode(input);
  }

  async function nativeLogin(previous: SavedLogin | null, input: NioNativeLoginInput): Promise<AccountStatus> {
    const partition = previous && !previous.partition ? 1 : 0;
    const isolated = partitions[partition];
    await clearSite(isolated);
    const { deviceId, terminal } = deviceIdentity();
    const blackbox = await getLoginBlackbox().catch(() => "");
    const common = { mobile: input.mobile, countryCode: input.countryCode, deviceId, terminal, blackbox };
    const login = input.mode === "sms"
      ? await loginWithSms({ ...common, code: input.code ?? "" })
      : await loginWithPassword({ ...common, password: input.password ?? "" });
    const payload: WebLogin & { tokenType?: string } = {
      token: login.token, expiresAt: login.expiresAt, userId: login.userId, tokenType: login.tokenType,
    };
    await commitLogin(previous, payload, partition, async isolatedSession => {
      await seedSiteCookie(isolatedSession, payload);
      await isolatedSession.cookies.flushStore();
    });
    const status = account.status();
    opts.onChanged(status);
    return status;
  }

  async function runAction(action: string, id?: unknown) {
    if (action === "status") return account.status();
    if (action === "send-code") return sendLoginCode(id as { mobile: string; countryCode?: string; captcha?: NioCaptcha });
    if (interacting) throw new Error("账号操作正在进行");
    const previous = account.login;
    if (action === "refresh") {
      if (await account.refresh(true)) opts.onChanged();
      return account.status();
    }
    if (action === "native-login") {
      interacting = true;
      try {
        return await nativeLogin(previous, id as NioNativeLoginInput);
      } finally {
        interacting = false;
      }
    }
    interacting = true;
    try {
      if (action === "login") {
        await signIn(previous);
      } else if (action === "logout") {
        await account.renewing;
        await opts.beforeSwitch();
        account.disconnect();
        await Promise.all(partitions.map(clearSite));
      } else if (previous && action === "vehicles") {
        await loadCars(account);
      } else if (previous && action === "select" && previous.cars.some(car => car.id === id)) {
        await opts.beforeSwitch();
        account.setCars(previous.cars, id as string);
      } else {
        throw new Error("请登录后选择账号下的车辆");
      }
      const changed = previous?.profile !== account.login?.profile || previous?.vehicleId !== account.login?.vehicleId;
      const status = account.status();
      opts.onChanged(changed ? status : undefined);
      return status;
    } finally {
      interacting = false;
    }
  }

  ipcMain.handle("nio:account", async (event, action: string, id?: unknown) => {
    const owner = opts.owner()?.webContents;
    if (!owner || event.sender !== owner || event.senderFrame !== owner.mainFrame || new URL(owner.getURL()).origin !== opts.origin()) {
      throw new Error("请从看板操作");
    }
    return runAction(action, id);
  });

  const renew = async () => {
    if (interacting || !account.login) return;
    const before = account.status().message;
    if (await account.refresh()) appendFetchLog("system", "success", "蔚来官网已更新会话");
    else if (account.status().message !== before) appendFetchLog("system", "info", account.status().message);
  };
  const timer = setInterval(() => void renew(), 60_000);
  return {
    start: () => void renew(),
    select: (id: string) => runAction("select", id),
    stop: () => {
      clearInterval(timer);
      ipcMain.removeHandler("nio:account");
      setDesktopSession(null);
    },
  };
}
