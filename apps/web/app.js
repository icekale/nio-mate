import { showPage } from './frames.js';
import { markVehicle, renderGarage } from './garage.js';
import { brandOf, groupOf, navGroups, navGroupsFor, pageAllowed, pageFromHash, pageLabels } from './nav.js';
import { renderRecent } from './recent.js';
import { followBrand } from './skin.js';

const byId = id => document.getElementById(id);
const actions = ['renew', 'verify', 'logout', 'forget'];
const steps = {
  opening: '正在登录蔚来账号…', verifying: '正在确认账号和车辆权限…', renewing: '正在检查登录状态…',
};
const results = {
  initial: '登录成功。',
  unchanged: '上次检查时登录有效。',
  retry: '暂时无法确认登录状态，稍后自动重试。',
  reauth: '登录已失效，请重新登录。',
};
const dates = new Intl.DateTimeFormat('zh-CN', {
  timeZone: 'Asia/Shanghai', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hourCycle: 'h23',
});
const time = (ts, fallback = '暂无') => ts ? dates.format(ts) : fallback;
let timer;
let sequence = 0;
let workspaceKey = '';
let idle = false;
/* 点选后还没切换完成的车 */
let wantedCar = '';
let requestedCar = '';
let lastUpdate;
let loginMode = 'sms';
let countdown = 0;
let countdownTimer;
let localNotice = '';
let localError = false;
let appVersion = '';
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

/* 首页和每个页面最下面都是同一个页脚 */
const footer = document.querySelector('.site-footer');
const addFooter = page => page.body.append(page.importNode(footer, true));
function showVersion(version) {
  appVersion = version;
  const pages = [...byId('workspace').children].map(frame => frame.contentDocument);
  for (const page of [document, ...pages]) {
    for (const label of page?.querySelectorAll('.site-version') ?? []) label.textContent = 'v' + version;
  }
}

/* 有新版本时，「设置」旁一直有圆点；首页的提示打开过一次就不再出现 */
async function updateNotice() {
  const response = await fetch('/api/app-update').catch(() => null);
  if (!response?.ok) return;
  const { current, latest } = (await response.json()).update;
  const version = latest?.version;
  if (current !== appVersion) showVersion(current);
  let seen;
  try {
    if (version && location.hash === '#app') localStorage.setItem('nio-seen-version', version);
    seen = localStorage.getItem('nio-seen-version');
  } catch { /* Without storage the notice stays. */ }
  for (const link of document.querySelectorAll('#groups a[href="#sync"], #tabs a[href="#app"]')) {
    link.classList.toggle('mark', Boolean(version));
    link.title = version ? '有新版本 v' + version : '';
  }
  const notice = byId('update-notice');
  notice.hidden = !version || version === seen;
  notice.textContent = version ? '有新版本 v' + version + '，查看更新内容和步骤' : '';
}

const navLink = (page, label) => {
  const link = document.createElement('a');
  link.href = '#' + page;
  link.textContent = label;
  return link;
};
let navBrand = 'nio';
function renderNavGroups() {
  byId('groups').replaceChildren(...navGroupsFor(navBrand).map(group => navLink(group.pages[0], group.label)));
}
renderNavGroups();

function markCurrent(nav, hash, value) {
  for (const link of nav.children) {
    if (link.hash === hash) link.setAttribute('aria-current', value);
    else link.removeAttribute('aria-current');
  }
  const current = nav.querySelector('[aria-current]');
  if (nav.scrollWidth > nav.clientWidth) {
    nav.scrollLeft += current.getBoundingClientRect().left - nav.getBoundingClientRect().left
      - (nav.clientWidth - current.clientWidth) / 2;
  }
}

function showSection(key) {
  let page = pageFromHash(location.hash);
  if (!pageAllowed(page, navBrand)) page = 'home';
  const group = groupOf(page);
  const tabs = byId('tabs');
  if (tabs.dataset.group !== group.id) {
    tabs.dataset.group = group.id;
    tabs.replaceChildren(...group.pages.filter(id => id !== 'account').map(id => navLink(id, pageLabels[id])));
  }
  const home = page === 'home';
  const container = byId('workspace');
  byId('dashboard').classList.toggle('in-section', !home);
  markCurrent(byId('groups'), '#' + group.pages[0], 'true');
  markCurrent(tabs, '#' + page, 'page');
  container.hidden = home;
  if (home || !key) container.replaceChildren();
  else showPage(container, key, page, addFooter);
  workspaceKey = key;
  void updateNotice();
}
window.addEventListener('hashchange', () => {
  showSection(workspaceKey);
  renderRecent();
});
window.addEventListener('message', event => {
  if (event.origin !== location.origin || event.source !== byId('workspace').firstElementChild?.contentWindow) return;
  if (event.data === 'refresh-state') void sync();
  if (event.data === 'account') byId('account').showModal();
});

function wantCar(key) {
  wantedCar = key;
  byId('dashboard').classList.toggle('switching', Boolean(key));
}

function render({ session, phase, notice }) {
  const busy = phase !== 'idle';
  idle = !busy;
  const active = Boolean(session && session.result !== 'reauth');
  const brand = brandOf(session?.brand);
  if (brand !== navBrand) { navBrand = brand; renderNavGroups(); }
  if (session) followBrand(brand);
  byId('startup').hidden = true;
  byId('signin').hidden = active;
  byId('dashboard').hidden = !active;
  for (const id of actions) byId(id).disabled = busy;
  for (const el of document.querySelectorAll('#native-login input, #native-login button')) {
    if (el.id !== 'forget') el.disabled = busy;
  }
  if (!busy) {
    byId('send-code').disabled = countdown > 0;
    byId('native-submit').textContent = loginMode === 'sms' ? '登录' : '密码登录';
  }
  if (!active) {
    wantCar('');
    if (workspaceKey) showSection('');
    byId('account').close();
    document.title = '蔚来账号 · NIO Mate';
    byId('feedback').classList.toggle('error', Boolean(notice) || localError);
    byId('feedback').textContent = notice || localNotice || steps[phase] || '';
    byId('title').textContent = session ? '请重新登录' : '连接蔚来账号';
    byId('hint').textContent = session ? results.reauth : '使用手机号和短信验证码，或使用密码直接登录。';
    byId('forget').hidden = !session;
    return;
  }
  if (!busy && session.vehicles.find(car => car.selected)?.key === wantedCar) wantCar('');
  renderGarage(session, busy, time, wantedCar);
  renderRecent(session);
  stockAlerts(session);
  if (workspaceKey !== session.workspaceKey) showSection(session.workspaceKey);
  if (!busy && lastUpdate !== session.verification?.at) {
    lastUpdate = session.verification?.at;
    void updateNotice();
    byId('workspace').firstElementChild?.contentWindow.postMessage('sample', location.origin);
  }
  const info = notice || (phase === 'renewing' ? steps.renewing : '') || (session.vehicles.find(car => car.selected)?.paused ? '这辆车已暂停记录，显示的是上次采样。可以在「设置 → 同步与设置 → 车辆 API」里恢复。' : '')
    || (session.verification?.stale ? '最近同步失败，当前显示上次采样' : '');
  byId('message').hidden = !info;
  byId('message').textContent = info;
  byId('message').classList.toggle('error', Boolean(notice));
  const restored = session.restored && session.verification?.status === 'ok' ? '已从本机恢复会话。' : '';
  byId('session-hint').textContent = notice || steps[phase] || restored + (results[session.result] || results.unchanged);
  byId('car').textContent = session.vehicles.length + ' 辆';
  byId('expiry').textContent = time(session.expiresAt, '蔚来未提供');
  byId('checked').textContent = time(session.checkedAt, '待检查');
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
      idle = false;
      requestedCar = key || '';
      const headers = { 'X-Dash': '1' };
      if (key) headers['X-Vehicle'] = key;
      const response = await fetch('/api/' + action, { method: 'POST', headers });
      if (response.status === 409) conflict = '其他操作正在进行，请稍后重试。';
      else if (response.status === 404 && key) conflict = '车辆列表已更新，请重新选择。';
      else if (!response.ok) throw new Error();
      else state = await response.json();
    }
    if (!state?.phase) {
      const response = await fetch('/api/session');
      if (!response.ok) throw new Error();
      state = await response.json();
    }
    if (id !== sequence) return;
    if (conflict) {
      state.notice = conflict;
      wantCar('');
    }
    render(state);
    // 刚才在忙的时候点了别的车，现在切换
    if (idle && wantedCar) {
      if (wantedCar !== requestedCar) return void sync('select', wantedCar);
      wantCar('');
      markVehicle(workspaceKey);
    }
    delay = state.phase === 'idle' ? (state.session ? 15000 : 60000) : state.phase === 'verifying' ? 140 : 650;
  } catch {
    if (id !== sequence) return;
    wantCar('');
    markVehicle(workspaceKey);
    const target = ['startup', 'dashboard'].find(name => !byId(name).hidden);
    const msg = byId(({ startup: 'startup', dashboard: 'message' })[target] || 'feedback');
    msg.hidden = false;
    msg.textContent = '服务连接失败，正在重试…';
    msg.classList.add('error');
    if (byId('account').open) byId('session-hint').textContent = msg.textContent;
  } finally {
    if (id === sequence && !document.hidden) timer = setTimeout(() => sync(), delay);
  }
}

for (const name of actions) {
  byId(name).onclick = () => {
    const action = name === 'forget' ? 'logout' : name;
    if (action === 'logout' && !confirm('退出后将删除本机保存的蔚来登录会话。确定退出？')) return;
    void sync(action);
  };
}
byId('vehicles').onclick = event => {
  const key = event.target.closest('button')?.dataset.key;
  if (!key || key === (wantedCar || workspaceKey)) return;
  wantCar(key);
  markVehicle(key);
  if (idle) void sync('select', key);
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
byId('change-server').hidden = !window.nioApp?.changeServer;
byId('change-server').onclick = () => window.nioApp.changeServer();
document.addEventListener('visibilitychange', () => {
  if (document.hidden) clearTimeout(timer);
  else void sync();
});
void sync();
