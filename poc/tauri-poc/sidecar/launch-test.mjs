#!/usr/bin/env node
/**
 * launch-test.mjs — launch Chromium through playwright-core against a local
 * 127.0.0.1 page, verify page JS + 2D canvas (and WebGL best-effort), and
 * measure launch time and RSS (ps -o rss=) at idle and after load.
 *
 * Usage:
 *   node launch-test.mjs \
 *     --playwright-core /tmp/poc-sidecar/scratch/node_modules/playwright-core \
 *     --browsers-path /tmp/poc-sidecar/browsers \
 *     --page /path/to/test-page.html \
 *     --mode headless-default|headless-full|headless-new|offscreen-headed \
 *     [--executable "/path/to/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing"] \
 *     [--out /tmp/poc-sidecar/logs/launch-<mode>.json]
 */
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { performance } from 'node:perf_hooks';
import { createRequire } from 'node:module';

function arg(name, fallback) {
  const i = process.argv.indexOf(`--${name}`);
  if (i >= 0 && i + 1 < process.argv.length) return process.argv[i + 1];
  return fallback;
}

const mode = arg('mode', 'headless-default');
const playwrightCorePath = arg('playwright-core', '/tmp/poc-sidecar/scratch/node_modules/playwright-core');
const browsersPath = arg('browsers-path', '/tmp/poc-sidecar/browsers');
const pagePath = arg('page', path.join(path.dirname(new URL(import.meta.url).pathname), 'test-page.html'));
const executable = arg('executable', '');
const outPath = arg('out', '');
const useSandbox = process.argv.includes('--sandbox');

process.env.PLAYWRIGHT_BROWSERS_PATH = browsersPath;
const require = createRequire(import.meta.url);
const { chromium } = require(playwrightCorePath);

const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

function psTable() {
  const out = execFileSync('ps', ['-axo', 'pid=,ppid=,rss=,command='], {
    encoding: 'utf8',
    maxBuffer: 32 * 1024 * 1024,
  });
  const rows = [];
  for (const line of out.split('\n')) {
    const m = line.match(/^\s*(\d+)\s+(\d+)\s+(\d+)\s+(.*)$/);
    if (!m) continue;
    const command = m[4];
    // Exclude the transient ps/pgrep processes spawned by this measurement itself.
    if (/^(\S*\/)?(ps|pgrep)(\s|$)/.test(command)) continue;
    rows.push({ pid: Number(m[1]), ppid: Number(m[2]), rssFromTable: Number(m[3]), command });
  }
  return rows;
}

function descendants(rootPid, table) {
  const children = new Map();
  for (const row of table) {
    if (!children.has(row.ppid)) children.set(row.ppid, []);
    children.get(row.ppid).push(row);
  }
  const result = [];
  const stack = [...(children.get(rootPid) || [])];
  while (stack.length) {
    const row = stack.pop();
    result.push(row);
    for (const child of children.get(row.pid) || []) stack.push(child);
  }
  return result;
}

function rssOf(pid) {
  // Required measurement method: ps -o rss= -p <pid> (KiB on macOS).
  try {
    const out = execFileSync('ps', ['-o', 'rss=', '-p', String(pid)], { encoding: 'utf8' }).trim();
    const value = Number(out);
    return Number.isFinite(value) ? value : null;
  } catch {
    return null;
  }
}

function footprintOf(pid) {
  // Physical footprint (dirty + compressed + IOKit), excluding clean shared file-backed pages.
  try {
    const out = execFileSync('/usr/bin/footprint', ['-p', String(pid), '-f', 'bytes', '--noCategories'], {
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
      timeout: 15_000,
    });
    const m = out.match(/Footprint:\s*(\d+)\s*B/);
    return m ? Number(m[1]) : null;
  } catch {
    return null;
  }
}

function classify(command) {
  if (/--type=renderer\b/.test(command)) return 'renderer';
  if (/--type=gpu-process\b/.test(command)) return 'gpu-process';
  if (/--type=utility\b/.test(command)) return 'utility';
  if (/--type=zygote\b/.test(command)) return 'zygote';
  if (/crashpad_handler/.test(command)) return 'crashpad';
  if (/--type=/.test(command)) return 'other-helper';
  return 'browser-main';
}

function snapshotRss(rootPid, label) {
  const table = psTable();
  const procs = descendants(rootPid, table);
  const details = procs.map(row => {
    const rss = rssOf(row.pid);
    const footprintBytes = footprintOf(row.pid);
    return {
      pid: row.pid,
      ppid: row.ppid,
      rssKb: rss ?? row.rssFromTable,
      footprintBytes,
      type: classify(row.command),
      executable: (row.command.split(/ --/)[0] || ''),
      command: row.command.length > 600 ? row.command.slice(0, 600) + '…' : row.command,
      typeFlags: (row.command.match(/--type=[^\s]+/) || [''])[0] || null,
    };
  });
  const nodeRssKb = rssOf(rootPid);
  const nodeFootprintBytes = footprintOf(rootPid);
  const totalBrowserRssKb = details.reduce((sum, p) => sum + p.rssKb, 0);
  const totalBrowserFootprintBytes = details.reduce((sum, p) => sum + (p.footprintBytes || 0), 0);
  const byType = {};
  for (const p of details) {
    byType[p.type] = (byType[p.type] || 0) + p.rssKb;
  }
  return {
    label,
    capturedAt: new Date().toISOString(),
    processCount: details.length,
    totalBrowserRssKb,
    totalBrowserFootprintBytes,
    nodeRssKb,
    nodeFootprintBytes,
    byTypeKb: byType,
    processes: details,
  };
}

async function main() {
  const pageHtml = fs.readFileSync(pagePath);
  const server = http.createServer((req, res) => {
    if (req.url === '/' || req.url === '/test-page.html') {
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-store' });
      res.end(pageHtml);
    } else {
      res.writeHead(404, { 'content-type': 'text/plain' });
      res.end('not found');
    }
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  const url = `http://127.0.0.1:${port}/test-page.html`;

  const launchOptions = { headless: true };
  const extraArgs = ['--disable-blink-features=AutomationControlled'];
  let description = '';

  if (mode === 'headless-default') {
    launchOptions.headless = true;
    launchOptions.args = extraArgs;
    description = 'Playwright default headless (no executablePath; uses bundled default for headless)';
  } else if (mode === 'headless-full') {
    if (!executable) throw new Error('--executable is required for headless-full');
    launchOptions.headless = true;
    launchOptions.executablePath = executable;
    launchOptions.args = extraArgs;
    description = 'Full Chromium executable, headless:true (sidecar NIO_CHROMIUM_PATH style)';
  } else if (mode === 'headless-new') {
    if (!executable) throw new Error('--executable is required for headless-new');
    launchOptions.headless = false;
    launchOptions.executablePath = executable;
    launchOptions.args = ['--headless=new', ...extraArgs];
    description = 'Full Chromium executable, headless:false + --headless=new';
  } else if (mode === 'offscreen-headed') {
    if (!executable) throw new Error('--executable is required for offscreen-headed');
    launchOptions.headless = false;
    launchOptions.executablePath = executable;
    launchOptions.args = [
      '--window-position=-3000,-3000',
      '--window-size=1080,760',
      '--disable-gpu',
      '--disable-features=Translate',
      ...extraArgs,
    ];
    description = 'Full Chromium executable, headed but positioned off-screen (hidden-window analogue)';
  } else if (mode === 'offscreen-headed-gpu') {
    if (!executable) throw new Error('--executable is required for offscreen-headed-gpu');
    launchOptions.headless = false;
    launchOptions.executablePath = executable;
    launchOptions.args = [
      '--window-position=-3000,-3000',
      '--window-size=1080,760',
      '--disable-features=Translate',
      ...extraArgs,
    ];
    description = 'Full Chromium executable, headed off-screen with GPU enabled (hidden-window analogue)';
  } else {
    throw new Error(`unknown mode: ${mode}`);
  }

  if (useSandbox) launchOptions.chromiumSandbox = true;

  const result = {
    mode,
    description,
    nodeVersion: process.version,
    platform: process.platform,
    arch: process.arch,
    browsersPath,
    playwrightCorePath,
    executableRequested: executable || null,
    launchOptions: {
      headless: launchOptions.headless,
      executablePath: launchOptions.executablePath || null,
      chromiumSandbox: launchOptions.chromiumSandbox === true,
      args: launchOptions.args,
    },
    ok: false,
    error: null,
    timingsMs: {},
    browserVersion: null,
    usedExecutable: null,
    rss: {},
    pageTest: null,
    orphanPidsAfterClose: [],
  };

  let browser;
  try {
    const t0 = performance.now();
    browser = await chromium.launch(launchOptions);
    const tLaunch = performance.now();
    result.timingsMs.launch = Math.round((tLaunch - t0) * 10) / 10;
    result.browserVersion = browser.version();

    await sleep(1000);
    result.rss.afterLaunch = snapshotRss(process.pid, 'afterLaunch');

    const context = await browser.newContext({
      locale: 'zh-CN',
      viewport: launchOptions.headless || mode === 'headless-new' ? { width: 1080, height: 760 } : null,
    });
    const page = await context.newPage();
    const tPage = performance.now();
    result.timingsMs.newPage = Math.round((tPage - tLaunch) * 10) / 10;

    await sleep(2500);
    result.rss.idle = snapshotRss(process.pid, 'idle-about-blank');

    const tGoto = performance.now();
    const response = await page.goto(url, { waitUntil: 'load', timeout: 30_000 });
    result.timingsMs.goto = Math.round((performance.now() - tGoto) * 10) / 10;
    result.httpStatus = response ? response.status() : null;

    await page.waitForFunction(() => Boolean(window.__TEST_RESULT__), null, { timeout: 15_000 });
    const tReady = performance.now();
    result.timingsMs.pageReady = Math.round((tReady - tGoto) * 10) / 10;
    result.timingsMs.totalToInteractive = Math.round((tReady - t0) * 10) / 10;

    await sleep(1500);
    result.rss.loaded = snapshotRss(process.pid, 'loaded-test-page');

    const pageResult = await page.evaluate(() => window.__TEST_RESULT__);
    result.pageTest = pageResult;

    const canvas = pageResult?.canvas;
    const jsOk = pageResult?.js === 30;
    const greenOk = Array.isArray(canvas?.greenPixel) &&
      canvas.greenPixel[0] === 0 && canvas.greenPixel[1] === 255 && canvas.greenPixel[2] === 0 && canvas.greenPixel[3] === 255;
    const cornerOk = Array.isArray(canvas?.cornerPixel) && canvas.cornerPixel[2] > 200 && canvas.cornerPixel[0] < 80;
    const digestOk = typeof canvas?.digest === 'string' && /^[0-9a-f]{64}$/.test(canvas.digest);
    result.verification = { jsOk, canvasGreenPixelOk: greenOk, canvasCornerPixelOk: cornerOk, canvasDigestOk: digestOk, canvasOk: greenOk && cornerOk && digestOk };

    const processes = snapshotRss(process.pid, 'at-close').processes;
    const main = processes.find(p => p.type === 'browser-main');
    const renderer = processes.find(p => p.type === 'renderer');
    result.usedExecutable = main?.executable || renderer?.executable || null;
    result.processExecutables = [...new Set(processes.map(p => p.executable))];

    result.ok = Boolean(jsOk && result.verification.canvasOk && result.httpStatus === 200);
  } catch (err) {
    result.error = String((err && err.stack) || err);
  } finally {
    if (browser) {
      try { await browser.close(); } catch (err) { result.closeError = String(err); }
      await sleep(1500);
      const remaining = snapshotRss(process.pid, 'afterClose');
      result.orphanPidsAfterClose = remaining.processes.map(p => ({ pid: p.pid, type: p.type, executable: p.executable }));
    }
    await new Promise(resolve => server.close(resolve));
  }

  if (!result.usedExecutable && result.processExecutables) result.usedExecutable = result.processExecutables[0] || null;
  if (outPath) {
    fs.mkdirSync(path.dirname(outPath), { recursive: true });
    fs.writeFileSync(outPath, JSON.stringify(result, null, 2));
  }
  const summary = {
    mode: result.mode,
    ok: result.ok,
    error: result.error,
    launchMs: result.timingsMs.launch,
    pageReadyMs: result.timingsMs.pageReady,
    totalToInteractiveMs: result.timingsMs.totalToInteractive,
    idleRssKb: result.rss.idle?.totalBrowserRssKb,
    loadedRssKb: result.rss.loaded?.totalBrowserRssKb,
    idleFootprintMiB: result.rss.idle ? +(result.rss.idle.totalBrowserFootprintBytes / 1048576).toFixed(1) : null,
    loadedFootprintMiB: result.rss.loaded ? +(result.rss.loaded.totalBrowserFootprintBytes / 1048576).toFixed(1) : null,
    nodeRssKb: result.rss.loaded?.nodeRssKb,
    usedExecutable: result.usedExecutable,
    browserVersion: result.browserVersion,
  };
  console.log(JSON.stringify(summary, null, 2));
  process.exit(result.ok ? 0 : 1);
}

main().catch(err => {
  console.error(String((err && err.stack) || err));
  process.exit(2);
});
