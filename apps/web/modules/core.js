/* NIO Mate · Workspace module core helpers.
 * Browser-safe ES module with no top-level DOM/window access so it can be
 * imported directly by Node tests as well as by modules.js in the browser. */

/* ---------- API ---------- */

export class ApiError extends Error {
  constructor(status, message) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
  }
}

export function apiErrorMessage(status, serverMessage) {
  if (status === 401) return '登录状态已失效，请重新登录';
  if (status === 403) return '无权访问或请求被拒绝';
  if (status === 409) return '当前车辆已切换，请刷新页面';
  if (status === 404) return '未找到记录';
  if (status === 400) return serverMessage || '请求内容格式不正确';
  if (status === 0) return '网络连接失败，请稍后重试';
  if (status === 500 && (!serverMessage || serverMessage === 'internal_error')) return '服务暂时不可用，请稍后重试';
  return serverMessage || '请求失败，请稍后重试';
}

export function extractServerMessage(data) {
  if (!data || typeof data !== 'object') return '';
  return typeof data.error === 'string' ? data.error : '';
}

export function createApi({ vehicleKey, fetchImpl } = {}) {
  return async function api(path, init = {}) {
    const headers = new Headers(init.headers);
    headers.set('X-Vehicle', vehicleKey ?? '');
    if (init.body != null) headers.set('Content-Type', 'application/json');
    let response;
    try {
      const doFetch = fetchImpl || ((input, options) => globalThis.fetch(input, options));
      response = await doFetch(path, { ...init, headers, credentials: 'same-origin' });
    } catch {
      throw new ApiError(0, apiErrorMessage(0));
    }
    const raw = await response.json().catch(() => ({}));
    const data = raw && typeof raw === 'object' ? raw : {};
    if (!response.ok || data.ok === false) {
      const message = apiErrorMessage(response.status, extractServerMessage(data));
      throw new ApiError(response.status, message);
    }
    return data;
  };
}

/* ---------- DOM helpers (CSP-safe: no innerHTML, no inline handlers) ---------- */

export function appendChildren(node, children) {
  for (const child of children.flat(Infinity)) {
    if (child === null || child === undefined || child === false) continue;
    node.append(child instanceof Node ? child : document.createTextNode(String(child)));
  }
  return node;
}

function setProps(node, props = {}) {
  for (const [key, value] of Object.entries(props)) {
    if (value === null || value === undefined || value === false) continue;
    if (key === 'class') node.className = value;
    else if (key === 'text') node.textContent = value;
    else if (key === 'on') {
      for (const [eventName, handler] of Object.entries(value)) {
        if (typeof handler === 'function') node.addEventListener(eventName, handler);
      }
    } else if (key === 'dataset') {
      for (const [dataKey, dataValue] of Object.entries(value)) {
        if (dataValue !== null && dataValue !== undefined) node.dataset[dataKey] = String(dataValue);
      }
    } else if (/^on/i.test(key)) {
      // Event handlers must be registered with addEventListener; never emit inline attributes under CSP.
      continue;
    } else if (key === 'value' || key === 'checked' || key === 'disabled' || key === 'selected'
      || key === 'hidden' || key === 'required' || key === 'open') {
      node[key] = value;
    } else if (value === true) {
      node.setAttribute(key, '');
    } else {
      node.setAttribute(key, String(value));
    }
  }
}

export function make(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  setProps(node, props);
  appendChildren(node, children);
  if (props.value !== undefined && props.value !== null && tag === 'select') node.value = String(props.value);
  return node;
}

export function pageHeader(title, subtitle, { onRefresh, actions = [], headingTag = 'h1' } = {}) {
  const tools = make('div', { class: 'page-tools' });
  if (onRefresh) {
    tools.append(make('button', {
      type: 'button', class: 'btn', text: '刷新',
      on: { click: onRefresh },
    }));
  }
  for (const action of actions) if (action) tools.append(action);
  return make('header', { class: 'page-head' },
    make('div', { class: 'page-head-copy' },
      make(headingTag, { text: title }),
      subtitle ? make('p', { class: 'page-sub', text: subtitle }) : null),
    tools.childNodes.length ? tools : null);
}

/* ---------- CSV ---------- */

/** 表格软件会执行以这些字符开头的单元格，前面加单引号按文本处理 */
export function toCsv(rows) {
  const cell = value => {
    let text = value === null || value === undefined ? '' : String(value);
    if (typeof value === 'string' && /^[=+\-@\t\r]/.test(text)) text = "'" + text;
    return /[",\r\n]/.test(text) ? '"' + text.replace(/"/g, '""') + '"' : text;
  };
  return '\ufeff' + rows.map(row => row.map(cell).join(',')).join('\r\n') + '\r\n';
}

/* ---------- Navigation ---------- */

export function navigateTarget(target, win = globalThis.window) {
  const text = String(target || '');
  const hash = text.startsWith('#') ? text : '#' + text;
  try {
    if (win && win.parent && win.parent !== win) {
      // Embedded same-origin: let the parent dashboard own the hash, nav state and iframe URL.
      win.parent.location.hash = hash;
      return 'parent';
    }
  } catch {
    /* Cross-origin parent: fall back to navigating this frame. */
  }
  if (win && win.location) win.location.hash = hash;
  return 'self';
}

/* ---------- Legacy / fallback link cards ---------- */

export function linkCardForRoute(route) {
  if (route === 'details') {
    return {
      title: '车辆详情',
      message: '车辆详情已拆分到独立页面：能源记录、行程轨迹、车辆状态与设置。请选择要查看的内容。',
      links: [
        ['查看能源记录', '#energy', true],
        ['查看行程', '#drives'],
        ['查看车辆状态', '#states'],
        ['打开设置', '#settings'],
      ],
    };
  }
  const title = route === 'tasks' ? '自动任务' : '积分签到';
  const message = route === 'tasks'
    ? '自动任务已从模块视图中移出，当前页面不再包含任务面板。你可以继续查看能源记录或调整设置。'
    : '积分签到已从模块视图中移出，当前页面不再包含签到面板。你可以继续查看能源记录或调整设置。';
  return {
    title,
    message,
    links: [['前往能源', '#energy', true], ['打开设置', '#settings']],
  };
}

export function renderLinkCard({ title, message, links = [] }) {
  const list = make('div', { class: 'link-list' });
  for (const [label, href, primary] of links) {
    const link = make('a', { class: 'btn' + (primary ? ' primary' : ''), href, text: label });
    link.addEventListener('click', event => {
      if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      if (typeof event.button === 'number' && event.button !== 0) return;
      event.preventDefault();
      navigateTarget(href);
    });
    list.append(link);
  }
  return make('div', { class: 'page' },
    pageHeader(title),
    make('section', { class: 'panel fallback-card' },
      make('h2', { text: '模块视图调整' }),
      make('p', { text: message }),
      list));
}

export function renderDetailsPage(ctx) {
  ctx.container.append(renderLinkCard(linkCardForRoute('details')));
}

export function renderLegacyFallback(ctx, route) {
  ctx.container.append(renderLinkCard(linkCardForRoute(route)));
}

/* ---------- Routing ---------- */

export function resolveRoute(rawHash) {
  const raw = String(rawHash || '').trim();
  switch (raw) {
    case '':
      return { route: 'energy', source: 'energy' };
    case 'energy':
    case 'drives':
    case 'states':
    case 'updates':
    case 'geofences':
    case 'settings':
      return { route: raw, source: raw };
    case 'trips':
      return { route: 'drives', source: 'trips' };
    case 'trends':
      return { route: 'energy', source: 'trends' };
    case 'orders':
      return { route: 'energy', source: 'orders' };
    case 'sync':
      return { route: 'settings', source: 'sync' };
    case 'geo':
      return { route: 'geofences', source: 'geo' };
    case 'log':
      return { route: 'log', source: 'log' };
    case 'details':
      return { route: 'details', source: 'details' };
    case 'checkin':
    case 'tasks':
      return { route: raw, source: raw };
    case 'account':
      return { route: 'account', source: 'account' };
    default:
      return { route: 'energy', source: 'energy' };
  }
}

/* ---------- 行程分析 ---------- */

const RAD = Math.PI / 180;

/** 两点间的直线距离（公里） */
export function distanceKm(lat1, lng1, lat2, lng2) {
  const a = Math.sin((lat2 - lat1) * RAD / 2) ** 2
    + Math.cos(lat1 * RAD) * Math.cos(lat2 * RAD) * Math.sin((lng2 - lng1) * RAD / 2) ** 2;
  return 12742 * Math.asin(Math.min(1, Math.sqrt(a)));
}

/** 相邻两次采样之间的平均速度（km/h），时间取两次采样的中点 */
export function driveSpeeds(positions) {
  return positions.slice(1).flatMap((to, i) => {
    const from = positions[i];
    const hours = (to.sampledAt - from.sampledAt) / 3600_000;
    if (!(hours > 0)) return [];
    return [{ sampledAt: (from.sampledAt + to.sampledAt) / 2, speed: distanceKm(from.lat, from.lng, to.lat, to.lng) / hours }];
  });
}

/** 里程表读数比采样点连线更接近实际里程 */
export function drivenKm(drive) {
  const odometer = drive.endMileage != null && drive.startMileage != null ? drive.endMileage - drive.startMileage : 0;
  return Math.max(drive.distanceKm || 0, odometer);
}

/** 百公里电耗；电量只精确到 1%，太短的行程算出来没有意义 */
export function consumption(drive) {
  const km = drivenKm(drive);
  const used = drive.startSoc - drive.endSoc;
  return km >= 5 && used >= 2 && drive.energyKwh > 0 ? drive.energyKwh / km * 100 : null;
}

export function median(values) {
  const sorted = [...values].sort((a, b) => a - b);
  const middle = sorted.length >> 1;
  return sorted.length % 2 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
}

function sameRoute(a, b) {
  const near = (lat1, lng1, lat2, lng2) => [lat1, lng1, lat2, lng2].every(Number.isFinite) && distanceKm(lat1, lng1, lat2, lng2) <= 0.5;
  return near(a.startLat, a.startLng, b.startLat, b.startLng) && near(a.endLat, a.endLng, b.endLat, b.endLng);
}

/** 一次行程的看点，与自己的其他行程相比；数据不够时不下结论 */
export function driveInsights(drive, drives) {
  const others = drives.filter(other => other.id !== drive.id);
  const insights = [];
  const add = (label, tone, text) => insights.push({ label, tone, text });
  const own = consumption(drive);
  const usual = others.map(consumption).filter(value => value !== null);
  const cold = drive.outsideTempAvg != null && drive.outsideTempAvg <= 5;
  if (own !== null && usual.length >= 5) {
    const ratio = own / median(usual) - 1;
    const percent = Math.round(Math.abs(ratio) * 100) + '%';
    if (ratio <= -0.15) add('省电', 'good', '百公里电耗 ' + own.toFixed(1) + ' kWh，比平时低 ' + percent + '。');
    if (ratio >= 0.2) {
      const reasons = [cold ? '低温' : '', drive.avgSpeedKmh >= 90 ? '车速较高' : ''].filter(Boolean);
      add('费电', 'warn', '百公里电耗 ' + own.toFixed(1) + ' kWh，比平时高 ' + percent
        + (reasons.length ? '，可能与' + reasons.join('、') + '有关' : '') + '。');
    }
  }
  if (cold) add('低温', 'neutral', '平均车外温度 ' + drive.outsideTempAvg + ' °C，低温会增加电耗并减弱动能回收。');
  if (drive.avgSpeedKmh > 0 && drive.avgSpeedKmh < 20 && drive.durationMin >= 20) {
    add('拥堵', 'neutral', '平均速度只有 ' + Math.round(drive.avgSpeedKmh) + ' km/h。');
  }
  if (drive.durationMin >= 120) add('久坐', 'warn', '连续行驶 ' + (drive.durationMin / 60).toFixed(1) + ' 小时，建议每两小时休息一次。');
  if (drivenKm(drive) >= 200) add('长途', 'neutral', '单次行驶 ' + Math.round(drivenKm(drive)) + ' km。');
  const route = others.filter(other => sameRoute(drive, other));
  if (route.length >= 2) {
    const minutes = median(route.map(other => other.durationMin));
    const difference = Math.round(drive.durationMin - minutes);
    add('常走路线', 'neutral', '这条路线共走过 ' + (route.length + 1) + ' 次，平时约 ' + Math.round(minutes) + ' 分钟，这次'
      + (difference ? (difference > 0 ? '多' : '少') + '用 ' + Math.abs(difference) + ' 分钟' : '差不多') + '。');
  }
  return insights;
}

/** 预计什么时候充满：接口给的是充到上限还要多少分钟，从采样那一刻算起；没在充电或没有数据时为空 */
export function chargeEnd(charging, minutes, sampledAt) {
  if (!charging || !(minutes > 0) || !(sampledAt > 0)) return '';
  const clock = new Date(sampledAt + minutes * 60_000).toLocaleTimeString('zh-CN', { timeZone: 'Asia/Shanghai', hour: '2-digit', minute: '2-digit' });
  const hours = Math.floor(minutes / 60);
  return clock + '，约 ' + (hours ? hours + ' 小时 ' : '') + Math.round(minutes % 60) + ' 分钟';
}
