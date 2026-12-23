import { fork, type ChildProcess } from 'node:child_process';
import { createHmac, randomBytes, timingSafeEqual } from 'node:crypto';
import { createReadStream, readdirSync } from 'node:fs';
import { createServer, type IncomingMessage } from 'node:http';
import { connect } from 'node:net';
import { type Duplex } from 'node:stream';
import { checked, garage, signedIn, vehicleKey, verify, type Verification } from './account.js';
import { AccountStore, type SavedAccount, type SiteLogin } from './storage.js';

import { Workspace } from './workspace.js';
import { notifyInBackground } from '../../scripts/notify.js';

process.umask(0o077);
process.env.NIO_APP_MODE = 'docker';
const port = 17861;
const webPassword = (process.env.NIO_WEB_PASSWORD ?? '').trim();
const authRequired = Boolean(webPassword);
const local = '127.0.0.1';
const store = new AccountStore('/data/session.enc', '/keys/session.key');
let account = store.read();
let verification: Verification | undefined;
let phase: 'idle' | 'opening' | 'login' | 'renewing' | 'verifying' = 'idle';
let notice = '';
let owner = '';
let viewer: Duplex | undefined;
let worker: ChildProcess | undefined;
let cancel: (() => void) | undefined;
let timer: NodeJS.Timeout | undefined;
let stopping = false;
let restored = Boolean(account);

const workspace = new Workspace(() => {
  const sample = workspace.cached();
  if (phase === 'idle' && sample && (!verification || sample.at > verification.at)) verification = sample;
}, () => {
  if (account && phase === 'idle' && (!account.checkedAt || Date.now() - account.checkedAt > 300_000)) {
    void run('renew');
  }
});

function save(next: SavedAccount | null) {
  store.write(next);
  account = next;
  workspace.activate(next && next.result !== 'reauth' ? next.login : null);
}

function schedule() {
  clearTimeout(timer);
  if (stopping || !account?.nextAt || phase !== 'idle') return;
  const wait = Math.min(86400_000, Math.max(0, account.nextAt - Date.now()));
  timer = setTimeout(() => {
    if (account && account.nextAt <= Date.now()) void run('renew');
    else schedule();
  }, wait);
}

interface WorkerMessage { type: 'ready' | 'done' | 'failed'; result?: SiteLogin | null }

// The browser worker and its display exist only for the duration of a visit.
function visit(prior: SavedAccount | null): Promise<SiteLogin | null> {
  return new Promise((resolve, reject) => {
    const child = fork('browser.cjs', [], { stdio: ['ignore', 'ignore', 'ignore', 'ipc'] });
    worker = child;
    let result: SiteLogin | null | undefined;
    let failure = '无法加载蔚来登录组件，请稍后重试';
    let interrupted = false;
    const close = () => {
      interrupted = true;
      child.kill('SIGTERM');
      setTimeout(() => { if (worker === child) child.kill('SIGKILL'); }, 4000).unref();
    };
    cancel = () => { failure = ''; close(); };
    const timeout = setTimeout(() => {
      failure = prior ? '官网会话检查超时' : '登录已超时，请重试';
      close();
    }, prior ? 60_000 : 5 * 60_000);
    child.on('message', (message: WorkerMessage) => {
      if (interrupted) return;
      if (message.type === 'ready' && !prior) phase = 'login';
      if (message.type === 'done') result = message.result;
    });
    child.once('error', () => close());
    child.once('close', () => {
      clearTimeout(timeout);
      worker = undefined;
      cancel = undefined;
      viewer?.destroy();
      viewer = undefined;
      if (interrupted || result === undefined) reject(new Error(failure));
      else resolve(result);
    });
    child.send({ state: prior?.state ?? null });
  });
}

async function run(action: 'login' | 'renew' | 'verify', selection?: string) {
  if (phase !== 'idle' || stopping) return;
  clearTimeout(timer);
  if (selection && account) {
    try {
      save({ ...account, login: { ...account.login, vehicleId: selection } });
      verification = workspace.cached();
    } catch {
      notice = '无法保存所选车辆，请重试';
      schedule();
      return;
    }
  }
  const prior = account;
  notice = '';
  try {
    let next = prior;
    if (action === 'login') {
      phase = 'opening';
      const site = await visit(null);
      if (!site) return;
      next = signedIn(site, Date.now());
      if (prior?.login.userId && prior.login.userId === next.login.userId) {
        next.login.vehicleId = prior.login.vehicleId;
      }
    } else if (action === 'renew' && prior) {
      phase = 'renewing';
      const site = await visit(prior);
      next = checked(prior, site, Date.now());
      if (next.result === 'reauth') {
        if (workspace.busy) throw new Error('后台任务正在写入');
        notifyInBackground('蔚来登录需要重新验证', '官网会话已失效，请打开看板重新登录。', 'session');
        save(next);
        verification = undefined;
        return;
      }
    }
    if (!next) return;
    phase = 'verifying';
    const { login, verification: result, payload } = await verify(next.login, selection, Boolean(selection));
    next = { ...next, login };
    if (selection && login.vehicleId !== selection) {
      notice = result.status === 'error' ? '车辆列表读取失败，请重试' : '车辆列表已变更，请重新选择';
    }
    if (result.status === 'denied') {
      if (action === 'login') { notice = '官网凭据未通过账号验证，请重新登录'; return; }
      next = { ...prior!, result: 'reauth', checkedAt: Date.now(), nextAt: 0 };
    } else if (action === 'renew' && result.status === 'error') {
      next = { ...next, result: 'retry', nextAt: Date.now() + 300_000 };
    }
    if (action === 'verify' && result.status === 'denied' && prior?.result !== 'reauth') {
      next = { ...next, nextAt: Date.now() };
    }
    const moving = next.result === 'reauth' || prior?.login.profile !== login.profile || prior?.login.vehicleId !== login.vehicleId;
    if (moving && workspace.busy) {
      notice = '后台任务正在写入，请稍后重试';
      if (prior && prior.nextAt <= Date.now()) save({ ...prior, nextAt: Date.now() + 60_000 });
      return;
    }
    save(next);
    if (action === 'login') restored = false;
    verification = result;
    if (payload && result.source) await workspace.record(payload, result.source);
    if (result.status === 'error' || result.status === 'unavailable') {
      const cached = workspace.cached();
      if (cached) {
        verification = cached;
        notice = '车况更新失败，当前显示上次采样';
      }
    }
  } catch (error) {
    if (stopping) return;
    notice = error instanceof Error && action === 'login' && phase !== 'verifying'
      ? error.message : '本次检查失败，请检查网络或存储后重试';
    if (action === 'renew' && prior && account === prior) {
      const retry: SavedAccount = { ...prior, checkedAt: Date.now(), nextAt: Date.now() + 300_000, result: 'retry' };
      try { save(retry); } catch { account = retry; }
    }
  } finally {
    phase = 'idle';
    owner = '';
    schedule();
  }
}

function mayView(req: IncomingMessage) {
  return owner && req.headers.cookie?.split(/;\s*/).includes('dash_view=' + owner);
}

function authToken() {
  return createHmac('sha256', webPassword).update('nio-mate-web-auth-v1').digest('hex');
}

const authFailures = new Map<string, { count: number; resetAt: number }>();

function passwordMatches(input: string) {
  const given = Buffer.from(input);
  const expected = Buffer.from(webPassword);
  return given.length === expected.length && timingSafeEqual(given, expected);
}

function mayAccess(req: IncomingMessage) {
  if (!authRequired) return true;
  const cookie = req.headers.cookie?.split(/;\s*/).find(part => part.startsWith('dash_auth='));
  if (!cookie) return false;
  const given = Buffer.from(cookie.slice('dash_auth='.length));
  const expected = Buffer.from(authToken());
  return given.length === expected.length && timingSafeEqual(given, expected);
}

function sameOrigin(req: IncomingMessage) {
  const host = req.headers.host;
  const origin = req.headers.origin;
  if (!host) return false;
  if (!origin) return true;
  return origin === 'http://' + host || origin === 'https://' + host;
}

function loginPage(error = '') {
  return `<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>登录 · NIO Mate</title>
<style>body{margin:0;min-height:100vh;display:grid;place-items:center;background:#f5f6f8;color:#151929;font:14px -apple-system,BlinkMacSystemFont,"PingFang SC",sans-serif}form{width:min(340px,calc(100% - 32px));background:#fff;border:1px solid rgba(13,25,42,.11);border-radius:14px;padding:24px;box-shadow:0 8px 24px rgba(13,25,42,.08)}h1{margin:0 0 8px;font-size:18px}p{margin:0 0 16px;color:#5a6171;line-height:1.5}input{width:100%;box-sizing:border-box;height:38px;padding:0 10px;border:1px solid rgba(13,25,42,.2);border-radius:8px;font:inherit}button{margin-top:12px;width:100%;height:38px;border:0;border-radius:8px;background:#00676e;color:#fff;font:inherit;font-weight:600;cursor:pointer}.err{color:#b91c1c;margin:10px 0 0}.hint{font-size:12px;margin-top:14px}</style></head>
<body><form method="post" action="/auth/login"><h1>NIO Mate</h1><p>此看板已启用访问保护，请输入访问密码。</p>
<label for="password">访问密码</label><input id="password" name="password" type="password" autocomplete="current-password" autofocus required>
<button type="submit">进入看板</button>${error ? `<p class="err" role="alert">${error}</p>` : ''}<p class="hint">密码由部署时的 NIO_WEB_PASSWORD 指定。</p></form></body></html>`;
}

function readRequestBody(req: IncomingMessage): Promise<string> {
  return new Promise((resolve, reject) => {
    const chunks: Buffer[] = [];
    let size = 0;
    req.on('data', (chunk: Buffer) => {
      size += chunk.length;
      if (size > 4096) { reject(new Error('too_large')); req.destroy(); return; }
      chunks.push(chunk);
    });
    req.on('end', () => resolve(Buffer.concat(chunks).toString('utf8')));
    req.on('error', reject);
  });
}

function publicState(req: IncomingMessage) {
  return {
    phase, notice, ownLogin: Boolean(mayView(req)),
    session: account && {
      expiresAt: account.login.expiresAt, checkedAt: account.checkedAt, rotatedAt: account.rotatedAt,
      extendedAt: account.extendedAt, nextAt: account.nextAt, result: account.result,
      verification, restored, alerts: workspace.alerts(), workspaceKey: vehicleKey(account.login, account.login.vehicleId ?? 'account'), vehicles: account.result === 'reauth' ? [] : garage(account.login),
    },
  };
}

function localRequest(req: IncomingMessage) {
  const host = req.headers.host;
  if (!authRequired) {
    if (host !== local + ':' + port && host !== 'localhost:' + port) return false;
    if (req.headers.origin && req.headers.origin !== 'http://' + host) return false;
  } else {
    if (!host) return false;
    if (!sameOrigin(req)) return false;
  }
  if (req.method === 'GET' && req.url === '/' && req.headers['sec-fetch-mode'] === 'navigate') return true;
  const site = req.headers['sec-fetch-site'];
  return !site || site === 'none' || site === 'same-origin';
}

const files = new Map([
  ['/', 'text/html; charset=utf-8'], ['/tokens.css', 'text/css'], ['/style.css', 'text/css'],
  ['/garage.js', 'text/javascript'], ['/garage.css', 'text/css'],
  ['/app.js', 'text/javascript'], ['/rfb.js', 'text/javascript'], ['/es6.jpg', 'image/jpeg'], ['/nio.svg', 'image/svg+xml'],
]);
for (const asset of readdirSync('web/cars')) {
  if (asset.endsWith('.webp')) files.set('/cars/' + asset, 'image/webp');
}
const moduleTypes: Record<string, string> = { js: 'text/javascript', css: 'text/css', png: 'image/png', webp: 'image/webp', html: 'text/html; charset=utf-8' };
for (const file of readdirSync('web/modules')) {
  const type = moduleTypes[file.split('.').at(-1)!];
  if (type) files.set('/modules/' + file, type);
}
const sessionRoutes = new Set(['/api/session', '/api/verify', '/api/select', '/api/logout', '/api/login', '/api/renew', '/api/cancel']);
const server = createServer((req, res) => {
  res.setHeader('Cache-Control', 'no-store');
  res.setHeader('X-Content-Type-Options', 'nosniff');
  // 浏览器在 Referrer-Policy: no-referrer 下提交表单时会发送 Origin: null，同源校验会拒绝。
  // 登录页要靠表单 POST 换取访问 Cookie，所以只给它 same-origin，看板其余页面仍然是 no-referrer。
  const loginView = authRequired && req.method === 'GET' && !(req.url ?? '').startsWith('/api/') && !mayAccess(req);
  res.setHeader('Referrer-Policy', loginView ? 'same-origin' : 'no-referrer');
  const hostHeader = req.headers.host ?? '127.0.0.1:' + port;
  res.setHeader('Content-Security-Policy', `default-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'; img-src 'self' data: blob:; connect-src 'self' ws://${hostHeader} wss://${hostHeader}`);
  const url = req.url ?? '';
  function reply(code: number, body: unknown = {}) {
    res.writeHead(code, { 'Content-Type': 'application/json; charset=utf-8' });
    res.end(JSON.stringify(body));
  }
  if (!localRequest(req)) return reply(403);
  const pathname = url.split('?')[0];
  if (pathname === '/health') return req.method === 'GET' ? reply(200, { ok: true }) : reply(405);
  if (authRequired && pathname === '/auth/login' && req.method === 'POST') {
    const client = req.socket.remoteAddress ?? 'unknown';
    const failure = authFailures.get(client);
    if (failure && failure.resetAt > Date.now() && failure.count >= 10) {
      res.writeHead(429, { 'Content-Type': 'text/html; charset=utf-8', 'Content-Security-Policy': "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'", 'Retry-After': String(Math.ceil((failure.resetAt - Date.now()) / 1000)) });
      res.end(loginPage('尝试次数过多，请稍后再试'));
      return;
    }
    readRequestBody(req).then(body => {
      let password = '';
      if ((req.headers['content-type'] ?? '').includes('application/json')) {
        try { password = String((JSON.parse(body) as { password?: unknown }).password ?? ''); } catch { /* ignore */ }
      } else {
        password = new URLSearchParams(body).get('password') ?? '';
      }
      if (!passwordMatches(password)) {
        const now = Date.now();
        const prev = authFailures.get(client);
        authFailures.set(client, prev && prev.resetAt > now ? { count: prev.count + 1, resetAt: prev.resetAt } : { count: 1, resetAt: now + 10 * 60_000 });
        res.writeHead(401, { 'Content-Type': 'text/html; charset=utf-8', 'Content-Security-Policy': "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'" });
        res.end(loginPage('访问密码不正确'));
        return;
      }
      authFailures.delete(client);
      res.writeHead(303, { 'Set-Cookie': 'dash_auth=' + authToken() + '; HttpOnly; SameSite=Lax; Path=/; Max-Age=2592000', Location: '/' });
      res.end();
    }).catch(() => reply(400));
    return;
  }
  if (authRequired && !mayAccess(req)) {
    if (pathname.startsWith('/api/')) return reply(401, { error: 'unauthorized' });
    res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store', 'Content-Security-Policy': "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'" });
    res.end(loginPage());
    return;
  }
  if ((pathname.startsWith('/api/') && !sessionRoutes.has(pathname)) || pathname.startsWith('/data/')) {
    if (!account || account.result === 'reauth') return reply(401);
    if (req.method !== 'GET') {
      if (req.headers.origin !== 'http://' + req.headers.host && req.headers.origin !== 'https://' + req.headers.host) return reply(403);
      if (phase !== 'idle') return reply(409, { error: '正在更新车辆，请稍后重试' });
    }
    const login = account.login;
    const key = vehicleKey(login, login.vehicleId ?? 'account');
    const photo = req.method === 'GET' && pathname.startsWith('/api/vehicle-photos/');
    const boundPhoto = photo && new URLSearchParams(url.split('?')[1]).get('vehicle') === key;
    if (req.headers['x-vehicle'] !== key && !boundPhoto) {
      return reply(409, { error: '当前车辆已切换，请刷新页面' });
    }
    void workspace.serve(req, res, pathname);
    return;
  }
  if (req.method === 'GET') {
    if (url === '/health') return reply(200, { ok: true });
    if (url === '/api/session') return reply(200, publicState(req));
    if (pathname === '/modules/index.html') {
      res.setHeader('Content-Security-Policy', "default-src 'self'; base-uri 'none'; frame-ancestors 'self'; form-action 'none'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https://*.tile.openstreetmap.org https://*.is.autonavi.com; connect-src 'self' https://nominatim.openstreetmap.org");
    }
    const mime = files.get(pathname);
    if (!mime) return reply(404);
    if (mime.startsWith('image/')) res.setHeader('Cache-Control', 'private, max-age=86400');
    res.setHeader('Content-Type', mime);
    const stream = createReadStream('web' + (pathname === '/' ? '/index.html' : pathname));
    stream.on('error', () => res.headersSent ? res.destroy() : reply(404));
    stream.pipe(res);
    return;
  }
  if (req.method !== 'POST' || !req.headers.origin || !sameOrigin(req) || req.headers['x-dash'] !== '1') return reply(403);
  if (url === '/api/cancel' && mayView(req) && cancel) {
    cancel();
    return reply(202);
  }
  if (phase !== 'idle' || workspace.busy) return reply(409);
  if (url === '/api/login') {
    owner = randomBytes(32).toString('hex');
    res.setHeader('Set-Cookie', 'dash_view=' + owner + '; HttpOnly; SameSite=Strict; Path=/; Max-Age=300');
    void run('login');
  } else if (url === '/api/renew' && account) {
    void run('renew');
  } else if (url === '/api/select' && account && account.result !== 'reauth') {
    const login = account.login;
    const selected = login.cars.find(car => vehicleKey(login, car.id) === req.headers['x-vehicle']);
    if (!selected) return reply(404);
    void run('verify', selected.id);
  } else if (url === '/api/verify' && account) {
    void run('verify');
  } else if (url === '/api/logout') {
    try { save(null); } catch { return reply(500); }
    verification = undefined;
    notice = '';
    clearTimeout(timer);
  } else return reply(404);
  reply(202, publicState(req));
});

server.on('upgrade', (req, socket, head) => {
  if (req.url !== '/screen' || !localRequest(req) || !req.headers.origin || !sameOrigin(req) ||
      phase !== 'login' || !mayView(req) || viewer) return socket.destroy();
  viewer = socket;
  const bridge = connect(5900, local, () => {
    const headers = ['GET / HTTP/1.1', 'Host: localhost:5900', 'Upgrade: websocket', 'Connection: Upgrade', 'Origin: http://localhost:5900'];
    for (const key of ['sec-websocket-key', 'sec-websocket-version', 'sec-websocket-protocol']) {
      if (req.headers[key]) headers.push(key + ': ' + req.headers[key]);
    }
    bridge.write(headers.join('\r\n') + '\r\n\r\n');
    if (head.length) bridge.write(head);
    socket.pipe(bridge).pipe(socket);
  });
  bridge.on('error', () => socket.destroy());
  socket.on('error', () => bridge.destroy());
  bridge.on('close', () => socket.destroy());
  socket.on('close', () => { if (viewer === socket) viewer = undefined; bridge.destroy(); });
});

server.listen(port, '0.0.0.0', () => {
  console.log('NIO Mate · 车辆看板已启动');
  if (account && account.result !== 'reauth') {
    workspace.activate(account.login);
    verification = workspace.cached();
    void run(account.nextAt <= Date.now() ? 'renew' : 'verify');
  }
});
process.once('SIGTERM', () => {
  stopping = true;
  clearTimeout(timer);
  workspace.stop();
  cancel?.();
  viewer?.destroy();
  server.close();
});