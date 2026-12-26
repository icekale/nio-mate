import { spawn, type ChildProcess } from 'node:child_process';
import { existsSync, mkdirSync } from 'node:fs';
import { connect } from 'node:net';
import { setTimeout as delay } from 'node:timers/promises';
import { chromium, type Browser, type BrowserContext } from 'playwright-core';
import { parseWebLogin, type WebLogin } from '../../scripts/nio-session.js';

type SiteState = Awaited<ReturnType<BrowserContext['storageState']>>;
interface SiteLogin { login: WebLogin; state: SiteState }

const site = 'https://www.nio.cn/';
const local = '127.0.0.1';
const children: ChildProcess[] = [];
let browser: Browser | undefined;
let closing = false;

async function stop() {
  if (closing) return;
  closing = true;
  await browser?.close().catch(() => {});
  for (const child of children.reverse()) child.kill();
  process.disconnect?.();
}

function start(command: string, args: string[]) {
  const child = spawn(command, args, { stdio: 'ignore' });
  children.push(child);
  child.on('error', () => void stop());
  child.on('exit', () => void stop());
}

async function waitFor(ready: () => boolean | Promise<boolean>) {
  for (let n = 0; n < 80 && !closing; n++) {
    if (await ready()) return;
    await delay(50);
  }
  throw new Error('启动超时');
}

function listening(port: number) {
  return new Promise<boolean>(resolve => {
    const socket = connect(port, local);
    socket.on('connect', () => { socket.destroy(); resolve(true); });
    socket.on('error', () => resolve(false));
  });
}

async function readSiteLogin(context: BrowserContext): Promise<SiteLogin | null> {
  const cookies = await context.cookies(site);
  for (const cookie of cookies) {
    if (cookie.name !== 'nio-account-info' || !['nio.cn', 'www.nio.cn'].includes(cookie.domain.replace(/^\./, ''))) continue;
    const login = parseWebLogin(cookie.value, cookie.expires);
    if (!login || (login.expiresAt && login.expiresAt <= Date.now())) continue;
    const state = await context.storageState();
    state.cookies = state.cookies.filter(c => /(^|\.)nio\.(cn|com)$/i.test(c.domain));
    state.origins = state.origins.filter(o => /(^|\.)nio\.(cn|com)$/i.test(new URL(o.origin).hostname));
    return { login, state };
  }
  return null;
}

async function visit(state: SiteState | null) {
  mkdirSync('/tmp/dash', { recursive: true, mode: 0o700 });
  start('Xvfb', [':99', '-screen', '0', '1080x760x24', '-nolisten', 'tcp']);
  await waitFor(() => existsSync('/tmp/.X11-unix/X99'));
  browser = await chromium.launch({
    executablePath: '/usr/bin/chromium', chromiumSandbox: true, headless: false,
    args: ['--kiosk', '--window-position=0,0', '--window-size=1080,760', '--disable-gpu', '--disable-features=Translate'],
  });
  const context = await browser.newContext({
    viewport: null, locale: 'zh-CN', storageState: state ?? undefined,
    acceptDownloads: false, permissions: [], serviceWorkers: 'block',
  });
  const page = await context.newPage();
  const cdp = await context.newCDPSession(page);
  const { windowId } = await cdp.send('Browser.getWindowForTarget');
  await cdp.send('Browser.setWindowBounds', { windowId, bounds: { windowState: 'fullscreen' } });
  await cdp.detach();
  context.on('page', popup => { if (popup !== page) void popup.close().catch(() => {}); });
  await context.route('**/*', route => {
    const req = route.request();
    const url = new URL(req.url());
    if (url.protocol !== 'https:' || req.resourceType() === 'media') return route.abort();
    // Skip the homepage car configurator and hero images, but leave login and challenges intact.
    if (req.resourceType() === 'image' && url.hostname.startsWith('cdn-public') &&
        url.pathname.startsWith('/www-nio-cn/')) {
      return route.fulfill({ contentType: 'image/gif', body: Buffer.from('R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7', 'base64') });
    }
    if (req.isNavigationRequest() && req.frame() === page.mainFrame() && !/(^|\.)nio\.(cn|com)$/i.test(url.hostname)) {
      return route.abort();
    }
    return route.continue();
  });
  const response = await page.goto(site, { waitUntil: 'commit', timeout: 25_000 });
  if (!response?.ok()) throw new Error('官网暂不可用');
  if (state) {
    // Allow the official page to finish its asynchronous account check.
    await page.locator('header, [class*="n-header"]').first().waitFor({ state: 'attached', timeout: 15_000 });
    await delay(8500);
    return readSiteLogin(context);
  }
  await page.locator('a[class*="account-signin"]').first().click({ timeout: 12_000 });
  const form = page.locator('#NIOWebLoginSDK .h5-login-wrap').first();
  await form.waitFor({ state: 'visible', timeout: 12_000 });
  // Keep the first-party form and challenge in their original browsing context.
  // Only the centered login surface is shared with the local application.
  await page.addStyleTag({
    content: '#__next { visibility: hidden !important; } #NIOWebLoginSDK .h5-login-wrap { background: white !important; }',
  });
  const frameWidth = 544;
  const frameHeight = 600;
  const left = (1080 - frameWidth) / 2;
  const top = (760 - frameHeight) / 2;
  start('x11vnc', ['-display', ':99', '-listen', local, '-no6', '-rfbport', '5900', '-forever',
    '-clip', frameWidth + 'x' + frameHeight + '+' + left + '+' + top,
    '-nopw', '-nosel', '-noremote', '-quiet', '-nocursor']);
  await waitFor(() => listening(5900));
  process.send?.({ type: 'ready' });
  let hiddenSince = 0;
  while (!closing && !page.isClosed()) {
    const result = await readSiteLogin(context);
    if (result) {
      await delay(650);
      return await readSiteLogin(context) ?? result;
    }
    // A successful login can dismiss the form shortly before its cookie arrives.
    if (await form.isVisible()) hiddenSince = 0;
    else if (!hiddenSince) hiddenSince = Date.now();
    else if (Date.now() - hiddenSince > 3000) return null;
    await delay(750);
  }
  return null;
}

process.once('SIGTERM', () => void stop());
process.once('disconnect', () => void stop());
process.once('message', async ({ state }: { state: SiteState | null }) => {
  try {
    const result = await visit(state);
    if (!closing) process.send?.({ type: 'done', result });
  } catch (error) {
    const reason = (error instanceof Error ? error.message : String(error)).split('\n')[0].slice(0, 200);
    if (!closing) process.send?.({ type: 'failed', reason });
  } finally {
    await stop();
  }
});
