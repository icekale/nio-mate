import { renderGarage } from './garage.js';

const byId = id => document.getElementById(id);
const actions = ['renew', 'verify', 'logout', 'forget'];
const steps = {
  opening: '正在登录蔚来账号…', login: '请在发起登录的浏览器中完成验证',
  verifying: '正在确认账号和车辆权限…', renewing: '正在检查官网会话…',
};
const results = {
  initial: '登录成功，将在到期前自动检查会话。',
  rotated: '官网已签发新的 Token。',
  extended: '官网延长了会话有效期，Token 仍为原值。',
  unchanged: '上次检查时 Token 和有效期均未变化。',
  retry: '会话检查暂时失败，稍后将自动重试。',
  reauth: '官网会话需要重新验证。',
};
const dates = new Intl.DateTimeFormat('zh-CN', {
  timeZone: 'Asia/Shanghai', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hourCycle: 'h23',
});
const time = (ts, fallback = '暂无') => ts ? dates.format(ts) : fallback;
let remote;
let timer;
let sequence = 0;
let lastPhase = '';
let workspaceKey = '';
let lastUpdate;
let loginMode = 'sms';
let countdown = 0;
let countdownTimer;
let localNotice = '';
let localError = false;
const notified = new Set();

function stockAlerts(session) {
  const alerts = session.alerts || [];
  const banner = byId('stock-alert');
  banner.hidden = !alerts.length;
  if (!alerts.length) { notified.clear(); return; }
  const body = alerts.map(item => item.name + ' · ' + item.label).join('，');
  banner.textContent = body + '　知道了';
  banner.onclick = async () => {
    const response = await fetch('/api/stock-watch/ack-alert', {
      method: 'POST', headers: { 'X-Vehicle': session.workspaceKey },
    });
    if (response.ok) banner.hidden = true;
  };
  if (!('Notification' in window) || Notification.permission !== 'granted') return;
  for (const item of alerts) {
    const tag = session.workspaceKey + ':' + item.id;
    if (notified.has(tag)) continue;
    try {
      const notification = new Notification(item.name, { body: item.label, tag });
      notification.onclick = () => { location.hash = 'details'; window.focus(); };
      notified.add(tag);
    } catch { /* The in-page alert also works without desktop notifications. */ }
  }
}

const REACT_SECTIONS = new Set(['details', 'trips', 'timeline', 'stats', 'trends', 'orders', 'checkin', 'tasks', 'sync', 'account']);

function showSection(key) {
  const links = [...document.querySelectorAll('.sections a')];
  const current = links.find(link => link.hash === location.hash) || links[0];
  for (const link of links) {
    if (current === link) link.setAttribute('aria-current', 'page');
    else link.removeAttribute('aria-current');
  }
  const nav = current.parentElement;
  if (nav.scrollWidth > nav.clientWidth) {
    nav.scrollLeft += current.getBoundingClientRect().left - nav.getBoundingClientRect().left
      - (nav.clientWidth - current.clientWidth) / 2;
  }
  const home = current === links[0];
  const container = byId('workspace');
  byId('dashboard').classList.toggle('in-section', !home);
  container.hidden = home;
  if (home || !key) {
    container.replaceChildren();
  } else {
    const frame = container.firstElementChild || document.createElement('iframe');
    frame.title = current.textContent;
    const section = current.hash.slice(1);
    const base = REACT_SECTIONS.has(section) ? '/react/index.html' : '/modules/index.html';
    const url = base + '?vehicle=' + encodeURIComponent(key) + current.hash;
    if (frame.getAttribute('src') !== url) frame.src = url;
    if (!frame.isConnected) container.append(frame);
  }
  workspaceKey = key;
}
window.addEventListener('hashchange', () => showSection(workspaceKey));
window.addEventListener('message', event => {
  if (event.origin !== location.origin || event.source !== byId('workspace').firstElementChild?.contentWindow) return;
  if (event.data === 'refresh-state') void sync();
  if (event.data === 'account') byId('account').showModal();
});

async function connectScreen() {
  byId('reconnect').hidden = true;
  byId('loading').hidden = false;
  byId('progress').textContent = '正在连接蔚来登录组件…';
  try {
    const { default: RFB } = await import('/rfb.js');
    if (lastPhase !== 'login' || byId('remote').hidden || remote) return;
    const display = new RFB(byId('screen'), 'ws://' + location.host + '/screen');
    remote = display;
    display.scaleViewport = true;
    display.background = 'white';
    display.addEventListener('connect', () => {
      if (remote !== display) return;
      byId('loading').hidden = true;
      display.focus({ preventScroll: true });
    });
    display.addEventListener('disconnect', () => {
      if (remote !== display) return;
      remote = undefined;
      byId('loading').hidden = false;
      byId('progress').textContent = '与登录组件的连接已断开';
      byId('reconnect').hidden = false;
    });
  } catch {
    byId('progress').textContent = '登录组件加载失败';
    byId('reconnect').hidden = false;
  }
}

function render({ session, phase, notice, ownLogin }) {
  const busy = phase !== 'idle';
  const inline = ownLogin && (phase === 'opening' || phase === 'login');
  const active = Boolean(session && session.result !== 'reauth' && !inline);
  byId('startup').hidden = true;
  byId('signin').hidden = active;
  byId('dashboard').hidden = !active;
  const showScreen = inline && phase === 'login';
  byId('remote').hidden = !inline;
  byId('summary').hidden = inline;
  if (inline && phase === 'opening') {
    byId('loading').hidden = false;
    byId('reconnect').hidden = true;
    byId('progress').textContent = '正在加载蔚来登录组件…';
  }
  if (showScreen && lastPhase !== 'login') void connectScreen();
  if (!showScreen && remote) {
    const display = remote;
    remote = undefined;
    display.disconnect();
  }
  lastPhase = phase;
  for (const id of actions) byId(id).disabled = busy;
  for (const el of document.querySelectorAll('#native-login input, #native-login button')) {
    if (el.id !== 'forget') el.disabled = busy;
  }
  if (!busy) {
    byId('send-code').disabled = countdown > 0;
    byId('native-submit').textContent = loginMode === 'sms' ? '登录' : '密码登录';
  }
  if (!active) {
    if (workspaceKey) showSection('');
    byId('account').close();
    document.title = '蔚来账号 · NIO Mate';
    byId('feedback').classList.toggle('error', Boolean(notice) || localError);
    byId('feedback').textContent = notice || localNotice || steps[phase] || '';
    byId('title').textContent = session ? '请重新登录' : '连接蔚来账号';
    byId('hint').textContent = session ? results.reauth : '使用手机号和短信验证码，或使用密码直接登录，无需打开蔚来官网窗口。';
    byId('forget').hidden = !session;
    return;
  }
  renderGarage(session, busy, time);
  stockAlerts(session);
  if (workspaceKey !== session.workspaceKey) showSection(session.workspaceKey);
  if (!busy && lastUpdate !== session.verification?.at) {
    lastUpdate = session.verification?.at;
    byId('workspace').firstElementChild?.contentWindow.postMessage('sample', location.origin);
  }
  const info = notice || (phase === 'renewing' ? steps.renewing : '') || (session.verification?.stale ? '最近同步失败，当前显示上次采样' : '');
  byId('message').hidden = !info;
  byId('message').textContent = info;
  byId('message').classList.toggle('error', Boolean(notice));
  const restored = session.restored && session.verification?.status === 'ok' ? '已从本机恢复会话。' : '';
  byId('session-hint').textContent = notice || steps[phase] || restored + results[session.result];
  byId('car').textContent = session.vehicles.length + ' 辆';
  byId('expiry').textContent = time(session.expiresAt, '官网未提供');
  byId('checked').textContent = time(session.checkedAt, '待检查');
  byId('rotated').textContent = time(session.rotatedAt, '尚未换发');
  byId('extended').textContent = time(session.extendedAt, '尚未延长');
  byId('next').textContent = time(session.nextAt, '等待重新登录');
}

async function sync(action, key) {
  const id = ++sequence;
  clearTimeout(timer);
  let delay = 4000;
  try {
    let conflict = '';
    let state;
    if (action) {
      for (const name of actions) byId(name).disabled = true;
      for (const button of byId('vehicles').children) button.setAttribute('aria-disabled', 'true');
      const headers = { 'X-Dash': '1' };
      if (key) headers['X-Vehicle'] = key;
      const response = await fetch('/api/' + action, { method: 'POST', headers });
      if (response.status === 409) conflict = '其他操作正在进行，请稍后重试。';
      else if (response.status === 404 && key) conflict = '车辆列表已更新，请重新选择。';
      else if (!response.ok) throw new Error();
      else if (action !== 'cancel') state = await response.json();
    }
    if (!state?.phase) {
      const response = await fetch('/api/session');
      if (!response.ok) throw new Error();
      state = await response.json();
    }
    if (id !== sequence) return;
    if (conflict) state.notice = conflict;
    render(state);
    delay = state.phase === 'idle' ? (state.session ? 15000 : 60000) : state.phase === 'verifying' ? 140 : 650;
  } catch {
    if (id !== sequence) return;
    const target = ['startup', 'dashboard', 'remote'].find(name => !byId(name).hidden);
    const msg = byId(({ startup: 'startup', dashboard: 'message', remote: 'progress' })[target] || 'feedback');
    msg.hidden = false;
    msg.textContent = '服务连接失败，正在重试…';
    msg.classList.add('error');
    if (byId('account').open) byId('session-hint').textContent = msg.textContent;
  } finally {
    if (id === sequence && !document.hidden) timer = setTimeout(() => sync(), delay);
  }
}

for (const name of [...actions, 'cancel']) {
  byId(name).onclick = () => {
    const action = name === 'forget' ? 'logout' : name;
    if (action === 'logout' && !confirm('退出后将删除本机保存的蔚来登录会话。确定退出？')) return;
    void sync(action);
  };
}
byId('vehicles').onclick = event => {
  const button = event.target.closest('button');
  if (button && button.getAttribute('aria-disabled') !== 'true' && button.getAttribute('aria-pressed') !== 'true') {
    void sync('select', button.dataset.key);
  }
};
function setFeedback(text, isError = false) {
  localNotice = text;
  localError = isError;
  const node = byId('feedback');
  node.textContent = text;
  node.classList.toggle('error', isError);
}

function updateSendCode() {
  const button = byId('send-code');
  button.textContent = countdown > 0 ? countdown + 's 后重发' : '获取验证码';
  button.disabled = countdown > 0;
}

function startCountdown(seconds) {
  countdown = seconds;
  clearInterval(countdownTimer);
  updateSendCode();
  countdownTimer = setInterval(() => {
    countdown = Math.max(0, countdown - 1);
    updateSendCode();
    if (!countdown) clearInterval(countdownTimer);
  }, 1000);
}

function setLoginMode(mode) {
  loginMode = mode;
  byId('mode-sms').classList.toggle('active', mode === 'sms');
  byId('mode-password').classList.toggle('active', mode === 'password');
  byId('mode-sms').setAttribute('aria-selected', String(mode === 'sms'));
  byId('mode-password').setAttribute('aria-selected', String(mode === 'password'));
  byId('code-row').hidden = mode !== 'sms';
  byId('password-row').hidden = mode !== 'password';
  byId('native-submit').textContent = mode === 'sms' ? '登录' : '密码登录';
  localNotice = '';
  localError = false;
}

async function postJson(path, body) {
  return fetch(path, {
    method: 'POST',
    headers: { 'X-Dash': '1', 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
}

const CAPTCHA_SCRIPT = 'https://cstaticdun.126.net/load.min.js';
const CAPTCHA_ID = '7dbe434c7764491daa9aea89c26f4836';

function loadCaptchaScript() {
  if (typeof window.initNECaptcha === 'function') return Promise.resolve();
  const existing = document.querySelector('script[data-nio-captcha="1"]');
  if (existing) {
    return new Promise((resolve, reject) => {
      existing.addEventListener('load', () => resolve(), { once: true });
      existing.addEventListener('error', () => reject(new Error('验证码组件加载失败')), { once: true });
    });
  }
  return new Promise((resolve, reject) => {
    const script = document.createElement('script');
    script.src = CAPTCHA_SCRIPT + '?t=' + Math.floor(Date.now() / 60000);
    script.async = true;
    script.dataset.nioCaptcha = '1';
    script.onload = () => resolve();
    script.onerror = () => reject(new Error('验证码组件加载失败，请检查网络'));
    document.head.appendChild(script);
  });
}

function closeCaptcha() {
  byId('captcha').hidden = true;
  byId('captcha-error').textContent = '';
  byId('captcha-box').replaceChildren();
}

function openCaptcha(captchaId) {
  byId('captcha').hidden = false;
  byId('captcha-error').textContent = '';
  loadCaptchaScript().then(() => {
    if (typeof window.initNECaptcha !== 'function') throw new Error('验证码组件不可用');
    window.initNECaptcha({
      captchaId,
      element: '#captcha-box',
      mode: 'embed',
      width: 'auto',
      maxWidth: '320px',
      protocol: 'https',
      lang: 'zh-CN',
      onVerify: (value, data) => {
        const ticket = value && value.validate ? value.validate : data && data.validate;
        if (!ticket) return;
        const id = captchaId;
        closeCaptcha();
        void sendLoginCode({ id, ticket, type: 'netease' });
      },
      onError: () => { byId('captcha-error').textContent = '安全验证失败，请重试'; },
    }, () => {}, () => { byId('captcha-error').textContent = '验证码组件初始化失败，请稍后重试'; });
  }).catch(err => {
    byId('captcha-error').textContent = err instanceof Error ? err.message : '验证码组件加载失败';
  });
}

async function sendLoginCode(captcha) {
  const mobile = byId('mobile').value.replace(/\D/g, '');
  if (!/^1\d{10}$/.test(mobile)) {
    setFeedback('请输入正确的 11 位手机号', true);
    return;
  }
  byId('send-code').disabled = true;
  setFeedback('正在发送验证码…');
  try {
    const response = await postJson('/api/login/code', { mobile, countryCode: '86', captcha });
    const result = await response.json().catch(() => ({}));
    if (!response.ok) throw new Error(result.error || '获取验证码失败');
    if (result.ok) {
      setFeedback('验证码已发送，请查收短信');
      startCountdown(60);
      return;
    }
    if (result.requireCaptcha) {
      setFeedback('');
      openCaptcha(result.captchaId || CAPTCHA_ID);
      return;
    }
    setFeedback(result.message || '获取验证码失败', true);
  } catch (err) {
    setFeedback(err instanceof Error ? err.message : '获取验证码失败', true);
  } finally {
    if (!countdown) byId('send-code').disabled = false;
  }
}

byId('mode-sms').onclick = () => setLoginMode('sms');
byId('mode-password').onclick = () => setLoginMode('password');
byId('send-code').onclick = () => void sendLoginCode();
byId('captcha-close').onclick = closeCaptcha;
byId('captcha').onclick = event => { if (event.target === byId('captcha')) closeCaptcha(); };
byId('native-login').addEventListener('submit', async event => {
  event.preventDefault();
  const mobile = byId('mobile').value.replace(/\D/g, '');
  const code = byId('code').value.replace(/\D/g, '');
  const password = byId('password').value;
  if (!/^1\d{10}$/.test(mobile)) { setFeedback('请输入正确的 11 位手机号', true); return; }
  if (loginMode === 'sms' && !/^\d{4,8}$/.test(code)) { setFeedback('请输入短信验证码', true); return; }
  if (loginMode === 'password' && !password) { setFeedback('请输入密码', true); return; }
  setFeedback('正在登录蔚来账号…');
  for (const el of document.querySelectorAll('#native-login input, #native-login button')) el.disabled = true;
  try {
    const response = await postJson('/api/login/native', {
      mode: loginMode, mobile, countryCode: '86', code, password,
    });
    if (response.status === 409) { setFeedback('其他操作正在进行，请稍后重试', true); return; }
    if (!response.ok) {
      const body = await response.json().catch(() => ({}));
      throw new Error(body.error || '登录失败，请稍后重试');
    }
    byId('code').value = '';
    byId('password').value = '';
    localNotice = '';
    localError = false;
    await sync();
  } catch (err) {
    setFeedback(err instanceof Error ? err.message : '登录失败，请稍后重试', true);
  } finally {
    for (const el of document.querySelectorAll('#native-login input, #native-login button')) {
      if (el.id !== 'forget') el.disabled = false;
    }
    byId('send-code').disabled = countdown > 0;
  }
});
byId('open-account').onclick = () => byId('account').showModal();
byId('close-account').onclick = () => byId('account').close();
byId('reconnect').onclick = connectScreen;
document.addEventListener('visibilitychange', () => {
  if (document.hidden) clearTimeout(timer);
  else void sync();
});
void sync();
