/* NIO Mate · Workspace modules (plain ES module, no external dependencies). */

import {
  ApiError,
  appendChildren,
  consumption,
  createApi,
  dayTitle,
  driveEnds,
  driveInsights,
  drivenKm,
  energySourceLabel,
  fromWorld,
  metersToPixels,
  tilesFor,
  toWorld,
  sameRoute,
  make,
  matchesDrive,
  noteBlocks,
  pageHeader,
  recentDates,
  renderDetailsPage,
  renderLegacyFallback,
  resolveRoute,
  saveInApp,
  sessionRows,
  svgEl,
  swapPrice,
  toCsv,
  toGpx,
  updateChanges,
} from './core.js';
import { chargePoster, drawPoster, drivePoster } from './poster.js';
import { routeView } from './route-view.js';
import { clock, lookingBack, may } from '../access.js';

const root = document.getElementById('root');
const vehicleKey = new URLSearchParams(location.search).get('vehicle');
const desktop = new URLSearchParams(location.search).has('desktop');
if (desktop) document.documentElement.classList.add('desktop');
const PRIMARY_ROUTES = new Set(['energy', 'drives', 'states', 'updates', 'geofences', 'settings']);

const energyUi = {
  kind: 'all',
  fromValue: '',
  toValue: '',
  fromMs: null,
  toMs: null,
  limit: 100,
  offset: 0,
  selectedId: null,
  scrolled: 0,
};
/** 行程列表没有筛选时的样子；`range` 是快捷的时间范围，只有自选日期时用 `from` 和 `to`；`pages` 为已经列出几页，`scrolled` 为列表滚到哪里 */
function noDriveFilters() {
  return { category: 'all', range: '', from: '', to: '', text: '', km: ['', ''], speed: ['', ''], per100: ['', ''], pages: 1, scrolled: 0 };
}
/** `chosen` 为批量选择时勾选的行程 id，没有在批量选择时为 null */
/** `mapBy` 是路线按什么上色，换一次行程时保留 */
/** `more` 为展开了更多条件；`open` 为手机上正在整屏看详情，`listAt` 是打开前列表滚到哪里；`drafts` 是没有保存的备注和分类 */
const drivesUi = { selectedId: null, chosen: null, mapBy: 'speed', more: false, open: false, listAt: 0, drafts: new Map(), ...noDriveFilters() };

let activeSeq = 0;
let lastRawHash = null;
let currentInfo = null;
let refreshCurrentView = () => {};
/** 页面自己会重新读取时由它设置，否则整页重画 */
let refreshPage = null;
let sampleTimer = 0;

/* ---------- Formatting ---------- */

const dateTimeFormat = new Intl.DateTimeFormat('zh-CN', {
  timeZone: 'Asia/Shanghai',
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
  hour: '2-digit',
  minute: '2-digit',
  hourCycle: 'h23',
});
const dateFormat = new Intl.DateTimeFormat('zh-CN', {
  timeZone: 'Asia/Shanghai',
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
});
const shortTimeFormat = new Intl.DateTimeFormat('zh-CN', {
  timeZone: 'Asia/Shanghai',
  hour: '2-digit',
  minute: '2-digit',
  hourCycle: 'h23',
});
const shortDateTimeFormat = new Intl.DateTimeFormat('zh-CN', {
  timeZone: 'Asia/Shanghai',
  month: '2-digit',
  day: '2-digit',
  hour: '2-digit',
  minute: '2-digit',
  hourCycle: 'h23',
});
const numberFormatCache = new Map();

function finiteNumber(value) {
  if (value === null || value === undefined || typeof value === 'boolean') return null;
  if (typeof value === 'string' && value.trim() === '') return null;
  const number = typeof value === 'number' ? value : Number(value);
  return Number.isFinite(number) ? number : null;
}

function numberFormatter(digits) {
  let formatter = numberFormatCache.get(digits);
  if (!formatter) {
    formatter = new Intl.NumberFormat('zh-CN', { maximumFractionDigits: digits });
    numberFormatCache.set(digits, formatter);
  }
  return formatter;
}

function formatNumber(value, digits = 2) {
  const number = finiteNumber(value);
  return number === null ? '—' : numberFormatter(digits).format(number);
}

function formatCount(value) {
  const number = finiteNumber(value);
  return number === null ? '—' : numberFormatter(0).format(Math.round(number));
}

function formatCost(value) {
  const number = finiteNumber(value);
  // 有零头时写满两位，¥2,727.80 不写成 ¥2,727.8
  return number === null ? '—' : '¥' + number.toLocaleString('zh-CN', { minimumFractionDigits: Number.isInteger(Math.round(number * 100) / 100) ? 0 : 2, maximumFractionDigits: 2 });
}

function formatKwh(value) {
  const number = finiteNumber(value);
  // 不到 1 度时多留一位，短途能耗不会变成 0
  return number === null ? '—' : formatNumber(number, Math.abs(number) < 1 ? 2 : 1) + ' kWh';
}

function formatPercent(value) {
  const number = finiteNumber(value);
  return number === null ? '—' : formatNumber(number, 1) + '%';
}

function formatDurationMin(value) {
  const number = finiteNumber(value);
  if (number === null) return '—';
  const total = Math.max(0, Math.round(number));
  if (total < 60) return total + ' 分钟';
  const hours = Math.floor(total / 60);
  const minutes = total % 60;
  if (hours >= 24) {
    const days = Math.floor(hours / 24);
    const restHours = hours % 24;
    return days + ' 天' + (restHours ? ' ' + restHours + ' 小时' : '');
  }
  return hours + ' 小时' + (minutes ? ' ' + minutes + ' 分钟' : '');
}

function formatDateTime(value) {
  const number = finiteNumber(value);
  return number === null || number <= 0 ? '—' : dateTimeFormat.format(new Date(number));
}

function formatDate(value) {
  const number = finiteNumber(value);
  return number === null || number <= 0 ? '—' : dateFormat.format(new Date(number));
}

function formatShortTime(value) {
  const number = finiteNumber(value);
  return number === null || number <= 0 ? '—' : shortTimeFormat.format(new Date(number));
}

/** 东八区的日期，例如 2026-12-27 */
const dayKey = ts => new Date(ts + 8 * 3600_000).toISOString().slice(0, 10);

/** 每天开了几次、多少公里 */
function dayTotals(drives) {
  const days = new Map();
  for (const drive of drives) {
    const day = days.get(dayKey(drive.startAt)) ?? { count: 0, km: 0 };
    day.count += 1;
    day.km += drive.distanceKm || 0;
    days.set(dayKey(drive.startAt), day);
  }
  return days;
}

function formatCoord(lat, lng) {
  const latitude = finiteNumber(lat);
  const longitude = finiteNumber(lng);
  if (latitude === null || longitude === null) return '—';
  return latitude.toFixed(6) + ', ' + longitude.toFixed(6);
}

function formatSocPair(startSoc, endSoc) {
  return formatPercent(startSoc) + ' → ' + formatPercent(endSoc);
}

function formatRangePair(startRange, endRange) {
  const start = finiteNumber(startRange);
  const end = finiteNumber(endRange);
  return (start === null ? '—' : formatNumber(start, 1) + ' km') + ' → '
    + (end === null ? '—' : formatNumber(end, 1) + ' km');
}

function formatMileagePair(startMileage, endMileage) {
  const start = finiteNumber(startMileage);
  const end = finiteNumber(endMileage);
  return (start === null ? '—' : formatNumber(start, 1) + ' km') + ' → '
    + (end === null ? '—' : formatNumber(end, 1) + ' km');
}

function formatPowerW(value) {
  const number = finiteNumber(value);
  return number === null ? '—' : formatNumber(number / 1000, 2) + ' kW';
}

function parseShanghaiDateTime(value) {
  const text = String(value || '').trim();
  if (!text) return null;
  let iso = text;
  if (/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/.test(iso)) iso += ':00';
  if (!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}$/.test(iso)) return Number.NaN;
  const ms = Date.parse(iso + '+08:00');
  return Number.isFinite(ms) ? ms : Number.NaN;
}

function formatShanghaiInput(ms) {
  const number = finiteNumber(ms);
  if (number === null) return '';
  const parts = new Intl.DateTimeFormat('en-CA', {
    timeZone: 'Asia/Shanghai',
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    hourCycle: 'h23',
  }).formatToParts(new Date(number));
  const pick = type => parts.find(part => part.type === type)?.value || '';
  return pick('year') + '-' + pick('month') + '-' + pick('day') + 'T' + pick('hour') + ':' + pick('minute');
}

/* ---------- Labels ---------- */

const KIND_LABEL = { charge: '充电', swap: '换电' };
const COST_SOURCE_LABEL = { manual: '手动', order: '订单', geofence: '围栏', none: '未计算' };
const SESSION_SOURCE_LABEL = { positions: '遥测位置', swap_order: '换电订单', merged: '合并记录', trips: '蔚来的行程记录' };
const CONFIDENCE_LABEL = { high: '高置信度', medium: '中置信度', low: '低置信度' };
const STATE_META = {
  parked: { label: '驻车', className: 'state-parked' },
  driving: { label: '行驶', className: 'state-driving' },
  charging: { label: '充电', className: 'state-charging' },
  swap: { label: '换电', className: 'state-swap' },
};
const STATE_ORDER = ['parked', 'driving', 'charging', 'swap'];

function kindLabel(kind) {
  return KIND_LABEL[kind] || String(kind || '记录');
}

function costSourceLabel(source) {
  return COST_SOURCE_LABEL[source] || '未计算';
}

function stateMeta(state) {
  return STATE_META[state] || { label: state ? String(state) : '未知', className: 'state-unknown' };
}

/* ---------- DOM helpers ---------- */

/** 记下列表滚到哪里，重新读取后放回去。清空和移走时浏览器也会报告滚动，不算 */
function keepScroll(listEl, ui) {
  listEl.addEventListener('scroll', () => { if (listEl.isConnected && listEl.firstChild) ui.scrolled = listEl.scrollTop; }, { passive: true });
}

/** 详情放不到列表旁边的宽度，与 modules.css 相同 */
const narrow = window.matchMedia('(max-width: 860px)');

/** 详情在列表下方，或者它的开头已经滚出屏幕时，点选后滚到开头。读取中内容很短，先撑满一屏才滚得到 */
function revealDetail(detailEl, ready) {
  if (!narrow.matches && detailEl.getBoundingClientRect().top >= 0) return;
  const reduce = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  detailEl.style.minHeight = '100dvh';
  detailEl.scrollIntoView({ block: 'start', behavior: reduce ? 'auto' : 'smooth' });
  void ready.finally(() => { detailEl.style.minHeight = ''; });
}

function clearNode(node) {
  node.replaceChildren();
  return node;
}

function showMessage(node, message) {
  if (!node) return;
  node.replaceChildren();
  if (!message) {
    node.hidden = true;
    return;
  }
  node.textContent = message;
  node.hidden = false;
}

function emptyCard(title, detail) {
  return make('div', { class: 'empty-card', role: 'status' },
    make('strong', { text: title }),
    detail ? make('p', { text: detail }) : null);
}

function errorMessage(error, fallback = '请稍后重试。') {
  if (error instanceof Error && error.message) return error.message;
  if (typeof error === 'string' && error) return error;
  return fallback;
}

function retryCard(title, detail, onRetry, retryLabel = '重试') {
  return make('div', { class: 'empty-card error-card', role: 'status' },
    make('strong', { text: title }),
    detail ? make('p', { text: detail }) : null,
    typeof onRetry === 'function'
      ? make('button', { type: 'button', class: 'btn', text: retryLabel, on: { click: onRetry } })
      : null);
}

function statusLine(text) {
  return make('p', { class: 'status-line', role: 'status', text });
}

function badge(text, className = 'neutral') {
  return make('span', { class: 'badge ' + className, text });
}

function kindBadge(kind) {
  return badge(kindLabel(kind), kind === 'swap' ? 'kind-swap' : 'kind-charge');
}

function confidenceBadge(confidence) {
  const tone = confidence === 'low' ? 'warn' : confidence === 'medium' ? 'medium' : 'neutral';
  return badge(CONFIDENCE_LABEL[confidence] || '置信度未知', tone);
}

function costSourceBadge(source) {
  const tone = source === 'manual' ? 'manual' : source === 'order' ? 'order'
    : source === 'geofence' ? 'geofence' : 'neutral';
  return badge(costSourceLabel(source), tone);
}

function field(labelText, control, hint) {
  const label = make('label', { class: 'field' },
    make('span', { class: 'field-label', text: labelText }),
    control);
  if (hint) label.append(make('span', { class: 'field-hint', text: hint }));
  return label;
}

function checkboxField(labelText, control, hint) {
  const label = make('label', { class: 'check-field' },
    control,
    make('span', { class: 'check-copy' },
      make('span', { class: 'field-label', text: labelText }),
      hint ? make('span', { class: 'field-hint', text: hint }) : null));
  return label;
}

function alertBox() {
  const node = make('div', { class: 'alert', role: 'alert', hidden: true });
  return node;
}

function noticeBox() {
  const node = make('div', { class: 'notice', role: 'status', hidden: true });
  return node;
}

function setPageAlert(node, error) {
  showMessage(node, error ? (error instanceof Error ? error.message : String(error)) : '');
}

function makeKv(entries) {
  const dl = make('dl', { class: 'kv' });
  for (const entry of entries) {
    if (!entry) continue;
    const [label, value] = entry;
    if (value === null || value === undefined) continue;
    dl.append(make('div', {},
      make('dt', { text: label }),
      make('dd', {}, value instanceof Node ? value : String(value))));
  }
  return dl;
}

function tableCell(content, label, className) {
  return make('td', { class: className || null, 'data-label': label },
    content instanceof Node ? content : String(content));
}

/** 手机上每行排成一张卡片；`slim` 的列少，手机上也是表格 */
function responsiveTable(headers, rows, slim = false) {
  const thead = make('thead', {},
    make('tr', {}, headers.map(header => make('th', {
      scope: 'col', class: header.align === 'right' ? 'num' : null, text: header.label,
    }))));
  const tbody = make('tbody');
  for (const row of rows) {
    const tr = make('tr');
    for (const cell of row) {
      const header = headers[cell.index];
      tr.append(tableCell(cell.content, header.label, cell.className || (header.align === 'right' ? 'num' : null)));
    }
    tbody.append(tr);
  }
  return make('div', { class: 'table-wrap' }, make('table', { class: 'data-table' + (slim ? ' slim' : '') }, thead, tbody));
}

/* ---------- API ---------- */

const api = createApi({ vehicleKey });

function notifyParent(message) {
  try {
    if (window.parent && window.parent !== window) window.parent.postMessage(message, location.origin);
  } catch {
    /* Parent notifications are best-effort. */
  }
}

function requestRefresh() {
  notifyParent('refresh-state');
  refreshCurrentView();
}

function queryPath(base, params) {
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) {
    if (value === null || value === undefined || value === '') continue;
    search.set(key, String(value));
  }
  const query = search.toString();
  return query ? base + '?' + query : base;
}

/* ---------- Charts ---------- */

function niceChartMax(value) {
  const max = finiteNumber(value);
  if (max === null || max <= 0) return 1;
  return max * 1.15;
}

const MAX_DOTS = 60;

function buildLineChart({
  samples,
  valueOf,
  domainStart,
  domainEnd,
  className,
  ariaLabel,
  yMaxOverride = null,
  yMin = 0,
  xOf = sample => sample?.sampledAt,
  xFormat = null,
  compare = [],
}) {
  const pointsOf = list => list.flatMap(sample => {
    const t = finiteNumber(xOf(sample));
    const value = finiteNumber(valueOf(sample));
    return t === null || value === null ? [] : [{ t, value }];
  }).sort((a, b) => a.t - b.t);
  const points = pointsOf(samples);
  if (points.length === 0) return null;
  const others = pointsOf(compare);
  const firstPoint = points[0];
  const lastPoint = points[points.length - 1];
  let xMin = finiteNumber(domainStart);
  let xMax = finiteNumber(domainEnd);
  if (xMin === null) xMin = firstPoint.t;
  if (xMax === null) xMax = lastPoint.t;
  xMin = Math.min(xMin, firstPoint.t, ...others.map(point => point.t));
  xMax = Math.max(xMax, lastPoint.t, ...others.map(point => point.t));
  if (xMax <= xMin) xMax = xMin + 1;
  const maxValue = Math.max(...points.concat(others).map(point => point.value), 0);
  const yMax = yMaxOverride !== null ? yMaxOverride : niceChartMax(maxValue);

  const wrap = make('div', { class: 'chart-wrap' });
  let renderedWidth = 0;

  function renderChart(width) {
    // 1 SVG 单位 = 1 CSS 像素，避免窄屏下 viewBox 缩放导致坐标文字过小。
    const w = Math.max(240, Math.round(width));
    const narrow = w < 420;
    const height = narrow ? 210 : 230;
    const pad = { left: narrow ? 46 : 52, right: narrow ? 14 : 18, top: 14, bottom: 32 };
    const plotW = w - pad.left - pad.right;
    const plotH = height - pad.top - pad.bottom;
    const yFloor = yMin;
    const ySpan = Math.max(0.0001, yMax - yFloor);
    const mapX = t => pad.left + ((t - xMin) / (xMax - xMin)) * plotW;
    const mapY = value => pad.top + plotH - ((Math.max(yFloor, value) - yFloor) / ySpan) * plotH;

    const chart = svgEl('svg', {
      class: 'chart ' + (className || ''),
      viewBox: '0 0 ' + w + ' ' + height,
      width: w,
      height,
      role: 'img',
      'aria-label': ariaLabel,
      preserveAspectRatio: 'xMidYMid meet',
    });

    const ticks = [0, 0.5, 1];
    for (const ratio of ticks) {
      const value = yFloor + ySpan * ratio;
      const y = mapY(value);
      chart.append(svgEl('line', {
        class: 'chart-grid',
        x1: pad.left, y1: y, x2: w - pad.right, y2: y,
      }));
      const label = svgEl('text', {
        class: 'chart-label', x: pad.left - 8, y: y + 4, 'text-anchor': 'end',
      });
      label.textContent = formatNumber(value, 1);
      chart.append(label);
    }

    chart.append(svgEl('line', {
      class: 'chart-axis',
      x1: pad.left, y1: pad.top + plotH, x2: w - pad.right, y2: pad.top + plotH,
    }));
    chart.append(svgEl('line', {
      class: 'chart-axis',
      x1: pad.left, y1: pad.top, x2: pad.left, y2: pad.top + plotH,
    }));

    const sameDay = new Date(xMin).toLocaleDateString('en-CA', { timeZone: 'Asia/Shanghai' })
      === new Date(xMax).toLocaleDateString('en-CA', { timeZone: 'Asia/Shanghai' });
    const timeFormat = sameDay ? shortTimeFormat : shortDateTimeFormat;
    const axisText = xFormat || (t => timeFormat.format(new Date(t)));
    const labelPositions = narrow
      ? [{ t: xMin, anchor: 'start' }, { t: xMax, anchor: 'end' }]
      : [
        { t: xMin, anchor: 'start' },
        { t: xMin + (xMax - xMin) / 2, anchor: 'middle' },
        { t: xMax, anchor: 'end' },
      ];
    for (const label of labelPositions) {
      const text = svgEl('text', {
        class: 'chart-label', x: mapX(label.t), y: height - 10, 'text-anchor': label.anchor,
      });
      text.textContent = axisText(label.t);
      chart.append(text);
    }

    const pathOf = list => list.map((point, index) => {
      const command = index === 0 ? 'M' : 'L';
      return command + mapX(point.t).toFixed(2) + ' ' + mapY(point.value).toFixed(2);
    }).join(' ');
    if (others.length) chart.append(svgEl('path', { class: 'chart-line chart-other', d: pathOf(others) }));
    chart.append(svgEl('path', { class: 'chart-line', d: pathOf(points) }));

    if (yFloor < 0) chart.append(svgEl('line', { class: 'chart-axis', x1: pad.left, y1: mapY(0), x2: w - pad.right, y2: mapY(0) }));
    // 点很密时连成一片，只画线
    for (const point of points.length > MAX_DOTS ? [] : points) {
      chart.append(svgEl('circle', {
        class: 'chart-dot',
        cx: mapX(point.t).toFixed(2),
        cy: mapY(point.value).toFixed(2),
        r: 4,
      }));
    }
    clearNode(wrap);
    wrap.append(chart);
    renderedWidth = w;
  }

  function measuredChartWidth() {
    const style = getComputedStyle(wrap);
    const paddingX = (parseFloat(style.paddingLeft) || 0) + (parseFloat(style.paddingRight) || 0);
    const inner = wrap.clientWidth - paddingX;
    return inner > 0 ? inner : 0;
  }

  function updateChart(force) {
    const available = measuredChartWidth();
    const width = available > 0 ? available : 640;
    if (!force && Math.abs(width - renderedWidth) < 2) return;
    renderChart(width);
  }

  renderChart(640);
  if (typeof ResizeObserver === 'function') {
    const observer = new ResizeObserver(() => {
      if (!wrap.isConnected) {
        observer.disconnect();
        return;
      }
      updateChart(false);
    });
    observer.observe(wrap);
  }
  if (typeof requestAnimationFrame === 'function') {
    requestAnimationFrame(() => {
      if (wrap.isConnected) updateChart(false);
    });
  }
  return wrap;
}

/** 电压只在很窄的范围里变化，从 0 画起会成一条直线 */
function spread(values) {
  const known = values.filter(value => finiteNumber(value) !== null);
  return { yMin: Math.floor(Math.min(...known) / 5) * 5, yMaxOverride: Math.ceil((Math.max(...known) + 0.1) / 5) * 5 };
}

/* ---------- Energy page ---------- */

function parseFilterValues(fromValue, toValue) {
  const fromMs = fromValue ? parseShanghaiDateTime(fromValue) : null;
  const toMs = toValue ? parseShanghaiDateTime(toValue) : null;
  if (Number.isNaN(fromMs) || Number.isNaN(toMs)) return { error: '时间格式无效' };
  if (fromMs !== null && toMs !== null && toMs <= fromMs) return { error: '结束时间必须晚于开始时间' };
  return { fromMs, toMs };
}

function parseEnergyFilters() {
  return parseFilterValues(energyUi.fromValue, energyUi.toValue);
}

function hasEnergyFilter(fromMs, toMs) {
  return energyUi.kind !== 'all' || fromMs !== null || toMs !== null;
}

function energyFilterParams() {
  const parsed = parseEnergyFilters();
  if (parsed.error) return {};
  const params = {};
  if (energyUi.kind !== 'all') params.kind = energyUi.kind;
  if (parsed.fromMs !== null) params.from = parsed.fromMs;
  if (parsed.toMs !== null) params.to = parsed.toMs;
  return params;
}

function summaryStatCard({ label, value, subLines = [], tone = '' }) {
  const card = make('article', { class: 'stat-card' + (tone ? ' ' + tone : '') },
    make('div', { class: 'stat-label', text: label }),
    make('strong', { class: 'stat-value', text: value }));
  if (subLines.length) {
    const sub = make('div', { class: 'stat-sub' });
    for (const line of subLines) sub.append(make('span', { text: line }));
    card.append(sub);
  }
  return card;
}

function renderEnergySummary(container, summary) {
  clearNode(container);
  const s = summary || {};
  const count = value => (finiteNumber(value) === null ? '—' : formatCount(value));
  const kwh = value => (finiteNumber(value) === null ? '—' : formatKwh(value));
  const cost = value => (finiteNumber(value) === null ? '—' : formatCost(value));
  const duration = value => (finiteNumber(value) === null ? '—' : formatDurationMin(value));
  const avg = finiteNumber(s.avgCostPerKwh);
  // 旧版服务器推算的充电都没有花费
  const unpriced = s.chargeEstimatedUnpricedCount ?? s.chargeEstimatedCount ?? 0;
  container.append(
    summaryStatCard({
      label: '总补能次数',
      value: count(s.sessionCount),
      subLines: ['充电 ' + count(s.chargeCount) + ' 次 · 换电 ' + count(s.swapCount) + ' 次'],
    }),
    summaryStatCard({
      label: '充电次数',
      value: count(s.chargeCount),
      subLines: ['充电电量 ' + kwh(s.chargeEnergyKwh), ...(s.chargeEstimatedCount ? [count(s.chargeEstimatedCount) + ' 次为推算'] : []),
        ...(s.chargeLeftOutCount ? ['另有 ' + count(s.chargeLeftOutCount) + ' 次推算的没有算'] : [])],
      tone: 'charge',
    }),
    summaryStatCard({
      label: '换电次数',
      value: count(s.swapCount),
      subLines: ['换电电量 ' + kwh(s.swapEnergyKwh)],
      tone: 'swap',
    }),
    summaryStatCard({
      label: '总电量',
      value: kwh(s.energyKwh),
      subLines: ['充电 ' + kwh(s.chargeEnergyKwh), '换电 ' + kwh(s.swapEnergyKwh)],
    }),
    summaryStatCard({
      label: '总费用',
      value: cost(s.cost),
      subLines: [
        '均价 ' + (avg === null ? '—' : '¥' + avg.toFixed(2) + '/kWh'),
        '充电 ' + (unpriced && unpriced === s.chargeCount ? '没有花费记录' : cost(s.chargeCost) + (unpriced ? '，另有 ' + count(unpriced) + ' 次没有花费记录' : '')),
        '换电 ' + cost(s.swapCost),
      ],
    }),
    summaryStatCard({
      label: '总时长',
      value: duration(s.durationMin),
      subLines: ['充电 ' + (s.chargeEstimatedCount && s.chargeEstimatedCount === s.chargeCount ? '没有时长记录' : duration(s.chargeDurationMin)), '换电 ' + duration(s.swapDurationMin)],
    }),
  );
}

function placeholderEnergySummary(container) {
  const labels = ['总补能次数', '充电次数', '换电次数', '总电量', '总费用', '总时长'];
  clearNode(container);
  for (const label of labels) {
    container.append(summaryStatCard({ label, value: '—' }));
  }
}

async function renderEnergyPage(ctx, info, reset) {
  if (reset) {
    energyUi.kind = info.source === 'orders' ? 'swap' : 'all';
    energyUi.fromValue = '';
    energyUi.toValue = '';
    energyUi.fromMs = null;
    energyUi.toMs = null;
    energyUi.offset = 0;
    energyUi.selectedId = null;
  }
  if (!energyUi.fromValue && energyUi.fromMs !== null) energyUi.fromValue = formatShanghaiInput(energyUi.fromMs);
  if (!energyUi.toValue && energyUi.toMs !== null) energyUi.toValue = formatShanghaiInput(energyUi.toMs);

  const alertEl = alertBox();
  const noticeEl = noticeBox();
  const summaryEl = make('section', { class: 'summary-grid', 'aria-label': '能源汇总' });
  placeholderEnergySummary(summaryEl);

  const listStatus = make('p', { class: 'status-line', role: 'status', text: '正在加载补能记录…' });
  const listEl = make('div', { class: 'session-list' });
  const paginationEl = make('div', { class: 'pagination' });
  const detailEl = make('aside', { class: 'panel detail-panel', 'aria-label': '补能详情' },
    statusLine('正在加载详情…'));
  const monthlyBody = make('div', { class: 'monthly-body' });
  const monthlyNote = make('p', { class: 'panel-sub', text: '按 Asia/Shanghai 月统计' });

  const fromInput = make('input', {
    type: 'datetime-local', name: 'from', step: '60', value: energyUi.fromValue,
  });
  const toInput = make('input', {
    type: 'datetime-local', name: 'to', step: '60', value: energyUi.toValue,
  });
  const kindButtons = [];
  const kindGroup = make('div', { class: 'segmented', role: 'group', 'aria-label': '能源类型筛选' });
  for (const [value, label] of [['all', '全部'], ['charge', '充电'], ['swap', '换电']]) {
    const button = make('button', {
      type: 'button', 'aria-pressed': String(energyUi.kind === value),
      dataset: { kind: value }, text: label,
    });
    button.addEventListener('click', () => {
      if (energyUi.kind === value) return;
      energyUi.kind = value;
      energyUi.offset = 0;
      energyUi.selectedId = null;
      updateKindButtons();
      void loadFiltered({ keepSelection: false });
    });
    kindButtons.push(button);
    kindGroup.append(button);
  }
  function updateKindButtons() {
    for (const button of kindButtons) {
      button.setAttribute('aria-pressed', String(button.dataset.kind === energyUi.kind));
    }
  }
  const applyButton = make('button', { type: 'submit', class: 'btn primary', text: '应用筛选' });
  const clearButton = make('button', { type: 'button', class: 'btn', text: '清除筛选' });
  const filterForm = make('form', { class: 'filters', on: { submit: event => {
    event.preventDefault();
    const nextFromValue = fromInput.value;
    const nextToValue = toInput.value;
    const parsed = parseFilterValues(nextFromValue, nextToValue);
    if (parsed.error) {
      setPageAlert(alertEl, parsed.error);
      return;
    }
    setPageAlert(alertEl, '');
    showMessage(noticeEl, '');
    energyUi.fromValue = nextFromValue;
    energyUi.toValue = nextToValue;
    energyUi.fromMs = parsed.fromMs;
    energyUi.toMs = parsed.toMs;
    energyUi.offset = 0;
    energyUi.selectedId = null;
    void loadFiltered({ keepSelection: false });
  } } },
    make('div', { class: 'filter-row' },
      field('类型', kindGroup),
      field('开始时间', fromInput),
      field('结束时间', toInput),
      make('div', { class: 'filter-actions' }, applyButton, clearButton)));
  clearButton.addEventListener('click', () => {
    energyUi.kind = 'all';
    energyUi.fromValue = '';
    energyUi.toValue = '';
    energyUi.fromMs = null;
    energyUi.toMs = null;
    energyUi.offset = 0;
    energyUi.selectedId = null;
    fromInput.value = '';
    toInput.value = '';
    updateKindButtons();
    setPageAlert(alertEl, '');
    showMessage(noticeEl, '');
    void loadAll({ keepSelection: false });
  });

  /** 导出筛选后的全部，不只是这一页 */
  const exportBtn = make('button', { type: 'button', class: 'btn', text: '导出 CSV', on: { click: async () => {
    exportBtn.disabled = true;
    try {
      const all = [];
      for (let total = 1; all.length < total;) {
        const data = await api(queryPath('/api/energy-sessions', { ...energyFilterParams(), limit: 500, offset: all.length }));
        if (!ctx.alive()) return;
        if (!data.sessions.length) break;
        all.push(...data.sessions);
        total = data.total;
      }
      if (all.length) downloadSessions(all);
      showMessage(noticeEl, all.length ? '已导出 ' + all.length + ' 条补能记录' : '没有符合条件的补能记录');
    } catch (error) {
      setPageAlert(alertEl, error);
    } finally {
      exportBtn.disabled = false;
    }
  } } });

  const page = make('div', { class: 'page' },
    pageHeader('能源', '均价只计电量和费用都已知的充电和换电，免费换电按 0 元计。', { onRefresh: requestRefresh, actions: [exportBtn] }),
    alertEl,
    noticeEl,
    summaryEl,
    make('section', { class: 'panel', 'aria-labelledby': 'energy-sessions-heading' },
      make('div', { class: 'panel-head' },
        make('div', {},
          make('h2', { id: 'energy-sessions-heading', text: '补能记录' }),
          make('p', { class: 'panel-sub', text: '用权益或优惠抵扣的换电显示原价，总费用只算实付。' }))),
      filterForm,
      make('div', { class: 'energy-layout' },
        make('div', { class: 'energy-list-column' },
          listStatus,
          listEl,
          paginationEl),
        detailEl)),
    make('section', { class: 'panel', 'aria-labelledby': 'energy-monthly-heading' },
      make('div', { class: 'panel-head' },
        make('div', {},
          make('h2', { id: 'energy-monthly-heading', text: '月度明细' }), monthlyNote)),
      monthlyBody));
  ctx.container.append(page);

  let unfilteredSummary = null;
  let detailSeq = 0;
  let detailReady;
  keepScroll(listEl, energyUi);
  let loadingSeq = 0;

  function setFilterBusy(busy) {
    for (const button of kindButtons) button.disabled = busy;
    applyButton.disabled = busy;
    clearButton.disabled = busy;
    fromInput.disabled = busy;
    toInput.disabled = busy;
  }

  function selectedSessionId(sessions, keepSelection) {
    if (keepSelection && energyUi.selectedId && sessions.some(session => session.id === energyUi.selectedId)) {
      return energyUi.selectedId;
    }
    return sessions.length ? sessions[0].id : null;
  }

  function renderPagination(total, limit, offset) {
    clearNode(paginationEl);
    if (!total) return;
    const start = Math.min(total, offset + 1);
    const end = Math.min(total, offset + limit);
    const prev = make('button', { type: 'button', class: 'btn', text: '上一页', disabled: offset <= 0 });
    const next = make('button', {
      type: 'button', class: 'btn', text: '下一页',
      disabled: offset + limit >= total,
    });
    prev.addEventListener('click', () => {
      if (energyUi.offset <= 0) return;
      energyUi.offset = Math.max(0, energyUi.offset - energyUi.limit);
      energyUi.selectedId = null;
      void loadFiltered({ keepSelection: false });
    });
    next.addEventListener('click', () => {
      if (energyUi.offset + energyUi.limit >= total) return;
      energyUi.offset += energyUi.limit;
      energyUi.selectedId = null;
      void loadFiltered({ keepSelection: false });
    });
    paginationEl.append(
      make('span', { class: 'pagination-info', text: '第 ' + start + '–' + end + ' 条，共 ' + total + ' 条' }),
      make('div', { class: 'pagination-actions' }, prev, next),
    );
  }

  function renderSessionRow(session) {
    const selected = session.id === energyUi.selectedId;
    const estimated = session.source === 'trips';
    const title = session.stationName || session.geofenceName || (estimated && session.address)
      || (session.kind === 'swap' ? '换电记录' : '充电记录');
    const timeLine = formatDateTime(session.startAt) + ' – '
      + (session.endAt !== null && session.endAt !== undefined ? formatDateTime(session.endAt) : '—')
      + (session.durationMin !== null && session.durationMin !== undefined
        ? ' · ' + formatDurationMin(session.durationMin) : '');
    const hasEnergy = finiteNumber(session.energyKwh) !== null;
    const energy = session.kind === 'swap' && !hasEnergy ? '电量未知' : formatKwh(session.energyKwh);
    const summaryLine = formatSocPair(session.startSoc, session.endSoc) + ' · ' + energy;
    const energyLabel = session.energySource === 'soc_delta' ? '估算' : energySourceLabel(session);
    const full = swapPrice(session, session.cost);
    const side = make('span', { class: 'record-side' },
      make('strong', { class: 'record-cost', text: formatCost(full ? full.price : session.cost) }),
      full && make('span', { class: 'record-meta', text: full.kind + '抵扣，实付 ' + formatCost(session.cost) }));
    const button = make('button', {
      type: 'button', class: 'record-row session-row', 'aria-pressed': String(selected),
      dataset: { id: session.id },
    },
      make('span', { class: 'record-leading' }, kindBadge(session.kind)),
      make('span', { class: 'record-main' },
        make('strong', { class: 'record-title', text: title }),
        make('span', { class: 'record-meta', text: timeLine }),
        make('span', { class: 'record-meta', text: summaryLine }),
        make('span', { class: 'record-tags' },
          estimated ? [badge('推算', 'neutral'), finiteNumber(session.cost) === null ? null : costSourceBadge(session.costSource)] : [costSourceBadge(session.costSource),
            confidenceBadge(session.confidence),
            hasEnergy && energyLabel ? badge(energyLabel) : null])),
      side);
    button.addEventListener('click', () => {
      energyUi.selectedId = session.id;
      for (const row of listEl.querySelectorAll('.session-row')) {
        row.setAttribute('aria-pressed', String(row.dataset.id === session.id));
      }
      revealDetail(detailEl, loadDetail(session.id));
    });
    return button;
  }

  function renderSessionList(sessions, total, limit, offset, keepSelection) {
    clearNode(listEl);
    renderPagination(total, limit, offset);
    if (!sessions.length) {
      const active = hasEnergyFilter(energyUi.fromMs, energyUi.toMs);
      listEl.append(emptyCard(
        active ? '当前筛选条件下没有补能记录' : '还没有补能记录',
        active ? '试试清除筛选或调整时间范围。' : '车辆充电或换电后，记录会显示在这里。',
      ));
      energyUi.selectedId = null;
      clearNode(detailEl);
      detailEl.append(emptyCard('暂无详情', '选择一条补能记录查看详情。'));
      return;
    }
    for (const session of sessions) listEl.append(renderSessionRow(session));
    listEl.scrollTop = energyUi.scrolled;
    const id = selectedSessionId(sessions, keepSelection);
    energyUi.selectedId = id;
    for (const row of listEl.querySelectorAll('.session-row')) {
      row.setAttribute('aria-pressed', String(row.dataset.id === id));
    }
    if (id) detailReady = loadDetail(id);
  }

  function renderMonthly(summary) {
    const rows = Array.isArray(summary?.monthly) ? summary.monthly : [];
    clearNode(monthlyBody);
    if (!rows.length) {
      monthlyBody.append(emptyCard('暂无月度数据', hasEnergyFilter(energyUi.fromMs, energyUi.toMs)
        ? '当前筛选条件下没有可汇总的月份。' : '产生补能记录后，这里会按月汇总。'));
      return;
    }
    monthlyBody.append(responsiveTable(
      [
        { label: '月份' }, { label: '总次数', align: 'right' }, { label: '充电', align: 'right' },
        { label: '换电', align: 'right' }, { label: '电量', align: 'right' }, { label: '费用', align: 'right' },
      ],
      rows.map(row => ([
        { index: 0, content: row.month },
        { index: 1, content: formatCount(row.sessionCount) },
        { index: 2, content: formatCount(row.chargeCount), className: 'num charge-text' },
        { index: 3, content: formatCount(row.swapCount), className: 'num swap-text' },
        { index: 4, content: formatKwh(row.energyKwh) },
        { index: 5, content: formatCost(row.cost) },
      ])),
    ));
  }

  function renderCostForm(session) {
    const formAlert = make('div', { class: 'alert', role: 'alert', hidden: true });
    const formStatus = make('p', { class: 'form-status', role: 'status' });
    const costInput = make('input', {
      type: 'number', name: 'cost', min: '0', max: '1000000000', step: '0.01',
      inputmode: 'decimal', required: true,
      value: finiteNumber(session.manualCost) !== null ? String(session.manualCost) : '',
      placeholder: finiteNumber(session.manualCost) === null && finiteNumber(session.cost) !== null
        ? '自动计算 ' + formatCost(session.cost) : '输入手动费用',
    });
    const notesInput = make('textarea', {
      name: 'notes', maxlength: '500', rows: '2', placeholder: '可选备注，最多 500 字',
    });
    notesInput.value = session.notes || '';
    const saveBtn = make('button', { type: 'submit', class: 'btn primary', text: '保存费用' });
    const autoBtn = make('button', { type: 'button', class: 'btn', text: '恢复自动' });
    let busy = false;

    function setBusy(next) {
      busy = next;
      saveBtn.disabled = next;
      autoBtn.disabled = next;
      costInput.disabled = next;
      notesInput.disabled = next;
      saveBtn.textContent = next ? '保存中…' : '保存费用';
    }

    function readNotes() {
      const raw = notesInput.value;
      if (raw.length > 500) return { error: '备注过长' };
      const trimmed = raw.trim();
      return { value: trimmed ? trimmed : null };
    }

    async function submitCost(cost, { successMessage }) {
      if (busy) return;
      const notes = readNotes();
      if (notes.error) {
        showMessage(formAlert, notes.error);
        formStatus.textContent = '';
        return;
      }
      showMessage(formAlert, '');
      formStatus.textContent = '';
      setBusy(true);
      try {
        await api('/api/energy-sessions/' + encodeURIComponent(session.id) + '/cost', {
          method: 'PUT',
          body: JSON.stringify({ cost, notes: notes.value }),
        });
        if (!ctx.alive()) return;
        notifyParent('refresh-state');
        const reloaded = await loadAll({ keepSelection: true });
        if (!ctx.alive()) return;
        if (!reloaded.ok) {
          showMessage(noticeEl, successMessage + '，但列表刷新失败，请点击列表中的“重试”。');
          return;
        }
        showMessage(noticeEl, successMessage);
      } catch (error) {
        if (!ctx.alive()) return;
        showMessage(formAlert, error instanceof Error ? error.message : '保存费用失败');
        formStatus.textContent = '';
      } finally {
        if (ctx.alive()) setBusy(false);
      }
    }

    saveBtn.addEventListener('click', event => {
      event.preventDefault();
      const raw = costInput.value.trim();
      if (raw === '') {
        showMessage(formAlert, '请输入费用，或点击“恢复自动”清除手动费用');
        formStatus.textContent = '';
        return;
      }
      const value = Number(raw);
      if (!Number.isFinite(value) || value < 0 || value > 1e9) {
        showMessage(formAlert, '费用必须是非负数字');
        formStatus.textContent = '';
        return;
      }
      void submitCost(value, { successMessage: '费用已保存' });
    });
    autoBtn.addEventListener('click', () => {
      void submitCost(null, { successMessage: '已恢复自动计费' });
    });

    const form = make('form', { class: 'cost-form needs-operate', on: { submit: event => {
      event.preventDefault();
      saveBtn.click();
    } } },
      make('h4', { text: '编辑费用' }),
      make('div', { class: 'field-row' },
        field('手动费用（CNY）', costInput, '留空不能保存；点击“恢复自动”可清除手动费用。'),
        field('备注', notesInput, '最多 500 字。')),
      formAlert,
      formStatus,
      make('div', { class: 'form-actions' }, saveBtn, autoBtn));
    return form;
  }

  function renderEstimatedDetail(session) {
    detailEl.append(
      make('div', { class: 'detail-head' }, make('div', {},
        make('h3', { text: '充电记录' }),
        make('div', { class: 'detail-tags' }, kindBadge('charge'), badge('推算', 'neutral')))),
      make('p', { class: 'status-line', text: '本应用当时没有记录到这次充电。它是按前后两段行程的电量推算的：中间没开车的几次充电算作一次，准确时间不知道。地点是前一段行程的终点，花费按那里的围栏电价估算，可以在下面改成实际金额。' }),
      makeKv([
        ['上一段行程结束', formatDateTime(session.startAt)],
        ['下一段行程开始', formatDateTime(session.endAt)],
        ['电量变化', formatSocPair(session.startSoc, session.endSoc)],
        ['充入', formatKwh(session.energyKwh)],
        ['地点', session.geofenceName || session.address || '—'],
        ['地理围栏', session.geofenceName || '未匹配'],
        ['费用', make('span', {}, formatCost(session.cost), ' ', costSourceBadge(session.costSource))],
        ['数据来源', SESSION_SOURCE_LABEL.trips],
      ]),
      renderCostForm(session));
  }

  function renderDetail(session, samples) {
    clearNode(detailEl);
    delete detailEl.dataset.error;
    if (session.source === 'trips') {
      renderEstimatedDetail(session);
      return;
    }
    const title = session.stationName || session.geofenceName
      || (session.kind === 'swap' ? '换电记录' : '充电记录');
    const tags = make('div', { class: 'detail-tags' },
      kindBadge(session.kind),
      confidenceBadge(session.confidence),
      session.energySource === 'soc_delta' && finiteNumber(session.energyKwh) !== null
        ? badge('估算电量', 'neutral') : null,
      session.kind === 'swap'
        ? badge(session.orderNo ? '换电订单' : '位置估算', session.orderNo ? 'order' : 'warn') : null);

    const kvEntries = [
      ['开始时间', formatDateTime(session.startAt)],
      ['结束时间', formatDateTime(session.endAt)],
      ['时长', formatDurationMin(session.durationMin)],
      ['SOC 变化', formatSocPair(session.startSoc, session.endSoc)],
      ['续航变化', formatRangePair(session.startRangeKm, session.endRangeKm)],
      ['里程变化', formatMileagePair(session.startMileage, session.endMileage)],
      ['电量', finiteNumber(session.energyKwh) === null ? '未知' : formatKwh(session.energyKwh)],
      ['最大功率', formatPowerW(session.maxPowerW)],
      ['数据来源', SESSION_SOURCE_LABEL[session.source] || session.source || '—'],
      ['电量依据', energySourceLabel(session) || null],
      ['站点', session.stationName || '—'],
      ['地址', session.address || '—'],
      ['坐标（WGS-84）', formatCoord(session.lat, session.lng)],
      ['地理围栏', session.geofenceName || (session.geofenceId ? '已匹配围栏' : '未匹配')],
    ];
    if (session.kind === 'swap' || session.orderNo) {
      kvEntries.splice(8, 0, ['换电订单号', session.orderNo || '尚未匹配订单']);
    }

    const order = swapPrice(session, session.orderCost);
    const costGrid = make('div', { class: 'cost-grid' },
      make('div', { class: 'cost-cell' },
        make('span', { class: 'cost-label', text: '订单费用' }),
        make('strong', { text: formatCost(order ? order.price : session.orderCost) }),
        order && make('span', { class: 'cost-label', text: order.name + '抵扣 ' + formatCost(order.saved) }),
        order && make('span', { class: 'cost-label', text: '实付 ' + formatCost(session.orderCost) })),
      make('div', { class: 'cost-cell' },
        make('span', { class: 'cost-label', text: '围栏费用' }),
        make('strong', { text: formatCost(session.geofenceCost) })),
      make('div', { class: 'cost-cell' },
        make('span', { class: 'cost-label', text: '手动费用' }),
        make('strong', { text: formatCost(session.manualCost) })),
      make('div', { class: 'cost-cell effective' },
        make('span', { class: 'cost-label', text: '生效费用' }),
        make('strong', { text: formatCost(session.cost) }),
        costSourceBadge(session.costSource)));

    const curves = make('div', { class: 'curves' });
    const curve = (title, unit, className, valueOf, options = {}) => {
      const known = samples.filter(sample => finiteNumber(valueOf(sample)) !== null);
      if (known.length < 2) return;
      curves.append(make('h4', { text: title }), buildLineChart({
        samples: known, valueOf, className, ariaLabel: title + '，单位 ' + unit,
        domainStart: session.startAt, domainEnd: session.endAt ?? energyUiEnd(samples), ...options,
      }));
    };
    curve('功率曲线（kW）', '千瓦', 'chart-power', sample => finiteNumber(sample.powerW) === null ? null : sample.powerW / 1000);
    curve('电量曲线（%）', '百分比', 'chart-soc', sample => sample.soc, { yMaxOverride: 100 });
    curve('电压曲线（V）', '伏', 'chart-soc', sample => sample.voltage, spread(samples.map(sample => sample.voltage)));
    curve('电流曲线（A）', '安', 'chart-power', sample => sample.current);
    curves.append(curves.childNodes.length
      ? make('p', { class: 'chart-note', text: '每 5 分钟采样一次。电压和电流是电池一侧的读数，从 2026 年 12 月 27 日更新后的充电开始记录。' })
      : make('p', { class: 'status-line', text: '采样点不足，无法绘制曲线。' }));
    if (session.kind === 'charge' && samples.length >= 2) curves.append(compareCharges(session, samples));

    const samplesSection = make('div', { class: 'samples-section' },
      make('h4', { text: '采样明细' }));
    if (samples.length) {
      samplesSection.append(responsiveTable(
        [{ label: '采样时间' }, { label: '功率', align: 'right' }, { label: 'SOC', align: 'right' }, { label: '续航', align: 'right' }],
        samples.map(sample => ([
          { index: 0, content: formatDateTime(sample.sampledAt) },
          { index: 1, content: formatPowerW(sample.powerW) },
          { index: 2, content: formatPercent(sample.soc) },
          { index: 3, content: finiteNumber(sample.rangeKm) === null ? '—' : formatNumber(sample.rangeKm, 1) + ' km' },
        ])),
      ));
    } else {
      samplesSection.append(make('p', { class: 'status-line', text: '无采样明细' }));
    }

    detailEl.append(
      make('div', { class: 'detail-head' },
        make('div', {},
          make('h3', { text: title }),
          tags),
        session.kind === 'charge' ? make('div', { class: 'detail-actions' },
          make('button', { type: 'button', class: 'btn', text: '分享图片', on: { click: () => openShareDialog(ctx, {
            fileName: 'nio-mate-charge-' + fileStamp(session.startAt),
            options: [
              ['curve', '功率曲线', true],
              ...(session.stationName || session.geofenceName ? [['places', '地点名称', false]] : []),
              ...(finiteNumber(session.cost) === null ? [] : [['cost', '花费', false]]),
            ],
            content: chosen => chargePoster(session, samples, chosen),
          }) } })) : null),
      make('h4', { text: '记录信息' }),
      makeKv(kvEntries),
      make('h4', { text: '费用' }),
      make('p', { class: 'panel-sub', text: '生效规则：手动费用 > 订单费用 > 围栏费用 > 未计算。0 表示已知免费。' }),
      costGrid,
      renderCostForm(session),
      curves,
      samplesSection,
    );
  }

  /** 与另一次充电比较：横轴是电量，时长不同的两次也能对上 */
  function compareCharges(session, samples) {
    const select = make('select', { 'aria-label': '对比的充电' }, make('option', { value: '', text: '选择一次充电' }));
    const result = make('div', {});
    const box = make('details', { class: 'charge-compare' }, make('summary', { text: '与另一次充电对比' }),
      make('div', { class: 'form-grid' }, field('对比的充电', select)), result);
    box.addEventListener('toggle', async () => {
      if (!box.open || select.options.length > 1) return;
      try {
        const data = await api('/api/energy-sessions?kind=charge&limit=100&offset=0');
        const others = data.sessions.filter(other => other.id !== session.id && finiteNumber(other.maxPowerW) !== null);
        for (const other of others) {
          select.append(make('option', { value: other.id, text: formatDateTime(other.startAt) + ' · '
            + [other.stationName || other.geofenceName, formatSocPair(other.startSoc, other.endSoc)].filter(Boolean).join(' · ') }));
        }
        if (!others.length) result.replaceChildren(statusLine('还没有其他充电记录。'));
      } catch (error) {
        result.replaceChildren(statusLine(errorMessage(error)));
      }
    });
    select.addEventListener('change', async () => {
      if (!select.value) { result.replaceChildren(); return; }
      result.replaceChildren(statusLine('正在读取…'));
      try {
        const other = await api('/api/energy-sessions/' + encodeURIComponent(select.value));
        const chart = buildLineChart({
          samples, compare: other.samples, className: 'chart-power', ariaLabel: '两次充电在相同电量下的功率，单位千瓦',
          xOf: sample => sample.soc, xFormat: soc => Math.round(soc) + '%',
          valueOf: sample => finiteNumber(sample.powerW) === null ? null : sample.powerW / 1000,
        });
        const average = item => finiteNumber(item.energyKwh) !== null && item.durationMin > 0
          ? formatNumber(item.energyKwh / item.durationMin * 60, 1) + ' kW' : '—';
        const row = (label, read) => [{ index: 0, content: label }, { index: 1, content: read(session) }, { index: 2, content: read(other.session) }];
        result.replaceChildren(...[
          chart && make('h4', { text: '相同电量下的功率（kW）' }), chart,
          chart && make('p', { class: 'chart-note', text: '实线是这次，虚线是对比的那次。' }),
          responsiveTable([{ label: '' }, { label: '这次' }, { label: '对比' }], [
            row('电量', item => formatSocPair(item.startSoc, item.endSoc)),
            row('时长', item => formatDurationMin(item.durationMin)),
            row('充入（估算）', item => formatKwh(item.energyKwh)),
            row('平均功率', average),
            row('最大功率', item => formatPowerW(item.maxPowerW)),
            row('费用', item => formatCost(item.cost)),
          ]),
        ].filter(Boolean));
      } catch (error) {
        result.replaceChildren(statusLine(errorMessage(error)));
      }
    });
    return box;
  }

  function energyUiEnd(samples) {
    const times = samples.map(sample => finiteNumber(sample.sampledAt)).filter(value => value !== null);
    return times.length ? Math.max(...times) : null;
  }

  function renderDetailError(error, fallbackId) {
    clearNode(detailEl);
    detailEl.dataset.error = '1';
    detailEl.append(
      make('h3', { text: '无法读取详情' }),
      make('div', { class: 'alert', role: 'alert', text: error instanceof Error ? error.message : '加载详情失败' }),
      make('div', { class: 'form-actions' },
        make('button', {
          type: 'button', class: 'btn', text: '重试',
          on: { click: () => void loadDetail(fallbackId) },
        })));
  }

  async function loadDetail(id) {
    const request = ++detailSeq;
    clearNode(detailEl);
    delete detailEl.dataset.error;
    detailEl.append(make('h3', { text: '补能详情' }), statusLine('正在加载详情…'));
    try {
      const data = await api('/api/energy-sessions/' + encodeURIComponent(id));
      if (!ctx.alive() || request !== detailSeq || energyUi.selectedId !== id) return;
      renderDetail(data.session, Array.isArray(data.samples) ? data.samples : []);
    } catch (error) {
      if (!ctx.alive() || request !== detailSeq) return;
      renderDetailError(error, id);
    }
  }

  function renderEnergyLoadError(error, retry) {
    setPageAlert(alertEl, error);
    listStatus.textContent = '加载失败';
    clearNode(listEl);
    clearNode(paginationEl);
    listEl.append(retryCard('无法加载补能记录', errorMessage(error), retry));
    clearNode(detailEl);
    delete detailEl.dataset.error;
    detailEl.append(retryCard('无法加载详情', '补能记录加载失败，请重试。', retry));
    clearNode(monthlyBody);
    monthlyBody.append(emptyCard('无法加载月度数据', '补能记录加载失败，请重试。'));
  }

  async function loadFiltered({ keepSelection }) {
    const request = ++loadingSeq;
    if (!keepSelection) energyUi.scrolled = 0;
    const parsed = parseEnergyFilters();
    if (parsed.error) {
      setPageAlert(alertEl, parsed.error);
      setFilterBusy(false);
      return { ok: false, error: new Error(parsed.error) };
    }
    energyUi.fromMs = parsed.fromMs;
    energyUi.toMs = parsed.toMs;
    setFilterBusy(true);
    listStatus.textContent = '正在加载补能记录…';
    listStatus.hidden = false;
    clearNode(listEl);
    clearNode(paginationEl);
    clearNode(detailEl);
    delete detailEl.dataset.error;
    detailEl.append(statusLine('正在加载详情…'));
    clearNode(monthlyBody);
    setPageAlert(alertEl, '');
    try {
      const params = energyFilterParams();
      const filtered = hasEnergyFilter(parsed.fromMs, parsed.toMs);
      const listQuery = queryPath('/api/energy-sessions', {
        ...params, limit: energyUi.limit, offset: energyUi.offset,
      });
      const summaryPromise = filtered
        ? api(queryPath('/api/energy-summary', params))
        : Promise.resolve(unfilteredSummary ? { summary: unfilteredSummary } : api('/api/energy-summary'));
      const [listData, summaryData] = await Promise.all([
        api(listQuery),
        summaryPromise,
      ]);
      if (!ctx.alive() || request !== loadingSeq) return { ok: true };
      if (filtered) {
        renderMonthly(summaryData.summary);
        monthlyNote.textContent = '当前筛选 · 按 Asia/Shanghai 月统计';
      } else {
        const summary = summaryData.summary;
        renderMonthly(summary);
        monthlyNote.textContent = '全部记录 · 按 Asia/Shanghai 月统计';
      }
      const sessions = Array.isArray(listData.sessions) ? listData.sessions : [];
      const total = finiteNumber(listData.total) ?? sessions.length;
      const limit = finiteNumber(listData.limit) ?? energyUi.limit;
      const offset = finiteNumber(listData.offset) ?? energyUi.offset;
      if (!sessions.length && total > 0 && offset >= total) {
        energyUi.offset = Math.max(0, Math.floor((total - 1) / energyUi.limit) * energyUi.limit);
        setFilterBusy(false);
        return loadFiltered({ keepSelection });
      }
      listStatus.textContent = total ? '共 ' + total + ' 条记录' : '暂无记录';
      renderSessionList(sessions, total, limit, offset, keepSelection);
      return { ok: true };
    } catch (error) {
      if (!ctx.alive() || request !== loadingSeq) return { ok: false, error };
      renderEnergyLoadError(error, () => { void loadFiltered({ keepSelection }); });
      return { ok: false, error };
    } finally {
      if (ctx.alive() && request === loadingSeq) setFilterBusy(false);
    }
  }

  async function loadAll({ keepSelection }) {
    const request = ++loadingSeq;
    setFilterBusy(true);
    showMessage(noticeEl, '');
    setPageAlert(alertEl, '');
    listStatus.textContent = '正在加载补能记录…';
    listStatus.hidden = false;
    clearNode(listEl);
    clearNode(paginationEl);
    clearNode(detailEl);
    delete detailEl.dataset.error;
    detailEl.append(statusLine('正在加载详情…'));
    clearNode(monthlyBody);
    try {
      const summaryData = await api('/api/energy-summary');
      if (!ctx.alive() || request !== loadingSeq) return { ok: true };
      unfilteredSummary = summaryData.summary;
      renderEnergySummary(summaryEl, unfilteredSummary);
    } catch (error) {
      if (!ctx.alive() || request !== loadingSeq) return { ok: false, error };
      unfilteredSummary = null;
      placeholderEnergySummary(summaryEl);
      renderEnergyLoadError(error, () => { void loadAll({ keepSelection: false }); });
      setFilterBusy(false);
      return { ok: false, error };
    }
    setFilterBusy(false);
    return loadFiltered({ keepSelection });
  }

  await loadAll({ keepSelection: !reset });
  await detailReady;
}

/* ---------- Drives page ---------- */

const DRIVES_SHOWN = 200;
const DEFAULT_CATEGORIES = ['工作', '个人'];
const INSIGHT_TONE = { good: 'ongoing', warn: 'warn', neutral: 'neutral' };

/** 规则编辑：起点围栏、方向、终点围栏、分类 */
function driveRulesPanel(ctx, onSaved) {
  const rows = make('div', { class: 'tariff-periods' });
  const message = make('p', { class: 'form-status', role: 'status' });
  let fences = [];
  const placeSelect = (label, value) => make('select', { 'aria-label': label, value: value || '' },
    make('option', { value: '', text: '任意地点' }),
    fences.map(fence => make('option', { value: fence.id, text: fence.name })),
    value && !fences.some(fence => fence.id === value) ? make('option', { value, text: '已删除的围栏' }) : null);
  const addRow = (rule = {}) => {
    const row = make('div', { class: 'tariff-period' },
      placeSelect('起点', rule.from),
      make('select', { 'aria-label': '方向', value: rule.bothWays ? 'both' : 'one' },
        make('option', { value: 'one', text: '→ 单向' }), make('option', { value: 'both', text: '↔ 双向' })),
      placeSelect('终点', rule.to),
      make('input', { type: 'text', maxlength: '20', list: 'drive-categories', 'aria-label': '分类', placeholder: '分类', value: rule.category || '' }),
      make('button', { type: 'button', class: 'btn ghost', text: '删除', 'aria-label': '删除规则', on: { click: () => row.remove() } }));
    rows.append(row);
  };
  const save = make('button', { type: 'button', class: 'btn primary', text: '保存规则', on: { click: async () => {
    save.disabled = true;
    message.textContent = '正在保存…';
    const rules = [...rows.children].map(row => {
      const [from, way, to] = [...row.querySelectorAll('select')].map(select => select.value);
      return { from: from || null, to: to || null, bothWays: way === 'both', category: row.querySelector('input').value };
    });
    try {
      await api('/api/drive-rules', { method: 'PUT', body: JSON.stringify({ rules }) });
      message.textContent = '规则已保存';
      await onSaved();
    } catch (error) {
      message.textContent = errorMessage(error);
    } finally {
      save.disabled = false;
    }
  } } });
  const panel = make('details', { class: 'drive-rules needs-operate' },
    make('summary', { text: '自动分类规则' }),
    make('p', { class: 'panel-sub', text: '按起点和终点所在的地理围栏分类，对历史行程同样有效。排在前面的规则优先；手动设置的分类不会被规则改动。' }),
    rows, message,
    make('div', { class: 'form-actions' },
      make('button', { type: 'button', class: 'btn', text: '添加规则', on: { click: () => addRow() } }), save));
  panel.addEventListener('toggle', async () => {
    if (!panel.open || rows.childNodes.length) return;
    try {
      const [fenceData, ruleData] = await Promise.all([api('/api/geofences'), api('/api/drive-rules')]);
      if (!ctx.alive()) return;
      fences = fenceData.geofences;
      for (const rule of ruleData.rules) addRow(rule);
      message.textContent = fences.length ? '' : '还没有地理围栏。先在「地理围栏」里添加常去的地点。';
    } catch (error) {
      message.textContent = errorMessage(error);
    }
  });
  return panel;
}

/** 围栏名称优先，其次是查询到的地名；side 为 start 或 end */
const placeOf = (drive, side) => drive[side + 'Place'] || drive[side + 'Address'] || '';

function saveFile(name, file) {
  if (desktop) {
    notifyParent({ save: name, file });
    return;
  }
  if (saveInApp(name, file)) return;
  const url = URL.createObjectURL(file);
  make('a', { href: url, download: name }).click();
  setTimeout(() => URL.revokeObjectURL(url), 10000);
}

/** 分享图片的预览和保存。`content` 按勾选的选项给出图片内容，`options` 为 [名称, 说明, 默认是否勾选] */
function openShareDialog(ctx, { fileName, options, content }) {
  const chosen = Object.fromEntries(options.map(([key, , checked]) => [key, checked]));
  let theme = 'light';
  let image = null;
  let turn = 0;
  const preview = make('img', { alt: '分享图片预览' });
  const alertEl = make('div', { class: 'alert', role: 'alert', hidden: true });
  const saveBtn = make('button', { type: 'button', class: 'btn primary', text: '保存图片', disabled: true, on: { click: () => saveFile(fileName + '.png', image) } });
  const draw = async () => {
    const mine = ++turn;
    try {
      const next = await drawPoster(content(chosen), theme);
      if (mine !== turn || !dialog.isConnected) return;
      URL.revokeObjectURL(preview.src);
      image = next;
      preview.src = URL.createObjectURL(next);
      saveBtn.disabled = false;
      showMessage(alertEl, '');
    } catch (error) {
      showMessage(alertEl, errorMessage(error, '无法生成图片'));
    }
  };
  const themeSelect = make('select', { on: { change: event => { theme = event.target.value; void draw(); } } },
    make('option', { value: 'light', text: '纸感' }), make('option', { value: 'dark', text: '深空灰' }));
  const closeBtn = make('button', { type: 'button', class: 'btn ghost', text: '关闭', 'aria-label': '关闭对话框', on: { click: () => dialog.close() } });
  const dialog = make('dialog', { class: 'modal share-dialog', 'aria-label': '分享图片' },
    make('div', { class: 'modal-body' },
      make('div', { class: 'modal-head' }, make('h2', { text: '分享图片' }), closeBtn),
      make('div', { class: 'share-layout' },
        make('div', { class: 'share-options' },
          field('样式', themeSelect),
          options.map(([key, label, checked, hint]) => checkboxField(label, make('input', { type: 'checkbox', checked,
            on: { change: event => { chosen[key] = event.target.checked; void draw(); } } }), hint)),
          make('p', { class: 'field-hint', text: '图片不包含车牌、账号和坐标。' }),
          alertEl, saveBtn),
        make('div', { class: 'share-preview' }, preview))));
  dialog.addEventListener('close', () => { turn += 1; URL.revokeObjectURL(preview.src); dialog.remove(); });
  ctx.container.append(dialog);
  dialog.showModal();
  void draw();
}

function downloadDrives(drives) {
  const rows = [['开始时间', '结束时间', '起点', '终点', '里程（km）', '时长（分钟）', '能耗（kWh，估算）', '起始电量（%）', '结束电量（%）', '分类', '备注', '来源']];
  for (const drive of drives) {
    rows.push([formatDateTime(drive.startAt), formatDateTime(drive.endAt), placeOf(drive, 'start'), placeOf(drive, 'end'), drive.distanceKm,
      drive.durationMin, drive.energyKwh, drive.startSoc, drive.endSoc, drive.category, drive.note, drive.fromNio ? '蔚来' : '本应用']);
  }
  saveFile('nio-mate-drives-' + formatShanghaiInput(Date.now()).slice(0, 10) + '.csv', new Blob([toCsv(rows)], { type: 'text/csv;charset=utf-8' }));
}

function downloadSessions(sessions) {
  saveFile('nio-mate-energy-' + formatShanghaiInput(Date.now()).slice(0, 10) + '.csv', new Blob([toCsv(sessionRows(sessions, formatDateTime))], { type: 'text/csv;charset=utf-8' }));
}

/** 文件名里的时间，例如 20261227-1145 */
const fileStamp = ts => formatShanghaiInput(ts).slice(0, 16).replace(/[-:]/g, '').replace(/\D/, '-');

/** 蔚来的轨迹约 10 秒一个点，还带车速；没有时用自己的采样 */
const wayOf = data => data.track?.length >= 2 ? data.track : data.positions;

const validPositionsOf = positions => (Array.isArray(positions) ? positions : []).filter(position =>
  finiteNumber(position.sampledAt) !== null && finiteNumber(position.lat) !== null && finiteNumber(position.lng) !== null);

/** 返回写进文件的行程数 */
function saveGpx(trips) {
  const gpx = toGpx(trips.map(({ drive, positions }) => ({
    drive, positions: validPositionsOf(positions),
    name: [formatDateTime(drive.startAt), [placeOf(drive, 'start'), placeOf(drive, 'end')].filter(Boolean).join(' → ')].filter(Boolean).join(' '),
  })));
  if (!gpx) return 0;
  const name = trips.length === 1 ? 'nio-mate-drive-' + fileStamp(trips[0].drive.startAt) : 'nio-mate-drives-' + fileStamp(Date.now()).slice(0, 8);
  saveFile(name + '.gpx', new Blob([gpx.text], { type: 'application/gpx+xml' }));
  return gpx.count;
}

async function renderDrivesPage(ctx, reset) {
  if (reset) Object.assign(drivesUi, { selectedId: null, chosen: null, open: false, more: false, ...noDriveFilters() });
  const alertEl = alertBox();
  const noticeEl = noticeBox();
  const listStatus = make('p', { class: 'status-line', role: 'status', text: '正在加载行程…' });
  const listEl = make('div', { class: 'record-list trip-list' });

  let drives = [];
  // 本应用没有记录到、来自蔚来的行程：按规则分类，不能手动分类和合并；路线还没有读到时没有地点
  let earlier = [];
  // 两种放在一起，新的在前
  let all = [];

  /* ---------- 筛选 ---------- */

  const categoryList = make('datalist', { id: 'drive-categories' });
  const placeList = make('datalist', { id: 'drive-places' });
  const textInput = make('input', { type: 'search', name: 'text', list: 'drive-places', placeholder: '搜索地名或备注', 'aria-label': '搜索地名或备注', value: drivesUi.text });
  const rangeSelect = make('select', { name: 'range', 'aria-label': '时间', value: drivesUi.range },
    [['', '全部时间'], ['7', '近 7 天'], ['30', '近 30 天'], ['year', '今年'], ['custom', '自选日期']].map(([value, text]) => make('option', { value, text })));
  const categorySelect = make('select', { name: 'category', 'aria-label': '分类' });
  const fromInput = make('input', { type: 'date', name: 'from', value: drivesUi.from });
  const toInput = make('input', { type: 'date', name: 'to', value: drivesUi.to });
  const limits = [['里程（km）', 'km'], ['平均车速（km/h）', 'speed'], ['百公里电耗（kWh）', 'per100']].map(([label, key]) => ({
    label, key, inputs: ['最小', '最大'].map((side, i) => make('input', {
      type: 'number', min: '0', step: 'any', inputmode: 'decimal', placeholder: side, 'aria-label': label + side, value: drivesUi[key][i],
      on: { change: event => { drivesUi[key][i] = event.target.value; refilter(); } },
    })),
  }));
  const filtering = () => Object.entries(noDriveFilters()).some(([key, none]) => key !== 'pages' && key !== 'scrolled' && String(drivesUi[key]) !== String(none));
  const clearFilters = () => {
    Object.assign(drivesUi, noDriveFilters());
    for (const [input, key] of [[rangeSelect, 'range'], [categorySelect, 'category'], [fromInput, 'from'], [toInput, 'to'], [textInput, 'text']]) input.value = drivesUi[key];
    for (const input of limits.flatMap(limit => limit.inputs)) input.value = '';
    refilter();
  };
  const clearBtn = make('button', { type: 'button', class: 'btn ghost', text: '清除条件', on: { click: () => { clearFilters(); textInput.focus(); } } });
  const moreBtn = make('button', { type: 'button', class: 'btn', 'aria-expanded': 'false', 'aria-controls': 'drive-more', on: { click: () => { drivesUi.more = !drivesUi.more; showFilters(); } } });
  const datesEl = make('div', { class: 'filter-dates' }, field('开始日期', fromInput), field('结束日期', toInput));
  const moreEl = make('div', { class: 'filter-more', id: 'drive-more' },
    make('div', { class: 'filter-limits' }, limits.map(({ label, inputs }) => make('div', { class: 'field', role: 'group', 'aria-label': label },
      make('span', { class: 'field-label', text: label }), make('div', { class: 'limits' }, inputs[0], '–', inputs[1])))),
    driveRulesPanel(ctx, () => refresh()));

  function showFilters() {
    const count = limits.filter(({ key }) => drivesUi[key].some(value => value !== '')).length;
    moreBtn.textContent = '更多' + (count ? '（' + count + '）' : '');
    moreBtn.setAttribute('aria-expanded', String(drivesUi.more));
    moreBtn.classList.toggle('on', count > 0);
    moreEl.hidden = !drivesUi.more;
    datesEl.hidden = drivesUi.range !== 'custom';
    clearBtn.hidden = !filtering();
  }
  function filteredDrives() {
    const { from, to } = drivesUi.range === 'custom' ? drivesUi : recentDates(drivesUi.range, dayKey(clock()));
    return all.filter(drive => (drivesUi.category === 'all' || (drive.category || '') === drivesUi.category)
      && (!from || dayKey(drive.startAt) >= from) && (!to || dayKey(drive.startAt) <= to) && matchesDrive(drive, drivesUi));
  }
  function refilter() {
    Object.assign(drivesUi, { pages: 1, scrolled: 0 });
    renderList();
    listEl.scrollTop = 0;
    if (drivesUi.chosen) return;
    keepSelected(listed);
    markRow();
    void showSelected();
  }
  for (const [input, key] of [[rangeSelect, 'range'], [categorySelect, 'category'], [fromInput, 'from'], [toInput, 'to']]) {
    input.addEventListener('change', () => { drivesUi[key] = input.value; refilter(); });
  }
  let typing = 0;
  textInput.addEventListener('input', () => {
    clearTimeout(typing);
    typing = setTimeout(() => {
      if (!ctx.alive()) return;
      drivesUi.text = textInput.value.trim();
      refilter();
    }, 250);
  });

  /* ---------- 批量操作 ---------- */

  const exportBtn = make('button', { type: 'button', class: 'btn', text: '导出 CSV', on: { click: () => downloadDrives(filteredDrives()) } });
  const chooseBtn = make('button', { type: 'button', class: 'btn', on: { click: () => { drivesUi.chosen = drivesUi.chosen ? null : new Set(); renderList(); } } });
  const batchCount = make('strong', { role: 'status' });
  const batchAll = make('button', { type: 'button', class: 'btn', on: { click: () => {
    const shown = filteredDrives().filter(drive => !drive.fromNio);
    drivesUi.chosen = new Set(drivesUi.chosen.size === shown.length ? [] : shown.map(drive => drive.id));
    renderList();
  } } });
  const batchCategory = make('input', { type: 'text', maxlength: '20', list: 'drive-categories', placeholder: '如 通勤', on: { input: () => updateBatch() } });
  const batchSave = make('button', { type: 'button', class: 'btn primary', on: { click: () => void saveBatch(batchCategory.value.trim()) } });
  const batchAuto = make('button', { type: 'button', class: 'btn', text: '恢复自动分类', on: { click: () => void saveBatch(null) } });
  const batchGpx = make('button', { type: 'button', class: 'btn', text: '导出 GPX', title: '文件包含准确的位置和时间', on: { click: () => void exportBatch() } });
  const batchStatus = make('p', { class: 'form-status', role: 'status' });
  const batchBar = make('div', { class: 'batch-bar', role: 'group', 'aria-label': '批量操作', hidden: true },
    make('div', { class: 'batch-row' }, batchCount, batchAll),
    make('div', { class: 'batch-row' }, make('div', { class: 'batch-row needs-operate' }, field('分类', batchCategory), batchSave, batchAuto), batchGpx), batchStatus);
  let batchBusy = false;

  function updateBatch() {
    const { chosen } = drivesUi;
    chooseBtn.textContent = chosen ? '完成' : '批量选择';
    chooseBtn.disabled = batchBusy;
    batchBar.hidden = !chosen;
    if (!chosen) return;
    const total = filteredDrives().filter(drive => !drive.fromNio).length;
    const name = batchCategory.value.trim();
    batchCount.textContent = '已选 ' + chosen.size + ' 条';
    batchAll.textContent = chosen.size === total ? '取消全选' : '全选 ' + total + ' 条';
    batchSave.textContent = name ? '设为“' + name + '”' : '设置分类';
    batchSave.disabled = batchBusy || !chosen.size || !name;
    for (const button of [batchAuto, batchGpx]) button.disabled = batchBusy || !chosen.size;
    for (const control of [batchAll, batchCategory]) control.disabled = batchBusy;
  }

  async function runBatch(work) {
    batchBusy = true;
    updateBatch();
    try {
      const done = await work(drives.filter(drive => drivesUi.chosen.has(drive.id)));
      if (!ctx.alive()) return;
      batchStatus.textContent = '';
      showMessage(noticeEl, done);
    } catch (error) {
      batchStatus.textContent = errorMessage(error);
    } finally {
      batchBusy = false;
      updateBatch();
    }
  }

  /** `null` 表示交还给分类规则。备注不变 */
  const saveBatch = category => runBatch(async chosen => {
    const { saved } = await api('/api/drives/labels', { method: 'PUT', body: JSON.stringify({ ids: chosen.map(drive => drive.id), category }) });
    drivesUi.chosen = null;
    batchCategory.value = '';
    renderList();
    await refresh(true);
    return category === null ? saved + ' 条行程已恢复自动分类' : saved + ' 条行程已设为“' + category + '”';
  });

  const exportBatch = () => runBatch(async chosen => {
    const trips = [];
    for (let i = 0; i < chosen.length; i += 6) {
      batchStatus.textContent = '正在读取轨迹 ' + i + ' / ' + chosen.length + '…';
      trips.push(...await Promise.all(chosen.slice(i, i + 6).map(async drive =>
        ({ drive, positions: wayOf(await api('/api/drives/' + encodeURIComponent(drive.id))) }))));
      if (!ctx.alive()) return '';
    }
    const count = saveGpx(trips);
    if (!count) return '选中的行程没有轨迹，无法导出';
    return '已导出 ' + count + ' 条行程的 GPX，文件包含准确的位置和时间' + (count < trips.length ? '；另有 ' + (trips.length - count) + ' 条没有轨迹' : '');
  });

  /* ---------- 页面 ---------- */

  const stepButton = (text, by) => make('button', { type: 'button', class: 'btn', text, on: { click: () => {
    const next = listed[place() + by];
    if (!next) return;
    select(next);
    window.scrollTo(0, 0);
  } } });
  const backBtn = make('button', { type: 'button', class: 'btn ghost', text: '‹ 行程列表', on: { click: () => closeTrip() } });
  const [newerBtn, olderBtn] = [stepButton('上一条', -1), stepButton('下一条', 1)];
  const bodyEl = make('div', { class: 'trip-body' }, statusLine('正在加载详情…'));
  const detailEl = make('aside', { class: 'panel detail-panel drive-detail', 'aria-label': '行程详情' },
    make('div', { class: 'trip-bar' }, backBtn, newerBtn, olderBtn), bodyEl);
  const page = make('div', { class: 'page drives-page' },
    pageHeader('行程记录', '查看每次行驶的距离、能耗和路线轨迹。', { onRefresh: () => { notifyParent('refresh-state'); void refresh(true); }, actions: [exportBtn] }),
    alertEl,
    noticeEl,
    categoryList,
    placeList,
    make('section', { class: 'panel drive-filters', 'aria-label': '筛选行程' },
      make('div', { class: 'filter-bar' }, [textInput, rangeSelect, categorySelect].map(control => make('div', { class: 'field' }, control)), moreBtn, clearBtn),
      datesEl, moreEl),
    make('div', { class: 'split-layout' },
      make('section', { class: 'panel list-panel', 'aria-label': '行程列表' },
        make('div', { class: 'panel-head' }, listStatus, chooseBtn),
        batchBar,
        listEl),
      detailEl));
  showFilters();
  updateBatch();
  ctx.container.append(page);

  /* ---------- 列表 ---------- */

  let listed = [];
  let totals = new Map();
  let rows = 0;
  const place = () => listed.findIndex(drive => drive.id === drivesUi.selectedId);
  const rowOf = id => [...listEl.querySelectorAll('.drive-row')].find(row => row.dataset.id === id);
  const today = () => lookingBack() ? '' : dayKey(clock());
  let listedOn = '';
  keepScroll(listEl, drivesUi);

  function renderRow(drive) {
    const { chosen } = drivesUi;
    const ends = driveEnds(drive);
    const located = finiteNumber(drive.startLat) !== null && finiteNumber(drive.endLat) !== null;
    const tag = drive.category || (drive.legs ? '合集' : '');
    // 每一项里面不换行
    const facts = [
      timeSpan(drive) + (drive.legs ? '，共 ' + drive.legs.length + ' 段' : ''),
      formatDurationMin(drive.durationMin),
      finiteNumber(drive.energyKwh) === null ? '没有耗电记录' : formatKwh(drive.energyKwh),
      ...(finiteNumber(drive.startSoc) === null || finiteNumber(drive.endSoc) === null ? [] : ['电量 ' + formatSocPair(drive.startSoc, drive.endSoc)]),
    ].map(text => text.replaceAll(' ', '\u00a0')).join(' · ');
    return make('button', { type: 'button', class: 'drive-row', tabindex: '-1', 'aria-pressed': String(chosen ? chosen.has(drive.id) : drive.id === drivesUi.selectedId), dataset: { id: drive.id } },
      chosen ? make('i', { class: 'choose-box', 'aria-hidden': 'true' }) : null,
      make('span', { class: 'record-main' },
        make('span', { class: 'trip-line' },
          make('strong', { class: 'record-title', text: ends ? ends.join(' → ') : formatShortTime(drive.startAt) + ' 的行程' }),
          make('strong', { class: 'record-cost', text: formatNumber(drive.distanceKm, 1) + ' km' })),
        make('span', { class: 'trip-line' },
          make('span', { class: 'record-meta', text: facts }),
          tag ? badge(tag, drive.category ? 'kind-charge' : 'neutral') : null),
        // 坐标只在两端都没有名称时显示
        !ends && located ? make('span', { class: 'record-meta', text: formatCoord(drive.startLat, drive.startLng) + ' → ' + formatCoord(drive.endLat, drive.endLng) }) : null,
        drive.note ? make('span', { class: 'record-meta trip-note', text: drive.note }) : null));
  }

  /** 接在已经列出的后面，一次多列一页；同一天的放在一起 */
  function showRows() {
    for (const drive of listed.slice(rows, drivesUi.pages * DRIVES_SHOWN)) {
      const day = dayKey(drive.startAt);
      if (listEl.lastElementChild?.dataset.day !== day) {
        const { count, km } = totals.get(day) ?? { count: 0, km: 0 };
        const title = dayTitle(day, listedOn);
        listEl.append(make('section', { class: 'trip-day', dataset: { day }, 'aria-label': title },
          make('h2', { class: 'trip-day-head' }, make('span', { text: title }), make('small', { text: count + ' 次 · ' + formatNumber(km, 1) + ' km' }))));
      }
      listEl.lastElementChild.append(renderRow(drive));
      rows += 1;
    }
    markRow();
  }
  /** 离底部不到一屏时接着列。手机上整页一起滚动 */
  function showMore() {
    if (!ctx.alive()) return void window.removeEventListener('scroll', showMore);
    const box = narrow.matches ? document.documentElement : listEl;
    if (rows >= listed.length || page.classList.contains('trip-open') || box.scrollTop + 2 * box.clientHeight < box.scrollHeight) return;
    drivesUi.pages += 1;
    showRows();
  }
  listEl.addEventListener('scroll', showMore, { passive: true });
  window.addEventListener('scroll', showMore, { passive: true });

  /** 标出正在看的一条。按 Tab 只停在它上面，上下方向键换行 */
  function markRow() {
    const { chosen, selectedId } = drivesUi;
    const items = [...listEl.querySelectorAll('.drive-row')];
    const current = items.find(row => row.dataset.id === selectedId) ?? items[0];
    for (const row of items) {
      row.tabIndex = row === current ? 0 : -1;
      if (!chosen) row.setAttribute('aria-pressed', String(row.dataset.id === selectedId));
    }
  }

  function renderList() {
    // 批量操作时只列出能选的
    const shown = filteredDrives().filter(drive => !drivesUi.chosen || !drive.fromNio);
    const focused = listEl.contains(document.activeElement) ? document.activeElement.dataset.id : null;
    exportBtn.disabled = !shown.length;
    // 筛选后看不到的行程不再算选中
    if (drivesUi.chosen) drivesUi.chosen = new Set(shown.filter(drive => drivesUi.chosen.has(drive.id)).map(drive => drive.id));
    chooseBtn.hidden = !drivesUi.chosen && shown.every(drive => drive.fromNio);
    updateBatch();
    showFilters();
    listed = shown;
    listedOn = today();
    totals = dayTotals(shown);
    rows = 0;
    // 清空时撑住原来的高度，页面不会跳
    listEl.style.minHeight = listEl.offsetHeight + 'px';
    clearNode(listEl);
    if (!all.length) {
      listStatus.textContent = '暂无行程';
      listEl.append(lookingBack() ? emptyCard('没有它的行程', '车离开账号以后，蔚来不再提供它的行程，只有离开之前导入的才会留下。')
        : emptyCard('还没有行程记录', '车辆行驶并产生足够采样后，行程会显示在这里。'));
    } else if (!shown.length) {
      listStatus.textContent = '没有符合条件的行程';
      listEl.append(retryCard(drivesUi.chosen ? '没有可以批量选择的行程' : '没有符合条件的行程', drivesUi.chosen ? '来自蔚来的行程不能手动分类。' : '', filtering() ? clearFilters : null, '清除条件'));
    } else {
      const distance = shown.reduce((sum, drive) => sum + (drive.distanceKm || 0), 0);
      const used = shown.filter(drive => consumption(drive) !== null);
      const usedKm = used.reduce((sum, drive) => sum + drivenKm(drive), 0);
      listStatus.textContent = '共 ' + shown.length + ' 条，' + formatNumber(distance, 1) + ' km'
        + (usedKm ? '，平均百公里 ' + formatNumber(used.reduce((sum, drive) => sum + drive.energyKwh, 0) / usedKm * 100, 1) + ' kWh' : '');
      // 正在看的一条在后面几页时，也要列出来
      drivesUi.pages = Math.max(drivesUi.pages, Math.ceil((place() + 1) / DRIVES_SHOWN));
      showRows();
    }
    listEl.style.minHeight = '';
    listEl.scrollTop = drivesUi.scrolled;
    if (focused) rowOf(focused)?.focus({ preventScroll: true });
    updateBar();
  }

  /** 从列表里换一条看 */
  function select(drive, { reveal = false } = {}) {
    drivesUi.selectedId = drive.id;
    if (place() >= rows) {
      drivesUi.pages = Math.ceil((place() + 1) / DRIVES_SHOWN);
      showRows();
    } else markRow();
    if (!narrow.matches) rowOf(drive.id)?.scrollIntoView({ block: 'nearest' });
    updateBar();
    const ready = showDetail(drive);
    if (reveal && !narrow.matches) revealDetail(detailEl, ready);
    if (drivesUi.open && history.state?.trip) history.replaceState({ trip: drive.id }, '');
  }
  function updateBar() {
    const at = place();
    newerBtn.disabled = at <= 0;
    olderBtn.disabled = at < 0 || at >= listed.length - 1;
  }

  listEl.addEventListener('click', event => {
    const row = event.target.closest('.drive-row');
    const drive = row && listed.find(item => item.id === row.dataset.id);
    if (!drive) return;
    const { chosen } = drivesUi;
    if (chosen) {
      if (batchBusy) return;
      if (!chosen.delete(drive.id)) chosen.add(drive.id);
      row.setAttribute('aria-pressed', String(chosen.has(drive.id)));
      updateBatch();
      return;
    }
    // Safari 点按钮不给焦点，方向键就不起作用
    row.focus({ preventScroll: true });
    select(drive, { reveal: true });
    if (narrow.matches) openTrip();
  });
  let turning = 0;
  listEl.addEventListener('keydown', event => {
    const by = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    const row = event.target.closest('.drive-row');
    if (!by || !row || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
    event.preventDefault();
    const next = listed[listed.findIndex(drive => drive.id === row.dataset.id) + by];
    if (!next) return;
    if (!rowOf(next.id)) { drivesUi.pages += 1; showRows(); }
    rowOf(next.id).focus();
    if (drivesUi.chosen || narrow.matches) return;
    drivesUi.selectedId = next.id;
    markRow();
    updateBar();
    // 按住方向键时，停下来再读取详情
    clearTimeout(turning);
    turning = setTimeout(() => { if (ctx.alive() && drivesUi.selectedId === next.id) showDetail(next); }, 160);
  });

  /* ---------- 手机上整屏看详情 ---------- */

  function showOpen() {
    const full = drivesUi.open && narrow.matches;
    page.classList.toggle('trip-open', full);
    // 网页版的外壳收起导航
    notifyParent({ full });
  }
  /** Mac 应用没有后退，只有网页和安卓应用记一条历史，按系统的返回也回到列表 */
  function openTrip() {
    if (!drivesUi.open) {
      drivesUi.listAt = window.scrollY;
      if (!desktop) {
        history.scrollRestoration = 'manual';
        history.pushState({ trip: drivesUi.selectedId }, '');
      }
    }
    drivesUi.open = true;
    showOpen();
    window.scrollTo(0, 0);
    backBtn.focus({ preventScroll: true });
  }
  function closeTrip() {
    if (history.state?.trip) history.back();
    else leaveTrip();
  }
  function leaveTrip() {
    drivesUi.open = false;
    showOpen();
    if (!narrow.matches) return;
    window.scrollTo(0, drivesUi.listAt);
    const row = rowOf(drivesUi.selectedId);
    row?.focus({ preventScroll: true });
    // 看过上一条、下一条以后，列表跟到那一条
    if (row) { const { top, bottom } = row.getBoundingClientRect(); if (top < 0 || bottom > window.innerHeight) row.scrollIntoView({ block: 'center' }); }
  }
  function onBack() {
    if (!ctx.alive()) return void window.removeEventListener('popstate', onBack);
    const drive = all.find(item => item.id === history.state?.trip);
    if (!drive) { if (drivesUi.open) leaveTrip(); return; }
    drivesUi.open = true;
    select(drive);
    showOpen();
    window.scrollTo(0, 0);
  }
  window.addEventListener('popstate', onBack);
  page.addEventListener('keydown', event => {
    if (event.key === 'Escape' && !event.defaultPrevented && !event.target.closest('dialog, input, select') && page.classList.contains('trip-open')) closeTrip();
  });
  function onWidth() {
    if (!ctx.alive()) return void narrow.removeEventListener('change', onWidth);
    showOpen();
    keepSelected();
    markRow();
    void showSelected();
  }
  narrow.addEventListener('change', onWidth);

  /* ---------- 详情 ---------- */

  let detailSeq = 0;
  /** 正在显示的详情：哪一条、读到的轨迹、可以单独更新的部分 */
  let detail = null;

  function showEmptyDetail(...cards) {
    detailSeq += 1;
    detail = null;
    bodyEl.replaceChildren(...cards);
  }
  /** 显示选中的一条；手机上没有打开详情时不读取 */
  function showSelected() {
    if (narrow.matches && !drivesUi.open) return showEmptyDetail();
    if (detail?.drive.id === drivesUi.selectedId) return undefined;
    const drive = all.find(item => item.id === drivesUi.selectedId);
    if (drive) return showDetail(drive);
    return showEmptyDetail(...(lookingBack() && !all.length ? [] : [emptyCard('暂无行程详情', all.length ? '调整筛选条件后再查看。' : '完成一次行驶后再来查看路线。')]));
  }
  const tell = message => showMessage(detail?.notice, message);

  /** 几点到几点，跨过零点时写明 */
  function timeSpan(drive) {
    const nights = Math.round((Date.parse(dayKey(drive.endAt)) - Date.parse(dayKey(drive.startAt))) / 86_400_000);
    const [, month, date] = dayKey(drive.endAt).split('-').map(Number);
    return formatShortTime(drive.startAt) + '–' + (nights === 1 ? '次日 ' : nights ? month + ' 月 ' + date + ' 日 ' : '') + formatShortTime(drive.endAt);
  }

  function renderLabelForm(drive) {
    if (drive.fromNio) {
      return make('p', { class: 'trip-source' }, drive.category ? badge(drive.category, 'kind-charge') : null,
        make('span', { text: '来自蔚来的记录，本应用当时没有记录到。分类按规则自动得出，不能手动修改。' }));
    }
    if (!may('operate')) {
      return drive.category || drive.note ? make('p', { class: 'trip-source' }, drive.category ? badge(drive.category, 'kind-charge') : null, drive.note ? make('span', { text: drive.note }) : null) : null;
    }
    const saved = { auto: drive.categorySource !== 'manual', category: drive.category || '', note: drive.note || '' };
    // 没有保存的修改一直留着，车况更新、换一条看再回来都还在
    const draft = drivesUi.drafts.get(drive.id) ?? saved;
    const auto = make('input', { type: 'checkbox', checked: draft.auto });
    const category = make('input', { type: 'text', maxlength: '20', list: 'drive-categories', placeholder: '不分类', value: draft.category });
    const note = make('input', { type: 'text', maxlength: '200', placeholder: '最多 200 字', value: draft.note });
    const status = make('span', { class: 'form-status', role: 'status' });
    const save = make('button', { type: 'submit', class: 'btn primary', text: '保存' });
    const update = () => {
      category.disabled = auto.checked;
      const changed = auto.checked !== saved.auto || note.value.trim() !== saved.note || (!auto.checked && category.value.trim() !== saved.category);
      save.disabled = !changed;
      status.textContent = changed ? '还没有保存' : '';
      if (changed) drivesUi.drafts.set(drive.id, { auto: auto.checked, category: category.value, note: note.value });
      else drivesUi.drafts.delete(drive.id);
    };
    for (const input of [category, note]) input.addEventListener('input', update);
    auto.addEventListener('change', () => {
      if (auto.checked) category.value = drive.categorySource === 'rule' ? saved.category : '';
      update();
      if (!auto.checked) category.focus();
    });
    update();
    const form = make('form', { class: 'trip-label needs-operate', on: { submit: async event => {
      event.preventDefault();
      if (save.disabled) return;
      save.disabled = true;
      status.textContent = '正在保存…';
      try {
        await api('/api/drives/' + encodeURIComponent(drive.id) + '/label', {
          method: 'PUT', body: JSON.stringify({ category: auto.checked ? null : category.value, note: note.value }),
        });
        drivesUi.drafts.delete(drive.id);
        if (!ctx.alive()) return;
        await refresh(true);
        // 保存好了但列表没有重新读到
        if (form.isConnected) { Object.assign(saved, { auto: auto.checked, category: category.value.trim(), note: note.value.trim() }); update(); }
        tell('备注和分类已保存');
      } catch (error) {
        status.textContent = errorMessage(error);
        save.disabled = false;
      }
    } } },
      field('备注', note), field('分类', category), save,
      make('div', { class: 'trip-label-foot' }, checkboxField('按规则自动分类', auto, drive.categorySource === 'rule' ? '规则结果：' + drive.category : ''), status));
    return form;
  }

  /** 先用列表里的数据写出标题、数字和备注，轨迹读到后再补上，换行程时页面不会空一下 */
  function showDetail(drive) {
    const request = ++detailSeq;
    const ends = driveEnds(drive);
    const notice = noticeBox();
    const label = make('div', { class: 'trip-labels' }, renderLabelForm(drive));
    const route = make('div', { class: 'trip-route' });
    const info = make('div', { class: 'trip-info' });
    const gpxBtn = make('button', { type: 'button', class: 'btn', text: '导出 GPX', title: '文件包含准确的位置和时间', disabled: true });
    const shareBtn = drive.fromNio ? null : make('button', { type: 'button', class: 'btn', text: '分享图片', disabled: true });
    const insights = drive.fromNio ? [] : driveInsights(drive, all);
    const used = consumption(drive);
    const speed = drive.avgSpeedKmh ?? (drive.durationMin > 0 ? drive.distanceKm / drive.durationMin * 60 : null);
    detail = { drive, label, notice, text: '' };
    // 没有内容的部分是 null，直接放进去会显示成文字
    bodyEl.replaceChildren(...[
      make('div', { class: 'trip-head' },
        make('div', {},
          make('h2', { text: ends ? ends.join(' → ') : formatShortTime(drive.startAt) + ' 的行程' }),
          make('p', { class: 'panel-sub', text: dayTitle(dayKey(drive.startAt), '') + ' ' + timeSpan(drive) })),
        make('div', { class: 'detail-actions' }, shareBtn, gpxBtn)),
      notice,
      make('dl', { class: 'trip-metrics' }, [
        ['里程', formatNumber(drive.distanceKm, 1), 'km'], [drive.legs ? '行驶时间' : '时长', formatDurationMin(drive.durationMin), ''], ['平均车速', formatNumber(speed, 0), 'km/h'],
        ['能耗', formatKwh(drive.energyKwh).replace(' kWh', ''), finiteNumber(drive.energyKwh) === null ? '' : 'kWh'], ['百公里电耗', used === null ? '—' : formatNumber(used, 1), used === null ? '' : 'kWh'], ['电量', ...(finiteNumber(drive.startSoc) === null && finiteNumber(drive.endSoc) === null ? ['—', ''] : [formatNumber(drive.startSoc, 1) + ' → ' + formatNumber(drive.endSoc, 1), '%'])],
      ].map(([name, value, unit]) => make('div', {}, make('dt', { text: name }), make('dd', {}, value, unit ? make('small', { text: ' ' + unit }) : null)))),
      label,
      insights.length ? make('ul', { class: 'drive-insights' }, insights.map(insight =>
        make('li', {}, badge(insight.label, INSIGHT_TONE[insight.tone]), make('span', { text: insight.text })))) : null,
      route,
      renderLegs(drive),
      renderSameRoute(drive),
      drive.fromNio ? null : renderJoin(drive),
      info,
    ].filter(Boolean));

    const fill = data => {
      let positions = drive.fromNio ? data?.positions : wayOf(data);
      // 合并过的行程，只画本应用没有记录到的几段
      if (drive.legs) positions = positions?.filter(({ sampledAt }) => drive.legs.some(leg => sampledAt >= leg.startAt && sampledAt <= leg.endAt));
      positions = validPositionsOf(positions);
      if (positions.length) {
        gpxBtn.disabled = false;
        gpxBtn.onclick = () => tell(saveGpx([{ drive, positions }]) ? '已导出 GPX，文件包含准确的位置和时间' : '这次行程没有轨迹，无法导出');
      }
      if (shareBtn) {
        shareBtn.disabled = false;
        shareBtn.onclick = () => openShareDialog(ctx, {
          fileName: 'nio-mate-drive-' + fileStamp(drive.startAt),
          options: [
            ['curve', '速度曲线', true],
            ['route', '路线形状', false, '没有底图，但熟悉路线的人可能认得出来。'],
            ...(ends ? [['places', '起点和终点名称', false]] : []),
          ],
          content: chosen => drivePoster(drive, positions, chosen),
        });
      }
      if (positions.length >= 2) {
        route.replaceChildren(routeView({
          positions, samples: drive.fromNio ? [] : validPositionsOf(data.positions), startAt: drive.startAt, endAt: drive.endAt, distance: drive.distanceKm,
          by: drivesUi.mapBy, onBy: by => { drivesUi.mapBy = by; },
        }));
      } else {
        route.replaceChildren(make('h4', { text: '路线轨迹' }),
          make('p', { class: 'status-line', text: !drive.fromNio ? '轨迹采样点不足，无法绘制路线。' : data ? '蔚来没有这次行程的路线。' : '路线还没有读到。' }));
      }
      const measured = drive.fromNio ? drive.measured : data.measured;
      info.replaceChildren(...infoOf({ ...drive, measured }, ends, positions));
    };
    if (drive.fromNio && finiteNumber(drive.endLat) === null) {
      fill(null);
      return Promise.resolve();
    }
    const load = async () => {
      route.replaceChildren(make('h4', { text: '路线轨迹' }), make('div', { class: 'route-waiting' }, statusLine('正在加载轨迹…')));
      try {
        const data = await api('/api/drives/' + encodeURIComponent(drive.id));
        if (!ctx.alive() || request !== detailSeq) return;
        detail.text = JSON.stringify(data);
        fill(data);
      } catch (error) {
        if (!ctx.alive() || request !== detailSeq) return;
        route.replaceChildren(make('h4', { text: '路线轨迹' }), retryCard('无法加载轨迹', errorMessage(error), () => void load()));
        info.replaceChildren(...infoOf(drive, ends, []));
      }
    };
    return load();
  }

  /** 上面已经写过的数字不再重复 */
  function infoOf(drive, ends, positions) {
    const speeds = positions.map(position => finiteNumber(position.speed)).filter(speed => speed !== null);
    const fastest = speeds.length ? Math.max(...speeds) : finiteNumber(drive.maxSpeedKmh);
    const full = ['start', 'end'].map((side, i) => [i ? '终点' : '起点', placeOf(drive, side)]).filter(([, name], i) => name && name !== ends?.[i]);
    const pair = (from, to) => finiteNumber(from) !== null || finiteNumber(to) !== null;
    const entries = [
      ...full,
      ...(fastest === null ? [] : [['最高速度', formatNumber(fastest, 0) + ' km/h']]),
      ...(finiteNumber(drive.outsideTempAvg) === null ? [] : [['车外', formatNumber(drive.outsideTempAvg, 1) + ' °C' + (drive.fromNio ? '（当地天气，来自 Open-Meteo）' : '')]]),
      ...(pair(drive.startRangeKm, drive.endRangeKm) ? [['续航变化', formatRangePair(drive.startRangeKm, drive.endRangeKm)]] : []),
      ...(!drive.fromNio && pair(drive.startMileage, drive.endMileage) ? [['里程变化', formatMileagePair(drive.startMileage, drive.endMileage)]] : []),
      ...measuredRows(drive.measured),
      ...(!drive.fromNio && pair(drive.startLat, drive.endLat) ? [['起点坐标（WGS-84）', formatCoord(drive.startLat, drive.startLng)], ['终点坐标（WGS-84）', formatCoord(drive.endLat, drive.endLng)]] : []),
    ];
    return entries.length ? [make('h4', { text: '行程信息' }), makeKv(entries)] : [];
  }

  /** 蔚来测得的部分，以及按路线和地形推算的爬升；短途没有，刚开完的要等后台读取 */
  function measuredRows(measured) {
    if (!measured) return [];
    const { climb } = measured;
    const times = [['急加速', measured.accelerations], ['急减速', measured.brakings], ['急转弯', measured.turns]].filter(([, count]) => finiteNumber(count) !== null);
    return [
      ['蔚来测得的耗电', formatNumber(measured.kwh, 1) + ' kWh' + (measured.distanceKm < 5 ? '' : '，每百公里 ' + formatNumber(measured.kwh / measured.distanceKm * 100, 1) + ' kWh')],
      ...(finiteNumber(measured.driving) === null ? [] : [['其中行驶', formatNumber(measured.driving, 0) + '%，其余为空调、座舱和电子设备']]),
      ...(finiteNumber(measured.recovered) === null ? [] : [['能量回收', formatNumber(measured.recovered, 0) + '%（占行驶耗电）']]),
      ...(climb ? [['爬升、下降', (climb.up || climb.down ? '约 ' + climb.up + ' 米、' + climb.down + ' 米' : '起伏不到 10 米') + '（海拔 ' + climb.lowest + '–' + climb.highest + ' 米）']] : []),
      ...(times.length ? [['急加速、急减速、急转弯', times.map(([, count]) => count).join('、') + ' 次']] : []),
      ...assistedRows(measured),
    ];
  }

  /** 蔚来统计的这次行程的辅助驾驶；没有用过时不列 */
  function assistedRows({ assisted, distanceKm }) {
    if (!(assisted?.assistedKm > 0 || assisted?.nopKm > 0)) return [];
    const km = value => formatNumber(value, 1) + ' km';
    const { nopKm = 0, nopHighwayKm: highway, nopCityKm: city, nopSeconds } = assisted;
    // 2026-03-20 以前没有区分高速和城区，两项都是 0
    const parts = [['高速', highway], ['城区', city]].filter(([, value]) => value >= 0.05).map(([name, value]) => name + ' ' + km(value));
    const other = (assisted.assistedKm ?? 0) - nopKm;
    const praise = [assisted.zeroTouch && '零介入（用 NOP+ 时没有中断）', assisted.zeroHardBrake && '零重刹（用 NOP+ 时没有重刹）'].filter(Boolean);
    return [
      ...(nopKm > 0 ? [['NOP+ 里程', km(nopKm) + '，占 ' + Math.min(100, Math.round(nopKm / distanceKm * 100)) + '%'
        + (parts.length ? '（' + parts.join('，') + '）' : '')]] : []),
      ...(nopKm > 0 && nopSeconds >= 60 ? [['NOP+ 时长', formatDurationMin(Math.round(nopSeconds / 60))]] : []),
      ...(other >= 0.05 ? [['其他辅助驾驶', km(other)]] : []),
      ...(nopKm > 0 && praise.length ? [['蔚来的评定', praise.join('、')]] : []),
    ];
  }

  /** 合并过的行程，每一段什么时候开、开了多远 */
  function renderLegs(drive) {
    if (!drive.legs) return null;
    return make('details', { class: 'trip-legs' },
      make('summary', { text: '合集，共 ' + drive.legs.length + ' 段' }),
      responsiveTable([{ label: '出发' }, { label: '里程', align: 'right' }, { label: '时长', align: 'right' }, { label: '能耗', align: 'right' }],
        drive.legs.map(leg => [
          { index: 0, content: formatDateTime(leg.startAt) },
          { index: 1, content: formatNumber(leg.distanceKm, 1) + ' km' },
          { index: 2, content: formatDurationMin(leg.durationMin) },
          { index: 3, content: formatKwh(leg.energyKwh) },
        ]), true),
      make('p', { class: 'chart-note', text: '这条行程在蔚来 APP 里合并过。这里按中途停车 30 分钟以上拆开，统计、纪录和旅途都按每一段算。蔚来只给合计，每段的里程和能耗是按轨迹估算的。' }));
  }

  /** 同一条路线的每一次，与正在看的这次放在一起比。先列最近 5 次，最省的一次总是列出 */
  function renderSameRoute(drive) {
    const others = all.filter(other => other.id !== drive.id && sameRoute(drive, other));
    if (!others.length) return null;
    const used = item => consumption(item) ?? Infinity;
    const best = [drive, ...others].reduce((a, b) => used(b) < used(a) ? b : a);
    const table = make('div', {});
    const more = make('button', { type: 'button', class: 'btn', on: { click: () => { count += 20; list(); } } });
    let count = 5;
    const list = () => {
      const recent = others.slice(0, count);
      const items = [drive, ...recent, ...(best === drive || recent.includes(best) ? [] : [best])];
      table.replaceChildren(responsiveTable([{ label: '出发' }, { label: '时长', align: 'right' }, { label: '百公里电耗', align: 'right' }, { label: '车外', align: 'right' }],
        items.map(item => [
          { index: 0, content: item === drive ? make('strong', { text: formatDateTime(item.startAt) + '（这次）' })
            : make('button', { type: 'button', class: 'link-button', text: formatDateTime(item.startAt), on: { click: () => { select(item, { reveal: true }); if (narrow.matches) window.scrollTo(0, 0); } } }) },
          { index: 1, content: formatDurationMin(item.durationMin) },
          { index: 2, content: used(item) === Infinity ? '—' : make('span', {}, formatNumber(used(item), 1) + ' kWh', item === best ? badge('最省', 'ongoing') : null) },
          { index: 3, content: finiteNumber(item.outsideTempAvg) === null ? '—' : formatNumber(item.outsideTempAvg, 1) + ' °C' },
        ]), true));
      more.hidden = count >= others.length;
      more.textContent = '再列 ' + Math.min(20, others.length - count) + ' 次';
    };
    list();
    return make('section', { class: 'same-route' }, make('h4', { text: '同一路线（共 ' + (others.length + 1) + ' 次）' }), table, more);
  }

  function renderJoin(drive) {
    const status = make('p', { class: 'form-status', role: 'status' });
    const change = async (method, done) => {
      status.textContent = '正在处理…';
      try {
        const result = await api('/api/drives/' + encodeURIComponent(drive.id) + '/join', { method });
        if (!ctx.alive()) return;
        drivesUi.selectedId = result.id;
        await refresh(true);
        tell(done);
      } catch (error) {
        status.textContent = errorMessage(error);
      }
    };
    const before = drives[drives.findIndex(item => item.id === drive.id) + 1];
    if (!before && !drive.joined) return null;
    return make('section', { class: 'drive-join needs-operate' },
      make('h4', { text: '合并行程' }),
      make('p', { class: 'panel-sub', text: drive.joined ? '这次行程由几段合并而成，拆开后恢复原样。' : '中途短暂停车时，一次出行会被记成两段，可以合并。中间有充电或换电时不能合并。' }),
      make('div', { class: 'detail-actions' },
        before ? make('button', { type: 'button', class: 'btn', text: '与前一次合并（' + formatDateTime(before.startAt) + '）', on: { click: () => void change('PUT', '行程已合并') } }) : null,
        drive.joined ? make('button', { type: 'button', class: 'btn ghost', text: '拆开', on: { click: () => void change('DELETE', '行程已拆开') } }) : null),
      status);
  }

  /* ---------- 读取 ---------- */

  /** 上一次读到的内容，用来判断有没有变 */
  let listText = '';

  async function readLists() {
    const [data, more] = await Promise.all([api('/api/drives?limit=100000'), api('/api/earlier-drives').catch(() => ({}))]);
    const text = JSON.stringify([data.drives, more.drives]);
    if (!ctx.alive() || text === listText) return false;
    listText = text;
    drives = Array.isArray(data.drives) ? data.drives : [];
    earlier = Array.isArray(more.drives) ? more.drives : [];
    all = [...drives, ...earlier].sort((a, b) => b.startAt - a.startAt);
    const names = [...new Set(all.map(drive => drive.category).filter(Boolean))].sort();
    const places = new Set(all.flatMap(drive => [drive.startPlace, drive.endPlace]).filter(Boolean));
    placeList.replaceChildren(...[...places].sort().map(value => make('option', { value })));
    categoryList.replaceChildren(...[...new Set([...DEFAULT_CATEGORIES, ...names])].map(value => make('option', { value })));
    if (drivesUi.category !== 'all' && drivesUi.category !== '' && !names.includes(drivesUi.category)) drivesUi.category = 'all';
    categorySelect.replaceChildren(make('option', { value: 'all', text: '全部分类' }), make('option', { value: '', text: '未分类' }),
      ...names.map(value => make('option', { value, text: value })));
    categorySelect.value = drivesUi.category;
    return true;
  }
  /** 选中的一条已经不在时选第一条；手机上先不选，点了才看 */
  function keepSelected(among = all) {
    if (among.some(drive => drive.id === drivesUi.selectedId)) return;
    drivesUi.selectedId = narrow.matches ? null : filteredDrives()[0]?.id ?? null;
  }

  async function loadDrives() {
    setPageAlert(alertEl, '');
    listStatus.textContent = '正在加载行程…';
    clearNode(listEl);
    try {
      await readLists();
      if (!ctx.alive()) return;
      // 手机上刷新网页后，回到刚才看的那一条
      if (!desktop && narrow.matches && all.some(drive => drive.id === history.state?.trip)) Object.assign(drivesUi, { selectedId: history.state.trip, open: true, listAt: 0 });
      keepSelected();
      renderList();
      showOpen();
      await showSelected();
    } catch (error) {
      if (!ctx.alive()) return;
      setPageAlert(alertEl, error);
      listStatus.textContent = '加载失败';
      listEl.replaceChildren(retryCard('无法加载行程', errorMessage(error), () => void loadDrives()));
      showEmptyDetail(retryCard('无法加载行程详情', '请重试加载行程记录。', () => void loadDrives()));
    }
  }

  const withoutLabel = drive => JSON.stringify({ ...drive, category: null, categorySource: null, note: null });
  /** 车况更新或保存以后重新读取，只改有变化的部分：列表停在原处，地图和正在填写的内容都不动 */
  async function refresh(asked = false) {
    if (!listText) return loadDrives();
    try {
      const changed = await readLists();
      if (!ctx.alive()) return;
      setPageAlert(alertEl, '');
      if (changed || listedOn !== today()) {
        keepSelected();
        renderList();
      }
      if (!detail) return void await showSelected();
      const drive = all.find(item => item.id === drivesUi.selectedId);
      if (!drive || drive.id !== detail.drive.id || withoutLabel(drive) !== withoutLabel(detail.drive)) {
        detail = null;
        return void await showSelected();
      }
      if (JSON.stringify(drive) !== JSON.stringify(detail.drive)) detail.label.replaceChildren(...[renderLabelForm(drive)].filter(Boolean));
      detail.drive = drive;
      // 刚开完的行程，蔚来测得的部分和轨迹要过一会儿才有
      if (!detail.text) return;
      const request = detailSeq;
      const data = await api('/api/drives/' + encodeURIComponent(drive.id));
      if (ctx.alive() && request === detailSeq && JSON.stringify(data) !== detail.text) await showDetail(drive);
    } catch (error) {
      if (ctx.alive() && asked) setPageAlert(alertEl, error);
    }
  }
  refreshPage = refresh;

  await loadDrives();
}

/* ---------- States page ---------- */

async function renderStatesPage(ctx, options = {}) {
  const embedded = Boolean(options.embedded);
  const alertEl = alertBox();
  const noticeEl = noticeBox();
  const legendEl = make('div', { class: 'legend', 'aria-label': '状态图例' });
  for (const state of STATE_ORDER) {
    const meta = STATE_META[state];
    legendEl.append(make('span', { class: 'legend-item' },
      make('span', { class: 'swatch ' + meta.className }),
      meta.label));
  }
  const timelineWrap = make('div', { class: 'state-timeline-wrap' });
  const summaryEl = make('div', { class: 'state-summary' });
  const listStatus = make('p', { class: 'status-line', role: 'status', text: '正在加载车辆状态…' });
  const listEl = make('div', { class: 'state-list' });

  const page = make('div', { class: 'page' + (embedded ? ' embedded' : '') },
    pageHeader('车辆状态', '驻车、行驶、充电和换电的时间线；换电为独立状态。', {
      onRefresh: embedded ? null : requestRefresh,
      headingTag: embedded ? 'h2' : 'h1',
    }),
    alertEl,
    noticeEl,
    make('section', { class: 'panel' },
      make('div', { class: 'panel-head' },
        make('div', {},
          make('h2', { text: '状态图例' }),
          make('p', { class: 'panel-sub', text: '四种状态使用不同颜色与文字标签。' }))),
      legendEl,
      timelineWrap),
    summaryEl,
    make('section', { class: 'panel' },
      make('div', { class: 'panel-head' },
        make('div', {},
          make('h2', { text: '状态记录' }),
          make('p', { class: 'panel-sub', text: '按开始时间倒序排列；未结束的状态显示为进行中。' }))),
      listStatus,
      listEl));
  ctx.container.append(page);

  function renderTimeline(states, now) {
    clearNode(timelineWrap);
    const sorted = [...states].sort((a, b) => finiteNumber(a.startAt) - finiteNumber(b.startAt));
    if (!sorted.length) return;
    const firstStart = finiteNumber(sorted[0].startAt) ?? now;
    let lastEnd = firstStart;
    const segments = [];
    for (const state of sorted) {
      const start = finiteNumber(state.startAt);
      if (start === null) continue;
      const end = finiteNumber(state.endAt) ?? now;
      const duration = Math.max(1, end - start);
      lastEnd = Math.max(lastEnd, end);
      const meta = stateMeta(state.state);
      segments.push({ state, meta, start, end, duration });
    }
    const total = Math.max(1, lastEnd - firstStart);
    const bar = make('div', {
      class: 'state-bar', role: 'img',
      'aria-label': '车辆状态时间线，从 ' + formatDateTime(firstStart) + ' 到 ' + formatDateTime(lastEnd),
    });
    for (const segment of segments) {
      const node = make('span', { class: 'state-seg ' + segment.meta.className });
      // 按真实起止时间百分比定位，不设最小宽度与间隔；段数再多也不会把末尾进行中段挤出可视区。
      const startPct = Math.min(100, Math.max(0, ((segment.start - firstStart) / total) * 100));
      const endPct = Math.min(100, Math.max(startPct, ((segment.end - firstStart) / total) * 100));
      node.style.left = startPct.toFixed(4) + '%';
      node.style.width = (endPct - startPct).toFixed(4) + '%';
      const endText = finiteNumber(segment.state.endAt) === null ? '进行中' : formatDateTime(segment.state.endAt);
      node.setAttribute('title', segment.meta.label + ' · ' + formatDateTime(segment.state.startAt) + ' – ' + endText);
      bar.append(node);
    }
    timelineWrap.append(
      bar,
      make('div', { class: 'timeline-bounds' },
        make('span', { text: formatDateTime(firstStart) }),
        make('span', { text: formatDateTime(lastEnd) })));
  }

  function renderSummary(states, now) {
    clearNode(summaryEl);
    const stats = new Map();
    for (const state of states) {
      const key = state.state;
      const entry = stats.get(key) || { count: 0, duration: 0, ongoing: false };
      entry.count += 1;
      const start = finiteNumber(state.startAt) ?? now;
      const end = finiteNumber(state.endAt);
      entry.duration += Math.max(0, (end ?? now) - start);
      if (end === null) entry.ongoing = true;
      stats.set(key, entry);
    }
    for (const stateKey of STATE_ORDER) {
      const meta = STATE_META[stateKey];
      const entry = stats.get(stateKey) || { count: 0, duration: 0, ongoing: false };
      summaryEl.append(make('article', { class: 'stat-card state-card ' + meta.className },
        make('div', { class: 'stat-label' },
          make('span', { class: 'swatch ' + meta.className }),
          meta.label),
        make('strong', { class: 'stat-value', text: formatCount(entry.count) + ' 段' }),
        make('div', { class: 'stat-sub' },
          make('span', { text: '累计 ' + formatDurationMin(entry.duration / 60000) + (entry.ongoing ? '（含进行中）' : '') }))));
    }
  }

  function renderList(states, now) {
    clearNode(listEl);
    const sorted = [...states].sort((a, b) => finiteNumber(b.startAt) - finiteNumber(a.startAt));
    if (!sorted.length) {
      listEl.append(emptyCard('还没有车辆状态记录', '车辆采样后，状态时间线会显示在这里。'));
      return;
    }
    const rows = sorted.map(state => {
      const meta = stateMeta(state.state);
      const start = finiteNumber(state.startAt);
      const end = finiteNumber(state.endAt);
      const ongoing = end === null;
      const duration = (ongoing ? now : end) - (start ?? now);
      return [
        { index: 0, content: badge(meta.label, meta.className + '-badge') },
        { index: 1, content: formatDateTime(start) },
        { index: 2, content: ongoing ? badge('进行中', 'ongoing') : formatDateTime(end) },
        { index: 3, content: (ongoing ? '进行中 · ' : '') + formatDurationMin(duration / 60000) },
      ];
    });
    listEl.append(responsiveTable(
      [{ label: '状态' }, { label: '开始时间' }, { label: '结束时间' }, { label: '时长' }],
      rows,
    ));
  }

  async function loadStates() {
    setPageAlert(alertEl, '');
    showMessage(noticeEl, '');
    listStatus.textContent = '正在加载车辆状态…';
    listStatus.hidden = false;
    clearNode(summaryEl);
    clearNode(timelineWrap);
    clearNode(listEl);
    try {
      const data = await api('/api/vehicle-states');
      if (!ctx.alive()) return;
      const states = Array.isArray(data.states) ? data.states : [];
      const now = Date.now();
      if (!states.length) {
        listStatus.textContent = '暂无状态记录';
        clearNode(summaryEl);
        clearNode(timelineWrap);
        timelineWrap.append(emptyCard('暂无状态时间线', '车辆采样后会自动生成状态时间线。'));
        clearNode(listEl);
        listEl.append(emptyCard('还没有车辆状态记录', '车辆采样后，状态列表会显示在这里。'));
        return;
      }
      listStatus.textContent = '共 ' + states.length + ' 段状态';
      renderTimeline(states, now);
      renderSummary(states, now);
      renderList(states, now);
    } catch (error) {
      if (!ctx.alive()) return;
      setPageAlert(alertEl, error);
      listStatus.textContent = '加载失败';
      const retry = () => { void loadStates(); };
      clearNode(summaryEl);
      clearNode(timelineWrap);
      timelineWrap.append(emptyCard('无法加载状态时间线', '请重试加载车辆状态。'));
      clearNode(listEl);
      listEl.append(retryCard('无法加载车辆状态', errorMessage(error), retry));
    }
  }

  await loadStates();
}

/* ---------- Updates page ---------- */

async function renderUpdatesPage(ctx, options = {}) {
  const embedded = Boolean(options.embedded);
  const alertEl = alertBox();
  const noticeEl = noticeBox();
  const listStatus = make('p', { class: 'status-line', role: 'status', text: '正在加载软件更新…' });
  const summaryEl = make('div', { class: 'update-summary' });
  const timelineEl = make('ol', { class: 'timeline' });

  const page = make('div', { class: 'page' + (embedded ? ' embedded' : '') },
    pageHeader('软件更新', '车机升级过哪些版本，每个版本更新了什么。', {
      onRefresh: embedded ? null : requestRefresh,
      headingTag: embedded ? 'h2' : 'h1',
    }),
    alertEl,
    noticeEl,
    summaryEl,
    make('section', { class: 'panel' },
      make('div', { class: 'panel-head' },
        make('div', {},
          make('h2', { text: '版本时间线' }),
          make('p', { class: 'panel-sub', text: '新的在前。更新内容自动取自蔚来的官方公告；有些小版本没有公告，可以自己添加。同一版本的几辆车共用一份。' }))),
      listStatus,
      timelineEl));
  ctx.container.append(page);

  const nameOf = entry => entry.name || entry.version || '未知版本';

  function openNoteDialog(entry) {
    const linkInput = make('input', { type: 'url', maxlength: '1000', placeholder: 'https://', value: entry.note?.link || '' });
    const textInput = make('textarea', { class: 'note-input', maxlength: '20000', rows: '12', placeholder: '把 APP 里的更新内容粘贴到这里，会按标题和条目排好。' });
    textInput.value = entry.note?.text || '';
    const errorEl = alertBox();
    const cancelBtn = make('button', { type: 'button', class: 'btn', text: '取消' });
    const submitBtn = make('button', { type: 'submit', class: 'btn primary', text: '保存' });
    const closeBtn = make('button', { type: 'button', class: 'btn ghost', text: '关闭', 'aria-label': '关闭对话框' });
    const save = event => {
      event.preventDefault();
      if (submitBtn.disabled) return;
      submitBtn.disabled = true;
      showMessage(errorEl, '');
      const note = { text: textInput.value, link: linkInput.value };
      api('/api/software-updates', { method: 'PUT', body: JSON.stringify({ version: entry.version, note }) }).then(async () => {
        if (!ctx.alive()) return;
        dialog.close();
        await loadUpdates();
        if (ctx.alive()) showMessage(noticeEl, note.text.trim() || note.link.trim() ? '已保存 ' + nameOf(entry) + ' 的更新内容' : '已清空 ' + nameOf(entry) + ' 的更新内容');
      }).catch(error => {
        if (!ctx.alive()) return;
        submitBtn.disabled = false;
        showMessage(errorEl, errorMessage(error));
      });
    };
    const dialog = make('dialog', { class: 'modal', 'aria-label': nameOf(entry) + ' 的更新内容' },
      make('div', { class: 'modal-body' },
        make('div', { class: 'modal-head' }, make('h2', { text: nameOf(entry) + ' 的更新内容' }), closeBtn),
        make('form', { class: 'dialog-form', novalidate: true, on: { submit: save } },
          field('更新内容', textInput),
          field('文章链接（选填）', linkInput, '没有文字时可以只填链接。两项都清空后保存，就会删除；有官方公告时恢复为公告。'),
          errorEl,
          make('div', { class: 'form-actions' }, cancelBtn, submitBtn))));
    for (const button of [closeBtn, cancelBtn]) button.addEventListener('click', () => dialog.close());
    dialog.addEventListener('close', () => dialog.remove());
    ctx.container.append(dialog);
    dialog.showModal();
    textInput.focus();
  }

  function noteSection(entry, open) {
    const editBtn = text => make('button', { type: 'button', class: 'btn needs-operate', text, on: { click: () => openNoteDialog(entry) } });
    if (!entry.note) {
      return make('div', { class: 'release-note empty' }, make('span', { text: '还没有更新内容' }), editBtn('添加更新内容'));
    }
    const body = [];
    let list = null;
    for (const { kind, text, level } of noteBlocks(entry.note.text)) {
      if (kind === 'item') {
        if (!list) body.push(list = make('ul'));
        list.append(make('li', { text }));
      } else {
        list = null;
        body.push(make(kind === 'heading' ? 'h' + (3 + (level || 1)) : 'p', { text }));
      }
    }
    return make('details', { class: 'release-note', open },
      make('summary', { text: '更新内容' }),
      body,
      make('div', { class: 'release-note-foot' },
        entry.note.link ? make('a', { href: entry.note.link, target: '_blank', rel: 'noreferrer', text: entry.noteByNio ? '查看蔚来官方公告' : '查看原文' }) : null,
        editBtn('编辑')));
  }

  /** 升级前后 30 天的电耗。前后跑的路和天气不同，所以另给出相同车速下的变化 */
  function changeSection({ before, after, sameSpeed }) {
    const part = ({ per100, km, trips }) => formatNumber(per100, 1) + ' kWh（' + trips + ' 段行程，' + formatNumber(km, 0) + ' km）';
    const change = Math.abs(sameSpeed ?? 0) < 1 ? '基本没有变化' : (sameSpeed > 0 ? '多用 ' : '少用 ') + formatNumber(Math.abs(sameSpeed), 0) + '%';
    return make('div', { class: 'update-change' },
      make('h4', { text: '升级前后的百公里电耗' }),
      makeKv([
        ['升级前 30 天', part(before)],
        ['升级后 30 天', part(after)],
        ...(sameSpeed === null ? [] : [['相同车速下行驶用电', change]]),
      ]),
      make('p', { class: 'chart-note', text: '数据来自蔚来的行程记录，不含 5 km 以下的行程。行驶用电不含空调和座舱设备；气温低时行驶本身也更费电，这部分没有扣除。' }));
  }

  function versionCard(entry, { current = false, rows, open = false, change }) {
    return make('li', { class: 'timeline-item' + (current ? ' current' : '') },
      make('article', { class: 'update-card' },
        make('div', { class: 'update-card-head' },
          make('h3', { text: nameOf(entry) }),
          current ? badge('当前版本', 'kind-charge') : null),
        makeKv(rows),
        change ? changeSection(change) : null,
        noteSection(entry, open),
        entry.name ? make('p', { class: 'raw-version', text: '完整版本号 ' + entry.version }) : null));
  }

  async function loadUpdates() {
    setPageAlert(alertEl, '');
    showMessage(noticeEl, '');
    listStatus.textContent = '正在加载软件更新…';
    listStatus.hidden = false;
    timelineEl.classList.remove('is-empty');
    clearNode(timelineEl);
    clearNode(summaryEl);
    try {
      // 没有电耗数据时照常显示版本
      const [data, energy] = await Promise.all([api('/api/software-updates'), api('/api/trip-energy').catch(() => null)]);
      if (!ctx.alive()) return;
      const changes = energy?.energy ? updateChanges(energy.energy) : [];
      const installed = version => energy?.energy?.updates.find(entry => entry.version === version)?.at;
      const updates = Array.isArray(data.updates) ? data.updates : [];
      const earlier = Array.isArray(data.earlier) ? data.earlier : [];
      if (!updates.length && !earlier.length) {
        listStatus.textContent = '暂无软件更新记录';
        timelineEl.classList.add('is-empty');
        timelineEl.append(make('li', { class: 'timeline-empty' },
          emptyCard('还没有软件更新记录', '车辆上报新的软件版本后会显示在这里。')));
        return;
      }
      listStatus.textContent = '共 ' + (updates.length + earlier.length) + ' 个版本';
      const sorted = [...updates].sort((a, b) => (finiteNumber(b.startAt) ?? 0) - (finiteNumber(a.startAt) ?? 0));
      sorted.forEach((update, index) => {
        const ongoing = update.endAt === null || update.endAt === undefined;
        // 最早的一条是开始记录时已有的版本，车辆没有报告安装时间时，不知道是哪天装上的
        const startAt = index === sorted.length - 1 ? installed(update.version) : update.startAt;
        const used = formatDurationMin(((ongoing ? Date.now() : update.endAt) - (startAt ?? update.startAt)) / 60000);
        if (index === 0) {
          summaryEl.append(make('article', { class: 'stat-card' },
            make('div', { class: 'stat-label', text: lookingBack() ? '最后的版本' : '当前版本' }),
            make('strong', { class: 'stat-value version-value', text: nameOf(update) }),
            make('div', { class: 'stat-sub' },
              make('span', { text: (startAt ? '已使用 ' : '至少已使用 ') + used }))));
        }
        timelineEl.append(versionCard(update, {
          current: ongoing,
          open: index === 0,
          change: changes.find(entry => entry.version === update.version),
          rows: [
            ['蔚来发布', formatDate(update.releasedAt)],
            ['换上新版', startAt ? formatDateTime(startAt) : '记录开始时已是这个版本'],
            ['使用时长', (startAt ? '' : '至少 ') + used],
          ],
        }));
      });
      for (const release of earlier) {
        timelineEl.append(versionCard(release, {
          rows: [['蔚来发布', formatDate(release.releasedAt)], ['使用时间', '早于开始记录，没有数据']],
        }));
      }
    } catch (error) {
      if (!ctx.alive()) return;
      setPageAlert(alertEl, error);
      listStatus.textContent = '加载失败';
      clearNode(summaryEl);
      timelineEl.classList.add('is-empty');
      clearNode(timelineEl);
      timelineEl.append(make('li', { class: 'timeline-empty' },
        retryCard('无法加载软件更新', errorMessage(error), () => { void loadUpdates(); })));
    }
  }

  await loadUpdates();
}

/* ---------- Log page (legacy alias) ---------- */

async function renderLogPage(ctx) {
  const statesSlot = make('div', { class: 'page-part' });
  const updatesSlot = make('div', { class: 'page-part' });
  const page = make('div', { class: 'page log-page' },
    pageHeader('车辆日志', '车辆状态时间线与软件版本更新记录。', { onRefresh: requestRefresh }),
    statesSlot,
    updatesSlot);
  ctx.container.append(page);
  await Promise.all([
    renderStatesPage({ ...ctx, container: statesSlot }, { embedded: true }),
    renderUpdatesPage({ ...ctx, container: updatesSlot }, { embedded: true }),
  ]);
}

/* ---------- Geofences page ---------- */

function parseGeofenceInput(values) {
  const name = values.name.trim();
  if (name.length < 1 || name.length > 80) return { error: '请输入 1 到 80 个字符的围栏名称' };
  const lat = values.lat.trim() === '' ? Number.NaN : Number(values.lat);
  if (!Number.isFinite(lat) || lat < -90 || lat > 90) return { error: '纬度必须是 -90 到 90 之间的数字' };
  const lng = values.lng.trim() === '' ? Number.NaN : Number(values.lng);
  if (!Number.isFinite(lng) || lng < -180 || lng > 180) return { error: '经度必须是 -180 到 180 之间的数字' };
  const radiusM = values.radiusM.trim() === '' ? Number.NaN : Number(values.radiusM);
  if (!Number.isFinite(radiusM) || radiusM <= 0 || radiusM > 100000) {
    return { error: '半径必须大于 0 且不超过 100000 米' };
  }
  const parseRate = raw => {
    const text = raw.trim();
    if (text === '') return 0;
    const number = Number(text);
    return Number.isFinite(number) && number >= 0 && number <= 100000 ? number : null;
  };
  const costPerKwh = parseRate(values.costPerKwh);
  const costPerMinute = parseRate(values.costPerMinute);
  const sessionFee = parseRate(values.sessionFee);
  if (costPerKwh === null || costPerMinute === null || sessionFee === null) {
    return { error: '费率必须是 0 到 100000 之间的数字' };
  }
  const tariffs = [];
  for (const [index, tariff] of values.tariffs.entries()) {
    const label = '第 ' + (index + 1) + ' 版电价';
    const price = parseRate(tariff.costPerKwh);
    if (price === null) return { error: label + '的电费必须是 0 到 100000 之间的数字' };
    const periods = [];
    for (const input of tariff.periods) {
      // 时间框无法输入 24:00，结束填 00:00 即当天结束
      const period = { ...input, end: input.end === '00:00' ? '24:00' : input.end };
      const periodPrice = period.costPerKwh.trim() === '' ? null : parseRate(period.costPerKwh);
      if (!period.start || !period.end || periodPrice === null) return { error: label + '有时段没有填完整' };
      if (period.start === period.end) return { error: label + '有时段的开始和结束时间相同' };
      periods.push({ ...period, costPerKwh: periodPrice });
    }
    if (tariffs.some(other => (other.from || '') === tariff.from)) return { error: '每版电价的生效日期不能相同' };
    tariffs.push({ ...(tariff.from ? { from: tariff.from } : {}), costPerKwh: price, periods });
  }
  const parking = {};
  for (const [name, label] of PARKING_FIELDS) {
    const number = parseRate(values.parking[name]);
    if (number === null || (name.endsWith('Minutes') && (number > 1440 || !Number.isInteger(number)))) {
      return { error: '停车规则的“' + label + '”不正确' };
    }
    parking[name] = number;
  }
  if (parking.stepPrice > 0 && !parking.stepMinutes) return { error: '请填写停车的计费单位（分钟）' };
  const hasParking = parking.stepPrice > 0 || parking.entryFee > 0 || parking.monthlyFee > 0;
  if (values.notes.length > 500) return { error: '备注过长' };
  const notes = values.notes.trim();
  return {
    payload: {
      name,
      lat,
      lng,
      radiusM,
      costPerKwh,
      costPerMinute,
      sessionFee,
      tariffs,
      parking: hasParking ? parking : null,
      notify: values.notify,
      notes: notes ? notes : null,
    },
  };
}

const PARKING_SHOWN = 50;
const TARIFF_DAYS = [['all', '每天'], ['weekday', '工作日'], ['weekend', '周末']];

/** 分时电价编辑器：若干版电价，每版一个生效日期、一个基础电费和若干时段 */
function tariffEditor(initial) {
  const versions = make('div', { class: 'tariff-list' });
  const price = (value, label) => make('input', {
    type: 'number', step: '0.0001', min: '0', max: '100000', inputmode: 'decimal', placeholder: '元/度', 'aria-label': label, value: value ?? '',
  });

  function addPeriod(list, period = {}) {
    const row = make('div', { class: 'tariff-period' },
      make('select', { 'aria-label': '适用日期', value: period.days || 'all' },
        TARIFF_DAYS.map(([value, text]) => make('option', { value, text }))),
      make('input', { type: 'time', 'aria-label': '开始时间', value: period.start || '22:00' }),
      make('span', { text: '至' }),
      make('input', { type: 'time', 'aria-label': '结束时间', value: period.end === '24:00' ? '00:00' : period.end || '08:00' }),
      price(period.costPerKwh, '时段电费（元/度）'),
      make('button', { type: 'button', class: 'btn ghost', text: '删除', 'aria-label': '删除时段', on: { click: () => row.remove() } }));
    list.append(row);
  }

  function addVersion(tariff = {}) {
    const periods = make('div', { class: 'tariff-periods' });
    const box = make('section', { class: 'tariff-version' },
      make('div', { class: 'form-grid' },
        field('生效日期', make('input', { type: 'date', name: 'from', value: tariff.from || '' }), '留空表示一直有效'),
        field('其他时间电费（元/度）', make('input', {
          type: 'number', name: 'base', step: '0.0001', min: '0', max: '100000', inputmode: 'decimal', value: tariff.costPerKwh ?? '',
        }))),
      periods,
      make('div', { class: 'card-actions' },
        make('button', { type: 'button', class: 'btn', text: '添加时段', on: { click: () => addPeriod(periods) } }),
        make('button', { type: 'button', class: 'btn ghost', text: '删除这版电价', on: { click: () => box.remove() } })));
    for (const period of tariff.periods || []) addPeriod(periods, period);
    if (!tariff.periods) addPeriod(periods);
    versions.append(box);
  }

  for (const tariff of initial || []) addVersion(tariff);
  return {
    node: make('fieldset', { class: 'tariff-editor' },
      make('legend', { text: '分时电价（可选）' }),
      make('p', { class: 'field-hint', text: '设置后代替上面的电费。调价时新增一版并填写生效日期，之前的账单不变。工作日和周末按当天日期判断，不含法定节假日。全天填 00:00 至 00:00；时段重叠时以排在前面的为准。' }),
      versions,
      make('button', { type: 'button', class: 'btn', text: '添加一版电价', on: { click: () => addVersion() } })),
    read: () => [...versions.children].map(box => ({
      from: box.querySelector('[name="from"]').value,
      costPerKwh: box.querySelector('[name="base"]').value,
      periods: [...box.querySelectorAll('.tariff-period')].map(row => {
        const [start, end, cost] = [...row.querySelectorAll('input')].map(input => input.value);
        return { days: row.querySelector('select').value, start, end, costPerKwh: cost };
      }),
    })),
  };
}

/** 字段名、标签、说明 */
const PARKING_FIELDS = [
  ['freeMinutes', '免费时长（分钟）', '超过后才开始计费'],
  ['stepMinutes', '计费单位（分钟）', '不足一个单位按一个单位算'],
  ['stepPrice', '每单位价格（元）', ''],
  ['entryFee', '入场费（元）', '超过免费时长后每次收一次'],
  ['dailyCap', '每 24 小时封顶（元）', '不含入场费；0 表示不封顶'],
  ['monthlyFee', '月租（元）', '填写后不再按次计费，当月停过就记一次'],
];

function parkingEditor(rule) {
  const inputs = Object.fromEntries(PARKING_FIELDS.map(([name]) => [name, make('input', {
    type: 'number', name: 'parking-' + name, min: '0', step: name.endsWith('Minutes') ? '1' : '0.01', inputmode: 'decimal',
    value: rule?.[name] || '', placeholder: '0',
  })]));
  return {
    node: make('fieldset', { class: 'tariff-editor parking-editor' },
      make('legend', { text: '停车费（可选）' }),
      make('div', { class: 'form-grid' }, PARKING_FIELDS.map(([name, label, hint]) => field(label, inputs[name], hint)))),
    read: () => Object.fromEntries(PARKING_FIELDS.map(([name]) => [name, inputs[name].value])),
  };
}

function parkingSummary(rule) {
  if (rule.monthlyFee > 0) return '月租 ' + formatCost(rule.monthlyFee);
  return [
    rule.freeMinutes > 0 ? '前 ' + rule.freeMinutes + ' 分钟免费' : '',
    rule.entryFee > 0 ? '入场 ' + formatCost(rule.entryFee) : '',
    rule.stepPrice > 0 ? '每 ' + rule.stepMinutes + ' 分钟 ' + formatCost(rule.stepPrice) : '',
    rule.dailyCap > 0 ? '封顶 ' + formatCost(rule.dailyCap) : '',
  ].filter(Boolean).join('；');
}

function tariffSummary(tariffs) {
  const today = new Intl.DateTimeFormat('sv-SE', { timeZone: 'Asia/Shanghai' }).format(new Date());
  const current = tariffs.filter(tariff => !tariff.from || tariff.from <= today).pop();
  if (!current) return tariffs[0].from + ' 起生效';
  return ['其他时间 ' + formatCost(current.costPerKwh), ...current.periods.map(period =>
    (period.days === 'all' ? '' : TARIFF_DAYS.find(([value]) => value === period.days)[1] + ' ')
      + period.start + '–' + period.end + ' ' + formatCost(period.costPerKwh))].join('；');
}

/** 拖动地图选位置：正中的圆点就是围栏中心，圆圈是半径。选好的坐标写进输入框，改输入框时地图跟着移动 */
function locationPicker(latInput, lngInput, radiusInput) {
  // 还没有坐标时显示全国
  const view = { ...toWorld(35, 105), zoom: 4 };
  const images = new Map();
  const tiles = make('div', { class: 'pick-tiles', 'aria-hidden': 'true' });
  const ring = make('i', { class: 'pick-ring', 'aria-hidden': 'true' });
  const zoomButton = (text, label, by) => make('button', { type: 'button', class: 'btn', text, 'aria-label': label, on: { click: () => zoom(by) } });
  const map = make('div', { class: 'pick-map', tabindex: '0', role: 'group', 'aria-label': '在地图上选择围栏中心，可以拖动，或按方向键移动' },
    tiles, ring, make('i', { class: 'pick-pin', 'aria-hidden': 'true' }),
    make('div', { class: 'pick-zoom' }, zoomButton('+', '放大', 1), zoomButton('−', '缩小', -1)),
    make('small', { text: '© 高德地图' }));

  const draw = () => {
    const [width, height, size] = [map.clientWidth, map.clientHeight, 256 * 2 ** view.zoom];
    const used = new Set();
    for (const { x, y, url } of tilesFor(view.x * size - width / 2, view.y * size - height / 2, width, height, view.zoom)) {
      used.add(url);
      if (!images.has(url)) {
        images.set(url, make('img', { src: url, alt: '', draggable: 'false' }));
        tiles.append(images.get(url));
      }
      images.get(url).style.transform = 'translate(' + Math.round(x) + 'px,' + Math.round(y) + 'px)';
    }
    for (const [url, image] of images) if (!used.has(url)) { image.remove(); images.delete(url); }
    const radius = Number(radiusInput.value);
    const across = radius > 0 && latInput.value ? 2 * metersToPixels(radius, fromWorld(view.x, view.y).lat, view.zoom) : 0;
    ring.style.width = ring.style.height = across + 'px';
  };
  const zoom = by => { view.zoom = Math.max(4, Math.min(18, view.zoom + by)); draw(); };
  const move = (dx, dy) => {
    const size = 256 * 2 ** view.zoom;
    view.x += dx / size;
    view.y += dy / size;
    const { lat, lng } = fromWorld(view.x, view.y);
    latInput.value = lat.toFixed(6);
    lngInput.value = lng.toFixed(6);
    draw();
  };
  const show = () => {
    const [lat, lng] = [latInput, lngInput].map(input => input.value.trim() === '' ? NaN : Number(input.value));
    if (!(Math.abs(lat) <= 85 && Math.abs(lng) <= 180)) return;
    Object.assign(view, toWorld(lat, lng));
    if (view.zoom < 10) view.zoom = 16;
    draw();
  };

  let drag = null;
  map.addEventListener('pointerdown', event => {
    if (event.button || event.target.closest('button')) return;
    drag = { x: event.clientX, y: event.clientY, moved: false };
    map.setPointerCapture(event.pointerId);
  });
  map.addEventListener('pointermove', event => {
    if (!drag) return;
    const [dx, dy] = [drag.x - event.clientX, drag.y - event.clientY];
    if (!drag.moved && Math.hypot(dx, dy) < 4) return;
    drag = { x: event.clientX, y: event.clientY, moved: true };
    move(dx, dy);
  });
  map.addEventListener('pointerup', event => {
    // 没有拖动就是点选，把点到的位置移到正中
    if (drag && !drag.moved) {
      const box = map.getBoundingClientRect();
      move(event.clientX - box.left - box.width / 2, event.clientY - box.top - box.height / 2);
    }
    drag = null;
  });
  map.addEventListener('pointercancel', () => { drag = null; });
  map.addEventListener('keydown', event => {
    const step = { ArrowLeft: [-40, 0], ArrowRight: [40, 0], ArrowUp: [0, -40], ArrowDown: [0, 40] }[event.key];
    if (!step || event.target !== map) return;
    event.preventDefault();
    move(...step);
  });
  for (const input of [latInput, lngInput]) input.addEventListener('input', show);
  radiusInput.addEventListener('input', draw);
  new ResizeObserver(draw).observe(map);
  show();
  return { node: map, show };
}

async function renderGeofencesPage(ctx) {
  const alertEl = alertBox();
  const noticeEl = noticeBox();
  const listStatus = make('p', { class: 'status-line', role: 'status', text: '正在加载地理围栏…' });
  const listEl = make('div', { class: 'geofence-grid' });
  const parkingEl = make('section', { class: 'panel', hidden: true });
  const newButton = make('button', { type: 'button', class: 'btn primary needs-operate', text: '新建围栏' });
  let activeDialog = null;

  function closeActiveDialog() {
    if (activeDialog && activeDialog.isConnected) activeDialog.close();
    activeDialog = null;
  }

  const page = make('div', { class: 'page' },
    pageHeader('地理围栏', '围栏内发生的充电或换电记录会按费率估算费用；坐标为 WGS-84。', {
      onRefresh: requestRefresh,
      actions: [newButton],
    }),
    alertEl,
    noticeEl,
    make('section', { class: 'panel' },
      make('div', { class: 'panel-head' },
        make('div', {},
          make('h2', { text: '围栏列表' }),
          make('p', { class: 'panel-sub', text: '费用计算为叠加式：电量费 + 时长费 + 单次服务费。' }))),
      listStatus,
      listEl),
    parkingEl);
  ctx.container.append(page);

  async function loadParking(fences) {
    parkingEl.hidden = !fences.some(fence => fence.parking);
    if (parkingEl.hidden) return;
    const { parking } = await api('/api/parking');
    if (!ctx.alive()) return;
    const shown = parking.records.slice(0, PARKING_SHOWN);
    const months = Object.entries(parking.months).sort().reverse();
    parkingEl.replaceChildren(
      make('div', { class: 'panel-head' }, make('div', {},
        make('h2', { text: '停车记录' }),
        make('p', { class: 'panel-sub', text: '按两段行驶之间的停留估算，修改规则后全部重算。标注“约”的，是没有采到前后行驶，实际可能更长。' }))),
      make('p', { class: 'status-line', text: months.length
        ? months.slice(0, 3).map(([month, cost]) => month + ' ' + formatCost(cost)).join('；')
        : '还没有落在这些围栏内的停车' }),
      shown.length ? responsiveTable(
        [{ label: '地点' }, { label: '开始' }, { label: '结束' }, { label: '时长', align: 'right' }, { label: '费用', align: 'right' }],
        shown.map(record => [
          { index: 0, content: record.geofenceName },
          { index: 1, content: formatDateTime(record.startAt) },
          { index: 2, content: record.endAt === null ? '停放中' : formatDateTime(record.endAt) },
          { index: 3, content: (record.approximate ? '约 ' : '') + formatDurationMin(record.minutes) },
          { index: 4, content: record.rented ? '月租' : formatCost(record.cost) },
        ])) : '',
      parking.records.length > shown.length
        ? make('p', { class: 'panel-sub', text: '只显示最近 ' + PARKING_SHOWN + ' 条，共 ' + parking.records.length + ' 条。' }) : '');
  }

  function openGeofenceDialog(fence) {
    closeActiveDialog();
    const editing = Boolean(fence);
    const nameInput = make('input', {
      type: 'text', name: 'name', maxlength: '80', required: true,
      value: fence?.name || '', placeholder: '如 家附近充电站',
    });
    const latInput = make('input', {
      type: 'number', name: 'lat', step: 'any', required: true, inputmode: 'decimal',
      value: fence?.lat ?? '', placeholder: '如 31.2304',
    });
    const lngInput = make('input', {
      type: 'number', name: 'lng', step: 'any', required: true, inputmode: 'decimal',
      value: fence?.lng ?? '', placeholder: '如 121.4737',
    });
    const radiusInput = make('input', {
      type: 'number', name: 'radiusM', step: 'any', required: true, inputmode: 'decimal',
      value: fence?.radiusM ?? '200', placeholder: '如 200',
    });
    const kwhInput = make('input', {
      type: 'number', name: 'costPerKwh', step: '0.01', min: '0', max: '100000',
      inputmode: 'decimal', value: fence?.costPerKwh ?? '0',
    });
    const minuteInput = make('input', {
      type: 'number', name: 'costPerMinute', step: '0.01', min: '0', max: '100000',
      inputmode: 'decimal', value: fence?.costPerMinute ?? '0',
    });
    const feeInput = make('input', {
      type: 'number', name: 'sessionFee', step: '0.01', min: '0', max: '100000',
      inputmode: 'decimal', value: fence?.sessionFee ?? '0',
    });
    const notesInput = make('textarea', {
      name: 'notes', maxlength: '500', rows: '3', placeholder: '可选备注，最多 500 字',
    });
    notesInput.value = fence?.notes || '';
    const picker = locationPicker(latInput, lngInput, radiusInput);
    const tariffs = tariffEditor(fence?.tariffs);
    const parking = parkingEditor(fence?.parking);
    const notifyInput = make('input', { type: 'checkbox', name: 'notify' });
    notifyInput.checked = Boolean(fence?.notify);
    const errorEl = make('div', { class: 'alert', role: 'alert', hidden: true });
    const cancelBtn = make('button', { type: 'button', class: 'btn', text: '取消' });
    const submitBtn = make('button', { type: 'submit', class: 'btn primary', text: editing ? '保存修改' : '创建围栏' });
    let busy = false;

    const form = make('form', {
      class: 'dialog-form', novalidate: true,
      on: { submit: event => {
        event.preventDefault();
        if (busy) return;
        const parsed = parseGeofenceInput({
          name: nameInput.value,
          lat: latInput.value,
          lng: lngInput.value,
          radiusM: radiusInput.value,
          costPerKwh: kwhInput.value,
          costPerMinute: minuteInput.value,
          sessionFee: feeInput.value,
          tariffs: tariffs.read(),
          parking: parking.read(),
          notify: notifyInput.checked,
          notes: notesInput.value,
        });
        if (parsed.error) {
          showMessage(errorEl, parsed.error);
          return;
        }
        showMessage(errorEl, '');
        busy = true;
        submitBtn.disabled = true;
        cancelBtn.disabled = true;
        submitBtn.textContent = '保存中…';
        const request = editing
          ? api('/api/geofences/' + encodeURIComponent(fence.id), { method: 'PUT', body: JSON.stringify(parsed.payload) })
          : api('/api/geofences', { method: 'POST', body: JSON.stringify(parsed.payload) });
        request.then(() => {
          if (!ctx.alive()) return;
          notifyParent('refresh-state');
          showMessage(noticeEl, editing ? '地理围栏已更新' : '地理围栏已创建');
          dialog.close();
          void loadGeofences();
        }).catch(error => {
          if (!ctx.alive()) return;
          busy = false;
          submitBtn.disabled = false;
          cancelBtn.disabled = false;
          submitBtn.textContent = editing ? '保存修改' : '创建围栏';
          showMessage(errorEl, error instanceof Error ? error.message : '保存围栏失败');
        });
      } },
    },
      picker.node,
      make('p', { class: 'field-hint', text: '拖动或点选地图，让圆点落在围栏中心；圆圈是围栏范围。' }),
      make('div', { class: 'form-grid titled' },
        field('名称', nameInput),
        field('纬度（WGS-84）', latInput, '-90 到 90'),
        field('经度（WGS-84）', lngInput, '-180 到 180'),
        field('半径（米）', radiusInput, '大于 0，最大 100000'),
        field('电费（元/度）', kwhInput, '按估算电量计费'),
        field('服务费（元/分钟）', minuteInput, '按补能时长计费'),
        field('单次服务费（元）', feeInput, '每次补能固定收取'),
        field('备注', notesInput, '最多 500 字')),
      checkboxField('到达和离开时提醒我', notifyInput, 'Mac 端发系统通知；填写了推送地址时同时推送。停车后立即提醒，行驶中需连续两次采样确认。'),
      tariffs.node,
      parking.node,
      make('p', { class: 'field-hint', text: '三项费率相加；不使用某项时填 0。修改围栏后，历史记录费用会自动重算。' }),
      errorEl,
      make('div', { class: 'form-actions' }, cancelBtn, submitBtn));

    const dialog = make('dialog', { class: 'modal', 'aria-label': editing ? '编辑地理围栏' : '新建地理围栏' },
      make('div', { class: 'modal-body' },
        make('div', { class: 'modal-head' },
          make('h2', { text: editing ? '编辑地理围栏' : '新建地理围栏' }),
          make('button', { type: 'button', class: 'btn ghost', text: '关闭', 'aria-label': '关闭对话框' })),
        form));
    const closeBtn = dialog.querySelector('.modal-head button');
    closeBtn.addEventListener('click', () => dialog.close());
    cancelBtn.addEventListener('click', () => dialog.close());
    dialog.addEventListener('close', () => {
      if (activeDialog === dialog) activeDialog = null;
      dialog.remove();
    });
    ctx.container.append(dialog);
    activeDialog = dialog;
    dialog.showModal();
    nameInput.focus();
    // 新围栏从最近的停车地点开始选，读不到时从全国地图开始
    if (!editing) api('/api/places').then(({ history }) => {
      const last = history.places.reduce((latest, place) => !latest || place.lastAt > latest.lastAt ? place : latest, null);
      if (!last || latInput.value || lngInput.value) return;
      latInput.value = last.lat.toFixed(6);
      lngInput.value = last.lng.toFixed(6);
      picker.show();
    }).catch(() => {});
  }

  function openDeleteDialog(fence) {
    closeActiveDialog();
    const errorEl = make('div', { class: 'alert', role: 'alert', hidden: true });
    const cancelBtn = make('button', { type: 'button', class: 'btn', text: '取消' });
    const deleteBtn = make('button', { type: 'button', class: 'btn danger', text: '确认删除' });
    let busy = false;

    const dialog = make('dialog', { class: 'modal', 'aria-label': '删除地理围栏' },
      make('div', { class: 'modal-body' },
        make('div', { class: 'modal-head' },
          make('h2', { text: '删除地理围栏' }),
          make('button', { type: 'button', class: 'btn ghost', text: '关闭', 'aria-label': '关闭对话框' })),
        make('p', { text: '确定删除“' + fence.name + '”吗？该围栏匹配过的补能记录会重新计算费用，历史记录不会删除。' }),
        errorEl,
        make('div', { class: 'form-actions' }, cancelBtn, deleteBtn)));
    const closeBtn = dialog.querySelector('.modal-head button');
    cancelBtn.addEventListener('click', () => dialog.close());
    closeBtn.addEventListener('click', () => dialog.close());
    deleteBtn.addEventListener('click', () => {
      if (busy) return;
      busy = true;
      cancelBtn.disabled = true;
      deleteBtn.disabled = true;
      deleteBtn.textContent = '删除中…';
      showMessage(errorEl, '');
      api('/api/geofences/' + encodeURIComponent(fence.id), { method: 'DELETE' }).then(() => {
        if (!ctx.alive()) return;
        notifyParent('refresh-state');
        showMessage(noticeEl, '地理围栏已删除');
        dialog.close();
        void loadGeofences();
      }).catch(error => {
        if (!ctx.alive()) return;
        busy = false;
        cancelBtn.disabled = false;
        deleteBtn.disabled = false;
        deleteBtn.textContent = '确认删除';
        showMessage(errorEl, error instanceof Error ? error.message : '删除围栏失败');
      });
    });
    dialog.addEventListener('close', () => {
      if (activeDialog === dialog) activeDialog = null;
      dialog.remove();
    });
    ctx.container.append(dialog);
    activeDialog = dialog;
    dialog.showModal();
    cancelBtn.focus();
  }

  function renderGeofenceCard(fence) {
    const actions = make('div', { class: 'card-actions needs-operate' });
    const editBtn = make('button', { type: 'button', class: 'btn', text: '编辑' });
    const deleteBtn = make('button', { type: 'button', class: 'btn danger', text: '删除' });
    editBtn.addEventListener('click', () => openGeofenceDialog(fence));
    deleteBtn.addEventListener('click', () => openDeleteDialog(fence));
    actions.append(editBtn, deleteBtn);
    return make('article', { class: 'card geofence-card' },
      make('h3', { text: fence.name }),
      makeKv([
        ['中心坐标（WGS-84）', formatCoord(fence.lat, fence.lng)],
        ['半径', formatNumber(fence.radiusM, 1) + ' 米'],
        ['电费', fence.tariffs?.length ? tariffSummary(fence.tariffs) : formatCost(fence.costPerKwh) + ' / kWh'],
        ['服务费', formatCost(fence.costPerMinute) + ' / 分钟'],
        ['单次服务费', formatCost(fence.sessionFee)],
        ['停车费', fence.parking ? parkingSummary(fence.parking) : '未设置'],
        ['到达和离开提醒', fence.notify ? '已开启' : '未开启'],
      ]),
      fence.notes ? make('p', { class: 'geofence-notes', text: fence.notes }) : null,
      actions);
  }

  async function loadGeofences() {
    setPageAlert(alertEl, '');
    listStatus.textContent = '正在加载地理围栏…';
    listStatus.hidden = false;
    clearNode(listEl);
    try {
      const data = await api('/api/geofences');
      if (!ctx.alive()) return;
      const fences = Array.isArray(data.geofences) ? data.geofences : [];
      clearNode(listEl);
      if (!fences.length) {
        listStatus.textContent = '暂无地理围栏';
        listEl.append(emptyCard('还没有地理围栏', '新建围栏后，落在围栏范围内的补能记录会自动按费率估算费用。'));
        return;
      }
      listStatus.textContent = '共 ' + fences.length + ' 个地理围栏';
      for (const fence of fences) listEl.append(renderGeofenceCard(fence));
      await loadParking(fences);
    } catch (error) {
      if (!ctx.alive()) return;
      setPageAlert(alertEl, error);
      listStatus.textContent = '加载失败';
      clearNode(listEl);
      listEl.append(retryCard('无法加载地理围栏', errorMessage(error), () => { void loadGeofences(); }));
    }
  }

  newButton.addEventListener('click', () => openGeofenceDialog(null));
  await loadGeofences();
}

/* ---------- Settings page ---------- */

async function renderSettingsPage(ctx) {
  const alertEl = alertBox();
  const noticeEl = noticeBox();
  const loadStatus = make('p', { class: 'status-line', role: 'status', text: '正在加载设置…' });
  const loadRetry = make('button', { type: 'button', class: 'btn', text: '重试加载设置', hidden: true });
  const loadRow = make('div', { class: 'load-row' }, loadStatus, loadRetry);

  const carError = make('div', { class: 'alert', role: 'alert', hidden: true });
  const carStatus = make('p', { class: 'form-status', role: 'status' });
  const usableInput = make('input', {
    type: 'number', name: 'usableKwh', step: 'any', min: '0', max: '1000',
    inputmode: 'decimal', placeholder: '75',
  });
  const measuredNote = make('p', { class: 'field-hint', role: 'status', hidden: true });
  const changesList = make('div', { class: 'tariff-periods' });
  const addChange = (change = {}) => {
    const row = make('div', { class: 'tariff-period' },
      make('input', { type: 'date', 'aria-label': '更换日期', value: change.from || '' }),
      make('span', { text: '起' }),
      make('input', { type: 'number', step: 'any', min: '0', max: '1000', inputmode: 'decimal', 'aria-label': '新电池可用容量（kWh）', value: change.usableKwh ?? '' }),
      make('span', { text: 'kWh' }),
      make('button', { type: 'button', class: 'btn ghost', text: '删除', 'aria-label': '删除更换记录', on: { click: () => row.remove() } }));
    changesList.append(row);
  };
  const lfpInput = make('input', { type: 'checkbox', name: 'lfpBattery' });
  const carSave = make('button', { type: 'submit', class: 'btn primary', text: '保存车辆设置', disabled: true });
  const carForm = make('form', { class: 'settings-form', novalidate: true },
    field('可用电池容量（kWh）', usableInput, '还没有蔚来的读数时，行程电耗和充电量按它计算。留空保持当前设置，默认 75 kWh。'),
    measuredNote,
    make('fieldset', { class: 'tariff-editor' },
      make('legend', { text: '换过不同容量的电池（可选）' }),
      make('p', { class: 'field-hint', text: '从更换日期起按新容量计算，之前的记录仍按原来的容量。同容量换电不用填写。' }),
      changesList,
      make('button', { type: 'button', class: 'btn', text: '添加一次更换', on: { click: () => addChange() } })),
    checkboxField('磷酸铁锂电池（LFP）', lfpInput, '「电池与续航」的充电建议会按这种电池给出。'),
    carError,
    carStatus,
    make('div', { class: 'form-actions' }, carSave));

  const page = make('div', { class: 'page' },
    pageHeader('车辆与电池', '每辆车分开保存，切换车辆后填写另一辆。', { onRefresh: requestRefresh }),
    alertEl,
    noticeEl,
    loadRow,
    make('div', { class: 'settings-grid' },
      make('section', { class: 'panel' },
        make('div', { class: 'panel-head' },
          make('div', {},
            make('h2', { text: '车辆设置' }),
            make('p', { class: 'panel-sub', text: '用于当前车辆的能耗与续航估算。' }))),
        carForm)));
  ctx.container.append(page);

  let loaded = false;
  let carBusy = false;

  function setSaveDisabled(disabled) {
    carSave.disabled = disabled || !loaded || carBusy;
  }

  function populateCar(settings) {
    const s = settings || {};
    usableInput.value = finiteNumber(s.usableKwh) === null ? '' : String(s.usableKwh);
    clearNode(changesList);
    for (const change of s.capacityChanges || []) addChange(change);
    lfpInput.checked = Boolean(s.lfpBattery);
  }

  async function loadSettings({ silent = false } = {}) {
    if (!silent) {
      setPageAlert(alertEl, '');
      showMessage(noticeEl, '');
      loadStatus.textContent = '正在加载设置…';
      loadStatus.hidden = false;
      loadRetry.hidden = true;
    }
    try {
      const carData = await api('/api/car-settings');
      if (!ctx.alive()) return false;
      populateCar(carData.settings);
      const measured = finiteNumber(carData.measuredKwh);
      measuredNote.hidden = measured === null;
      measuredNote.textContent = measured === null ? '' : '蔚来读到的当前电池约 ' + formatNumber(measured, 1) + ' kWh，已用它计算；换电后会自动更新。';
      loaded = true;
      setPageAlert(alertEl, '');
      loadStatus.textContent = '';
      loadStatus.hidden = true;
      loadRetry.hidden = true;
      setSaveDisabled(false);
      return true;
    } catch (error) {
      if (!ctx.alive()) return false;
      loaded = false;
      loadStatus.textContent = silent ? '' : '设置加载失败';
      loadStatus.hidden = Boolean(silent);
      loadRetry.hidden = false;
      setSaveDisabled(true);
      setPageAlert(alertEl, error);
      return false;
    }
  }
  loadRetry.addEventListener('click', () => { void loadSettings(); });

  carForm.addEventListener('submit', event => {
    event.preventDefault();
    if (carBusy || !loaded) return;
    showMessage(carError, '');
    carStatus.textContent = '';
    const rawUsable = usableInput.value.trim();
    const patch = {
      capacityChanges: [...changesList.children].map(row => {
        const [from, usableKwh] = [...row.querySelectorAll('input')].map(input => input.value);
        return { from, usableKwh: Number(usableKwh) };
      }),
      lfpBattery: lfpInput.checked,
    };
    if (rawUsable !== '') {
      const usableKwh = Number(rawUsable);
      if (!Number.isFinite(usableKwh) || usableKwh <= 0 || usableKwh >= 1000) {
        showMessage(carError, '可用电池容量必须大于 0 且小于 1000 kWh');
        return;
      }
      patch.usableKwh = usableKwh;
    }
    carBusy = true;
    setSaveDisabled(true);
    carSave.textContent = '保存中…';
    api('/api/car-settings', { method: 'PUT', body: JSON.stringify(patch) }).then(async () => {
      if (!ctx.alive()) return;
      notifyParent('refresh-state');
      const reloaded = await loadSettings({ silent: true });
      if (!ctx.alive()) return;
      if (reloaded) {
        carStatus.textContent = '车辆设置已保存';
        showMessage(noticeEl, '');
      } else {
        carStatus.textContent = '';
        showMessage(noticeEl, '车辆设置已保存，但设置重新加载失败，请点击“重试加载设置”。');
      }
    }).catch(error => {
      if (!ctx.alive()) return;
      showMessage(carError, error instanceof Error ? error.message : '保存车辆设置失败');
    }).finally(() => {
      if (!ctx.alive()) return;
      carBusy = false;
      carSave.textContent = '保存车辆设置';
      setSaveDisabled(false);
    });
  });

  await loadSettings();
}

/* ---------- Routing / bootstrap ---------- */

function dispatchPage(info, ctx, reset) {
  switch (info.route) {
    case 'energy':
      return renderEnergyPage(ctx, info, reset);
    case 'drives':
      return renderDrivesPage(ctx, reset);
    case 'states':
      return renderStatesPage(ctx);
    case 'updates':
      return renderUpdatesPage(ctx);
    case 'geofences':
      return renderGeofencesPage(ctx);
    case 'settings':
      return renderSettingsPage(ctx);
    case 'account':
      return renderSettingsPage(ctx);
    case 'log':
      return renderLogPage(ctx);
    case 'details':
      return renderDetailsPage(ctx);
    case 'checkin':
    case 'tasks':
      return renderLegacyFallback(ctx, info.route);
    default:
      return renderEnergyPage(ctx, { route: 'energy', source: 'energy' }, reset);
  }
}

function renderFatal(title, detail) {
  root.replaceChildren(make('div', { class: 'fatal-wrap' },
    make('section', { class: 'card fatal-card', role: 'alert' },
      make('h1', { text: title }),
      make('p', { text: detail }))));
}

function renderCrash(ctx, error) {
  if (!ctx.alive()) return;
  const message = error instanceof ApiError ? error.message : '页面加载失败，请刷新重试。';
  ctx.container.replaceChildren(make('div', { class: 'page' },
    make('section', { class: 'panel fallback-card' },
      make('h1', { text: '页面无法显示' }),
      make('div', { class: 'alert', role: 'alert', text: message }),
      make('div', { class: 'link-list' },
        make('button', {
          type: 'button', class: 'btn primary', text: '重新加载',
          on: { click: () => location.reload() },
        })))));
}

function renderCurrent(info, { reset, notifyAccount = false, scrollToTop = false }) {
  const seq = ++activeSeq;
  currentInfo = info;
  const ctx = {
    container: root,
    seq,
    alive: () => seq === activeSeq,
    route: info.route,
    source: info.source,
  };
  if (info.route === 'account' && notifyAccount) notifyParent('account');
  // 重新读取时先撑住原来的高度，内容清空后页面不会跳回顶部
  root.style.minHeight = scrollToTop ? '' : root.offsetHeight + 'px';
  root.replaceChildren();
  refreshPage = null;
  if (scrollToTop) window.scrollTo(0, 0);
  const release = () => { if (ctx.alive()) root.style.minHeight = ''; };
  let result;
  try {
    result = dispatchPage(info, ctx, reset);
  } catch (error) {
    renderCrash(ctx, error);
  }
  if (result && typeof result.catch === 'function') {
    result.catch(error => renderCrash(ctx, error)).finally(release);
  } else {
    release();
  }
}

function shouldDeferSampleRefresh() {
  if (document.querySelector('dialog.modal[open], .batch-bar:not([hidden])')) return true;
  const active = document.activeElement;
  return Boolean(active && active !== document.body && root.contains(active)
    && /^(INPUT|TEXTAREA|SELECT)$/.test(active.tagName));
}

function start() {
  if (!vehicleKey) {
    renderFatal('无法打开模块', '缺少车辆标识。请从 NIO Mate 看板重新进入此页面。');
    return;
  }
  refreshCurrentView = () => {
    if (!currentInfo) return;
    if (refreshPage) { void refreshPage(); return; }
    renderCurrent(currentInfo, { reset: false, notifyAccount: false, scrollToTop: false });
  };
  window.addEventListener('hashchange', () => {
    clearTimeout(sampleTimer);
    const raw = location.hash.slice(1);
    const info = resolveRoute(raw);
    const changed = raw !== lastRawHash;
    lastRawHash = raw;
    renderCurrent(info, { reset: changed, notifyAccount: info.route === 'account', scrollToTop: true });
  });
  window.addEventListener('message', event => {
    if (event.origin !== location.origin || event.source !== window.parent || event.data !== 'sample') return;
    if (shouldDeferSampleRefresh()) return;
    clearTimeout(sampleTimer);
    sampleTimer = setTimeout(() => refreshCurrentView(), 350);
  });
  lastRawHash = location.hash.slice(1);
  const initial = resolveRoute(lastRawHash);
  renderCurrent(initial, { reset: true, notifyAccount: initial.route === 'account', scrollToTop: false });
}

start();
