import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { currentAccessToken, type MysteryBoxChannel } from "./nio-mystery-box.js";
import { getProjectRoot } from "./paths.js";

/**
 * 开盒接口的 Black-Box 头来自同盾（TrustDevice）设备指纹。
 * App 内由原生 SDK 的 getTongdunBlackbox 提供；普通 H5 的做法是配置 window._fmOpt 后加载
 * palm.nio.com/static/fm.js，由 _fmOpt.success(blackbox) 回调返回指纹。
 * 这里复刻活动 H5（community_app_h5）的同一套参数，在真实浏览器环境里现场生成，
 * 不做逆向、不复用旧指纹：Electron 用隐藏窗口，Docker/Node 用 playwright-core + Chromium。
 */
export const TONGDUN_HOST = "https://palm.nio.com";
export const TONGDUN_PARTNER = "nio";
export const TONGDUN_APP_NAME = "community-app-h5";
export const LOTTERY_PAGE = "https://app.nio.com/app/community_app_h5/module_10018/lottery_draw/lottery_page";

const ANDROID_UA =
  "Mozilla/5.0 (Linux; Android 15; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36";
const IOS_UA =
  "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.7 Mobile/15E148 Safari/604.1";
const LOGIN_BLACKBOX_UA =
  "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

export interface BlackboxRequest {
  planId?: string;
  channel?: MysteryBoxChannel;
  token?: string | null;
  timeoutMs?: number;
  /** 默认是盲盒 H5 的 community-app-h5；登录等场景可覆盖 */
  appName?: string;
  /** 采集指纹时打开的页面，默认是抽奖页 */
  pageUrl?: string;
  /** 是否用移动端 UA/视口；登录使用桌面 UA */
  mobile?: boolean;
}

interface PlaywrightPage {
  goto(url: string, options?: { waitUntil?: string; timeout?: number }): Promise<unknown>;
  evaluate<T>(script: string): Promise<T>;
}

interface PlaywrightContext {
  addCookies(cookies: Array<Record<string, unknown>>): Promise<void>;
  newPage(): Promise<PlaywrightPage>;
}

interface PlaywrightBrowser {
  newContext(options?: Record<string, unknown>): Promise<PlaywrightContext>;
  close(): Promise<void>;
}

interface PlaywrightModule {
  chromium: { launch(options?: Record<string, unknown>): Promise<PlaywrightBrowser> };
}

interface ElectronWebContents {
  setUserAgent(userAgent: string): void;
  session: { cookies: { set(details: Record<string, unknown>): Promise<unknown> } };
  executeJavaScript<T>(code: string, userGesture?: boolean): Promise<T>;
}

interface ElectronWindow {
  webContents: ElectronWebContents;
  loadURL(url: string): Promise<unknown>;
  isDestroyed(): boolean;
  destroy(): void;
}

interface ElectronModule {
  BrowserWindow: new (options: Record<string, unknown>) => ElectronWindow;
}

export function channelUserAgent(channel: MysteryBoxChannel): string {
  return channel === "iOS" ? IOS_UA : ANDROID_UA;
}

/** 指纹要在活动 H5 自己的站点（app.nio.com）里采集，页面地址带上 plan_id 与 App 内一致。 */
export function lotteryPageUrl(planId?: string): string {
  const custom = process.env.NIO_MYSTERY_BOX_PAGE_URL?.trim();
  const url = new URL(custom || LOTTERY_PAGE);
  if (planId) url.searchParams.set("drawing_task_id", planId);
  if (!custom) {
    url.searchParams.set("is_nav_show", "false");
    url.searchParams.set("wv", "lg");
  }
  return url.toString();
}

/** 页面内执行的脚本：与 H5 的 getBlackBox() 回退分支完全一致。 */
export function tongdunLoaderScript(timeoutMs = 20_000, appName = TONGDUN_APP_NAME): string {
  return `new Promise(function (resolve, reject) {
  var host = ${JSON.stringify(TONGDUN_HOST)};
  var timer = setTimeout(function () { reject(new Error("同盾指纹生成超时")); }, ${Math.max(1000, Math.trunc(timeoutMs))});
  window._fmOpt = {
    partner: ${JSON.stringify(TONGDUN_PARTNER)},
    appName: ${JSON.stringify(appName)},
    fpHost: host,
    success: function (blackbox) { clearTimeout(timer); resolve(String(blackbox || "")); }
  };
  var script = document.createElement("script");
  script.type = "text/javascript";
  script.async = true;
  script.src = host + "/static/fm.js?t=" + (Date.now() / 36e5).toFixed(0);
  var first = document.getElementsByTagName("script")[0];
  (first && first.parentNode ? first.parentNode : document.head).insertBefore(script, first);
})`;
}

function nodeRequire(name: string): unknown {
  const bases = [process.cwd(), getProjectRoot(), path.join(getProjectRoot(), "apps", "session")];
  let lastError: unknown;
  for (const base of bases) {
    try {
      return createRequire(path.join(base, "package.json"))(name);
    } catch (err) {
      lastError = err;
    }
  }
  throw lastError instanceof Error ? lastError : new Error(`无法加载 ${name}`);
}

function withTimeout<T>(work: Promise<T>, ms: number, message: string): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(message)), ms);
    work.then(
      (value) => { clearTimeout(timer); resolve(value); },
      (err) => { clearTimeout(timer); reject(err); },
    );
  });
}

function tokenCookie(token: string | null | undefined): Array<Record<string, unknown>> {
  return token
    ? [{ name: "nio-token-c", value: token, domain: ".nio.com", path: "/", secure: true, sameSite: "Lax" }]
    : [];
}

async function electronBlackbox(url: string, request: BlackboxRequest, timeoutMs: number): Promise<string> {
  const { BrowserWindow } = nodeRequire("electron") as ElectronModule;
  const channel = request.channel ?? "Android";
  const win = new BrowserWindow({
    show: false,
    width: request.mobile === false ? 1280 : 390,
    height: request.mobile === false ? 800 : 844,
    webPreferences: {
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true,
      backgroundThrottling: false,
      partition: "mystery-box",
    },
  });
  try {
    win.webContents.setUserAgent(request.mobile === false ? LOGIN_BLACKBOX_UA : channelUserAgent(channel));
    const token = request.token === undefined ? currentAccessToken() : request.token;
    // Electron 的 cookies.set 只接受小写的 sameSite。
    for (const cookie of tokenCookie(token)) {
      await win.webContents.session.cookies.set({ url: "https://app.nio.com/", ...cookie, sameSite: "lax" });
    }
    await win.loadURL(url);
    const blackbox = await withTimeout(
      win.webContents.executeJavaScript<string>(tongdunLoaderScript(timeoutMs, request.appName), true),
      timeoutMs + 15_000,
      "同盾指纹生成超时",
    );
    return String(blackbox ?? "").trim();
  } finally {
    if (!win.isDestroyed()) win.destroy();
  }
}

async function playwrightBlackbox(url: string, request: BlackboxRequest, timeoutMs: number): Promise<string> {
  const { chromium } = nodeRequire("playwright-core") as PlaywrightModule;
  const channel = request.channel ?? "Android";
  const mobile = request.mobile !== false;
  const configured = process.env.NIO_CHROMIUM_PATH?.trim();
  const executablePath = configured || (fs.existsSync("/usr/bin/chromium") ? "/usr/bin/chromium" : undefined);
  const launch = (extraArgs: string[]) =>
    chromium.launch({
      ...(executablePath ? { executablePath } : { channel: "chrome" }),
      headless: true,
      args: ["--disable-blink-features=AutomationControlled", ...extraArgs],
    });
  let browser: PlaywrightBrowser;
  try {
    browser = await launch([]);
  } catch (err) {
    // 容器里以非 root 运行时沙箱通常可用；只有明确报沙箱错误才降级。
    if (!/sandbox/i.test(err instanceof Error ? err.message : String(err))) throw err;
    browser = await launch(["--no-sandbox"]);
  }
  try {
    const context = await browser.newContext({
      userAgent: mobile ? channelUserAgent(channel) : LOGIN_BLACKBOX_UA,
      locale: "zh-CN",
      viewport: mobile ? { width: 390, height: 844 } : { width: 1280, height: 800 },
      deviceScaleFactor: mobile ? 3 : 1,
      isMobile: mobile,
      hasTouch: mobile,
    });
    const token = request.token === undefined ? currentAccessToken() : request.token;
    await context.addCookies(tokenCookie(token));
    const page = await context.newPage();
    await page.goto(url, { waitUntil: "domcontentloaded", timeout: 30_000 });
    const blackbox = await withTimeout(
      page.evaluate<string>(tongdunLoaderScript(timeoutMs, request.appName)),
      timeoutMs + 15_000,
      "同盾指纹生成超时",
    );
    return String(blackbox ?? "").trim();
  } finally {
    await browser.close().catch(() => {});
  }
}

/**
 * 取一个新鲜的 Black-Box。优先级：手工填写的固定值 → Electron 隐藏窗口 → playwright-core。
 * 每次开盒都调用一次，指纹不复用。
 */
export async function getMysteryBoxBlackbox(request: BlackboxRequest = {}): Promise<string> {
  const manual = process.env.NIO_MYSTERY_BOX_BLACKBOX?.trim();
  if (manual) return manual;
  const timeoutMs = request.timeoutMs ?? 20_000;
  const url = request.pageUrl || lotteryPageUrl(request.planId);
  const blackbox = process.versions.electron
    ? await electronBlackbox(url, request, timeoutMs)
    : await playwrightBlackbox(url, request, timeoutMs);
  if (!blackbox) throw new Error("同盾指纹为空");
  return blackbox;
}

/** 官网登录页使用的同盾指纹（appName = nio_h5_login）。 */
export async function getLoginBlackbox(timeoutMs = 20_000): Promise<string> {
  return getMysteryBoxBlackbox({
    appName: "nio_h5_login",
    pageUrl: "https://www.nio.cn/",
    mobile: false,
    timeoutMs,
  });
}
