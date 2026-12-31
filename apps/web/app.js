import { keepLevel } from './access.js';
import { showPage } from './frames.js';
import { markVehicle, renderCompanions, renderGarage, switchRange } from './garage.js';
import { brandOf, groupOf, labelOf, navGroupsFor, pageAllowed, pageFromHash } from './nav.js';
import { accountActions, renderAccounts, taskAccounts } from './accounts.js';
import { renderRecent } from './recent.js';
import { dressLogin, followBrand } from './skin.js';

const byId = id => document.getElementById(id);
const brandNames = { nio: '蔚来', onvo: '乐道', firefly: '萤火虫' };
const steps = {
  opening: '正在登录…', verifying: '正在确认账号和车辆权限…', renewing: '正在检查登录状态…',
};
/* 与「家庭成员」页的说明一致 */
const levelNotes = {
  status: '可以看车况，不含位置和行程。', all: '可以查看全部，不能修改。', operate: '可以查看和操作。', admin: '有管理员的全部权限。',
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
/* 正在看的老伙伴。只在这个页面里切换，不告诉服务器，其他设备和自动读取都不受影响 */
let companion = null;
let lastUpdate;
let loginMode = 'sms';
let loginBrand = '';
/* 已登录时再加一个账号（new），或让失效的账号重新登录（again） */
let adding = '';
let countdown = 0;
let countdownTimer;
let localNotice = '';
let localError = false;
let appVersion = '';
let lastState;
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

/* 有新版本时，「设置」旁一直有圆点；首页的提示打开过一次就不再出现。记录会随容器一起删除时，登录页和首页一直提示 */
async function updateNotice() {
  const response = await fetch('/api/app-update').catch(() => null);
  if (!response?.ok) return;
  const mine = pageAllowed('app', seen);
  const { current, latest, dataMounted } = (await response.json()).update;
  for (const link of document.querySelectorAll('.data-notice')) link.hidden = !mine || dataMounted !== false;
  const version = mine && latest?.version;
  if (current !== appVersion) showVersion(current);
  let dismissed;
  try {
    if (version && location.hash === '#app') localStorage.setItem('nio-seen-version', version);
    dismissed = localStorage.getItem('nio-seen-version');
  } catch { /* Without storage the notice stays. */ }
  for (const link of document.querySelectorAll('#groups a[href="#sync"], #tabs a[href="#app"]')) {
    link.classList.toggle('mark', Boolean(version));
    link.title = version ? '有新版本 v' + version : '';
  }
  const notice = byId('update-notice');
  notice.hidden = !version || version === dismissed;
  notice.textContent = version ? '有新版本 v' + version + '，查看更新内容和步骤' : '';
}

/* 提醒主人创建账户，或给账户起名字。点开过一次，首页就不再提示；创建账户的按钮在「我的账号」里一直都有 */
const ownerTasks = {
  missing: ['/auth/create', '还没有创建账户，只能在这台机器上看。创建后，手机和其他设备才能连接'],
  unnamed: ['#visitors', '访问密码照旧能用。现在可以给自己起个名字，也可以在页面里改密码'],
};
function ownerNotice(todo) {
  let seen;
  try { seen = localStorage.getItem('nio-seen-owner'); } catch { /* Without storage the notice stays. */ }
  const notice = byId('owner-notice');
  const task = ownerTasks[todo];
  notice.hidden = !task || seen === todo;
  byId('create-owner').hidden = todo !== 'missing';
  if (task) [notice.href, notice.textContent] = task;
  notice.onclick = () => {
    try { localStorage.setItem('nio-seen-owner', todo); } catch { /* As above. */ }
    notice.hidden = true;
  };
}
byId('create-owner').onclick = () => { location.href = '/auth/create'; };

const navLink = (page, label) => {
  const link = document.createElement('a');
  link.href = '#' + page;
  link.textContent = label;
  return link;
};
/* 这台设备能看到哪些页面，由会话决定 */
let seen = {};
function renderNavGroups(next) {
  if (JSON.stringify(next) === JSON.stringify(seen)) return false;
  seen = next;
  byId('groups').replaceChildren(...navGroupsFor(seen).map(group => navLink(group.pages[0], group.label)));
  delete byId('tabs').dataset.group;
  return true;
}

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
  if (!pageAllowed(page, seen)) page = companion ? 'companion' : 'home';
  const group = navGroupsFor(seen).find(({ id }) => id === groupOf(page).id);
  const tabs = byId('tabs');
  if (tabs.dataset.group !== group.id) {
    tabs.dataset.group = group.id;
    tabs.replaceChildren(...group.pages.filter(id => id !== 'account').map(id => navLink(id, labelOf(id, seen.level))));
  }
  const home = page === 'home';
  const container = byId('workspace');
  byId('dashboard').classList.toggle('in-section', !home);
  byId('dashboard').classList.remove('full');
  markCurrent(byId('groups'), '#' + group.pages[0], 'true');
  markCurrent(tabs, '#' + page, 'page');
  container.hidden = home;
  if (home || !key) container.replaceChildren();
  else showPage(container, key, page, addFooter, companion?.lastAt);
  workspaceKey = key;
  void updateNotice();
}
window.addEventListener('hashchange', () => {
  showSection(workspaceKey);
  if (!companion) renderRecent();
});
window.addEventListener('message', event => {
  if (event.origin !== location.origin || event.source !== byId('workspace').firstElementChild?.contentWindow) return;
  if (event.data === 'refresh-state') void sync();
  if (event.data === 'account') byId('open-account').click();
  // 手机上整屏看一次行程
  if (typeof event.data?.full === 'boolean') byId('dashboard').classList.toggle('full', event.data.full);
});

/* 登录请求已经发出，处理完又没有报错，就是登录好了 */
let submitted = false;
const signedIn = state => submitted && !state.notice;

/* 登录页打开后问过一次有没有以前账号的记录；离开登录页后再打开时重新问 */
let lookedFor = null;

function wantCar(key) {
  wantedCar = key;
  byId('dashboard').classList.toggle('switching', Boolean(key));
}

/* 登录失效时后面带一个按钮；文字没变就不重画，免得正要点的按钮被换掉 */
function showMessage(text, isError, brand) {
  const node = byId('message');
  const again = '重新登录';
  node.hidden = !text;
  node.classList.toggle('error', isError);
  if (node.textContent === text + (brand ? again : '')) return;
  node.textContent = text;
  if (!brand) return;
  const button = document.createElement('button');
  button.type = 'button';
  button.textContent = again;
  button.onclick = () => openLogin(brand);
  node.append(button);
}

function render(state) {
  // 旧版服务器只有一个账号
  state.accounts ??= [];
  lastState = state;
  const { session, phase, notice } = state;
  const busy = phase !== 'idle';
  idle = !busy;
  const active = Boolean(session);
  const { level, name, protected: guarded } = state.access;
  keepLevel(level);
  // 签到、福利和库存属于蔚来账号，看乐道的车时也保留
  const rewards = Boolean(session?.nioAccount);
  // 隐藏了，或又回到账号里，就回到现在的车
  companion = active && companion && session.companions?.find(car => car.key === companion.key && !car.hidden) || null;
  const moved = renderNavGroups(companion ? { companion: true } : { rewards, tasks: rewards || taskAccounts(state.accounts).length > 0, level, guarded });
  if (session) followBrand(brandOf(companion?.brand ?? session.brand));
  if (!loginBrand) setBrand(state.loginBrand);
  if (adding && !busy && signedIn(state)) closeLogin();
  if (level !== 'admin') adding = '';
  ownerNotice(state.access.owner);
  // 安卓应用自己保存凭据，在「更换服务器」里换身份
  byId('leave').hidden = !guarded || Boolean(window.nioApp);
  byId('visitor').hidden = !name;
  byId('visitor').textContent = name ? '你以「' + name + '」的身份登录，' + levelNotes[level] : '';
  // 访客不能登录蔚来账号，没有车时说明原因
  const nothing = !active && level !== 'admin';
  const signin = !nothing && (!active || adding);
  dressLogin(signin ? loginBrand : '');
  byId('startup').hidden = !nothing;
  if (nothing) {
    byId('signin').hidden = byId('dashboard').hidden = true;
    byId('startup').textContent = '暂时没有你可以看的车，请联系管理员。';
    if (workspaceKey) showSection('');
    return;
  }
  byId('signin').hidden = !signin;
  byId('dashboard').hidden = signin;
  byId('verify').disabled = busy;
  for (const el of document.querySelectorAll('#native-login input, #native-login button')) el.disabled = busy;
  if (!busy) {
    byId('send-code').disabled = countdown > 0;
    byId('native-submit').textContent = loginMode === 'sms' ? '登录' : '密码登录';
  }
  byId('cancel-login').hidden = !adding;
  // 已经有账号时，在「设置 → 同步与设置 → 自动备份」里恢复
  byId('restore').hidden = adding || Boolean(session);
  if (signin) {
    wantCar('');
    if (workspaceKey) showSection('');
    byId('account').close();
    document.title = '登录 · NIO Mate';
    byId('feedback').classList.toggle('error', Boolean(notice) || localError);
    byId('feedback').textContent = notice || localNotice || steps[phase] || '';
    byId('title').textContent = adding === 'new' ? '添加账号' : (adding ? '重新登录' : '连接') + brandNames[loginBrand] + '账号';
    byId('hint').hidden = adding !== 'new';
    if (!appVersion) void updateNotice();
    if (lookedFor !== adding) void lookForEarlier();
    lookedFor = adding;
    return;
  }
  lookedFor = null;
  const shown = session.vehicles.find(car => car.selected);
  if (!busy && shown?.key === wantedCar) wantCar('');
  renderGarage(session, busy, time, wantedCar, companion);
  if (companion) document.title = (companion.name || '老伙伴') + ' · NIO Mate';
  else renderRecent(session);
  stockAlerts(session);
  const key = companion?.key ?? session.workspaceKey;
  if (moved || workspaceKey !== key) showSection(key);
  if (!busy && lastUpdate !== session.verification?.at) {
    lastUpdate = session.verification?.at;
    void updateNotice();
    if (!companion) byId('workspace').firstElementChild?.contentWindow.postMessage('sample', location.origin);
  }
  const ended = !companion && !notice && !busy && session.result === 'reauth';
  const info = notice || (companion ? '' : (phase === 'renewing' ? steps.renewing : '')
    || (session.unbound ? '这个账号已解除绑定，已停止更新，以前的记录照常查看。' : session.result === 'reauth' ? '登录已失效，已停止更新，以前的记录照常查看。' + (level === 'admin' ? '' : '请联系管理员重新登录。') : '')
    || (shown?.paused ? '这辆车已暂停记录，显示的是上次采样。可以在「设置 → 同步与设置 → 车辆 API」里恢复。' : '')
    || (session.verification?.stale ? '最近同步失败，当前显示上次采样' : ''));
  showMessage(info, Boolean(notice), ended && level === 'admin' ? session.brand : '');
  byId('session-hint').textContent = notice || steps[phase] || '';
  renderAccounts(byId('accounts'), state.accounts, busy, time);
  renderCompanions((session.companions ?? []).filter(car => !car.hidden));
}

async function sync(action, key, account, body) {
  const id = ++sequence;
  clearTimeout(timer);
  let delay = 4000;
  try {
    let conflict = '';
    let state;
    if (action) {
      byId('verify').disabled = true;
      idle = false;
      requestedCar = key || '';
      const headers = { 'X-Dash': '1' };
      if (key) headers['X-Vehicle'] = key;
      if (account) headers['X-Account'] = account;
      const response = await fetch('/api/' + action, { method: 'POST', headers, body: body && JSON.stringify(body) });
      if (response.status === 409) conflict = '其他操作正在进行，请稍后重试。';
      else if (response.status === 404 && key) conflict = '车辆列表已更新，请重新选择。';
      else if (response.status === 403) conflict = '你没有这项权限，请联系管理员。';
      else if (!response.ok) throw new Error();
      else state = await response.json();
    }
    if (!state?.phase) {
      const response = await fetch('/api/session');
      // 密码已更改或访客已删除：回到输入密码的页面
      if (response.status === 401) return void location.reload();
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

byId('verify').onclick = () => void sync('verify');
byId('range-switch').onclick = switchRange;
/* 看一位老伙伴的记录；不是老伙伴就什么都不做 */
function lookBack(key) {
  const former = lastState.session.companions?.find(car => car.key === key);
  if (!former) return false;
  companion = former;
  wantCar('');
  render(lastState);
  return true;
}
byId('companion-list').onclick = event => {
  const key = event.target.closest('button')?.dataset.key;
  if (key && lookBack(key)) byId('account').close();
};
byId('vehicles').onclick = event => {
  const key = event.target.closest('button')?.dataset.key;
  if (!key || key === (wantedCar || workspaceKey)) return;
  if (lookBack(key)) return;
  companion = null;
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
    const response = await postJson('/api/login/code', { brand: loginBrand, mobile, countryCode: '86', captcha });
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
  setFeedback('正在登录' + brandNames[loginBrand] + '账号…');
  submitted = false;
  for (const el of document.querySelectorAll('#native-login input, #native-login button')) el.disabled = true;
  try {
    const response = await postJson('/api/login/native', {
      brand: loginBrand, mode: loginMode, mobile, countryCode: '86', code, password,
    });
    if (response.status === 409) { setFeedback('其他操作正在进行，请稍后重试', true); return; }
    if (!response.ok) {
      const body = await response.json().catch(() => ({}));
      throw new Error(body.error || '登录失败，请稍后重试');
    }
    submitted = true;
    byId('code').value = '';
    byId('password').value = '';
    localNotice = '';
    localError = false;
    await sync();
  } catch (err) {
    setFeedback(err instanceof Error ? err.message : '登录失败，请稍后重试', true);
  } finally {
    for (const el of document.querySelectorAll('#native-login input, #native-login button')) el.disabled = false;
    byId('send-code').disabled = countdown > 0;
  }
});
function setBrand(brand) {
  loginBrand = brandOf(brand);
  for (const button of document.querySelectorAll('.brand-tabs button')) {
    button.setAttribute('aria-checked', String(button.dataset.brand === loginBrand));
  }
  // 乐道和萤火虫的网页登录只有短信验证码
  document.querySelector('.login-tabs').hidden = !passwordLogin();
  if (!passwordLogin() && loginMode === 'password') setLoginMode('sms');
}
const passwordLogin = () => loginBrand === 'nio';
document.querySelector('.brand-tabs').onclick = event => {
  const brand = event.target.closest('button')?.dataset.brand;
  if (!brand) return;
  setBrand(brand);
  setFeedback('');
  render(lastState);
};

function openLogin(brand) {
  adding = brand ? 'again' : 'new';
  submitted = false;
  if (brand) setBrand(brand);
  setFeedback('');
  render(lastState);
  byId('mobile').focus();
}
function closeLogin() {
  adding = '';
  localNotice = '';
}
byId('add-account').onclick = () => openLogin();
byId('cancel-login').onclick = () => { closeLogin(); render(lastState); };
byId('accounts').onclick = event => accountActions(event, lastState.accounts, {
  renew: key => void sync('renew', '', key),
  login: account => openLogin(account.brand),
  rename: (key, name) => void sync('account-name', '', key, { name }),
  logout: (key, forget) => void sync('logout', '', key, { forget }),
});

/* 退出或移除过的账号还有记录时，登录页和「我的账号」给出入口；不是主人时服务器不回答 */
async function lookForEarlier() {
  const response = await fetch('/api/earlier-accounts').catch(() => null);
  const { accounts = [] } = response?.ok ? await response.json() : {};
  for (const link of document.querySelectorAll('.earlier-link')) link.hidden = !accounts.length;
}
byId('open-account').onclick = () => {
  byId('account').showModal();
  void lookForEarlier();
};
byId('close-account').onclick = () => byId('account').close();
byId('leave').onclick = async () => {
  await fetch('/auth/logout', { method: 'POST' }).catch(() => {});
  location.reload();
};
byId('change-server').hidden = !window.nioApp?.changeServer;
byId('change-server').onclick = () => window.nioApp.changeServer();
document.addEventListener('visibilitychange', () => {
  if (document.hidden) clearTimeout(timer);
  else void sync();
});
void sync();
