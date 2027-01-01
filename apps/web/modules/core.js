/* NIO Mate · Workspace module core helpers.
 * Browser-safe ES module with no top-level DOM/window access so it can be
 * imported directly by Node tests as well as by modules.js in the browser. */

/* ---------- API ---------- */

import { locale, t } from '../i18n.js';
export class ApiError extends Error {
  constructor(status, message) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
  }
}

export function apiErrorMessage(status, serverMessage) {
  if (status === 401) return t`登录状态已失效，请重新登录`;
  if (status === 403) return t`无权访问或请求被拒绝`;
  if (status === 409) return t`当前车辆已切换，请刷新页面`;
  if (status === 404) return t`未找到记录`;
  if (status === 400) return serverMessage || t`请求内容格式不正确`;
  if (status === 0) return t`网络连接失败，请稍后重试`;
  if (status === 500 && (!serverMessage || serverMessage === 'internal_error')) return t`服务暂时不可用，请稍后重试`;
  return serverMessage || t`请求失败，请稍后重试`;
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

export function svgEl(tag, attrs = {}, ...children) {
  const node = document.createElementNS('http://www.w3.org/2000/svg', tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (value === null || value === undefined || value === false) continue;
    node.setAttribute(key, String(value));
  }
  return appendChildren(node, children);
}

export function pageHeader(title, subtitle, { onRefresh, actions = [], headingTag = 'h1' } = {}) {
  const tools = make('div', { class: 'page-tools' });
  if (onRefresh) {
    tools.append(make('button', {
      type: 'button', class: 'btn', text: t`刷新`,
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

/* ---------- 保存文件 ---------- */

/**
 * 安卓应用的网页组件不能下载网页自己生成的文件，由应用分段接收后保存。不在应用里时返回 null。
 * 每段单独编码，备份有几十 MB 时也不会一次占用太多内存。
 */
export function saveInApp(name, file, app = globalThis.nioApp) {
  if (!app?.beginSave) return null;
  return (async () => {
    const id = app.beginSave(name, file.type);
    for (let at = 0; at < file.size; at += SAVE_PART) {
      const bytes = new Uint8Array(await file.slice(at, at + SAVE_PART).arrayBuffer());
      app.writeSave(id, btoa(Array.from(bytes, byte => String.fromCharCode(byte)).join('')));
    }
    app.endSave(id);
  })();
}
const SAVE_PART = 512 * 1024;

/**
 * 安卓应用比 current（服务器）或 latest（最新发布）旧时，返回新的版本号，否则是空的。
 * 不会回答版本号的应用，比第一个有这段代码的网页都旧。不在应用里时也是空的。
 */
export function newerApp(current, latest, app = globalThis.nioApp) {
  const newest = latest || current;
  if (!app || !newest) return '';
  const installed = app.version?.() ?? '0';
  return installed.localeCompare(newest, 'en', { numeric: true }) < 0 ? newest : '';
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

/** 换电的原价和抵扣，`paid` 是付了多少。没有抵扣，或自己填的费用不低于原价时为 null */
export function swapPrice({ discount }, paid) {
  if (!discount || typeof paid !== 'number' || paid >= discount.price) return null;
  const kind = discount.benefit ? t`权益` : t`优惠`;
  return { price: discount.price, saved: discount.price - paid, kind, name: discount.coveredBy || (discount.benefit ? t`车主权益` : kind) };
}

/** 推算的充电用 source 标明行程来源，换电由 energySource 标明电量依据。 */
export function energySourceLabel({ source, energySource }) {
  if (energySource === 'order') return t`蔚来换电订单`;
  if (source === 'trips' || energySource === 'trips') return t`蔚来行程记录`;
  if (energySource === 'soc_delta') return t`SOC 差值估算`;
  return energySource === 'none' ? '' : energySource || '';
}

/**
 * 几次补能合计多少，充电和换电各多少。换来的电池比原来的少时，电量不倒扣；
 * 推算的充电不算次数（中间没开车的几次会合成一次），只算电量和费用，有几条在 `guessed`。
 * 均价 `average` 只算电量和费用都知道的，免费的按 0 元算，一次也没有时为 null。
 */
export function energyTotals(sessions) {
  const part = () => ({ count: 0, energy: 0, cost: 0, minutes: 0 });
  const total = { ...part(), charge: part(), swap: part(), guessed: 0, average: null };
  let [paid, kwh] = [0, 0];
  for (const { kind, energyKwh, cost, durationMin, source } of sessions) {
    const guess = source === 'trips';
    if (guess) total.guessed += 1;
    const energy = kind === 'charge' || energyKwh > 0 ? energyKwh ?? 0 : 0;
    for (const sum of [total, total[kind === 'charge' ? 'charge' : 'swap']]) {
      sum.count += guess ? 0 : 1;
      sum.energy += energy;
      sum.cost += cost ?? 0;
      sum.minutes += durationMin ?? 0;
    }
    if (typeof cost === 'number' && energyKwh > 0) { paid += cost; kwh += energyKwh; }
  }
  if (kwh > 0) total.average = paid / kwh;
  return total;
}

/** 补能记录的表格，第一行是列名；`time` 把毫秒写成日期和时间 */
export function sessionRows(sessions, time) {
  const sources = { manual: t`手动填写`, order: t`订单`, geofence: t`按围栏电价估算` };
  const origins = { positions: t`本应用`, swap_order: t`换电订单`, charge_order: t`充电订单`, merged: t`合并记录`, trips: t`按行程推算` };
  return [[t`类型`, t`开始时间`, t`结束时间`, t`时长（分钟）`, t`地点`, t`起始电量（%）`, t`结束电量（%）`, t`充入电量（kWh）`, t`费用（元）`, t`费用来源`, t`备注`, t`来源`, t`电量依据`],
    ...sessions.map(session => [
      session.kind === 'swap' ? t`换电` : t`充电`, time(session.startAt), session.endAt == null ? '' : time(session.endAt), session.durationMin,
      session.stationName || session.geofenceName || session.address, session.startSoc, session.endSoc, session.energyKwh,
      session.cost, session.cost == null ? '' : sources[session.costSource], session.notes,
      origins[session.source] || t`本应用`,
      energySourceLabel(session),
    ])];
}

/* ---------- 更新内容 ---------- */

const LIST_MARK = /^(?:[-*•·●▪◦‣–—]\s*|\d{1,2}(?:[、)）]\s*|[.．](?!\d)\s*)|[（(]\d{1,2}[)）]\s*)/;
const HEADING = /^(?:#{1,6}\s+|【.{1,30}】$|[一二三四五六七八九十]{1,3}、)|[：:]$/;

/** 把更新内容分成标题和条目；# 的个数为标题级别。没有列表符号的行，标题之下算条目，否则算正文 */
export function noteBlocks(text) {
  const lines = String(text ?? '').split(/\r?\n/).map(line => line.trim()).filter(Boolean);
  const blocks = [];
  let listed = false;
  // 自动读取的公告已标出标题和条目，其余的行就是正文
  const marked = lines.some(line => /^#{1,3} /.test(line)) && lines.some(line => line.startsWith('• '));
  for (const line of lines) {
    if (marked) {
      const [, sign, rest] = /^(#{1,3} |• )?(.*)$/.exec(line);
      if (sign && sign !== '• ') blocks.push({ kind: 'heading', text: rest, level: sign.length - 1 });
      else blocks.push({ kind: sign ? 'item' : 'text', text: rest });
      continue;
    }
    const item = line.replace(LIST_MARK, '');
    if (item !== line && item) blocks.push({ kind: 'item', text: item });
    else if (HEADING.test(line) && line.length <= 40) {
      blocks.push({ kind: 'heading', text: line.replace(/^#{1,6}\s+/, '').replace(/^【(.+)】$/, '$1').replace(/[：:]$/, '') });
      listed = true;
    } else blocks.push({ kind: listed ? 'item' : 'text', text: line });
  }
  return blocks;
}

/* ---------- GPX ---------- */

const FAR_KM = 0.05;

/** 去掉 XML 不允许的控制字符，再转义 */
const xml = text => String(text).replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f\ufffe\uffff]/g, '')
  .replace(/[&<>"]/g, char => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[char]);

/**
 * 若干次行程的 GPX 1.1 文件，每次行程一条轨迹，坐标为 WGS-84；没有轨迹的行程不写入，都没有时返回 null。
 * 起点和终点取自前后的停车采样，离行驶中的采样较远时补上；它们没有准确的经过时间，所以不写时间。
 */
export function toGpx(trips) {
  const tracks = trips.flatMap(({ name, drive, positions }) => {
    const points = positions.map(({ sampledAt, lat, lng, height }) => ({ lat, lng, height, time: new Date(sampledAt).toISOString() }));
    const ends = [{ lat: drive.startLat, lng: drive.startLng }, { lat: drive.endLat, lng: drive.endLng }];
    const far = (end, point) => Number.isFinite(end.lat) && Number.isFinite(end.lng)
      && (!point || distanceKm(end.lat, end.lng, point.lat, point.lng) > FAR_KM);
    if (far(ends[0], points[0])) points.unshift(ends[0]);
    if (far(ends[1], points[points.length - 1])) points.push(ends[1]);
    if (points.length < 2) return [];
    return ['<trk><name>' + xml(name) + '</name><trkseg>' + points.map(({ lat, lng, height, time }) =>
      '<trkpt lat="' + lat + '" lon="' + lng + '">' + (Number.isFinite(height) ? '<ele>' + height + '</ele>' : '') + (time ? '<time>' + time + '</time>' : '') + '</trkpt>').join('') + '</trkseg></trk>'];
  });
  return tracks.length ? { count: tracks.length, text: '<?xml version="1.0" encoding="UTF-8"?>\n<gpx version="1.1" creator="NIO Mate" xmlns="http://www.topografix.com/GPX/1/1">\n'
    + tracks.join('\n') + '\n</gpx>\n' } : null;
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
      title: t`车辆详情`,
      message: t`车辆详情已拆分到独立页面：能源记录、行程轨迹、车辆状态与设置。请选择要查看的内容。`,
      links: [
        [t`查看能源记录`, '#energy', true],
        [t`查看行程`, '#drives'],
        [t`查看车辆状态`, '#states'],
        [t`打开设置`, '#settings'],
      ],
    };
  }
  const title = route === 'tasks' ? t`自动任务` : t`积分签到`;
  const message = route === 'tasks'
    ? t`自动任务已从模块视图中移出，当前页面不再包含任务面板。你可以继续查看能源记录或调整设置。`
    : t`积分签到已从模块视图中移出，当前页面不再包含签到面板。你可以继续查看能源记录或调整设置。`;
  return {
    title,
    message,
    links: [[t`前往能源`, '#energy', true], [t`打开设置`, '#settings']],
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
      make('h2', { text: t`模块视图调整` }),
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

/* ---------- 地名 ---------- */

const REGION = /^(?:中国)?(北京市|天津市|上海市|重庆市|内蒙古自治区|广西壮族自治区|西藏自治区|宁夏回族自治区|新疆维吾尔自治区|香港特别行政区|澳门特别行政区|[\u4e00-\u9fa5]{2,3}省)([\u4e00-\u9fa5]{2,8}?(?:市|自治州|地区|盟))?/;

/** 从完整地址里取城市；换电站的“某某方向高速服务区”这类名称没有行政区，不猜 */
export function cityOf(address) {
  const match = address?.trim().match(REGION);
  if (!match) return null;
  const [, province, city] = match;
  if (/市$|特别行政区$/.test(province)) return { province, city: province };
  return city ? { province, city } : null;
}

/** 不归任何市管的县，蔚来写成“海南省海南省直辖县琼中黎族苗族自治县” */
const DIRECT = /^([\u4e00-\u9fa5]{2,3}省)\1?省?直辖县(?:级行政区划)?/;
const DISTRICT = /^(?:[\u4e00-\u9fa5]{1,4}?[县区市旗]|[\u4e00-\u9fa5]{1,14}?自治[县旗])/;
/** 东莞等市不设区，后面直接是地点名 */
const NOT_DISTRICT = /(?:[小园社校景务厂院]区|[超夜]市)$/;
const PEOPLES = /(?:(?:土家|布依|哈尼|傈僳|景颇|朝鲜|蒙古|仡佬|仫佬|毛南|撒拉|保安|东乡|裕固|达斡尔|鄂温克|拉祜|纳西|普米|独龙|布朗|塔吉克|锡伯|各|[壮回藏苗彝侗瑶白傣黎羌满畲土水佤怒])族|蒙古|哈萨克|柯尔克孜)+(?=自治[州县旗]$)/;

/** “宁波市”叫“宁波”，“琼中黎族苗族自治县”叫“琼中”；“雄县”去掉后只剩一个字，不去 */
function shortName(name) {
  const short = name.replace(PEOPLES, '').replace(/(?:特别行政区|(?:壮族|回族|维吾尔)?自治区|自治[州县旗]|地区|[省市盟县区旗])$/, '');
  return short.length > 1 ? short : name;
}

/** 把“省、市、区县、地点”连着写的地址拆开。行政区都是短名；`spot` 是行政区后面的地点名 */
export function regionOf(address) {
  const text = address?.trim().replace(/^中国/, '') ?? '';
  const match = text.match(REGION);
  if (!match) return null;
  const [, province, found] = match;
  const direct = text.match(DIRECT)?.[0];
  const own = /市$|特别行政区$/.test(province);
  const city = direct ? null : own ? province : found ?? null;
  const rest = text.slice(direct?.length ?? (own ? province.length : match[0].length));
  const first = rest.match(DISTRICT)?.[0];
  const district = first && !NOT_DISTRICT.test(first) ? first : null;
  return { province: shortName(province), city: city && shortName(city), district: district && shortName(district), spot: rest.slice(district?.length ?? 0) };
}

/** “城市 · 地点”，拆不开时原样返回 */
export function shortAddress(address) {
  const place = regionOf(address);
  return place ? [place.city ?? place.district, place.spot || (place.city && place.district)].filter(Boolean).join(' · ') : address;
}

/**
 * 一次行程起点和终点的短名，两端都没有名称时为 null。围栏名称优先，其次是查询到的地名。
 * 不写省市区；两端不在一个城市，或不知道另一端在哪里时带上城市。
 */
export function driveEnds(drive) {
  const ends = ['start', 'end'].map(side => ({ place: drive[side + 'Place'] || '', address: drive[side + 'Address'] || '' }));
  if (!ends.some(({ place, address }) => place || address)) return null;
  const cities = ends.map(({ place, address }) => { const region = regionOf(address) ?? regionOf(place); return region && (region.city ?? region.province); });
  return ends.map(({ place, address }, i) => {
    const name = place || address;
    const region = regionOf(name);
    if (!region) return name || t`其他地点`;
    const spot = region.spot || region.district || region.city || name;
    return cities[0] === cities[1] || spot === cities[i] ? spot : cities[i] + ' · ' + spot;
  });
}

/* ---------- 日期 ---------- */

const dayAt = day => Date.parse(day + 'T00:00:00Z');
const shiftDay = (day, by) => new Date(dayAt(day) + by * 86_400_000).toISOString().slice(0, 10);

/** 快捷选项对应的日期，`day` 是今天（2026-12-31）；近 7 天包括今天。没有这个选项时不限 */
export function recentDates(range, day) {
  if (range === 'year') return { from: day.slice(0, 4) + '-01-01', to: '' };
  return { from: Number(range) > 0 ? shiftDay(day, 1 - Number(range)) : '', to: '' };
}

const DRIVE_DATES = 'nio-drive-dates';
/** 从别的页面打开行程记录时，先按这几天筛选好；换页会重新载入，所以记在这个标签页里 */
export function askDriveDates(from, to) {
  try { sessionStorage.setItem(DRIVE_DATES, JSON.stringify({ from, to })); } catch { /* 照样打开，只是没有筛选 */ }
}
/** 取走后就没有了，以后再打开行程记录不受影响 */
export function takeDriveDates() {
  try {
    const asked = JSON.parse(sessionStorage.getItem(DRIVE_DATES));
    sessionStorage.removeItem(DRIVE_DATES);
    return asked ? { range: 'custom', from: asked.from, to: asked.to } : {};
  } catch { return {}; }
}

/** “12 月 31 日 周四”，不是今年的带上年份；`today` 为空时不写今天、昨天 */
export function dayTitle(day, today, thisYear = today.slice(0, 4)) {
  const [year, month, date] = day.split('-').map(Number);
  const near = !today ? '' : day === today ? t`今天 · ` : day === shiftDay(today, -1) ? t`昨天 · ` : '';
  return t`${near}${(String(year) === thisYear ? '' : t`${year} 年 `)}${month} 月 ${date} 日 ${new Date(dayAt(day)).toLocaleDateString(locale, { weekday: 'short', timeZone: 'UTC' })}`;
}

/* ---------- 行程分析 ---------- */

const RAD = Math.PI / 180;

/** 两点间的直线距离（公里） */
export function distanceKm(lat1, lng1, lat2, lng2) {
  const a = Math.sin((lat2 - lat1) * RAD / 2) ** 2
    + Math.cos(lat1 * RAD) * Math.cos(lat2 * RAD) * Math.sin((lng2 - lng1) * RAD / 2) ** 2;
  return 12742 * Math.asin(Math.min(1, Math.sqrt(a)));
}

/** 这一段路的速度（km/h）：蔚来的轨迹有车速，自己的采样只能按距离和时间算平均 */
function speedBetween(from, to) {
  if (Number.isFinite(from.speed) && Number.isFinite(to.speed)) return (from.speed + to.speed) / 2;
  const hours = (to.sampledAt - from.sampledAt) / 3600_000;
  return hours > 0 ? distanceKm(from.lat, from.lng, to.lat, to.lng) / hours : 0;
}

/** 有车速时逐点给出，否则为相邻两次采样之间的平均速度（km/h），时间取两次采样的中点 */
export function driveSpeeds(positions) {
  const measured = positions.filter(position => Number.isFinite(position.speed));
  if (measured.length) return measured.map(({ sampledAt, speed }) => ({ sampledAt, speed }));
  return positions.slice(1).flatMap((to, i) => {
    const from = positions[i];
    return to.sampledAt > from.sampledAt ? [{ sampledAt: (from.sampledAt + to.sampledAt) / 2, speed: speedBetween(from, to) }] : [];
  });
}

const leftText = seconds => seconds === null ? t`正在统计数量` : seconds < 60 ? t`还要不到 1 分钟`
  : t`大约还要 ${(seconds < 3570 ? t`${Math.round(seconds / 60)} 分钟` : t`${Math.round(seconds / 1800) / 2} 小时`)}`;

/** 首次使用时导入以前的记录：剩余时间、说明和每一步的进度；都读完了为 null */
export function importView(progress) {
  if (!progress) return null;
  const { orders, months, lists, tripsRead, trips, secondsLeft, keepOpen } = progress;
  const left = [orders, months, lists, 1];
  const current = left.findIndex(count => count > 0);
  return {
    left: leftText(secondsLeft),
    note: t`已经导入的可以先看。${(keepOpen ? t`Mac 版需要保持打开，关掉后下次接着导入。` : '')}`,
    steps: [t`换电、维保等订单`, t`每天的里程和耗电`, t`每段行程的时间和里程`, t`每段行程的耗电，并推算以前的充电`].map((name, i) => ({
      name, state: i < current ? t`已完成` : i > current ? t`等待中` : i === 3 ? tripsRead.toLocaleString(locale) + ' / ' + trips.toLocaleString(locale) : t`正在读取`,
    })),
    share: current === 3 && trips ? tripsRead / trips : null,
  };
}

/** 里程表读数比采样点连线更接近实际里程 */
export function drivenKm(drive) {
  const odometer = drive.endMileage != null && drive.startMileage != null ? drive.endMileage - drive.startMileage : 0;
  return Math.max(drive.distanceKm || 0, odometer);
}

/** 百公里电耗；电量只精确到 1%，太短的行程算出来没有意义 */
export function consumption(drive) {
  const km = drivenKm(drive);
  // 来自蔚来的行程，耗电是测得的
  const used = drive.fromNio ? 100 : drive.startSoc - drive.endSoc;
  return km >= 5 && used >= 2 && drive.energyKwh > 0 ? drive.energyKwh / km * 100 : null;
}

/** 行程列表的筛选。`text` 里的每个词都要出现在起点、终点或备注里；数值范围为 [最小, 最大]，留空不限，没有这项数据的行程不符合 */
export function matchesDrive(drive, { text = '', km = [], speed = [], per100 = [] }) {
  const within = (value, [min, max]) => {
    const [from, to] = [min, max].map(limit => limit === '' || limit == null ? null : Number(limit));
    if (from === null && to === null) return true;
    return value !== null && (from === null || value >= from) && (to === null || value <= to);
  };
  const about = [drive.startPlace, drive.startAddress, drive.endPlace, drive.endAddress, drive.note].filter(Boolean).join('\n').toLowerCase();
  return text.toLowerCase().split(/\s+/).every(word => about.includes(word)) && within(drivenKm(drive), km)
    && within(drive.durationMin > 0 ? drivenKm(drive) / drive.durationMin * 60 : null, speed) && within(consumption(drive), per100);
}

export function median(values) {
  const sorted = [...values].sort((a, b) => a - b);
  const middle = sorted.length >> 1;
  return sorted.length % 2 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
}

/** 起点和终点都在 500 米以内；合并过的行程绕了很多地方，不算同一条路线 */
export function sameRoute(a, b) {
  if (a.legs || b.legs) return false;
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
    if (ratio <= -0.15) add(t`省电`, 'good', t`百公里电耗 ${own.toFixed(1)} kWh，比平时低 ${percent}。`);
    if (ratio >= 0.2) {
      const reasons = [cold ? t`低温` : '', drive.avgSpeedKmh >= 90 ? t`车速较高` : ''].filter(Boolean);
      add(t`费电`, 'warn', t`百公里电耗 ${own.toFixed(1)} kWh，比平时高 ${percent}${(reasons.length ? t`，可能与${reasons.join(t`、`)}有关` : '')}。`);
    }
  }
  if (cold) add(t`低温`, 'neutral', t`平均车外温度 ${drive.outsideTempAvg} °C，低温会增加电耗并减弱动能回收。`);
  if (drive.avgSpeedKmh > 0 && drive.avgSpeedKmh < 20 && drive.durationMin >= 20) {
    add(t`拥堵`, 'neutral', t`平均速度只有 ${Math.round(drive.avgSpeedKmh)} km/h。`);
  }
  if (drive.durationMin >= 120) add(t`久坐`, 'warn', t`连续行驶 ${(drive.durationMin / 60).toFixed(1)} 小时，建议每两小时休息一次。`);
  if (drivenKm(drive) >= 200) add(t`长途`, 'neutral', t`单次行驶 ${Math.round(drivenKm(drive))} km。`);
  const route = others.filter(other => sameRoute(drive, other));
  if (route.length >= 2) {
    const minutes = median(route.map(other => other.durationMin));
    const difference = Math.round(drive.durationMin - minutes);
    add(t`常走路线`, 'neutral', t`这条路线共走过 ${(route.length + 1)} 次，平时约 ${Math.round(minutes)} 分钟，这次${(difference ? t`${(difference > 0 ? t`多` : t`少`)}用 ${Math.abs(difference)} 分钟` : t`差不多`)}。`);
  }
  return insights;
}

/** 预计什么时候充满：接口给的是充到上限还要多少分钟，从采样那一刻算起；没在充电或没有数据时为空 */
/** 电量最多一位小数，网页、Mac 首页和车辆详情用同一种写法 */
export const socText = value => typeof value === 'number' && Number.isFinite(value) ? String(Math.round(value * 10) / 10) : '—';

/** 几点充满，例如 06:12；没在充电或不知道还要多久时为空 */
export function chargeEndClock(charging, minutes, sampledAt) {
  if (!charging || !(minutes > 0) || !(sampledAt > 0)) return '';
  return new Date(sampledAt + minutes * 60_000).toLocaleTimeString(locale, { timeZone: 'Asia/Shanghai', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
}

export function chargeEnd(charging, minutes, sampledAt) {
  const clock = chargeEndClock(charging, minutes, sampledAt);
  if (!clock) return '';
  const hours = Math.floor(minutes / 60);
  return t`${clock}，约 ${(hours ? t`${hours} 小时 ` : '')}${Math.round(minutes % 60)} 分钟`;
}

/* 坐标：本机保存 WGS-84，高德底图和蔚来接口使用 GCJ-02 */

const PI = Math.PI;
const AXIS = 6378245.0;
const EE = 0.006693421622965943;

function transformLat(lng, lat) {
  let ret =
    -100.0 +
    2.0 * lng +
    3.0 * lat +
    0.2 * lat * lat +
    0.1 * lng * lat +
    0.2 * Math.sqrt(Math.abs(lng));
  ret += ((20.0 * Math.sin(6.0 * lng * PI) + 20.0 * Math.sin(2.0 * lng * PI)) * 2.0) / 3.0;
  ret += ((20.0 * Math.sin(lat * PI) + 40.0 * Math.sin((lat / 3.0) * PI)) * 2.0) / 3.0;
  ret += ((160.0 * Math.sin((lat / 12.0) * PI) + 320 * Math.sin((lat * PI) / 30.0)) * 2.0) / 3.0;
  return ret;
}

function transformLng(lng, lat) {
  let ret =
    300.0 +
    lng +
    2.0 * lat +
    0.1 * lng * lng +
    0.1 * lng * lat +
    0.1 * Math.sqrt(Math.abs(lng));
  ret += ((20.0 * Math.sin(6.0 * lng * PI) + 20.0 * Math.sin(2.0 * lng * PI)) * 2.0) / 3.0;
  ret += ((20.0 * Math.sin(lng * PI) + 40.0 * Math.sin((lng / 3.0) * PI)) * 2.0) / 3.0;
  ret += ((150.0 * Math.sin((lng / 12.0) * PI) + 300.0 * Math.sin((lng / 30.0) * PI)) * 2.0) / 3.0;
  return ret;
}

/** 蔚来 API 坐标一般为 GCJ-02；转为 WGS-84 后保存 */
export function gcj02ToWgs84(lng, lat) {
  const dLat = transformLat(lng - 105.0, lat - 35.0);
  const dLng = transformLng(lng - 105.0, lat - 35.0);
  const radLat = (lat / 180.0) * PI;
  let magic = Math.sin(radLat);
  magic = 1 - EE * magic * magic;
  const sqrtMagic = Math.sqrt(magic);
  const adjLat = (dLat * 180.0) / (((AXIS * (1 - EE)) / (magic * sqrtMagic)) * PI);
  const adjLng = (dLng * 180.0) / ((AXIS / sqrtMagic) * Math.cos(radLat) * PI);
  return {
    lat: Math.round((lat - adjLat) * 1e6) / 1e6,
    lng: Math.round((lng - adjLng) * 1e6) / 1e6,
  };
}

/** 在中国境外坐标几乎不变；简单用经纬度范围判断是否转换 */
export function mapCoordsFromGcj02(lat, lng) {
  if (!Number.isFinite(lat) || !Number.isFinite(lng)) return { lat, lng };
  if (lng < 72 || lng > 138 || lat < 0.8 || lat > 56) return { lat, lng };
  return gcj02ToWgs84(lng, lat);
}

/** WGS-84 → GCJ-02，供高德底图显示已存 WGS 轨迹时使用 */
export function wgs84ToGcj02(lng, lat) {
  if (!Number.isFinite(lat) || !Number.isFinite(lng)) return { lat, lng };
  if (lng < 72 || lng > 138 || lat < 0.8 || lat > 56) return { lat, lng };

  let gLng = lng;
  let gLat = lat;
  for (let i = 0; i < 2; i++) {
    const wgs = gcj02ToWgs84(gLng, gLat);
    gLng = lng + (gLng - wgs.lng);
    gLat = lat + (gLat - wgs.lat);
  }
  return {
    lat: Math.round(gLat * 1e6) / 1e6,
    lng: Math.round(gLng * 1e6) / 1e6,
  };
}

/**
 * 高德底图。OpenStreetMap 的公共服务器会拒绝本应用的请求，在国内也不稳定。
 * 不要换回 webrd：那套图停在 2018 年以前，没有后来修的路和机场。
 */
export const TILE_URL = 'https://wprd0{s}.is.autonavi.com/appmaptile?lang=zh_cn&size=1&scl=1&style=7&x={x}&y={y}&z={z}';
/** 这套图上的字是给高清屏画的，照原样显示会大一倍。所以取下一级的图，256 像素缩成 128 显示 */
export const TILE_SIZE = 128;

const SPEED_BANDS = [[20, '#dc2626', '0–20'], [40, '#ea580c', '20–40'], [80, '#ca8a04', '40–80'], [120, '#16a34a', '80–120'], [Infinity, '#2563eb', t`120 以上`]];

/** 蔚来轨迹上每个点的辅助驾驶状态：0 自己开，1、2 为自适应巡航和 Pilot，3 高速 NOP+，4 城区 NOP+ */
const ASSIST_KINDS = [['#64748b', t`自己开`], ['#ca8a04', t`其他辅助驾驶`], ['#2563eb', t`高速 NOP+`], ['#9333ea', t`城区 NOP+`]]
  .map(([color, label]) => ({ color, label }));
const assistKind = state => ASSIST_KINDS[state === 0 ? 0 : state >= 3 ? state - 1 : 1];

/** 路上有没有用过辅助驾驶 */
export const usedAssist = positions => positions.some(position => position.assist > 0);

/** 合并过的行程，中途停着的时间不算行驶。知道每一段的起止时就按它；不知道时，停车前后的点可能还带着车速，所以按距离判断 */
function stoodBetween(from, to, legs) {
  if (legs) return !legs.some(leg => from.sampledAt >= leg.startAt && to.sampledAt <= leg.endAt);
  const minutes = (to.sampledAt - from.sampledAt) / 60_000;
  return minutes >= 30 && distanceKm(from.lat, from.lng, to.lat, to.lng) / minutes * 60 < 10;
}

/**
 * 曲线的横轴：中途停着的时间不占位置。`stretches` 是每一段开车的起止时间，`at` 把时间换成 0 到 1 的位置，`time` 反过来。
 */
export function driveAxis(positions, startAt, endAt, legs) {
  const stretches = [{ from: Math.min(startAt, positions[0].sampledAt), to: 0 }];
  positions.slice(1).forEach((to, i) => {
    if (!stoodBetween(positions[i], to, legs)) return;
    stretches[stretches.length - 1].to = positions[i].sampledAt;
    stretches.push({ from: to.sampledAt, to: 0 });
  });
  stretches[stretches.length - 1].to = Math.max(endAt, positions[positions.length - 1].sampledAt);
  return axisOf(stretches);
}

/** 几段时间接成的横轴 */
export function axisOf(stretches) {
  const total = stretches.reduce((sum, { from, to }) => sum + to - from, 0) || 1;
  return {
    stretches,
    at(time) {
      let before = 0;
      for (const { from, to } of stretches) {
        if (time <= to) return (before + Math.max(0, time - from)) / total;
        before += to - from;
      }
      return 1;
    },
    time(at) {
      let left = Math.max(0, at) * total;
      for (const { from, to } of stretches) {
        if (left <= to - from) return from + left;
        left -= to - from;
      }
      return stretches[stretches.length - 1].to;
    },
  };
}

/** 时间离 `time` 最近的是第几个；`list` 按时间排好 */
export function nearestIndex(list, time) {
  let [low, high] = [0, list.length - 1];
  while (high - low > 1) {
    const middle = (low + high) >> 1;
    if (list[middle].sampledAt <= time) low = middle;
    else high = middle;
  }
  return high > low && list[high].sampledAt - time < time - list[low].sampledAt ? high : low;
}

/** 纵轴的刻度：两到三格整齐的数值，最低和最高的读数都在里面，留空最少的一种 */
export function axisTicks(low, high) {
  const unit = 10 ** Math.floor(Math.log10((high - low) / 3 || 1));
  let best = null;
  for (const times of [1, 2, 2.5, 3, 4, 5, 6, 10, 20]) {
    const step = times * unit;
    const from = Math.floor(low / step + 1e-9);
    const count = Math.max(2, Math.ceil(high / step - 1e-9) - from);
    if (count <= 3 && (!best || count * step < best.count * best.step + 1e-9)) best = { step, from, count };
  }
  return Array.from({ length: best.count + 1 }, (_, i) => Number(((best.from + i) * best.step).toFixed(6)));
}

/** 一次行程里各速度区间占多少时间，慢的在前；没有出现的区间不列出。`legs` 是合并过的行程的每一段 */
export function speedShares(positions, legs) {
  const bands = SPEED_BANDS.map(([limit, color, label]) => ({ limit, color, label, minutes: 0 }));
  positions.slice(1).forEach((to, i) => {
    const minutes = (to.sampledAt - positions[i].sampledAt) / 60_000;
    if (!(minutes > 0)) return;
    if (stoodBetween(positions[i], to, legs)) return;
    const speed = speedBetween(positions[i], to);
    bands.find(band => speed < band.limit).minutes += minutes;
  });
  const total = bands.reduce((sum, band) => sum + band.minutes, 0);
  return bands.filter(band => band.minutes > 0).map(({ color, label, minutes }) => ({ color, label, minutes, share: minutes / total }));
}

/** WGS-84 坐标在高德底图上的位置：整个世界的宽和高都是 1 */
export function toWorld(lat, lng) {
  const point = wgs84ToGcj02(lng, lat);
  const sin = Math.sin(point.lat * RAD);
  return { x: (point.lng + 180) / 360, y: 0.5 - Math.log((1 + sin) / (1 - sin)) / (4 * Math.PI) };
}

/** `toWorld` 的反向换算 */
export function fromWorld(x, y) {
  return mapCoordsFromGcj02(Math.atan(Math.sinh(Math.PI * (1 - 2 * y))) / RAD, x * 360 - 180);
}

/** 盖住一块画面的底图瓦片；`originX`、`originY` 是画面左上角在这个缩放级别的像素位置 */
export function tilesFor(originX, originY, width, height, zoom) {
  const tiles = [];
  for (let x = Math.floor(originX / TILE_SIZE); x * TILE_SIZE < originX + width; x += 1) {
    for (let y = Math.floor(originY / TILE_SIZE); y * TILE_SIZE < originY + height; y += 1) {
      tiles.push({ x: x * TILE_SIZE - originX, y: y * TILE_SIZE - originY,
        url: TILE_URL.replace('{s}', String(1 + (x + y) % 4)).replace('{x}', String(x)).replace('{y}', String(y)).replace('{z}', String(zoom + 1)) });
    }
  }
  return tiles;
}

/** 地面上的若干米在这个缩放级别是多少像素 */
export const metersToPixels = (meters, lat, zoom) => meters / (40_075_017 * Math.cos(lat * RAD)) * 256 * 2 ** zoom;

/** 放得下整条路线的位置和最大缩放级别；`world` 是 `toWorld` 的结果，`pad` 是四周留的空 */
export function fitView(world, width, height, pad = 34) {
  const [xs, ys] = [world.map(p => p.x), world.map(p => p.y)];
  const [left, right, top, bottom] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
  let zoom = 17;
  while (zoom > 3 && ((right - left) * 256 * 2 ** zoom > width - pad * 2 || (bottom - top) * 256 * 2 ** zoom > height - pad * 2)) zoom -= 1;
  return { x: (left + right) / 2, y: (top + bottom) / 2, zoom };
}

/**
 * 路线怎么上色：颜色相同的连续几段合成一条，`from`、`to` 是轨迹点的序号；图例只列出现过的。`by` 为 assist 时按辅助驾驶，否则按车速。
 */
export function routeColors(positions, by = 'speed') {
  const kinds = by === 'assist' ? ASSIST_KINDS : SPEED_BANDS.map(([limit, color, label]) => ({ limit, color, label }));
  const used = new Set();
  const runs = [];
  positions.slice(1).forEach((to, i) => {
    const speed = speedBetween(positions[i], to);
    const kind = by === 'assist' ? assistKind(to.assist ?? 0) : kinds.find(({ limit }) => speed < limit);
    used.add(kind);
    const last = runs[runs.length - 1];
    if (last?.color === kind.color) last.to = i + 1;
    else runs.push({ color: kind.color, from: i, to: i + 1 });
  });
  return { runs, legend: kinds.filter(kind => used.has(kind)).map(({ color, label }) => ({ color, label })) };
}

/* ---------- 蔚来测得的行程电耗 ---------- */

const DAY_MS = 86_400_000;
/** 一档不到这么多公里时，几次加速就会左右结果 */
const MIN_BAND_KM = 20;

/** 从 since 起不同车速的百公里电耗，慢的在前；里程太少的档不列。后台按约 1 公里一小段的平均速度分档，每档 20 km/h，最高一档不封顶 */
export function speedBands(trips, since = Date.now() - 90 * DAY_MS) {
  const total = new Map();
  for (const trip of trips) {
    if (trip.startAt < since) continue;
    for (const [from, used] of Object.entries(trip.speeds)) {
      const entry = total.get(Number(from)) ?? { km: 0, kwh: 0 };
      total.set(Number(from), { km: entry.km + used.km, kwh: entry.kwh + used.kwh });
    }
  }
  return [...total].filter(([, used]) => used.km >= MIN_BAND_KM).sort((a, b) => a[0] - b[0])
    .map(([from, used]) => ({ from, to: from >= 120 ? null : from + 20, km: used.km, per100: used.kwh / used.km * 100 }));
}

/** 升级前后各看多久；至少这么多段行程、这么多公里才比较 */
const AROUND_MS = 30 * DAY_MS;
const MIN_TRIPS = 8;
const MIN_TRIPS_KM = 150;

/** 还没装好的新版本走到哪一步，步骤与 nio-core 的 UPDATE_STEPS 相同；`done` 是这一步的百分比。没有在升级时为空 */
export function updateStep(step, done) {
  const name = { 3: t`等待安装`, 4: t`正在安装`, 6: t`准备下载`, 7: t`正在下载` }[step] ?? '';
  return name && Number.isFinite(done) ? name + ' ' + Math.max(0, Math.min(100, Math.round(done))) + '%' : name;
}

function tripsSummary(trips) {
  const km = trips.reduce((sum, trip) => sum + trip.distanceKm, 0);
  return { trips: trips.length, km, per100: km ? trips.reduce((sum, trip) => sum + trip.kwh, 0) / km * 100 : 0 };
}

/** 只算行驶用的电：开暖风和空调的季节不同，会盖过升级带来的变化 */
const drivingOnly = trips => trips.filter(trip => trip.driving != null).map(trip => ({
  ...trip, speeds: Object.fromEntries(Object.entries(trip.speeds).map(([from, used]) => [from, { km: used.km, kwh: used.kwh * trip.driving / 100 }])),
}));

/** 每次升级前后 30 天的电耗，不跨到另一次升级；行程不够时不列。updates 新的在前 */
export function updateChanges({ trips, updates }, now = Date.now()) {
  return updates.flatMap((update, i) => {
    const from = Math.max(update.at - AROUND_MS, updates[i + 1]?.at ?? 0);
    const to = Math.min(update.at + AROUND_MS, updates[i - 1]?.at ?? now);
    const old = trips.filter(trip => trip.startAt >= from && trip.endAt <= update.at);
    const fresh = trips.filter(trip => trip.startAt >= update.at && trip.startAt < to);
    const [before, after] = [tripsSummary(old), tripsSummary(fresh)];
    if ([before, after].some(part => part.trips < MIN_TRIPS || part.km < MIN_TRIPS_KM)) return [];
    // 前后跑的路不一样，所以按升级后的里程分布，比较同一档车速要用多少
    const then = new Map(speedBands(drivingOnly(old), 0).map(band => [band.from, band.per100]));
    const same = speedBands(drivingOnly(fresh), 0).filter(band => then.has(band.from));
    const used = pick => same.reduce((sum, band) => sum + pick(band) * band.km, 0);
    const enough = used(() => 1) >= after.km / 2;
    return [{ version: update.version, before, after, sameSpeed: enough ? (used(band => band.per100) / used(band => then.get(band.from)) - 1) * 100 : null }];
  });
}
