import { locale, t, translatePage } from './i18n.js';
import { keepLevel } from './access.js';
import { showPage } from './frames.js';
import { keepEvery, wantsEvery } from './every-car.js';
import { markVehicle, openCarSheet, renderGarage, switchRange } from './garage.js';
import { brandOf, everyCarPages, feedbackPage, feedbackUrl, groupOf, labelOf, navGroupsFor, pageAllowed, pageFromHash, partFromHash } from './nav.js';
import { newerApp } from './modules/core.js';
import { pullToRefresh } from './pull.js';
import { taskAccounts } from './accounts.js';
import { readCharges, renderRecent } from './recent.js';
import { dressLogin, followBrand } from './skin.js';

translatePage();
const byId = id => document.getElementById(id);
const brandNames = { nio: t`蔚来`, onvo: t`乐道`, firefly: t`萤火虫` };
const steps = {
  opening: t`正在登录…`, verifying: t`正在确认账号和车辆权限…`, renewing: t`正在检查登录状态…`,
};
const dates = new Intl.DateTimeFormat(locale, {
  timeZone: 'Asia/Shanghai', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hourCycle: 'h23',
});
const time = (ts, fallback = t`暂无`) => ts ? dates.format(ts) : fallback;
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
/* 已登录时再加一个账号（'new'），或让一个账号重新登录（那个账号） */
let adding = null;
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
  const body = alerts.map(item => item.name + ' · ' + item.label).join(t`，`);
  banner.textContent = t`${body}　知道了`;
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
  const { app, current, latest, android, dataMounted } = (await response.json()).update;
  feedbackLink.href = feedbackUrl(globalThis.nioApp ? 'android' : app, current);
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
    link.title = version ? t`有新版本 v${version}` : '';
  }
  const notice = byId('update-notice');
  notice.hidden = !version || version === dismissed;
  notice.textContent = version ? t`有新版本 v${version}，查看更新内容和步骤` : '';
  appNotice(newerApp(current, latest?.version), android?.urls[0]);
}

/* 安卓应用和服务器分开更新，分开提示。旧版应用只能打开下载地址，点开过一次就不再出现，「应用更新」里一直能看到 */
const SEEN_APP = 'nio-seen-app';
function appNotice(version, download) {
  let dismissed;
  try { dismissed = localStorage.getItem(SEEN_APP); } catch { /* Without storage the notice stays. */ }
  const notice = byId('app-notice'), own = globalThis.nioApp?.update;
  notice.hidden = !version || !own && version === dismissed;
  notice.textContent = !version ? '' : own ? t`安卓应用有新版本 v${version}，点这里更新` : t`安卓应用有新版本 v${version}，点这里下载安装包`;
  if (download) notice.href = download;
  notice.onclick = event => {
    if (own) {
      event.preventDefault();
      return nioApp.update();
    }
    try { localStorage.setItem(SEEN_APP, version); } catch { /* Without storage the notice stays. */ }
    notice.hidden = true;
  };
}

/* 提醒主人创建账户，或给账户起名字。点开过一次，首页就不再提示；创建账户的按钮在「我的账号」页一直都有 */
const ownerTasks = {
  missing: ['/auth/create', t`还没有创建账户，只能在这台机器上看。创建后，手机和其他设备才能连接`],
  unnamed: ['#account', t`访问密码照旧能用。现在可以给自己起个名字，也可以在页面里改密码`],
};
function ownerNotice(todo) {
  let seen;
  try { seen = localStorage.getItem('nio-seen-owner'); } catch { /* Without storage the notice stays. */ }
  const notice = byId('owner-notice');
  const task = ownerTasks[todo];
  notice.hidden = !task || seen === todo;
  if (task) [notice.href, notice.textContent] = task;
  notice.onclick = () => {
    try { localStorage.setItem('nio-seen-owner', todo); } catch { /* As above. */ }
    notice.hidden = true;
  };
}

const navLink = (page, label) => {
  const link = document.createElement('a');
  link.href = '#' + page;
  link.textContent = label;
  return link;
};
/* 读到版本号以后换成带版本号的地址 */
const feedbackLink = Object.assign(document.createElement('a'), {
  href: feedbackPage, target: '_blank', rel: 'noopener', textContent: t`反馈问题`,
});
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

/* 选了「所有车」，而且这一页能合在一起看 */
const together = page => wantsEvery() && everyCarPages.has(page) && !companion && lastState?.session?.vehicles.length > 1;
/* 换车、换页以后，选车栏上标出现在看的是哪辆 */
function markCars() {
  const page = pageFromHash(location.hash);
  markVehicle(together(page) ? 'all' : companion?.key ?? (wantedCar || workspaceKey), everyCarPages.has(page));
}

/* 首页最下面的「全部车况」：内容是 React 页面里的一段，按它自己的高度撑开 */
let statusOpen = false;
let wantStatus = false;
function showStatus(open = statusOpen) {
  statusOpen = open;
  const [box, button] = [byId('all-status-frame'), byId('all-status-toggle')];
  button.setAttribute('aria-expanded', String(open));
  box.hidden = !open;
  const src = '/react/index.html?vehicle=' + encodeURIComponent(workspaceKey) + '&part=1#details';
  if (!open || !workspaceKey) return box.replaceChildren();
  if (box.firstElementChild?.getAttribute('src') === src) return;
  const frame = document.createElement('iframe');
  frame.title = t`全部车况`;
  frame.src = src;
  box.replaceChildren(frame);
}

function showSection(key) {
  let page = pageFromHash(location.hash);
  if (!pageAllowed(page, seen)) page = companion ? 'companion' : 'home';
  const group = navGroupsFor(seen).find(({ id }) => id === groupOf(page).id);
  const tabs = byId('tabs');
  if (tabs.dataset.group !== group.id) {
    tabs.dataset.group = group.id;
    tabs.replaceChildren(...group.pages.map(id => navLink(id, labelOf(id, seen.level))));
    if (group.id === 'settings') tabs.append(feedbackLink);
  }
  const home = page === 'home';
  const container = byId('workspace');
  byId('dashboard').classList.toggle('in-section', !home);
  byId('dashboard').classList.remove('full');
  // 手机上先列出每一项，点进去以后不再显示上面这排标签
  const part = seen.level === 'admin' ? partFromHash(location.hash) : '';
  byId('dashboard').classList.toggle('in-part', Boolean(part));
  markCurrent(byId('groups'), '#' + group.pages[0], 'true');
  markCurrent(tabs, '#' + page, 'page');
  container.hidden = home;
  if (home || !key) container.replaceChildren();
  else showPage(container, key, page, addFooter, companion?.lastAt, together(page), part);
  workspaceKey = key;
  // 以前的「车辆详情」，有货的通知也打开这里
  const asked = home && key && location.hash === '#details';
  if (asked) history.replaceState(null, '', '#home');
  if (home) showStatus(asked || statusOpen);
  else byId('all-status-frame').replaceChildren();
  // 内容读到、高度撑开以后才滚得到；已经展开着的马上滚
  const ready = byId('all-status-frame').firstElementChild?.style.height;
  if (asked && ready) byId('all-status').scrollIntoView();
  wantStatus = asked && !ready;
  markCars();
  void updateNotice();
}
window.addEventListener('hashchange', () => {
  showSection(workspaceKey);
  if (!companion) renderRecent();
});
window.addEventListener('message', event => {
  const from = [byId('workspace').firstElementChild, byId('all-status-frame').firstElementChild].find(frame => frame?.contentWindow === event.source);
  if (event.origin !== location.origin || !from) return;
  if (event.data?.height > 0 && from.parentElement.id === 'all-status-frame') {
    from.style.height = event.data.height + 'px';
    if (wantStatus) byId('all-status').scrollIntoView();
    wantStatus = false;
  }
  if (event.data === 'refresh-state') void sync();
  if (event.data === 'account') location.hash = 'account';
  // 「我的账号」页：登录在这里做，老伙伴也由这里打开
  if (typeof event.data?.login === 'string') openLogin(lastState.accounts.find(account => account.key === event.data.login));
  if (event.data?.companion) lookBack(event.data.companion);
  // 手机上整屏看一次行程
  if (typeof event.data?.full === 'boolean') byId('dashboard').classList.toggle('full', event.data.full);
});

/* 登录请求已经发出，处理完又没有报错，就是登录好了 */
let submitted = false;
const signedIn = state => submitted && !state.notice;

/* 登录表单只有一份：还没有账号时在登录页上；已登录时在弹窗里，后面仍是原来的页面 */
const loginDialog = byId('login-dialog');
loginDialog.onclose = () => { if (adding) { closeLogin(); render(lastState); } };
loginDialog.oncancel = event => {
  if (byId('captcha').hidden) return;
  event.preventDefault();
  closeCaptcha();
};
byId('close-login').onclick = () => loginDialog.close();
function placeLogin() {
  const place = adding ? loginDialog : byId('panel');
  if (byId('summary').parentElement !== place) place.prepend(byId('summary'), byId('captcha'));
  if (adding && !loginDialog.open) loginDialog.showModal();
  if (!adding && loginDialog.open) loginDialog.close();
}

/* 登录页打开后问过一次有没有以前账号的记录；离开登录页后再打开时重新问 */
let lookedFor = false;

function wantCar(key) {
  wantedCar = key;
  byId('dashboard').classList.toggle('switching', Boolean(key));
}

/* 登录失效时后面带一个按钮；文字没变就不重画，免得正要点的按钮被换掉 */
function showMessage(text, isError, account) {
  const node = byId('message');
  const again = t`重新登录`;
  node.hidden = !text;
  node.classList.toggle('error', isError);
  if (node.textContent === text + (account ? again : '')) return;
  node.textContent = text;
  if (!account) return;
  const button = document.createElement('button');
  button.type = 'button';
  button.textContent = again;
  button.onclick = () => openLogin(account);
  node.append(button);
}

function render(state) {
  // 旧版服务器只有一个账号
  state.accounts ??= [];
  lastState = state;
  const { session, phase, notice } = state;
  const busy = phase !== 'idle';
  idle = !busy;
  if (idle) pulled();
  const active = Boolean(session);
  const { level } = state.access;
  keepLevel(level);
  // 签到、福利和库存属于蔚来账号，看乐道的车时也保留
  const rewards = Boolean(session?.nioAccount);
  // 隐藏了，或又回到账号里，就回到现在的车
  companion = active && companion && session.companions?.find(car => car.key === companion.key && !car.hidden) || null;
  const moved = renderNavGroups(companion ? { companion: true } : { rewards, tasks: rewards || taskAccounts(state.accounts).length > 0, level });
  if (session) followBrand(brandOf(companion?.brand ?? session.brand));
  if (!loginBrand) setBrand(state.loginBrand);
  if (!active || level !== 'admin') adding = null;
  const added = adding && !busy && signedIn(state);
  if (added) closeLogin();
  placeLogin();
  ownerNotice(state.access.owner);
  // 访客不能登录蔚来账号，没有车时说明原因
  const nothing = !active && level !== 'admin';
  const signin = !nothing && !active;
  dressLogin(signin ? loginBrand : '');
  byId('startup').hidden = !nothing;
  if (nothing) {
    byId('signin').hidden = byId('dashboard').hidden = true;
    byId('startup').textContent = t`暂时没有你可以看的车，请联系管理员。`;
    if (workspaceKey) showSection('');
    return;
  }
  byId('signin').hidden = !signin;
  byId('dashboard').hidden = signin;
  byId('verify').disabled = busy;
  for (const el of document.querySelectorAll('#native-login input, #native-login button')) el.disabled = busy;
  if (!busy) {
    byId('send-code').disabled = countdown > 0;
    byId('native-submit').textContent = loginMode === 'sms' ? t`登录` : t`密码登录‖按钮`;
  }
  const again = adding && adding !== 'new';
  // 弹窗里只写这一次登录的结果，不带出以前的提示
  const failed = adding && !submitted ? '' : notice;
  byId('feedback').classList.toggle('error', Boolean(failed) || localError);
  byId('feedback').textContent = failed || localNotice || (adding && !submitted ? '' : steps[phase]) || '';
  byId('title').textContent = again ? t`重新登录「${adding.title}」` : adding ? t`添加账号` : t`连接${brandNames[loginBrand]}账号`;
  byId('hint').hidden = !adding;
  byId('hint').textContent = again ? t`用这个账号原来的手机号。换成别的手机号不会保存，也不会多出一个账号。` : t`每个品牌要分别登录，手机号可以相同。`;
  document.querySelector('.brand-tabs').hidden = again;
  if (signin) {
    wantCar('');
    if (workspaceKey) showSection('');
    document.title = t`登录 · NIO Mate`;
    if (!appVersion) void updateNotice();
    if (!lookedFor) {
      lookedFor = true;
      void lookForEarlier();
    }
    return;
  }
  lookedFor = false;
  const shown = session.vehicles.find(car => car.selected);
  if (!busy && shown?.key === wantedCar) wantCar('');
  renderGarage(session, busy, time, wantedCar, companion);
  markCars();
  if (companion) document.title = (companion.name || t`老伙伴`) + ' · NIO Mate';
  else renderRecent(session);
  stockAlerts(session);
  const key = companion?.key ?? session.workspaceKey;
  if (moved || workspaceKey !== key) showSection(key);
  if (!busy && (added || lastUpdate !== session.verification?.at)) {
    lastUpdate = session.verification?.at;
    void updateNotice();
    if (!companion) for (const frame of [byId('workspace').firstElementChild, byId('all-status-frame').firstElementChild]) frame?.contentWindow.postMessage('sample', location.origin);
  }
  // 弹窗开着时，登录的结果只写在弹窗里
  const said = adding ? '' : notice;
  const ended = !companion && !said && !busy && session.result === 'reauth';
  const info = said || (companion ? '' : (phase === 'renewing' ? steps.renewing : '')
    || (session.unbound ? t`这个账号已解除绑定，已停止更新，以前的记录照常查看。` : session.result === 'reauth' ? t`登录已失效，已停止更新，以前的记录照常查看。${(level === 'admin' ? '' : t`请联系管理员重新登录。`)}` : '')
    || (shown?.paused ? t`这辆车已暂停记录，显示的是上次采样。可以在「设置 → 同步与设置 → 数据读取」里恢复。` : '')
    || (session.verification?.stale ? t`最近同步失败，当前显示上次采样` : ''));
  showMessage(info, Boolean(said), ended && level === 'admin' ? state.accounts.find(account => account.key === session.account) : null);
}

async function sync(action, key) {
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
      const response = await fetch('/api/' + action, { method: 'POST', headers });
      if (response.status === 409) conflict = t`其他操作正在进行，请稍后重试。`;
      else if (response.status === 404 && key) conflict = t`车辆列表已更新，请重新选择。`;
      else if (response.status === 403) conflict = t`你没有这项权限，请联系管理员。`;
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
      markCars();
    }
    delay = state.phase === 'idle' ? (state.session ? 15000 : 60000) : state.phase === 'verifying' ? 140 : 650;
  } catch {
    if (id !== sequence) return;
    pulled();
    wantCar('');
    markCars();
    const target = ['startup', 'dashboard'].find(name => !byId(name).hidden);
    const msg = byId(!adding && { startup: 'startup', dashboard: 'message' }[target] || 'feedback');
    msg.hidden = false;
    msg.textContent = t`服务连接失败，正在重试…`;
    msg.classList.add('error');
  } finally {
    if (id === sequence && !document.hidden) timer = setTimeout(() => sync(), delay);
  }
}

byId('verify').onclick = () => void sync('verify');
/* 在首页，「刷新车况」能点的时候才能下拉。登录失效、访客没有权限时按钮不在 */
const pulled = pullToRefresh(byId('dashboard'), byId('pull'), () => {
  const button = byId('verify');
  return !button.disabled && button.getClientRects().length > 0 && !document.querySelector('dialog[open]');
}, () => void sync('verify'));
byId('range-switch').onclick = switchRange;
byId('all-status-toggle').onclick = () => showStatus(!statusOpen);
/* 看一位老伙伴的记录；不是老伙伴就什么都不做 */
function lookBack(key) {
  const former = lastState.session.companions?.find(car => car.key === key);
  if (!former) return false;
  companion = former;
  wantCar('');
  // 从「我的账号」打开时停在它的页面；切回现在的车就到首页
  if (pageFromHash(location.hash) === 'account') location.hash = 'companion';
  render(lastState);
  return true;
}
/* 看老伙伴时没有这一页，先回到现在的车 */
byId('open-account').onclick = () => {
  if (!companion) return;
  companion = null;
  location.hash = 'account';
  render(lastState);
};
byId('car-switch').onclick = () => openCarSheet(readCharges());
byId('close-cars').onclick = () => byId('car-sheet').close();
/* 点卡片外面变暗的地方 */
byId('car-sheet').onclick = event => {
  if (event.target === event.currentTarget) event.currentTarget.close();
};
byId('vehicles').onclick = byId('car-cards').onclick = event => {
  const key = event.target.closest('button')?.dataset.key;
  if (!key) return;
  byId('car-sheet').close();
  const all = key === 'all';
  const joined = together(pageFromHash(location.hash));
  if (all && joined) return;
  if (all || joined) {
    keepEvery(all);
    // 看着老伙伴时选「所有车」，先回到现在的车
    if (all && companion) {
      companion = null;
      return render(lastState);
    }
    if (all || key === workspaceKey) return showSection(workspaceKey);
  }
  if (key === (wantedCar || workspaceKey)) return;
  if (lookBack(key)) return;
  companion = null;
  wantCar(key);
  markCars();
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
  button.textContent = countdown > 0 ? t`${countdown}s 后重发` : t`获取验证码`;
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
  byId('native-submit').textContent = mode === 'sms' ? t`登录` : t`密码登录‖按钮`;
  localNotice = '';
  localError = false;
}

async function postJson(path, body) {
  return fetch(path, {
    method: 'POST',
    headers: { 'X-Dash': '1', 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  }).catch(() => { throw new Error(t`连不上服务器，请检查网络或稍后再试`); });
}

const CAPTCHA_SCRIPT = 'https://cstaticdun.126.net/load.min.js';
const CAPTCHA_ID = '7dbe434c7764491daa9aea89c26f4836';

function loadCaptchaScript() {
  if (typeof window.initNECaptcha === 'function') return Promise.resolve();
  const existing = document.querySelector('script[data-nio-captcha="1"]');
  if (existing) {
    return new Promise((resolve, reject) => {
      existing.addEventListener('load', () => resolve(), { once: true });
      existing.addEventListener('error', () => reject(new Error(t`验证码组件加载失败`)), { once: true });
    });
  }
  return new Promise((resolve, reject) => {
    const script = document.createElement('script');
    script.src = CAPTCHA_SCRIPT + '?t=' + Math.floor(Date.now() / 60000);
    script.async = true;
    script.dataset.nioCaptcha = '1';
    // 留着没有用的，再点时等的还是这一个；要先登录的无线网会给出别的内容
    const fail = () => { script.remove(); reject(new Error(t`验证码组件加载失败，请检查网络`)); };
    script.onload = () => typeof window.initNECaptcha === 'function' ? resolve() : fail();
    script.onerror = fail;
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
    if (typeof window.initNECaptcha !== 'function') throw new Error(t`验证码组件不可用`);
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
      onError: () => { byId('captcha-error').textContent = t`安全验证失败，请重试`; },
    }, () => {}, () => { byId('captcha-error').textContent = t`验证码组件初始化失败，请稍后重试`; });
  }).catch(err => {
    byId('captcha-error').textContent = err instanceof Error ? err.message : t`验证码组件加载失败`;
  });
}

async function sendLoginCode(captcha) {
  const mobile = byId('mobile').value.replace(/\D/g, '');
  if (!/^1\d{10}$/.test(mobile)) {
    setFeedback(t`请输入正确的 11 位手机号`, true);
    return;
  }
  byId('send-code').disabled = true;
  setFeedback(t`正在发送验证码…`);
  try {
    const response = await postJson('/api/login/code', { brand: loginBrand, mobile, countryCode: '86', captcha });
    const result = await response.json().catch(() => ({}));
    if (!response.ok) throw new Error(result.error || t`获取验证码失败`);
    if (result.ok) {
      setFeedback(t`验证码已发送，请查收短信`);
      startCountdown(60);
      return;
    }
    if (result.requireCaptcha) {
      setFeedback('');
      openCaptcha(result.captchaId || CAPTCHA_ID);
      return;
    }
    setFeedback(result.message || t`获取验证码失败`, true);
  } catch (err) {
    setFeedback(err instanceof Error ? err.message : t`获取验证码失败`, true);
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
  if (!/^1\d{10}$/.test(mobile)) { setFeedback(t`请输入正确的 11 位手机号`, true); return; }
  if (loginMode === 'sms' && !/^\d{4,8}$/.test(code)) { setFeedback(t`请输入短信验证码`, true); return; }
  if (loginMode === 'password' && !password) { setFeedback(t`请输入密码`, true); return; }
  setFeedback(t`正在登录${brandNames[loginBrand]}账号…`);
  submitted = false;
  for (const el of document.querySelectorAll('#native-login input, #native-login button')) el.disabled = true;
  try {
    const response = await postJson('/api/login/native', {
      brand: loginBrand, account: adding?.key, mode: loginMode, mobile, countryCode: '86', code, password,
    });
    if (response.status === 409) { setFeedback(t`其他操作正在进行，请稍后重试`, true); return; }
    if (!response.ok) {
      const body = await response.json().catch(() => ({}));
      throw new Error(body.error || t`登录失败，请稍后重试`);
    }
    submitted = true;
    byId('code').value = '';
    byId('password').value = '';
    localNotice = '';
    localError = false;
    await sync();
  } catch (err) {
    setFeedback(err instanceof Error ? err.message : t`登录失败，请稍后重试`, true);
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

/* 不指明账号就是再加一个 */
function openLogin(account) {
  adding = account ?? 'new';
  submitted = false;
  if (account) setBrand(account.brand);
  byId('mobile').value = '';
  setFeedback('');
  render(lastState);
  byId('mobile').focus();
}
function closeLogin() {
  adding = null;
  localNotice = '';
}

/* 退出或移除过的账号还有记录时，登录页给出入口；不是主人时服务器不回答 */
async function lookForEarlier() {
  const response = await fetch('/api/earlier-accounts').catch(() => null);
  // 没有读到的，下次更新状态时再问
  if (!response || response.status >= 500) lookedFor = false;
  const { accounts = [] } = response?.ok ? await response.json() : {};
  for (const link of document.querySelectorAll('.earlier-link')) link.hidden = !accounts.length;
}
document.addEventListener('visibilitychange', () => {
  if (document.hidden) clearTimeout(timer);
  else void sync();
});
void sync();
