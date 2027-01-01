/* NIO Mate · Workspace modules (plain ES module, no external dependencies). */

import { locale, t } from '../i18n.js';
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
  energyTotals,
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
  takeDriveDates,
  renderDetailsPage,
  renderLegacyFallback,
  resolveRoute,
  saveInApp,
  sessionRows,
  shortAddress,
  svgEl,
  swapPrice,
  toCsv,
  toGpx,
  updateChanges,
  updateStep,
} from './core.js';
import { chargePoster, drawPoster, drivePoster, posterStyles, skinStyle } from './poster.js';
import { chargeView, powerBySoc, routeView } from './route-view.js';
import { clock, lookingBack, may } from '../access.js';

const root = document.getElementById('root');
const vehicleKey = new URLSearchParams(location.search).get('vehicle');
const desktop = new URLSearchParams(location.search).has('desktop');
if (desktop) document.documentElement.classList.add('desktop');
const PRIMARY_ROUTES = new Set(['energy', 'drives', 'states', 'updates', 'geofences', 'settings']);

/** 补能记录没有筛选时的样子，各项同下 */
function noEnergyFilters() {
  return { kind: 'all', range: '', from: '', to: '', text: '', pages: 1, scrolled: 0 };
}
/** `months` 为月度明细列出几个月；`notes` 为手机上展开了汇总的说明；`drafts` 是没有保存的费用和备注 */
const energyUi = { selectedId: null, months: 12, notes: false, open: false, listAt: 0, drafts: new Map(), ...noEnergyFilters() };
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
/** 页面上有没有填了还没保存的内容 */
let hasUnsaved = () => false;
let sampleTimer = 0;

/* ---------- Formatting ---------- */

const dateTimeFormat = new Intl.DateTimeFormat(locale, {
  timeZone: 'Asia/Shanghai',
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
  hour: '2-digit',
  minute: '2-digit',
  hourCycle: 'h23',
});
const dateFormat = new Intl.DateTimeFormat(locale, {
  timeZone: 'Asia/Shanghai',
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
});
const shortTimeFormat = new Intl.DateTimeFormat(locale, {
  timeZone: 'Asia/Shanghai',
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
    formatter = new Intl.NumberFormat(locale, { maximumFractionDigits: digits });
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
  return number === null ? '—' : '¥' + number.toLocaleString(locale, { minimumFractionDigits: Number.isInteger(Math.round(number * 100) / 100) ? 0 : 2, maximumFractionDigits: 2 });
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
  if (total < 60) return t`${total} 分钟`;
  const hours = Math.floor(total / 60);
  const minutes = total % 60;
  if (hours >= 24) {
    const days = Math.floor(hours / 24);
    const restHours = hours % 24;
    return t`${days} 天${(restHours ? t` ${restHours} 小时` : '')}`;
  }
  return t`${hours} 小时${(minutes ? t` ${minutes} 分钟` : '')}`;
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

/** 几项事实写成一行，每一项里面不换行 */
const factLine = facts => facts.map(text => text.replaceAll(' ', '\u00a0')).join('\u00a0· ');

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

/** 详情里的电量，两头都不知道时写一杠 */
function socMetric({ startSoc, endSoc }) {
  if (finiteNumber(startSoc) === null && finiteNumber(endSoc) === null) return [t`电量`, '—'];
  return [t`电量`, formatNumber(startSoc, 1) + ' → ' + formatNumber(endSoc, 1), '%'];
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

const KIND_LABEL = { charge: t`充电`, swap: t`换电` };
const SESSION_SOURCE_LABEL = { positions: t`遥测位置`, swap_order: t`换电订单`, charge_order: t`充电订单`, merged: t`合并记录`, trips: t`蔚来的行程记录` };
const CONFIDENCE_LABEL = { high: t`高置信度`, medium: t`中置信度`, low: t`低置信度` };
const STATE_META = {
  parked: { label: t`驻车`, className: 'state-parked' },
  driving: { label: t`行驶`, className: 'state-driving' },
  charging: { label: t`充电`, className: 'state-charging' },
  swap: { label: t`换电`, className: 'state-swap' },
};
const STATE_ORDER = ['parked', 'driving', 'charging', 'swap'];

function kindLabel(kind) {
  return KIND_LABEL[kind] || String(kind || t`记录`);
}

function stateMeta(state) {
  return STATE_META[state] || { label: state ? String(state) : t`未知`, className: 'state-unknown' };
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

function errorMessage(error, fallback = t`请稍后重试。`) {
  if (error instanceof Error && error.message) return error.message;
  if (typeof error === 'string' && error) return error;
  return fallback;
}

function retryCard(title, detail, onRetry, retryLabel = t`重试`) {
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
  return badge(CONFIDENCE_LABEL[confidence] || t`置信度未知`, tone);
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

/* ---------- 列表和详情 ---------- */

/** 快捷的时间范围 */
const RANGES = [['', t`全部时间`], ['7', t`近 7 天`], ['30', t`近 30 天`], ['year', t`今年`], ['custom', t`自选日期`]];
/** 一次列出多少条 */
const SHOWN = 200;

/** 今天的日期；看老伙伴时没有今天 */
const today = () => lookingBack() ? '' : dayKey(clock());

/** 几点到几点，跨过零点时写明 */
function timeSpan({ startAt, endAt }) {
  if (finiteNumber(endAt) === null) return t`${formatShortTime(startAt)} 开始`;
  const nights = Math.round((Date.parse(dayKey(endAt)) - Date.parse(dayKey(startAt))) / 86_400_000);
  const [, month, date] = dayKey(endAt).split('-').map(Number);
  return formatShortTime(startAt) + '–' + (nights === 1 ? t`次日 ` : nights ? t`${month} 月 ${date} 日 ` : '') + formatShortTime(endAt);
}

/** 按快捷的时间范围或自选日期筛选 */
function inDates(ui) {
  const { from, to } = ui.range === 'custom' ? ui : recentDates(ui.range, dayKey(clock()));
  return ({ startAt }) => (!from || dayKey(startAt) >= from) && (!to || dayKey(startAt) <= to);
}

/** 一条记录最重要的几个数字，每项是名称、数字和单位 */
const metricList = figures => make('dl', { class: 'detail-metrics' }, figures.map(([name, value, unit]) =>
  make('div', {}, make('dt', { text: name }), make('dd', {}, value, unit ? make('small', { text: ' ' + unit }) : null))));

/**
 * 列表和详情并排的页面。列表分组，快到底时接着列，上下方向键换一条；手机上列表随整页滚动，点一条后整屏看详情。
 * 车况更新后自己重新读取，只改有变化的部分：列表停在原处，曲线、地图和没有保存的内容都不动。
 *
 * `ui` 在离开页面后仍然保留：选中的 `selectedId`，列了几页 `pages`，列表滚到哪里 `scrolled`，手机上是否正在看详情 `open`，打开前页面滚到哪里 `listAt`。
 * `page` 是各个页面不同的部分：
 * - `noun` 是记录的名称，`path` 是读取一条详情的接口；
 * - `read()` 重新读取，有变化时返回 true，`all()` 给出读到的全部；
 * - `render()` 筛选后交给 `list()` 列出，`first()` 是没有选中时先看的一条；
 * - `row(item)` 是一行的内容，`groupOf(item)` 是它属于哪一组，`headOf(group)` 是组名和合计；
 * - `draw(item)` 写出详情，返回要放进去的 `nodes`、写结果的 `notice`，以及读取中、读到后和失败时怎么显示：`wait()`、`fill(data)`、`fail(card)`。没有可读的内容时 `none` 为 true；
 * - `empty()` 是没有可看的记录时详情里写什么；
 * - `pick(item, row)` 在批量选择时代替打开详情；`bare(item)` 和 `form(item)` 用来只更新表单。
 */
function recordBrowser(ctx, ui, page) {
  const alertEl = alertBox();
  const statusEl = make('p', { class: 'status-line', role: 'status' });
  const listEl = make('div', { class: 'record-list' });
  const bodyEl = make('div', { class: 'detail-body' }, statusLine(t`正在加载详情…`));
  const stepButton = (text, by) => make('button', { type: 'button', class: 'btn', text, on: { click: () => {
    const next = listed[place() + by];
    if (!next) return;
    select(next);
    window.scrollTo(0, 0);
  } } });
  const backBtn = make('button', { type: 'button', class: 'btn ghost', text: t`‹ ${page.noun}列表`, on: { click: () => close() } });
  const [newerBtn, olderBtn] = [stepButton(t`上一条`, -1), stepButton(t`下一条`, 1)];
  const detailEl = make('aside', { class: 'panel detail-panel', 'aria-label': t`${page.noun}详情` },
    make('div', { class: 'detail-bar' }, backBtn, newerBtn, olderBtn), bodyEl);
  const layout = make('div', { class: 'split-layout' },
    make('section', { class: 'panel list-panel', 'aria-label': t`${page.noun}列表` },
      make('div', { class: 'panel-head' }, statusEl, page.listTools ?? null), page.listBar ?? null, listEl),
    detailEl);

  /* 列表 */

  let listed = [];
  let rows = 0;
  let listedOn = '';
  const place = () => listed.findIndex(item => item.id === ui.selectedId);
  const rowOf = id => [...listEl.querySelectorAll('.record-row')].find(row => row.dataset.id === id);
  keepScroll(listEl, ui);

  /** 接在已经列出的后面，一次多列一页；同一组的放在一起 */
  function showRows() {
    for (const item of listed.slice(rows, ui.pages * SHOWN)) {
      const group = page.groupOf(item);
      if (listEl.lastElementChild?.dataset.group !== group) {
        const { title, note } = page.headOf(group);
        listEl.append(make('section', { class: 'record-group', dataset: { group }, 'aria-label': title },
          make('h2', { class: 'record-group-head' }, make('span', { text: title }), make('small', { text: note }))));
      }
      listEl.lastElementChild.append(make('button', {
        type: 'button', class: 'record-row', tabindex: '-1', 'aria-pressed': String(ui.chosen ? ui.chosen.has(item.id) : item.id === ui.selectedId), dataset: { id: item.id },
      }, page.row(item)));
      rows += 1;
    }
    markRow();
  }
  /** 离底部不到一屏时接着列。手机上整页一起滚动 */
  function showMore() {
    if (!ctx.alive()) return void window.removeEventListener('scroll', showMore);
    const box = narrow.matches ? document.documentElement : listEl;
    if (rows >= listed.length || opened() || box.scrollTop + 2 * box.clientHeight < box.scrollHeight) return;
    ui.pages += 1;
    showRows();
  }
  listEl.addEventListener('scroll', showMore, { passive: true });
  window.addEventListener('scroll', showMore, { passive: true });

  /** 标出正在看的一条。按 Tab 只停在它上面，上下方向键换行 */
  function markRow() {
    const items = [...listEl.querySelectorAll('.record-row')];
    const current = items.find(row => row.dataset.id === ui.selectedId) ?? items[0];
    for (const row of items) {
      row.tabIndex = row === current ? 0 : -1;
      if (!ui.chosen) row.setAttribute('aria-pressed', String(row.dataset.id === ui.selectedId));
    }
  }

  /** 列出这些记录；一条也没有时显示 `none` */
  function list(items, none) {
    const focused = listEl.contains(document.activeElement) ? document.activeElement.dataset.id : null;
    listed = items;
    listedOn = today();
    rows = 0;
    // 清空时撑住原来的高度，页面不会跳
    listEl.style.minHeight = listEl.offsetHeight + 'px';
    clearNode(listEl);
    if (items.length) {
      // 正在看的一条在后面几页时，也要列出来
      ui.pages = Math.max(ui.pages, Math.ceil((place() + 1) / SHOWN));
      showRows();
    } else listEl.append(none);
    listEl.style.minHeight = '';
    listEl.scrollTop = ui.scrolled;
    if (focused) rowOf(focused)?.focus({ preventScroll: true });
    updateBar();
  }

  /** 从列表里换一条看 */
  function select(item, { reveal = false } = {}) {
    ui.selectedId = item.id;
    if (place() >= rows) {
      ui.pages = Math.ceil((place() + 1) / SHOWN);
      showRows();
    } else markRow();
    if (!narrow.matches) rowOf(item.id)?.scrollIntoView({ block: 'nearest' });
    updateBar();
    const ready = show(item);
    if (reveal && !narrow.matches) revealDetail(detailEl, ready);
    if (ui.open && history.state?.record) history.replaceState({ record: item.id }, '');
  }
  function updateBar() {
    const at = place();
    newerBtn.disabled = at <= 0;
    olderBtn.disabled = at < 0 || at >= listed.length - 1;
  }

  listEl.addEventListener('click', event => {
    const row = event.target.closest('.record-row');
    const item = row && listed.find(({ id }) => id === row.dataset.id);
    if (!item) return;
    if (ui.chosen) return void page.pick(item, row);
    // Safari 点按钮不给焦点，方向键就不起作用
    row.focus({ preventScroll: true });
    select(item, { reveal: true });
    if (narrow.matches) open();
  });
  let turning = 0;
  listEl.addEventListener('keydown', event => {
    const by = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    const row = event.target.closest('.record-row');
    if (!by || !row || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
    event.preventDefault();
    const next = listed[listed.findIndex(({ id }) => id === row.dataset.id) + by];
    if (!next) return;
    if (!rowOf(next.id)) { ui.pages += 1; showRows(); }
    rowOf(next.id).focus();
    if (ui.chosen || narrow.matches) return;
    ui.selectedId = next.id;
    markRow();
    updateBar();
    // 按住方向键时，停下来再读取详情
    clearTimeout(turning);
    turning = setTimeout(() => { if (ctx.alive() && ui.selectedId === next.id) show(next); }, 160);
  });

  /* 手机上整屏看详情 */

  const opened = () => ui.open && narrow.matches;
  function showOpen() {
    layout.parentElement.classList.toggle('detail-open', opened());
    // 网页版的外壳收起导航
    notifyParent({ full: opened() });
  }
  /** Mac 应用没有后退，只有网页和安卓应用记一条历史，按系统的返回也回到列表 */
  function open() {
    if (!ui.open) {
      ui.listAt = window.scrollY;
      if (!desktop) {
        history.scrollRestoration = 'manual';
        history.pushState({ record: ui.selectedId }, '');
      }
    }
    ui.open = true;
    showOpen();
    window.scrollTo(0, 0);
    backBtn.focus({ preventScroll: true });
  }
  function close() {
    if (history.state?.record) history.back();
    else leave();
  }
  function leave() {
    ui.open = false;
    showOpen();
    if (!narrow.matches) return;
    window.scrollTo(0, ui.listAt);
    const row = rowOf(ui.selectedId);
    row?.focus({ preventScroll: true });
    // 看过上一条、下一条以后，列表跟到那一条
    if (row) { const { top, bottom } = row.getBoundingClientRect(); if (top < 0 || bottom > window.innerHeight) row.scrollIntoView({ block: 'center' }); }
  }
  function onBack() {
    if (!ctx.alive()) return void window.removeEventListener('popstate', onBack);
    const item = page.all().find(({ id }) => id === history.state?.record);
    if (!item) { if (ui.open) leave(); return; }
    ui.open = true;
    select(item);
    showOpen();
    window.scrollTo(0, 0);
  }
  window.addEventListener('popstate', onBack);
  layout.addEventListener('keydown', event => {
    if (event.key === 'Escape' && !event.defaultPrevented && !event.target.closest('input, select, textarea') && opened()) close();
  });
  function onWidth() {
    if (!ctx.alive()) return void narrow.removeEventListener('change', onWidth);
    showOpen();
    keepSelected();
    markRow();
    void showSelected();
  }
  narrow.addEventListener('change', onWidth);

  /* 详情 */

  let turn = 0;
  /** 正在显示的详情：`item` 是哪一条，`data` 和 `text` 是读到的内容，其余见 `draw` */
  let detail = null;

  function showNothing(cards) {
    turn += 1;
    detail = null;
    bodyEl.replaceChildren(...cards);
  }
  /** 先用列表里的内容写出标题和数字，其余读到后再补上，换一条时页面不会空一下。`known` 是已经读到的 */
  function show(item, known) {
    const mine = ++turn;
    const drawn = page.draw(item);
    detail = { item, data: null, text: '', ...known, ...drawn };
    // 没有内容的部分是 null，直接放进去会显示成文字
    bodyEl.replaceChildren(...drawn.nodes.filter(Boolean));
    if (drawn.none || known) {
      drawn.fill(known?.data ?? null);
      return Promise.resolve();
    }
    const load = async () => {
      drawn.wait();
      try {
        const data = await api(page.path + encodeURIComponent(item.id));
        if (!ctx.alive() || mine !== turn) return;
        Object.assign(detail, { data, text: JSON.stringify(data) });
        drawn.fill(data);
      } catch (error) {
        if (ctx.alive() && mine === turn) drawn.fail(retryCard(t`没有读到`, errorMessage(error), () => void load()));
      }
    };
    return load();
  }
  /** 显示选中的一条；手机上没有打开详情时不读取 */
  function showSelected() {
    if (narrow.matches && !ui.open) return showNothing([]);
    if (detail?.item.id === ui.selectedId) return undefined;
    const item = page.all().find(({ id }) => id === ui.selectedId);
    return item ? show(item) : showNothing(page.empty());
  }

  /* 读取 */

  /** 选中的一条已经不在时选第一条；手机上先不选，点了才看 */
  function keepSelected(among = page.all()) {
    if (!among.some(item => item.id === ui.selectedId)) ui.selectedId = narrow.matches ? null : page.first()?.id ?? null;
  }

  let loaded = false;
  async function load() {
    setPageAlert(alertEl, '');
    statusEl.textContent = t`正在加载${page.noun}…`;
    clearNode(listEl);
    try {
      await page.read();
      if (!ctx.alive()) return;
      loaded = true;
      // 手机上刷新网页后，回到刚才看的那一条
      if (!desktop && narrow.matches && page.all().some(({ id }) => id === history.state?.record)) Object.assign(ui, { selectedId: history.state.record, open: true, listAt: 0 });
      keepSelected();
      page.render();
      showOpen();
      await showSelected();
    } catch (error) {
      if (!ctx.alive()) return;
      setPageAlert(alertEl, error);
      statusEl.textContent = t`加载失败`;
      listEl.replaceChildren(retryCard(t`无法加载${page.noun}`, errorMessage(error), () => void load()));
      showNothing([retryCard(t`无法加载${page.noun}详情`, t`请重试。`, () => void load())]);
    }
  }

  /** `asked` 为用户点了刷新或刚保存，读取失败时要说明 */
  async function refresh(asked = false) {
    if (!loaded) return load();
    try {
      const changed = await page.read();
      if (!ctx.alive()) return;
      setPageAlert(alertEl, '');
      if (changed || listedOn !== today()) {
        keepSelected();
        page.render();
      }
      const item = page.all().find(({ id }) => id === ui.selectedId);
      if (!detail || detail.item.id !== item?.id) {
        detail = null;
        return void await showSelected();
      }
      if (JSON.stringify(item) !== JSON.stringify(detail.item)) {
        if (page.bare && page.bare(item) === page.bare(detail.item)) {
          detail.form.replaceChildren(...[page.form(item)].filter(Boolean));
          detail.item = item;
        } else await show(item, detail.data ? { data: detail.data, text: detail.text } : undefined);
      }
      // 刚结束的记录，有些内容要过一会儿才有
      if (!detail.text) return;
      const mine = turn;
      const data = await api(page.path + encodeURIComponent(item.id));
      const text = JSON.stringify(data);
      if (!ctx.alive() || mine !== turn || text === detail.text) return;
      Object.assign(detail, { data, text });
      detail.fill(data);
    } catch (error) {
      if (ctx.alive() && asked) setPageAlert(alertEl, error);
    }
  }
  refreshPage = refresh;

  /** 换了筛选条件：从头列出，选中的一条不在里面时换成第一条 */
  function refilter() {
    Object.assign(ui, { pages: 1, scrolled: 0 });
    page.render();
    listEl.scrollTop = 0;
    if (ui.chosen) return;
    keepSelected(listed);
    markRow();
    void showSelected();
  }

  return { alertEl, statusEl, layout, list, select, load, refresh, refilter, tell: message => showMessage(detail?.notice, message) };
}

/* ---------- Energy page ---------- */

/** 一次补能在哪里：换电站和围栏的名称优先，其次是短地址 */
const sessionTitle = session => session.stationName || session.geofenceName || (session.address && shortAddress(session.address)) || t`${kindLabel(session.kind)}记录`;

/** 补能记录：左边按月分组，右边是费用、曲线和依据 */
async function renderEnergyPage(ctx, info, reset) {
  if (reset) Object.assign(energyUi, { selectedId: null, open: false, months: 12, ...noEnergyFilters() }, info.source === 'orders' ? { kind: 'swap' } : null);
  const noticeEl = noticeBox();
  let all = [];

  /* ---------- 筛选 ---------- */

  const placeList = make('datalist', { id: 'energy-places' });
  const textInput = make('input', { type: 'search', name: 'text', list: 'energy-places', placeholder: t`搜索地点或备注`, 'aria-label': t`搜索地点或备注`, value: energyUi.text });
  const rangeSelect = make('select', { name: 'range', 'aria-label': t`时间`, value: energyUi.range }, RANGES.map(([value, text]) => make('option', { value, text })));
  const [fromInput, toInput] = ['from', 'to'].map(name => make('input', { type: 'date', name, value: energyUi[name] }));
  const kinds = [['all', t`全部`], ['charge', t`充电`], ['swap', t`换电`]].map(([kind, text]) => make('button', {
    type: 'button', text, dataset: { kind }, on: { click: () => { if (energyUi.kind !== kind) { energyUi.kind = kind; records.refilter(); } } },
  }));
  const clearFilters = () => {
    Object.assign(energyUi, noEnergyFilters());
    for (const input of [rangeSelect, textInput, fromInput, toInput]) input.value = '';
    records.refilter();
  };
  const clearBtn = make('button', { type: 'button', class: 'btn ghost', text: t`清除条件`, on: { click: () => { clearFilters(); textInput.focus(); } } });
  const datesEl = make('div', { class: 'filter-dates' }, field(t`开始日期`, fromInput), field(t`结束日期`, toInput));
  const filtering = () => ['kind', 'range', 'from', 'to', 'text'].some(key => energyUi[key] !== noEnergyFilters()[key]);

  function showFilters() {
    for (const button of kinds) button.setAttribute('aria-pressed', String(button.dataset.kind === energyUi.kind));
    datesEl.hidden = energyUi.range !== 'custom';
    clearBtn.hidden = !filtering();
  }
  function filteredSessions() {
    const [dated, words] = [inDates(energyUi), energyUi.text.toLowerCase().split(/\s+/)];
    return all.filter(session => {
      if (!dated(session) || (energyUi.kind !== 'all' && session.kind !== energyUi.kind)) return false;
      const about = [session.stationName, session.geofenceName, session.address, session.notes].filter(Boolean).join('\n').toLowerCase();
      return words.every(word => about.includes(word));
    });
  }
  for (const input of [rangeSelect, fromInput, toInput]) input.addEventListener('change', () => { energyUi[input.name] = input.value; records.refilter(); });
  let typing = 0;
  textInput.addEventListener('input', () => {
    clearTimeout(typing);
    typing = setTimeout(() => {
      if (!ctx.alive()) return;
      energyUi.text = textInput.value.trim();
      records.refilter();
    }, 250);
  });

  /* ---------- 页面 ---------- */

  /** 导出筛选后的全部 */
  const exportBtn = make('button', { type: 'button', class: 'btn', text: t`导出 CSV`, on: { click: () => {
    const shown = filteredSessions();
    downloadSessions(shown);
    showMessage(noticeEl, t`已导出 ${shown.length} 条补能记录`);
  } } });
  const figuresEl = make('dl', {});
  // 手机上先只列四个数字，免得记录被挤到第二屏
  const notesBtn = make('button', { type: 'button', class: 'link-button', on: { click: () => { energyUi.notes = !energyUi.notes; showNotes(); } } });
  const totalsEl = make('section', { class: 'panel energy-totals', 'aria-label': t`能源汇总` }, figuresEl, notesBtn);
  const showNotes = () => {
    totalsEl.classList.toggle('noted', energyUi.notes);
    notesBtn.setAttribute('aria-expanded', String(energyUi.notes));
    notesBtn.textContent = energyUi.notes ? t`收起说明` : t`充电和换电各多少`;
  };
  showNotes();
  const monthlyEl = make('div', {});
  let months = new Map();
  const records = recordBrowser(ctx, energyUi, {
    noun: t`补能记录`, path: '/api/energy-sessions/', read: readSessions, all: () => all, first: () => filteredSessions()[0],
    render: renderList, row: rowParts, groupOf: session => dayKey(session.startAt).slice(0, 7),
    headOf(month) {
      const [year, number] = month.split('-').map(Number);
      const { count, energy, cost, guessed } = months.get(month);
      return { title: t`${(month.slice(0, 4) === today().slice(0, 4) ? '' : t`${year} 年 ‖接月份`)}${number} 月`, note: [...(guessed ? [] : [t`${count} 次‖补能`]), ...(energy ? [formatKwh(energy)] : []), formatCost(cost)].join(' · ') };
    },
    draw: drawSession,
    empty: () => [emptyCard(t`暂无详情`, all.length ? t`调整筛选条件后再查看。` : t`充电或换电后再来查看。`)],
  });
  ctx.container.append(make('div', { class: 'page records-page' },
    pageHeader(t`能源`, t`每次充电和换电的电量和费用。`, { onRefresh: () => { notifyParent('refresh-state'); void records.refresh(true); }, actions: [exportBtn] }),
    records.alertEl,
    noticeEl,
    placeList,
    make('section', { class: 'panel record-filters', 'aria-label': t`筛选补能记录` },
      make('div', { class: 'filter-bar' }, [textInput, rangeSelect].map(control => make('div', { class: 'field' }, control)),
        make('div', { class: 'segmented', role: 'group', 'aria-label': t`类型` }, kinds), clearBtn),
      datesEl),
    totalsEl,
    records.layout,
    make('section', { class: 'panel energy-months', 'aria-labelledby': 'energy-monthly-heading' },
      make('div', { class: 'panel-head' }, make('h2', { id: 'energy-monthly-heading', text: t`月度明细` })),
      monthlyEl,
      make('p', { class: 'chart-note', text: t`按行程推算的充电不算次数，有推算的月份，充电一列写度数。均价只算电量和费用都知道的充电和换电，免费换电按 0 元算。用权益或优惠抵扣的换电，列表里写原价，合计只算实付。月份按北京时间。` }))));

  /* ---------- 汇总 ---------- */

  /** 跟着筛选条件变。只有一种时不分开写 */
  function renderTotals(sessions) {
    const { count, energy, cost, minutes, average, charge, swap, guessed } = energyTotals(sessions);
    const split = (read, text) => (charge.count || guessed) && swap.count ? t`充电 ${text(read(charge))} · 换电 ${text(read(swap))}` : '';
    const unpriced = sessions.filter(session => finiteNumber(session.cost) === null).length;
    figuresEl.replaceChildren(...[
      [guessed ? t`次数（不含推算）` : t`次数`, formatCount(count), split(part => part.count, formatCount)],
      [t`电量‖度数`, formatKwh(energy), split(part => part.energy, formatKwh), guessed && t`含推算的充电`],
      [t`费用`, formatCost(cost), average === null ? '' : t`均价 ¥${average.toFixed(2)}/kWh`, split(part => part.cost, formatCost), unpriced && (guessed ? t`有些没有费用记录` : t`${unpriced} 次没有费用记录`)],
      [t`时长`, minutes ? formatDurationMin(minutes) : '—', minutes ? split(part => part.minutes, formatDurationMin) : '', guessed && t`不含推算的充电`],
    ].map(([name, value, ...notes]) => make('div', {}, make('dt', { text: name }), make('dd', { text: value }),
      notes.filter(Boolean).map(text => make('dd', { class: 'inline-note', text })))));
  }

  function renderMonthly() {
    const rows = [...months].slice(0, energyUi.months);
    if (!rows.length) return void monthlyEl.replaceChildren(emptyCard(t`暂无月度数据`, filtering() ? t`当前筛选条件下没有可汇总的月份。` : t`产生补能记录后，这里会按月汇总。`));
    monthlyEl.replaceChildren(responsiveTable(
      [{ label: t`月份` }, { label: t`次数`, align: 'right' }, { label: t`充电`, align: 'right' }, { label: t`换电`, align: 'right' }, { label: t`电量‖度数`, align: 'right' }, { label: t`费用`, align: 'right' }],
      rows.map(([month, { count, energy, cost, charge, swap, guessed }]) => [
        { index: 0, content: month }, { index: 1, content: formatCount(count) },
        { index: 2, content: guessed ? t`约 ${formatNumber(charge.energy, 0)} 度` : formatCount(charge.count), className: 'num charge-text' }, { index: 3, content: formatCount(swap.count), className: 'num swap-text' },
        { index: 4, content: formatKwh(energy) }, { index: 5, content: formatCost(cost) },
      ]), true),
    ...(rows.length < months.size ? [make('button', { type: 'button', class: 'btn', text: t`列出全部 ${months.size} 个月`, on: { click: () => { energyUi.months = Infinity; renderMonthly(); } } })] : []));
  }

  /* ---------- 列表 ---------- */

  function rowParts(session) {
    const guessed = session.source === 'trips';
    const full = swapPrice(session, session.cost);
    const facts = [
      t`${Number(dayKey(session.startAt).slice(8))} 日 ${timeSpan(session)}${(guessed ? t` 之间` : '')}`,
      ...(finiteNumber(session.durationMin) === null ? [] : [formatDurationMin(session.durationMin)]),
      finiteNumber(session.energyKwh) === null ? t`电量未知` : formatKwh(session.energyKwh),
      ...(finiteNumber(session.startSoc) === null || finiteNumber(session.endSoc) === null ? [] : [formatNumber(session.startSoc, 0) + '% → ' + formatNumber(session.endSoc, 0) + '%']),
    ];
    const tag = guessed ? t`推算` : session.confidence === 'low' ? CONFIDENCE_LABEL.low : '';
    return [
      kindBadge(session.kind),
      make('span', { class: 'record-main' },
        make('span', { class: 'record-line' },
          make('strong', { class: 'record-title', text: sessionTitle(session) }),
          finiteNumber(session.cost) === null ? make('span', { class: 'record-side none', text: t`没有费用记录` }) : make('strong', { class: 'record-side', text: formatCost(full ? full.price : session.cost) })),
        make('span', { class: 'record-line' },
          make('span', { class: 'record-meta', text: factLine(facts) }),
          tag ? badge(tag, guessed ? 'neutral' : 'warn') : null),
        full ? make('span', { class: 'record-meta', text: t`${full.kind}抵扣，实付 ${formatCost(session.cost)}` }) : null,
        session.notes ? make('span', { class: 'record-meta record-note', text: session.notes }) : null),
    ];
  }

  function renderList() {
    const shown = filteredSessions();
    exportBtn.disabled = !shown.length;
    showFilters();
    const groups = new Map();
    for (const session of shown) {
      const month = dayKey(session.startAt).slice(0, 7);
      if (!groups.has(month)) groups.set(month, []);
      groups.get(month).push(session);
    }
    months = new Map([...groups].map(([month, sessions]) => [month, energyTotals(sessions)]));
    renderTotals(shown);
    renderMonthly();
    records.statusEl.textContent = shown.length ? t`共 ${shown.length} 条` : all.length ? t`没有符合条件的记录` : t`暂无记录`;
    records.list(shown, all.length ? retryCard(t`没有符合条件的补能记录`, '', clearFilters, t`清除条件`) : emptyCard(t`还没有补能记录`, t`车辆充电或换电后，记录会显示在这里。`));
  }

  /* ---------- 详情 ---------- */

  function drawSession(session) {
    const guessed = session.source === 'trips';
    // 只有订单知道的充电，没有采样，也不知道充了多久
    const ordered = session.source === 'charge_order';
    const charge = session.kind === 'charge';
    const notice = noticeBox();
    const form = make('div', { class: 'detail-form' }, renderCostForm(session));
    const curves = make('div', { class: 'charge-curves' });
    const energy = finiteNumber(session.energyKwh);
    const full = swapPrice(session, session.cost);
    const average = charge && energy !== null && session.durationMin > 0 ? energy / session.durationMin * 60 : null;
    const shareBtn = charge && !guessed && !ordered ? make('button', { type: 'button', class: 'btn', text: t`分享图片`, disabled: true }) : null;
    const nodes = [
      make('div', { class: 'detail-head' },
        make('div', {},
          make('h2', { text: sessionTitle(session) }),
          make('p', { class: 'panel-sub', text: dayTitle(dayKey(session.startAt), '') + ' ' + timeSpan(session) + (guessed ? t` 之间` : '') }),
          make('div', { class: 'detail-tags' }, kindBadge(session.kind), guessed ? badge(t`推算`) : ordered ? badge(t`充电订单`, 'order') : confidenceBadge(session.confidence),
            charge ? null : badge(session.orderNo ? t`换电订单` : t`位置估算`, session.orderNo ? 'order' : 'warn'))),
        shareBtn ? make('div', { class: 'detail-actions' }, shareBtn) : null),
      notice,
      guessed ? make('p', { class: 'detail-source', text: t`本应用当时没有记录到这次充电。它是按前后两段行程的电量推算的：中间没开车的几次充电算作一次，准确时间不知道。地点是前一段行程的终点，费用按那里的围栏电价估算，可以改成实际金额。` }) : null,
      ordered ? make('p', { class: 'detail-source', text: t`本应用当时没有记录到这次充电，时间、地点和费用来自充电订单。${energy === null ? t`充了多少度不知道。` : t`度数按前后两段行程的电量算。`}` }) : null,
      metricList([
        [(charge ? t`充入` : t`增加‖换电`) + (session.energySource === 'soc_delta' && energy !== null ? t`（估算）` : ''), formatKwh(energy).replace(' kWh', ''), energy === null ? '' : 'kWh'],
        [full ? t`实付` : t`费用`, formatCost(session.cost)],
        // 手机上第三列能撑开，长的放在那里
        socMetric(session),
        ...(full ? [[t`原价`, formatCost(full.price)]] : []),
        ...(average === null ? [] : [[t`平均功率`, formatNumber(average, 1), 'kW']]),
        ...(session.maxPowerW > 0 ? [[t`最大功率`, formatNumber(session.maxPowerW / 1000, 1), 'kW']] : []),
        ...(guessed || ordered ? [] : [[t`时长`, formatDurationMin(session.durationMin)]]),
      ]),
      form,
      costSources(session),
      guessed || ordered ? null : curves,
      make('div', {}, make('h4', { text: t`记录信息` }), makeKv(infoOf(session))),
    ];
    if (compare?.id !== session.id) compare = null;

    const fill = data => {
      if (!data) return;
      const samples = Array.isArray(data.samples) ? data.samples : [];
      if (shareBtn) {
        shareBtn.disabled = false;
        shareBtn.onclick = () => openShareDialog(ctx, {
          fileName: 'nio-mate-charge-' + fileStamp(session.startAt),
          options: [
            ['curve', t`功率曲线`, true],
            ...(session.stationName || session.geofenceName ? [['places', t`地点名称`, false]] : []),
            ...(finiteNumber(session.cost) === null ? [] : [['cost', t`花费`, false]]),
          ],
          content: chosen => chargePoster(session, samples, chosen),
        });
      }
      const drawn = chargeView({ samples, startAt: session.startAt, endAt: session.endAt, charge });
      const unfolded = curves.querySelector('.charge-samples')?.open;
      if (charge && drawn) {
        if (compare) Object.assign(compare, { session, samples });
        else compare = compareCharges(session, samples);
      }
      curves.replaceChildren(...[
        drawn ? make('h4', { text: charge ? t`充电曲线` : t`换电前后` }) : null,
        drawn ?? (charge ? statusLine(t`采样点不足，无法绘制曲线。`) : null),
        charge && drawn ? compare.node : null,
        samples.length ? samplesTable(samples, unfolded) : null,
      ].filter(Boolean));
    };
    return {
      nodes, notice, form, fill, none: guessed || ordered,
      wait: () => { if (charge) curves.replaceChildren(make('h4', { text: t`充电曲线` }), make('div', { class: 'curves-waiting' }, statusLine(t`正在加载曲线…`))); },
      fail: card => curves.replaceChildren(card),
    };
  }

  /** 上面已经写过的数字不再重复 */
  function infoOf(session) {
    if (session.source === 'trips') {
      return [
        [t`上一段行程结束`, formatDateTime(session.startAt)], [t`下一段行程开始`, formatDateTime(session.endAt)],
        ...(session.address ? [[t`地址`, session.address]] : []),
        [t`地理围栏`, session.geofenceName || t`未匹配`], [t`数据来源`, SESSION_SOURCE_LABEL.trips],
      ];
    }
    const pair = (from, to) => finiteNumber(from) !== null || finiteNumber(to) !== null;
    return [
      [t`开始时间`, formatDateTime(session.startAt)], [t`结束时间`, formatDateTime(session.endAt)],
      ...(pair(session.startRangeKm, session.endRangeKm) ? [[t`续航变化`, formatRangePair(session.startRangeKm, session.endRangeKm)]] : []),
      ...(pair(session.startMileage, session.endMileage) ? [[t`里程变化`, formatMileagePair(session.startMileage, session.endMileage)]] : []),
      ...(session.kind === 'swap' ? [[t`换电订单号`, session.orderNo || t`尚未匹配订单`]] : session.orderNo ? [[t`充电订单号`, session.orderNo.replaceAll(',', t`、`)]] : []),
      [t`数据来源`, SESSION_SOURCE_LABEL[session.source] || session.source || '—'],
      ...(energySourceLabel(session) ? [[t`电量依据`, energySourceLabel(session)]] : []),
      ...(session.address && session.address !== sessionTitle(session) ? [[t`地址`, session.address]] : []),
      ...(pair(session.lat, session.lng) ? [[t`坐标（WGS-84）`, formatCoord(session.lat, session.lng)]] : []),
      [t`地理围栏`, session.geofenceName || (session.geofenceId ? t`已匹配围栏` : t`未匹配`)],
    ];
  }

  /** 费用和备注一起保存；费用留空就是自动计算 */
  function renderCostForm(session) {
    if (!may('operate')) return session.notes ? make('p', { class: 'detail-source', text: session.notes }) : null;
    const saved = { cost: finiteNumber(session.manualCost) === null ? '' : String(session.manualCost), notes: session.notes || '' };
    // 没有保存的修改一直留着，车况更新、换一条看再回来都还在
    const draft = energyUi.drafts.get(session.id) ?? saved;
    const automatic = finiteNumber(session.orderCost) ?? finiteNumber(session.geofenceCost);
    const cost = make('input', { type: 'number', name: 'cost', min: '0', max: '1000000000', step: '0.01', inputmode: 'decimal', value: draft.cost, placeholder: automatic === null ? t`没有自动算出` : t`自动 ${formatCost(automatic)}` });
    // 以前写的备注可能有几行
    const notes = make('textarea', { name: 'notes', rows: '1', maxlength: '500', placeholder: t`最多 500 字` });
    notes.value = draft.notes;
    const status = make('span', { class: 'form-status', role: 'status' });
    const save = make('button', { type: 'submit', class: 'btn primary', text: t`保存` });
    const autoBtn = make('button', { type: 'button', class: 'link-button', text: t`恢复自动计算`, on: { click: () => { cost.value = ''; update(); cost.focus(); } } });
    const update = () => {
      const changed = !cost.validity.valid || cost.value.trim() !== saved.cost || notes.value.trim() !== saved.notes.trim();
      save.disabled = !changed;
      status.textContent = changed ? t`还没有保存` : '';
      autoBtn.hidden = !cost.value;
      if (changed) energyUi.drafts.set(session.id, { cost: cost.value, notes: notes.value });
      else energyUi.drafts.delete(session.id);
    };
    for (const input of [cost, notes]) input.addEventListener('input', update);
    update();
    const form = make('form', { class: 'label-form needs-operate', on: { submit: async event => {
      event.preventDefault();
      if (save.disabled) return;
      save.disabled = true;
      status.textContent = t`正在保存…`;
      try {
        await api('/api/energy-sessions/' + encodeURIComponent(session.id) + '/cost', {
          method: 'PUT', body: JSON.stringify({ cost: cost.value.trim() === '' ? null : Number(cost.value), notes: notes.value.trim() || null }),
        });
        energyUi.drafts.delete(session.id);
        if (!ctx.alive()) return;
        notifyParent('refresh-state');
        await records.refresh(true);
        // 保存好了但列表没有重新读到
        if (form.isConnected) { Object.assign(saved, { cost: cost.value.trim(), notes: notes.value.trim() }); update(); }
        records.tell(t`费用和备注已保存`);
      } catch (error) {
        status.textContent = errorMessage(error);
        save.disabled = false;
      }
    } } },
      field(t`备注`, notes), field(t`实际费用（元）`, cost), save,
      make('div', { class: 'label-foot' }, make('span', { class: 'field-hint', text: t`费用留空时自动计算。` }), autoBtn, status));
    return form;
  }

  /** 费用从哪里来：手动、订单、围栏，用的是第一个有的 */
  function costSources(session) {
    const order = swapPrice(session, session.orderCost);
    const rows = [['manual', t`手动填写`, session.manualCost], ['order', session.kind === 'swap' ? t`换电订单` : t`充电订单`, session.orderCost], ['geofence', t`围栏电价`, session.geofenceCost]];
    return make('details', { class: 'cost-sources' },
      make('summary', { text: finiteNumber(session.cost) === null ? t`费用来源：没有` : t`费用来源：${rows.find(([source]) => source === session.costSource)?.[1]}` }),
      responsiveTable([{ label: t`来源` }, { label: t`金额`, align: 'right' }], rows.map(([source, name, cost]) => [
        { index: 0, content: make('span', {}, name, source === session.costSource ? badge(t`在用`, 'ongoing') : null) },
        { index: 1, content: source === 'order' && order ? t`${formatCost(order.price)}，${order.name}抵扣 ${formatCost(order.saved)}，实付 ${formatCost(session.orderCost)}` : formatCost(cost) },
      ]), true),
      make('p', { class: 'chart-note', text: t`几个都有时，手动填写的优先，其次是订单，最后是围栏电价。0 元表示已知免费。` }));
  }

  function samplesTable(samples, open = false) {
    const box = make('details', { class: 'charge-samples' }, make('summary', { text: t`采样明细，共 ${samples.length} 条` }));
    box.addEventListener('toggle', () => {
      if (!box.open || box.children.length > 1) return;
      box.append(responsiveTable([{ label: t`采样时间` }, { label: t`功率`, align: 'right' }, { label: t`电量`, align: 'right' }, { label: t`续航`, align: 'right' }],
        samples.map(sample => [
          { index: 0, content: formatDateTime(sample.sampledAt) },
          { index: 1, content: formatPowerW(sample.powerW) },
          { index: 2, content: formatPercent(sample.soc) },
          { index: 3, content: finiteNumber(sample.rangeKm) === null ? '—' : formatNumber(sample.rangeKm, 1) + ' km' },
        ]), true));
    });
    box.open = open;
    return box;
  }

  /** 正在看的充电和它的对比，车况更新时留着选好的那一次 */
  let compare = null;
  /** 与另一次充电比较：横轴是电量，时长不同的两次也能对上 */
  function compareCharges(session, samples) {
    const now = { id: session.id, session, samples };
    const others = all.filter(other => other.kind === 'charge' && other.id !== session.id && finiteNumber(other.maxPowerW) !== null).slice(0, 100);
    const select = make('select', { 'aria-label': t`对比的充电` }, make('option', { value: '', text: t`选择一次充电` }),
      others.map(other => make('option', { value: other.id, text: formatDateTime(other.startAt) + ' · ' + sessionTitle(other) + ' · ' + formatSocPair(other.startSoc, other.endSoc) })));
    const result = make('div', {});
    select.addEventListener('change', async () => {
      if (!select.value) return void result.replaceChildren();
      result.replaceChildren(statusLine(t`正在读取…`));
      try {
        const other = await api('/api/energy-sessions/' + encodeURIComponent(select.value));
        const chart = powerBySoc(now.samples, other.samples);
        const average = item => finiteNumber(item.energyKwh) !== null && item.durationMin > 0 ? formatNumber(item.energyKwh / item.durationMin * 60, 1) + ' kW' : '—';
        const row = (label, read) => [{ index: 0, content: label }, { index: 1, content: read(now.session) }, { index: 2, content: read(other.session) }];
        result.replaceChildren(...[
          chart && make('h4', { text: t`相同电量下的功率（kW）` }), chart,
          chart && make('p', { class: 'chart-note', text: t`实线是这次，虚线是对比的那次。` }),
          responsiveTable([{ label: '' }, { label: t`这次`, align: 'right' }, { label: t`对比`, align: 'right' }], [
            row(t`电量`, item => formatSocPair(item.startSoc, item.endSoc)),
            row(t`时长`, item => formatDurationMin(item.durationMin)),
            row(t`充入（估算）`, item => formatKwh(item.energyKwh)),
            row(t`平均功率`, average),
            row(t`最大功率`, item => formatPowerW(item.maxPowerW)),
            row(t`费用`, item => formatCost(item.cost)),
          ], true),
        ].filter(Boolean));
      } catch (error) {
        result.replaceChildren(statusLine(errorMessage(error)));
      }
    });
    now.node = make('details', { class: 'charge-compare' }, make('summary', { text: t`与另一次充电对比` }), others.length ? field(t`对比的充电`, select) : statusLine(t`还没有其他充电记录。`), result);
    return now;
  }

  /* ---------- 读取 ---------- */

  /** 上一次读到的内容，用来判断有没有变 */
  let listText = '';
  async function readSessions() {
    const sessions = [];
    for (let total = 1; sessions.length < total;) {
      const page = await api('/api/energy-sessions?limit=500&offset=' + sessions.length);
      if (!page.sessions.length) break;
      sessions.push(...page.sessions);
      total = page.total;
    }
    const text = JSON.stringify(sessions);
    if (!ctx.alive() || text === listText) return false;
    listText = text;
    all = sessions;
    placeList.replaceChildren(...[...new Set(all.map(session => session.stationName || session.geofenceName).filter(Boolean))].sort().map(value => make('option', { value })));
    return true;
  }

  await records.load();
}

/* ---------- Drives page ---------- */

const DEFAULT_CATEGORIES = [t`工作`, t`个人`];
const INSIGHT_TONE = { good: 'ongoing', warn: 'warn', neutral: 'neutral' };

/** 规则编辑：起点围栏、方向、终点围栏、分类 */
function driveRulesPanel(ctx, onSaved) {
  const rows = make('div', { class: 'tariff-periods' });
  const message = make('p', { class: 'form-status', role: 'status' });
  let fences = [];
  const placeSelect = (label, value) => make('select', { 'aria-label': label, value: value || '' },
    make('option', { value: '', text: t`任意地点` }),
    fences.map(fence => make('option', { value: fence.id, text: fence.name })),
    value && !fences.some(fence => fence.id === value) ? make('option', { value, text: t`已删除的围栏` }) : null);
  const addRow = (rule = {}) => {
    const row = make('div', { class: 'tariff-period' },
      placeSelect(t`起点`, rule.from),
      make('select', { 'aria-label': t`方向`, value: rule.bothWays ? 'both' : 'one' },
        make('option', { value: 'one', text: t`→ 单向` }), make('option', { value: 'both', text: t`↔ 双向` })),
      placeSelect(t`终点`, rule.to),
      make('input', { type: 'text', maxlength: '20', list: 'drive-categories', 'aria-label': t`分类`, placeholder: t`分类`, value: rule.category || '' }),
      make('button', { type: 'button', class: 'btn ghost', text: t`删除`, 'aria-label': t`删除规则`, on: { click: () => row.remove() } }));
    rows.append(row);
  };
  const save = make('button', { type: 'button', class: 'btn primary', text: t`保存规则`, on: { click: async () => {
    save.disabled = true;
    message.textContent = t`正在保存…`;
    const rules = [...rows.children].map(row => {
      const [from, way, to] = [...row.querySelectorAll('select')].map(select => select.value);
      return { from: from || null, to: to || null, bothWays: way === 'both', category: row.querySelector('input').value };
    });
    try {
      await api('/api/drive-rules', { method: 'PUT', body: JSON.stringify({ rules }) });
      message.textContent = t`规则已保存`;
      await onSaved();
    } catch (error) {
      message.textContent = errorMessage(error);
    } finally {
      save.disabled = false;
    }
  } } });
  const panel = make('details', { class: 'drive-rules needs-operate' },
    make('summary', { text: t`自动分类规则` }),
    make('p', { class: 'panel-sub', text: t`按起点和终点所在的地理围栏分类，对历史行程同样有效。排在前面的规则优先；手动设置的分类不会被规则改动。` }),
    rows, message,
    make('div', { class: 'form-actions' },
      make('button', { type: 'button', class: 'btn', text: t`添加规则`, on: { click: () => addRow() } }), save));
  panel.addEventListener('toggle', async () => {
    if (!panel.open || rows.childNodes.length) return;
    try {
      const [fenceData, ruleData] = await Promise.all([api('/api/geofences'), api('/api/drive-rules')]);
      if (!ctx.alive()) return;
      fences = fenceData.geofences;
      for (const rule of ruleData.rules) addRow(rule);
      message.textContent = fences.length ? '' : t`还没有地理围栏。先在「地理围栏」里添加常去的地点。`;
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
  let theme = skinStyle();
  let image = null;
  let turn = 0;
  const preview = make('img', { alt: t`分享图片预览` });
  const alertEl = make('div', { class: 'alert', role: 'alert', hidden: true });
  const saveBtn = make('button', { type: 'button', class: 'btn primary', text: t`保存图片`, disabled: true, on: { click: () => saveFile(fileName + '.png', image) } });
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
      showMessage(alertEl, errorMessage(error, t`无法生成图片`));
    }
  };
  const themeSelect = make('select', { value: theme, on: { change: event => { theme = event.target.value; void draw(); } } },
    posterStyles.map(({ id, label }) => make('option', { value: id, text: label })));
  const closeBtn = make('button', { type: 'button', class: 'btn ghost', text: t`关闭`, 'aria-label': t`关闭对话框`, on: { click: () => dialog.close() } });
  const dialog = make('dialog', { class: 'modal share-dialog', 'aria-label': t`分享图片` },
    make('div', { class: 'modal-body' },
      make('div', { class: 'modal-head' }, make('h2', { text: t`分享图片` }), closeBtn),
      make('div', { class: 'share-layout' },
        make('div', { class: 'share-options' },
          field(t`样式`, themeSelect),
          options.map(([key, label, checked, hint]) => checkboxField(label, make('input', { type: 'checkbox', checked,
            on: { change: event => { chosen[key] = event.target.checked; void draw(); } } }), hint)),
          make('p', { class: 'field-hint', text: t`图片不包含车牌、账号和坐标。` }),
          alertEl, saveBtn),
        make('div', { class: 'share-preview' }, preview))));
  dialog.addEventListener('close', () => { turn += 1; URL.revokeObjectURL(preview.src); dialog.remove(); });
  ctx.container.append(dialog);
  dialog.showModal();
  void draw();
}

function downloadDrives(drives) {
  const rows = [[t`开始时间`, t`结束时间`, t`起点`, t`终点`, t`里程（km）`, t`时长（分钟）`, t`能耗（kWh，估算）`, t`起始电量（%）`, t`结束电量（%）`, t`分类`, t`备注`, t`来源`]];
  for (const drive of drives) {
    rows.push([formatDateTime(drive.startAt), formatDateTime(drive.endAt), placeOf(drive, 'start'), placeOf(drive, 'end'), drive.distanceKm,
      drive.durationMin, drive.energyKwh, drive.startSoc, drive.endSoc, drive.category, drive.note, drive.fromNio ? t`蔚来` : t`本应用`]);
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
  if (reset) Object.assign(drivesUi, { selectedId: null, chosen: null, open: false, more: false, ...noDriveFilters(), ...takeDriveDates() });
  const noticeEl = noticeBox();

  let drives = [];
  // 本应用没有记录到、来自蔚来的行程：按规则分类，不能手动分类和合并；路线还没有读到时没有地点
  let earlier = [];
  // 两种放在一起，新的在前
  let all = [];

  /* ---------- 筛选 ---------- */

  const categoryList = make('datalist', { id: 'drive-categories' });
  const placeList = make('datalist', { id: 'drive-places' });
  const textInput = make('input', { type: 'search', name: 'text', list: 'drive-places', placeholder: t`搜索地名或备注`, 'aria-label': t`搜索地名或备注`, value: drivesUi.text });
  const rangeSelect = make('select', { name: 'range', 'aria-label': t`时间`, value: drivesUi.range },
    RANGES.map(([value, text]) => make('option', { value, text })));
  const categorySelect = make('select', { name: 'category', 'aria-label': t`分类` });
  const fromInput = make('input', { type: 'date', name: 'from', value: drivesUi.from });
  const toInput = make('input', { type: 'date', name: 'to', value: drivesUi.to });
  const limits = [[t`里程（km）`, 'km'], [t`平均车速（km/h）`, 'speed'], [t`百公里电耗（kWh）`, 'per100']].map(([label, key]) => ({
    label, key, inputs: [t`最小`, t`最大`].map((side, i) => make('input', {
      type: 'number', min: '0', step: 'any', inputmode: 'decimal', placeholder: side, 'aria-label': label + side, value: drivesUi[key][i],
      on: { change: event => { drivesUi[key][i] = event.target.value; records.refilter(); } },
    })),
  }));
  const filtering = () => Object.entries(noDriveFilters()).some(([key, none]) => key !== 'pages' && key !== 'scrolled' && String(drivesUi[key]) !== String(none));
  const clearFilters = () => {
    Object.assign(drivesUi, noDriveFilters());
    for (const [input, key] of [[rangeSelect, 'range'], [categorySelect, 'category'], [fromInput, 'from'], [toInput, 'to'], [textInput, 'text']]) input.value = drivesUi[key];
    for (const input of limits.flatMap(limit => limit.inputs)) input.value = '';
    records.refilter();
  };
  const clearBtn = make('button', { type: 'button', class: 'btn ghost', text: t`清除条件`, on: { click: () => { clearFilters(); textInput.focus(); } } });
  const moreBtn = make('button', { type: 'button', class: 'btn', 'aria-expanded': 'false', 'aria-controls': 'drive-more', on: { click: () => { drivesUi.more = !drivesUi.more; showFilters(); } } });
  const datesEl = make('div', { class: 'filter-dates' }, field(t`开始日期`, fromInput), field(t`结束日期`, toInput));
  const moreEl = make('div', { class: 'filter-more', id: 'drive-more' },
    make('div', { class: 'filter-limits' }, limits.map(({ label, inputs }) => make('div', { class: 'field', role: 'group', 'aria-label': label },
      make('span', { class: 'field-label', text: label }), make('div', { class: 'limits' }, inputs[0], '–', inputs[1])))),
    driveRulesPanel(ctx, () => records.refresh()));

  function showFilters() {
    const count = limits.filter(({ key }) => drivesUi[key].some(value => value !== '')).length;
    moreBtn.textContent = t`更多${(count ? t`（${count}）` : '')}`;
    moreBtn.setAttribute('aria-expanded', String(drivesUi.more));
    moreBtn.classList.toggle('on', count > 0);
    moreEl.hidden = !drivesUi.more;
    datesEl.hidden = drivesUi.range !== 'custom';
    clearBtn.hidden = !filtering();
  }
  function filteredDrives() {
    const dated = inDates(drivesUi);
    return all.filter(drive => (drivesUi.category === 'all' || (drive.category || '') === drivesUi.category) && dated(drive) && matchesDrive(drive, drivesUi));
  }
  for (const [input, key] of [[rangeSelect, 'range'], [categorySelect, 'category'], [fromInput, 'from'], [toInput, 'to']]) {
    input.addEventListener('change', () => { drivesUi[key] = input.value; records.refilter(); });
  }
  let typing = 0;
  textInput.addEventListener('input', () => {
    clearTimeout(typing);
    typing = setTimeout(() => {
      if (!ctx.alive()) return;
      drivesUi.text = textInput.value.trim();
      records.refilter();
    }, 250);
  });

  /* ---------- 批量操作 ---------- */

  const exportBtn = make('button', { type: 'button', class: 'btn', text: t`导出 CSV`, on: { click: () => downloadDrives(filteredDrives()) } });
  const chooseBtn = make('button', { type: 'button', class: 'btn', on: { click: () => { drivesUi.chosen = drivesUi.chosen ? null : new Set(); renderList(); } } });
  const batchCount = make('strong', { role: 'status' });
  const batchAll = make('button', { type: 'button', class: 'btn', on: { click: () => {
    const shown = filteredDrives().filter(drive => !drive.fromNio);
    drivesUi.chosen = new Set(drivesUi.chosen.size === shown.length ? [] : shown.map(drive => drive.id));
    renderList();
  } } });
  const batchCategory = make('input', { type: 'text', maxlength: '20', list: 'drive-categories', placeholder: t`如 通勤`, on: { input: () => updateBatch() } });
  const batchSave = make('button', { type: 'button', class: 'btn primary', on: { click: () => void saveBatch(batchCategory.value.trim()) } });
  const batchAuto = make('button', { type: 'button', class: 'btn', text: t`恢复自动分类`, on: { click: () => void saveBatch(null) } });
  const batchGpx = make('button', { type: 'button', class: 'btn', text: t`导出 GPX`, title: t`文件包含准确的位置和时间`, on: { click: () => void exportBatch() } });
  const batchStatus = make('p', { class: 'form-status', role: 'status' });
  const batchBar = make('div', { class: 'batch-bar', role: 'group', 'aria-label': t`批量操作`, hidden: true },
    make('div', { class: 'batch-row' }, batchCount, batchAll),
    make('div', { class: 'batch-row' }, make('div', { class: 'batch-row needs-operate' }, field(t`分类`, batchCategory), batchSave, batchAuto), batchGpx), batchStatus);
  let batchBusy = false;

  function updateBatch() {
    const { chosen } = drivesUi;
    chooseBtn.textContent = chosen ? t`完成` : t`批量选择`;
    chooseBtn.disabled = batchBusy;
    batchBar.hidden = !chosen;
    if (!chosen) return;
    const total = filteredDrives().filter(drive => !drive.fromNio).length;
    const name = batchCategory.value.trim();
    batchCount.textContent = t`已选 ${chosen.size} 条`;
    batchAll.textContent = chosen.size === total ? t`取消全选` : t`全选 ${total} 条`;
    batchSave.textContent = name ? t`设为“${name}”` : t`设置分类`;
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
    await records.refresh(true);
    return category === null ? t`${saved} 条行程已恢复自动分类` : t`${saved} 条行程已设为“${category}”`;
  });

  const exportBatch = () => runBatch(async chosen => {
    const trips = [];
    for (let i = 0; i < chosen.length; i += 6) {
      batchStatus.textContent = t`正在读取轨迹 ${i} / ${chosen.length}…`;
      trips.push(...await Promise.all(chosen.slice(i, i + 6).map(async drive =>
        ({ drive, positions: wayOf(await api('/api/drives/' + encodeURIComponent(drive.id))) }))));
      if (!ctx.alive()) return '';
    }
    const count = saveGpx(trips);
    if (!count) return t`选中的行程没有轨迹，无法导出`;
    return t`已导出 ${count} 条行程的 GPX，文件包含准确的位置和时间${(count < trips.length ? t`；另有 ${(trips.length - count)} 条没有轨迹` : '')}`;
  });

  /* ---------- 页面 ---------- */

  let totals = new Map();
  const records = recordBrowser(ctx, drivesUi, {
    noun: t`行程`, path: '/api/drives/', read: readLists, all: () => all, first: () => filteredDrives()[0],
    render: renderList, row: rowParts, groupOf: drive => dayKey(drive.startAt),
    headOf(day) {
      const { count, km } = totals.get(day) ?? { count: 0, km: 0 };
      return { title: dayTitle(day, today()), note: t`${count} 次 · ${formatNumber(km, 1)} km` };
    },
    draw: drawDrive, form: renderLabelForm, bare: drive => JSON.stringify({ ...drive, category: null, categorySource: null, note: null }),
    empty: () => lookingBack() && !all.length ? [] : [emptyCard(t`暂无行程详情`, all.length ? t`调整筛选条件后再查看。` : t`完成一次行驶后再来查看路线。`)],
    pick(drive, row) {
      if (batchBusy) return;
      const { chosen } = drivesUi;
      if (!chosen.delete(drive.id)) chosen.add(drive.id);
      row.setAttribute('aria-pressed', String(chosen.has(drive.id)));
      updateBatch();
    },
    listTools: chooseBtn, listBar: batchBar,
  });
  ctx.container.append(make('div', { class: 'page records-page' },
    pageHeader(t`行程记录`, t`查看每次行驶的距离、能耗和路线轨迹。`, { onRefresh: () => { notifyParent('refresh-state'); void records.refresh(true); }, actions: [exportBtn] }),
    records.alertEl,
    noticeEl,
    categoryList,
    placeList,
    make('section', { class: 'panel record-filters', 'aria-label': t`筛选行程` },
      make('div', { class: 'filter-bar' }, [textInput, rangeSelect, categorySelect].map(control => make('div', { class: 'field' }, control)), moreBtn, clearBtn),
      datesEl, moreEl),
    records.layout));
  showFilters();
  updateBatch();

  /* ---------- 列表 ---------- */

  function rowParts(drive) {
    const ends = driveEnds(drive);
    const located = finiteNumber(drive.startLat) !== null && finiteNumber(drive.endLat) !== null;
    const tag = drive.category || (drive.legs ? t`合集` : '');
    // 每一项里面不换行
    const facts = [
      timeSpan(drive) + (drive.legs ? t`，共 ${drive.legs.length} 段` : ''),
      formatDurationMin(drive.durationMin),
      finiteNumber(drive.energyKwh) === null ? t`没有耗电记录` : formatKwh(drive.energyKwh),
      ...(finiteNumber(drive.startSoc) === null || finiteNumber(drive.endSoc) === null ? [] : [t`电量 ${formatSocPair(drive.startSoc, drive.endSoc)}`]),
    ];
    return [
      drivesUi.chosen ? make('i', { class: 'choose-box', 'aria-hidden': 'true' }) : null,
      make('span', { class: 'record-main' },
        make('span', { class: 'record-line' },
          make('strong', { class: 'record-title', text: ends ? ends.join(' → ') : t`${formatShortTime(drive.startAt)} 的行程` }),
          make('strong', { class: 'record-side', text: formatNumber(drive.distanceKm, 1) + ' km' })),
        make('span', { class: 'record-line' },
          make('span', { class: 'record-meta', text: factLine(facts) }),
          tag ? badge(tag, drive.category ? 'kind-charge' : 'neutral') : null),
        // 坐标只在两端都没有名称时显示
        !ends && located ? make('span', { class: 'record-meta', text: formatCoord(drive.startLat, drive.startLng) + ' → ' + formatCoord(drive.endLat, drive.endLng) }) : null,
        drive.note ? make('span', { class: 'record-meta record-note', text: drive.note }) : null),
    ];
  }

  function renderList() {
    // 批量操作时只列出能选的
    const shown = filteredDrives().filter(drive => !drivesUi.chosen || !drive.fromNio);
    exportBtn.disabled = !shown.length;
    // 筛选后看不到的行程不再算选中
    if (drivesUi.chosen) drivesUi.chosen = new Set(shown.filter(drive => drivesUi.chosen.has(drive.id)).map(drive => drive.id));
    chooseBtn.hidden = !drivesUi.chosen && shown.every(drive => drive.fromNio);
    updateBatch();
    showFilters();
    totals = dayTotals(shown);
    let none = null;
    if (!all.length) {
      records.statusEl.textContent = t`暂无行程`;
      none = lookingBack() ? emptyCard(t`没有它的行程`, t`车离开账号以后，蔚来不再提供它的行程，只有离开之前导入的才会留下。`)
        : emptyCard(t`还没有行程记录`, t`车辆行驶并产生足够采样后，行程会显示在这里。`);
    } else if (!shown.length) {
      records.statusEl.textContent = t`没有符合条件的行程`;
      none = retryCard(drivesUi.chosen ? t`没有可以批量选择的行程` : t`没有符合条件的行程`, drivesUi.chosen ? t`来自蔚来的行程不能手动分类。` : '', filtering() ? clearFilters : null, t`清除条件`);
    } else {
      const distance = shown.reduce((sum, drive) => sum + (drive.distanceKm || 0), 0);
      const used = shown.filter(drive => consumption(drive) !== null);
      const usedKm = used.reduce((sum, drive) => sum + drivenKm(drive), 0);
      records.statusEl.textContent = t`共 ${shown.length} 条，${formatNumber(distance, 1)} km${(usedKm ? t`，平均百公里 ${formatNumber(used.reduce((sum, drive) => sum + drive.energyKwh, 0) / usedKm * 100, 1)} kWh` : '')}${(unlistedKm && !filtering() && !drivesUi.chosen ? t`。更早的 ${formatNumber(unlistedKm, 0)} km 蔚来只有每天的里程，没有单次行程` : '')}`;
    }
    records.list(shown, none);
  }

  /* ---------- 详情 ---------- */

  function renderLabelForm(drive) {
    if (drive.fromNio) {
      return make('p', { class: 'detail-source' }, drive.category ? badge(drive.category, 'kind-charge') : null,
        make('span', { text: t`来自蔚来的记录，本应用当时没有记录到。分类按规则自动得出，不能手动修改。` }));
    }
    if (!may('operate')) {
      return drive.category || drive.note ? make('p', { class: 'detail-source' }, drive.category ? badge(drive.category, 'kind-charge') : null, drive.note ? make('span', { text: drive.note }) : null) : null;
    }
    const saved = { auto: drive.categorySource !== 'manual', category: drive.category || '', note: drive.note || '' };
    // 没有保存的修改一直留着，车况更新、换一条看再回来都还在
    const draft = drivesUi.drafts.get(drive.id) ?? saved;
    const auto = make('input', { type: 'checkbox', checked: draft.auto });
    const category = make('input', { type: 'text', maxlength: '20', list: 'drive-categories', placeholder: t`不分类`, value: draft.category });
    const note = make('input', { type: 'text', maxlength: '200', placeholder: t`最多 200 字`, value: draft.note });
    const status = make('span', { class: 'form-status', role: 'status' });
    const save = make('button', { type: 'submit', class: 'btn primary', text: t`保存` });
    const update = () => {
      category.disabled = auto.checked;
      const changed = auto.checked !== saved.auto || note.value.trim() !== saved.note || (!auto.checked && category.value.trim() !== saved.category);
      save.disabled = !changed;
      status.textContent = changed ? t`还没有保存` : '';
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
    const form = make('form', { class: 'label-form needs-operate', on: { submit: async event => {
      event.preventDefault();
      if (save.disabled) return;
      save.disabled = true;
      status.textContent = t`正在保存…`;
      try {
        await api('/api/drives/' + encodeURIComponent(drive.id) + '/label', {
          method: 'PUT', body: JSON.stringify({ category: auto.checked ? null : category.value, note: note.value }),
        });
        drivesUi.drafts.delete(drive.id);
        if (!ctx.alive()) return;
        await records.refresh(true);
        // 保存好了但列表没有重新读到
        if (form.isConnected) { Object.assign(saved, { auto: auto.checked, category: category.value.trim(), note: note.value.trim() }); update(); }
        records.tell(t`备注和分类已保存`);
      } catch (error) {
        status.textContent = errorMessage(error);
        save.disabled = false;
      }
    } } },
      field(t`备注`, note), field(t`分类`, category), save,
      make('div', { class: 'label-foot' }, checkboxField(t`按规则自动分类`, auto, drive.categorySource === 'rule' ? t`规则结果：${drive.category}` : ''), status));
    return form;
  }

  function drawDrive(drive) {
    const ends = driveEnds(drive);
    const notice = noticeBox();
    const form = make('div', { class: 'detail-form' }, renderLabelForm(drive));
    const route = make('div', { class: 'trip-route' });
    const info = make('div', { class: 'trip-info' });
    const gpxBtn = make('button', { type: 'button', class: 'btn', text: t`导出 GPX`, title: t`文件包含准确的位置和时间`, disabled: true });
    const shareBtn = drive.fromNio ? null : make('button', { type: 'button', class: 'btn', text: t`分享图片`, disabled: true });
    const insights = drive.fromNio ? [] : driveInsights(drive, all);
    const used = consumption(drive);
    const speed = drive.avgSpeedKmh ?? (drive.durationMin > 0 ? drive.distanceKm / drive.durationMin * 60 : null);
    const nodes = [
      make('div', { class: 'detail-head' },
        make('div', {},
          make('h2', { text: ends ? ends.join(' → ') : t`${formatShortTime(drive.startAt)} 的行程` }),
          make('p', { class: 'panel-sub', text: dayTitle(dayKey(drive.startAt), '') + ' ' + timeSpan(drive) })),
        make('div', { class: 'detail-actions' }, shareBtn, gpxBtn)),
      notice,
      metricList([
        [t`里程`, formatNumber(drive.distanceKm, 1), 'km'], [drive.legs ? t`行驶时间` : t`时长`, formatDurationMin(drive.durationMin)], [t`平均车速`, formatNumber(speed, 0), 'km/h'],
        [t`能耗`, formatKwh(drive.energyKwh).replace(' kWh', ''), finiteNumber(drive.energyKwh) === null ? '' : 'kWh'], [t`百公里电耗`, used === null ? '—' : formatNumber(used, 1), used === null ? '' : 'kWh'], socMetric(drive),
      ]),
      form,
      insights.length ? make('ul', { class: 'drive-insights' }, insights.map(insight =>
        make('li', {}, badge(insight.label, INSIGHT_TONE[insight.tone]), make('span', { text: insight.text })))) : null,
      route,
      renderLegs(drive),
      renderSameRoute(drive),
      drive.fromNio ? null : renderJoin(drive),
      info,
    ];

    const fill = data => {
      let positions = drive.fromNio ? data?.positions : wayOf(data);
      // 合并过的行程，只画本应用没有记录到的几段
      if (drive.legs) positions = positions?.filter(({ sampledAt }) => drive.legs.some(leg => sampledAt >= leg.startAt && sampledAt <= leg.endAt));
      positions = validPositionsOf(positions);
      if (positions.length) {
        gpxBtn.disabled = false;
        gpxBtn.onclick = () => records.tell(saveGpx([{ drive, positions }]) ? t`已导出 GPX，文件包含准确的位置和时间` : t`这次行程没有轨迹，无法导出`);
      }
      if (shareBtn) {
        shareBtn.disabled = false;
        shareBtn.onclick = () => openShareDialog(ctx, {
          fileName: 'nio-mate-drive-' + fileStamp(drive.startAt),
          options: [
            ['curve', t`速度曲线`, true],
            ['route', t`路线形状`, false, t`没有底图，但熟悉路线的人可能认得出来。`],
            ...(ends ? [['places', t`起点和终点名称`, false]] : []),
          ],
          content: chosen => drivePoster(drive, positions, chosen),
        });
      }
      if (positions.length >= 2) {
        route.replaceChildren(routeView({
          positions, samples: drive.fromNio ? [] : validPositionsOf(data.positions), startAt: drive.startAt, endAt: drive.endAt, distance: drive.distanceKm, legs: drive.legs,
          by: drivesUi.mapBy, onBy: by => { drivesUi.mapBy = by; },
        }));
      } else {
        route.replaceChildren(make('h4', { text: t`路线轨迹` }),
          make('p', { class: 'status-line', text: !drive.fromNio ? t`轨迹采样点不足，无法绘制路线。` : data ? t`蔚来没有这次行程的路线。` : t`路线还没有读到。` }));
      }
      const measured = drive.fromNio ? drive.measured : data.measured;
      info.replaceChildren(...infoOf({ ...drive, measured }, ends, positions));
    };
    return {
      nodes, notice, form, fill,
      none: drive.fromNio && finiteNumber(drive.endLat) === null,
      wait: () => route.replaceChildren(make('h4', { text: t`路线轨迹` }), make('div', { class: 'route-waiting' }, statusLine(t`正在加载轨迹…`))),
      fail(card) {
        route.replaceChildren(make('h4', { text: t`路线轨迹` }), card);
        info.replaceChildren(...infoOf(drive, ends, []));
      },
    };
  }

  /** 上面已经写过的数字不再重复 */
  function infoOf(drive, ends, positions) {
    const speeds = positions.map(position => finiteNumber(position.speed)).filter(speed => speed !== null);
    const fastest = speeds.length ? Math.max(...speeds) : finiteNumber(drive.maxSpeedKmh);
    const full = ['start', 'end'].map((side, i) => [i ? t`终点` : t`起点`, placeOf(drive, side)]).filter(([, name], i) => name && name !== ends?.[i]);
    const pair = (from, to) => finiteNumber(from) !== null || finiteNumber(to) !== null;
    const entries = [
      ...full,
      ...(fastest === null ? [] : [[t`最高速度`, formatNumber(fastest, 0) + ' km/h']]),
      ...(finiteNumber(drive.outsideTempAvg) === null ? [] : [[t`车外`, formatNumber(drive.outsideTempAvg, 1) + ' °C' + (drive.fromNio ? t`（当地天气，来自 Open-Meteo）` : '')]]),
      ...(pair(drive.startRangeKm, drive.endRangeKm) ? [[t`续航变化`, formatRangePair(drive.startRangeKm, drive.endRangeKm)]] : []),
      ...(!drive.fromNio && pair(drive.startMileage, drive.endMileage) ? [[t`里程变化`, formatMileagePair(drive.startMileage, drive.endMileage)]] : []),
      ...measuredRows(drive.measured),
      ...(!drive.fromNio && pair(drive.startLat, drive.endLat) ? [[t`起点坐标（WGS-84）`, formatCoord(drive.startLat, drive.startLng)], [t`终点坐标（WGS-84）`, formatCoord(drive.endLat, drive.endLng)]] : []),
    ];
    return entries.length ? [make('h4', { text: t`行程信息` }), makeKv(entries)] : [];
  }

  /** 蔚来测得的部分，以及按路线和地形推算的爬升；短途没有，刚开完的要等后台读取 */
  function measuredRows(measured) {
    if (!measured) return [];
    const { climb } = measured;
    const times = [[t`急加速`, measured.accelerations], [t`急减速`, measured.brakings], [t`急转弯`, measured.turns]].filter(([, count]) => finiteNumber(count) !== null);
    return [
      [t`蔚来测得的耗电`, formatNumber(measured.kwh, 1) + ' kWh' + (measured.distanceKm < 5 ? '' : t`，每百公里 ${formatNumber(measured.kwh / measured.distanceKm * 100, 1)} kWh`)],
      ...(finiteNumber(measured.driving) === null ? [] : [[t`其中行驶`, t`${formatNumber(measured.driving, 0)}%，其余为空调、座舱和电子设备`]]),
      ...(finiteNumber(measured.recovered) === null ? [] : [[t`能量回收`, t`${formatNumber(measured.recovered, 0)}%（占行驶耗电）`]]),
      ...(climb ? [[t`爬升、下降`, t`${(climb.up || climb.down ? t`约 ${climb.up} 米、${climb.down} 米` : t`起伏不到 10 米`)}（海拔 ${climb.lowest}–${climb.highest} 米）`]] : []),
      ...(times.length ? [[t`急加速、急减速、急转弯`, t`${times.map(([, count]) => count).join(t`、`)} 次`]] : []),
      ...assistedRows(measured),
    ];
  }

  /** 蔚来统计的这次行程的辅助驾驶；没有用过时不列 */
  function assistedRows({ assisted, distanceKm }) {
    if (!(assisted?.assistedKm > 0 || assisted?.nopKm > 0)) return [];
    const km = value => formatNumber(value, 1) + ' km';
    const { nopKm = 0, nopHighwayKm: highway, nopCityKm: city, nopSeconds } = assisted;
    // 2026-03-20 以前没有区分高速和城区，两项都是 0
    const parts = [[t`高速`, highway], [t`城区`, city]].filter(([, value]) => value >= 0.05).map(([name, value]) => name + ' ' + km(value));
    const other = (assisted.assistedKm ?? 0) - nopKm;
    const praise = [assisted.zeroTouch && t`零介入（用 NOP+ 时没有中断）`, assisted.zeroHardBrake && t`零重刹（用 NOP+ 时没有重刹）`].filter(Boolean);
    return [
      ...(nopKm > 0 ? [[t`NOP+ 里程`, t`${km(nopKm)}，占 ${Math.min(100, Math.round(nopKm / distanceKm * 100))}%${(parts.length ? t`（${parts.join(t`，`)}）` : '')}`]] : []),
      ...(nopKm > 0 && nopSeconds >= 60 ? [[t`NOP+ 时长`, formatDurationMin(Math.round(nopSeconds / 60))]] : []),
      ...(other >= 0.05 ? [[t`其他辅助驾驶`, km(other)]] : []),
      ...(nopKm > 0 && praise.length ? [[t`蔚来的评定`, praise.join(t`、`)]] : []),
    ];
  }

  /** 合并过的行程，每一段什么时候开、开了多远 */
  function renderLegs(drive) {
    if (!drive.legs) return null;
    return make('details', { class: 'trip-legs' },
      make('summary', { text: t`合集，共 ${drive.legs.length} 段` }),
      responsiveTable([{ label: t`出发` }, { label: t`里程`, align: 'right' }, { label: t`时长`, align: 'right' }, { label: t`能耗`, align: 'right' }],
        drive.legs.map(leg => [
          { index: 0, content: formatDateTime(leg.startAt) },
          { index: 1, content: formatNumber(leg.distanceKm, 1) + ' km' },
          { index: 2, content: formatDurationMin(leg.durationMin) },
          { index: 3, content: formatKwh(leg.energyKwh) },
        ]), true),
      make('p', { class: 'chart-note', text: t`这条行程在蔚来 APP 里合并过，统计、纪录和旅途都按每一段算。${drive.legsFrom === 'originals'
        ? t`每段的时间和里程取自 APP 的「查看原旅程」，能耗按轨迹估算。`
        : t`没有读到 APP 的「原旅程」，这里按中途停车 30 分钟以上拆开，每段的里程和能耗是按轨迹估算的。`}` }));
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
      table.replaceChildren(responsiveTable([{ label: t`出发` }, { label: t`时长`, align: 'right' }, { label: t`百公里电耗`, align: 'right' }, { label: t`车外`, align: 'right' }],
        items.map(item => [
          { index: 0, content: item === drive ? make('strong', { text: t`${formatDateTime(item.startAt)}（这次）` })
            : make('button', { type: 'button', class: 'link-button', text: formatDateTime(item.startAt), on: { click: () => { records.select(item, { reveal: true }); if (narrow.matches) window.scrollTo(0, 0); } } }) },
          { index: 1, content: formatDurationMin(item.durationMin) },
          { index: 2, content: used(item) === Infinity ? '—' : make('span', {}, formatNumber(used(item), 1) + ' kWh', item === best ? badge(t`最省`, 'ongoing') : null) },
          { index: 3, content: finiteNumber(item.outsideTempAvg) === null ? '—' : formatNumber(item.outsideTempAvg, 1) + ' °C' },
        ]), true));
      more.hidden = count >= others.length;
      more.textContent = t`再列 ${Math.min(20, others.length - count)} 次`;
    };
    list();
    return make('section', { class: 'same-route' }, make('h4', { text: t`同一路线（共 ${(others.length + 1)} 次）` }), table, more);
  }

  function renderJoin(drive) {
    const status = make('p', { class: 'form-status', role: 'status' });
    const change = async (method, done) => {
      status.textContent = t`正在处理…`;
      try {
        const result = await api('/api/drives/' + encodeURIComponent(drive.id) + '/join', { method });
        if (!ctx.alive()) return;
        drivesUi.selectedId = result.id;
        await records.refresh(true);
        records.tell(done);
      } catch (error) {
        status.textContent = errorMessage(error);
      }
    };
    const before = drives[drives.findIndex(item => item.id === drive.id) + 1];
    if (!before && !drive.joined) return null;
    return make('section', { class: 'drive-join needs-operate' },
      make('h4', { text: t`合并行程` }),
      make('p', { class: 'panel-sub', text: drive.joined ? t`这次行程由几段合并而成，拆开后恢复原样。` : t`中途短暂停车时，一次出行会被记成两段，可以合并。中间有充电或换电时不能合并。` }),
      make('div', { class: 'detail-actions' },
        before ? make('button', { type: 'button', class: 'btn', text: t`与前一次合并（${formatDateTime(before.startAt)}）`, on: { click: () => void change('PUT', t`行程已合并`) } }) : null,
        drive.joined ? make('button', { type: 'button', class: 'btn ghost', text: t`拆开`, on: { click: () => void change('DELETE', t`行程已拆开`) } }) : null),
      status);
  }

  /* ---------- 读取 ---------- */

  /** 上一次读到的内容，用来判断有没有变 */
  let listText = '';
  /** 蔚来只有每天的里程、没有单次行程的部分，打开页面时读一次；旧版服务器没有 */
  let unlistedKm = null;

  async function readLists() {
    const [data, more, km] = await Promise.all([api('/api/drives?limit=100000'), api('/api/earlier-drives').catch(() => ({})),
      unlistedKm ?? api('/api/statistics').then(({ statistics }) => statistics.months.reduce((sum, row) => sum + (row.driveUnlistedKm ?? 0), 0)).catch(() => 0)]);
    unlistedKm = km;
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
    categorySelect.replaceChildren(make('option', { value: 'all', text: t`全部分类` }), make('option', { value: '', text: t`未分类` }),
      ...names.map(value => make('option', { value, text: value })));
    categorySelect.value = drivesUi.category;
    return true;
  }

  await records.load();
}

/* ---------- States page ---------- */

async function renderStatesPage(ctx, options = {}) {
  const embedded = Boolean(options.embedded);
  const alertEl = alertBox();
  const noticeEl = noticeBox();
  const legendEl = make('div', { class: 'legend', 'aria-label': t`状态图例` });
  for (const state of STATE_ORDER) {
    const meta = STATE_META[state];
    legendEl.append(make('span', { class: 'legend-item' },
      make('span', { class: 'swatch ' + meta.className }),
      meta.label));
  }
  const timelineWrap = make('div', { class: 'state-timeline-wrap' });
  const summaryEl = make('div', { class: 'state-summary' });
  const listStatus = make('p', { class: 'status-line', role: 'status', text: t`正在加载车辆状态…` });
  const listEl = make('div', { class: 'state-list' });

  const page = make('div', { class: 'page' + (embedded ? ' embedded' : '') },
    pageHeader(t`车辆状态`, t`驻车、行驶、充电和换电的时间线；换电为独立状态。`, {
      onRefresh: embedded ? null : requestRefresh,
      headingTag: embedded ? 'h2' : 'h1',
    }),
    alertEl,
    noticeEl,
    make('section', { class: 'panel' },
      make('div', { class: 'panel-head' },
        make('div', {},
          make('h2', { text: t`状态图例` }),
          make('p', { class: 'panel-sub', text: t`四种状态使用不同颜色与文字标签。` }))),
      legendEl,
      timelineWrap),
    summaryEl,
    make('section', { class: 'panel' },
      make('div', { class: 'panel-head' },
        make('div', {},
          make('h2', { text: t`状态记录` }),
          make('p', { class: 'panel-sub', text: t`按开始时间倒序排列；未结束的状态显示为进行中。` }))),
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
      'aria-label': t`车辆状态时间线，从 ${formatDateTime(firstStart)} 到 ${formatDateTime(lastEnd)}`,
    });
    for (const segment of segments) {
      const node = make('span', { class: 'state-seg ' + segment.meta.className });
      // 按真实起止时间百分比定位，不设最小宽度与间隔；段数再多也不会把末尾进行中段挤出可视区。
      const startPct = Math.min(100, Math.max(0, ((segment.start - firstStart) / total) * 100));
      const endPct = Math.min(100, Math.max(startPct, ((segment.end - firstStart) / total) * 100));
      node.style.left = startPct.toFixed(4) + '%';
      node.style.width = (endPct - startPct).toFixed(4) + '%';
      const endText = finiteNumber(segment.state.endAt) === null ? t`进行中` : formatDateTime(segment.state.endAt);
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
        make('strong', { class: 'stat-value', text: t`${formatCount(entry.count)} 段` }),
        make('div', { class: 'stat-sub' },
          make('span', { text: t`累计 ${formatDurationMin(entry.duration / 60000)}${(entry.ongoing ? t`（含进行中）` : '')}` }))));
    }
  }

  function renderList(states, now) {
    clearNode(listEl);
    const sorted = [...states].sort((a, b) => finiteNumber(b.startAt) - finiteNumber(a.startAt));
    if (!sorted.length) {
      listEl.append(emptyCard(t`还没有车辆状态记录`, t`车辆采样后，状态时间线会显示在这里。`));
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
        { index: 2, content: ongoing ? badge(t`进行中`, 'ongoing') : formatDateTime(end) },
        { index: 3, content: (ongoing ? t`进行中 · ` : '') + formatDurationMin(duration / 60000) },
      ];
    });
    listEl.append(responsiveTable(
      [{ label: t`状态` }, { label: t`开始时间` }, { label: t`结束时间` }, { label: t`时长` }],
      rows,
    ));
  }

  async function loadStates() {
    setPageAlert(alertEl, '');
    showMessage(noticeEl, '');
    listStatus.textContent = t`正在加载车辆状态…`;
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
        listStatus.textContent = t`暂无状态记录`;
        clearNode(summaryEl);
        clearNode(timelineWrap);
        timelineWrap.append(emptyCard(t`暂无状态时间线`, t`车辆采样后会自动生成状态时间线。`));
        clearNode(listEl);
        listEl.append(emptyCard(t`还没有车辆状态记录`, t`车辆采样后，状态列表会显示在这里。`));
        return;
      }
      listStatus.textContent = t`共 ${states.length} 段状态`;
      renderTimeline(states, now);
      renderSummary(states, now);
      renderList(states, now);
    } catch (error) {
      if (!ctx.alive()) return;
      setPageAlert(alertEl, error);
      listStatus.textContent = t`加载失败`;
      const retry = () => { void loadStates(); };
      clearNode(summaryEl);
      clearNode(timelineWrap);
      timelineWrap.append(emptyCard(t`无法加载状态时间线`, t`请重试加载车辆状态。`));
      clearNode(listEl);
      listEl.append(retryCard(t`无法加载车辆状态`, errorMessage(error), retry));
    }
  }

  await loadStates();
}

/* ---------- Updates page ---------- */

async function renderUpdatesPage(ctx, options = {}) {
  const embedded = Boolean(options.embedded);
  const alertEl = alertBox();
  const noticeEl = noticeBox();
  const listStatus = make('p', { class: 'status-line', role: 'status', text: t`正在加载软件更新…` });
  const summaryEl = make('div', { class: 'update-summary' });
  const timelineEl = make('ol', { class: 'timeline' });

  const page = make('div', { class: 'page' + (embedded ? ' embedded' : '') },
    pageHeader(t`软件更新`, t`车机升级过哪些版本，每个版本更新了什么。`, {
      onRefresh: embedded ? null : requestRefresh,
      headingTag: embedded ? 'h2' : 'h1',
    }),
    alertEl,
    noticeEl,
    summaryEl,
    make('section', { class: 'panel' },
      make('div', { class: 'panel-head' },
        make('div', {},
          make('h2', { text: t`版本时间线` }),
          make('p', { class: 'panel-sub', text: t`新的在前。更新内容自动取自蔚来的官方公告；有些小版本没有公告，可以自己添加。同一版本的几辆车共用一份。` }))),
      listStatus,
      timelineEl));
  ctx.container.append(page);

  const nameOf = entry => entry.name || entry.version || t`未知版本`;

  function openNoteDialog(entry) {
    const linkInput = make('input', { type: 'url', maxlength: '1000', placeholder: 'https://', value: entry.note?.link || '' });
    const textInput = make('textarea', { class: 'note-input', maxlength: '20000', rows: '12', placeholder: t`把 APP 里的更新内容粘贴到这里，会按标题和条目排好。` });
    textInput.value = entry.note?.text || '';
    const errorEl = alertBox();
    const cancelBtn = make('button', { type: 'button', class: 'btn', text: t`取消` });
    const submitBtn = make('button', { type: 'submit', class: 'btn primary', text: t`保存` });
    const closeBtn = make('button', { type: 'button', class: 'btn ghost', text: t`关闭`, 'aria-label': t`关闭对话框` });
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
        if (ctx.alive()) showMessage(noticeEl, note.text.trim() || note.link.trim() ? t`已保存 ${nameOf(entry)} 的更新内容` : t`已清空 ${nameOf(entry)} 的更新内容`);
      }).catch(error => {
        if (!ctx.alive()) return;
        submitBtn.disabled = false;
        showMessage(errorEl, errorMessage(error));
      });
    };
    const dialog = make('dialog', { class: 'modal', 'aria-label': t`${nameOf(entry)} 的更新内容` },
      make('div', { class: 'modal-body' },
        make('div', { class: 'modal-head' }, make('h2', { text: t`${nameOf(entry)} 的更新内容` }), closeBtn),
        make('form', { class: 'dialog-form', novalidate: true, on: { submit: save } },
          field(t`更新内容`, textInput),
          field(t`文章链接（选填）`, linkInput, t`没有文字时可以只填链接。两项都清空后保存，就会删除；有官方公告时恢复为公告。`),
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
      return make('div', { class: 'release-note empty' }, make('span', { text: t`还没有更新内容` }), editBtn(t`添加更新内容`));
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
      make('summary', { text: t`更新内容` }),
      body,
      make('div', { class: 'release-note-foot' },
        entry.note.link ? make('a', { href: entry.note.link, target: '_blank', rel: 'noreferrer', text: entry.noteByNio ? t`查看蔚来官方公告` : t`查看原文` }) : null,
        editBtn(t`编辑`)));
  }

  /** 升级前后 30 天的电耗。前后跑的路和天气不同，所以另给出相同车速下的变化 */
  function changeSection({ before, after, sameSpeed }) {
    const part = ({ per100, km, trips }) => t`${formatNumber(per100, 1)} kWh（${trips} 段行程，${formatNumber(km, 0)} km）`;
    const change = Math.abs(sameSpeed ?? 0) < 1 ? t`基本没有变化` : (sameSpeed > 0 ? t`多用 ` : t`少用 `) + formatNumber(Math.abs(sameSpeed), 0) + '%';
    return make('div', { class: 'update-change' },
      make('h4', { text: t`升级前后的百公里电耗` }),
      makeKv([
        [t`升级前 30 天`, part(before)],
        [t`升级后 30 天`, part(after)],
        ...(sameSpeed === null ? [] : [[t`相同车速下行驶用电`, change]]),
      ]),
      make('p', { class: 'chart-note', text: t`数据来自蔚来的行程记录，不含 5 km 以下的行程。行驶用电不含空调和座舱设备；气温低时行驶本身也更费电，这部分没有扣除。` }));
  }

  function versionCard(entry, { current = false, step = '', rows, open = false, change }) {
    return make('li', { class: 'timeline-item' + (current ? ' current' : '') },
      make('article', { class: 'update-card' },
        make('div', { class: 'update-card-head' },
          make('h3', { text: nameOf(entry) }),
          current ? badge(t`当前版本`, 'kind-charge') : step ? badge(step, 'ongoing') : null),
        makeKv(rows),
        change ? changeSection(change) : null,
        noteSection(entry, open),
        entry.name ? make('p', { class: 'raw-version', text: t`完整版本号 ${entry.version}` }) : null));
  }

  async function loadUpdates() {
    setPageAlert(alertEl, '');
    showMessage(noticeEl, '');
    listStatus.textContent = t`正在加载软件更新…`;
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
      // 离开账号的车停在最后一次采样，不再写它正在下载
      const coming = lookingBack() ? null : data.coming ?? null;
      if (!coming && !updates.length && !earlier.length) {
        listStatus.textContent = t`暂无软件更新记录`;
        timelineEl.classList.add('is-empty');
        timelineEl.append(make('li', { class: 'timeline-empty' },
          emptyCard(t`还没有软件更新记录`, t`车辆上报新的软件版本后会显示在这里。`)));
        return;
      }
      listStatus.textContent = t`共 ${(updates.length + earlier.length)} 个版本${(coming ? t`，另有 1 个还没装上` : '')}`;
      const sorted = [...updates].sort((a, b) => (finiteNumber(b.startAt) ?? 0) - (finiteNumber(a.startAt) ?? 0));
      if (coming) {
        timelineEl.append(versionCard(coming, {
          step: updateStep(coming.step, coming.percent),
          open: true,
          rows: [[t`蔚来发布`, formatDate(coming.releasedAt)], [t`换上新版`, t`还没有装上`]],
        }));
      }
      sorted.forEach((update, index) => {
        const ongoing = update.endAt === null || update.endAt === undefined;
        // 最早的一条是开始记录时已有的版本，车辆没有报告安装时间时，不知道是哪天装上的
        const startAt = index === sorted.length - 1 ? installed(update.version) : update.startAt;
        const used = formatDurationMin(((ongoing ? Date.now() : update.endAt) - (startAt ?? update.startAt)) / 60000);
        if (index === 0) {
          summaryEl.append(make('article', { class: 'stat-card' },
            make('div', { class: 'stat-label', text: lookingBack() ? t`最后的版本` : t`当前版本` }),
            make('strong', { class: 'stat-value version-value', text: nameOf(update) }),
            make('div', { class: 'stat-sub' },
              make('span', { text: (startAt ? t`已使用 ` : t`至少已使用 `) + used }))));
        }
        timelineEl.append(versionCard(update, {
          current: ongoing,
          open: index === 0 && !coming,
          change: changes.find(entry => entry.version === update.version),
          rows: [
            [t`蔚来发布`, formatDate(update.releasedAt)],
            [t`换上新版`, startAt ? formatDateTime(startAt) : t`记录开始时已是这个版本`],
            [t`使用时长`, (startAt ? '' : t`至少 `) + used],
          ],
        }));
      });
      for (const release of earlier) {
        timelineEl.append(versionCard(release, {
          rows: [[t`蔚来发布`, formatDate(release.releasedAt)], [t`使用时间`, t`早于开始记录，没有数据`]],
        }));
      }
    } catch (error) {
      if (!ctx.alive()) return;
      setPageAlert(alertEl, error);
      listStatus.textContent = t`加载失败`;
      clearNode(summaryEl);
      timelineEl.classList.add('is-empty');
      clearNode(timelineEl);
      timelineEl.append(make('li', { class: 'timeline-empty' },
        retryCard(t`无法加载软件更新`, errorMessage(error), () => { void loadUpdates(); })));
    }
  }

  await loadUpdates();
}

/* ---------- Log page (legacy alias) ---------- */

async function renderLogPage(ctx) {
  const statesSlot = make('div', { class: 'page-part' });
  const updatesSlot = make('div', { class: 'page-part' });
  const page = make('div', { class: 'page log-page' },
    pageHeader(t`车辆日志`, t`车辆状态时间线与软件版本更新记录。`, { onRefresh: requestRefresh }),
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
  if (name.length < 1 || name.length > 80) return { error: t`请输入 1 到 80 个字符的围栏名称` };
  const lat = values.lat.trim() === '' ? Number.NaN : Number(values.lat);
  if (!Number.isFinite(lat) || lat < -90 || lat > 90) return { error: t`纬度必须是 -90 到 90 之间的数字` };
  const lng = values.lng.trim() === '' ? Number.NaN : Number(values.lng);
  if (!Number.isFinite(lng) || lng < -180 || lng > 180) return { error: t`经度必须是 -180 到 180 之间的数字` };
  const radiusM = values.radiusM.trim() === '' ? Number.NaN : Number(values.radiusM);
  if (!Number.isFinite(radiusM) || radiusM <= 0 || radiusM > 100000) {
    return { error: t`半径必须大于 0 且不超过 100000 米` };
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
    return { error: t`费率必须是 0 到 100000 之间的数字` };
  }
  const tariffs = [];
  for (const [index, tariff] of values.tariffs.entries()) {
    const label = t`第 ${(index + 1)} 版电价`;
    const price = parseRate(tariff.costPerKwh);
    if (price === null) return { error: t`${label}的电费必须是 0 到 100000 之间的数字` };
    const periods = [];
    for (const input of tariff.periods) {
      // 时间框无法输入 24:00，结束填 00:00 即当天结束
      const period = { ...input, end: input.end === '00:00' ? '24:00' : input.end };
      const periodPrice = period.costPerKwh.trim() === '' ? null : parseRate(period.costPerKwh);
      if (!period.start || !period.end || periodPrice === null) return { error: t`${label}有时段没有填完整` };
      if (period.start === period.end) return { error: t`${label}有时段的开始和结束时间相同` };
      periods.push({ ...period, costPerKwh: periodPrice });
    }
    if (tariffs.some(other => (other.from || '') === tariff.from)) return { error: t`每版电价的生效日期不能相同` };
    tariffs.push({ ...(tariff.from ? { from: tariff.from } : {}), costPerKwh: price, periods });
  }
  const parking = {};
  for (const [name, label] of PARKING_FIELDS) {
    const number = parseRate(values.parking[name]);
    if (number === null || (name.endsWith('Minutes') && (number > 1440 || !Number.isInteger(number)))) {
      return { error: t`停车规则的“${label}”不正确` };
    }
    parking[name] = number;
  }
  if (parking.stepPrice > 0 && !parking.stepMinutes) return { error: t`请填写停车的计费单位（分钟）` };
  const hasParking = parking.stepPrice > 0 || parking.entryFee > 0 || parking.monthlyFee > 0;
  if (values.notes.length > 500) return { error: t`备注过长` };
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
const TARIFF_DAYS = [['all', t`每天`], ['weekday', t`工作日`], ['weekend', t`周末`]];

/** 分时电价编辑器：若干版电价，每版一个生效日期、一个基础电费和若干时段 */
function tariffEditor(initial) {
  const versions = make('div', { class: 'tariff-list' });
  const price = (value, label) => make('input', {
    type: 'number', step: '0.0001', min: '0', max: '100000', inputmode: 'decimal', placeholder: t`元/度`, 'aria-label': label, value: value ?? '',
  });

  function addPeriod(list, period = {}) {
    const row = make('div', { class: 'tariff-period' },
      make('select', { 'aria-label': t`适用日期`, value: period.days || 'all' },
        TARIFF_DAYS.map(([value, text]) => make('option', { value, text }))),
      make('input', { type: 'time', 'aria-label': t`开始时间`, value: period.start || '22:00' }),
      make('span', { text: t`至` }),
      make('input', { type: 'time', 'aria-label': t`结束时间`, value: period.end === '24:00' ? '00:00' : period.end || '08:00' }),
      price(period.costPerKwh, t`时段电费（元/度）`),
      make('button', { type: 'button', class: 'btn ghost', text: t`删除`, 'aria-label': t`删除时段`, on: { click: () => row.remove() } }));
    list.append(row);
  }

  function addVersion(tariff = {}) {
    const periods = make('div', { class: 'tariff-periods' });
    const box = make('section', { class: 'tariff-version' },
      make('div', { class: 'form-grid' },
        field(t`生效日期`, make('input', { type: 'date', name: 'from', value: tariff.from || '' }), t`留空表示一直有效`),
        field(t`其他时间电费（元/度）`, make('input', {
          type: 'number', name: 'base', step: '0.0001', min: '0', max: '100000', inputmode: 'decimal', value: tariff.costPerKwh ?? '',
        }))),
      periods,
      make('div', { class: 'card-actions' },
        make('button', { type: 'button', class: 'btn', text: t`添加时段`, on: { click: () => addPeriod(periods) } }),
        make('button', { type: 'button', class: 'btn ghost', text: t`删除这版电价`, on: { click: () => box.remove() } })));
    for (const period of tariff.periods || []) addPeriod(periods, period);
    if (!tariff.periods) addPeriod(periods);
    versions.append(box);
  }

  for (const tariff of initial || []) addVersion(tariff);
  return {
    node: make('fieldset', { class: 'tariff-editor' },
      make('legend', { text: t`分时电价（可选）` }),
      make('p', { class: 'field-hint', text: t`设置后代替上面的电费。调价时新增一版并填写生效日期，之前的账单不变。工作日和周末按当天日期判断，不含法定节假日。全天填 00:00 至 00:00；时段重叠时以排在前面的为准。` }),
      versions,
      make('button', { type: 'button', class: 'btn', text: t`添加一版电价`, on: { click: () => addVersion() } })),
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
  ['freeMinutes', t`免费时长（分钟）`, t`超过后才开始计费`],
  ['stepMinutes', t`计费单位（分钟）`, t`不足一个单位按一个单位算`],
  ['stepPrice', t`每单位价格（元）`, ''],
  ['entryFee', t`入场费（元）`, t`超过免费时长后每次收一次`],
  ['dailyCap', t`每 24 小时封顶（元）`, t`不含入场费；0 表示不封顶`],
  ['monthlyFee', t`月租（元）`, t`填写后不再按次计费，当月停过就记一次`],
];

function parkingEditor(rule) {
  const inputs = Object.fromEntries(PARKING_FIELDS.map(([name]) => [name, make('input', {
    type: 'number', name: 'parking-' + name, min: '0', step: name.endsWith('Minutes') ? '1' : '0.01', inputmode: 'decimal',
    value: rule?.[name] || '', placeholder: '0',
  })]));
  return {
    node: make('fieldset', { class: 'tariff-editor parking-editor' },
      make('legend', { text: t`停车费（可选）` }),
      make('div', { class: 'form-grid' }, PARKING_FIELDS.map(([name, label, hint]) => field(label, inputs[name], hint)))),
    read: () => Object.fromEntries(PARKING_FIELDS.map(([name]) => [name, inputs[name].value])),
  };
}

function parkingSummary(rule) {
  if (rule.monthlyFee > 0) return t`月租 ${formatCost(rule.monthlyFee)}`;
  return [
    rule.freeMinutes > 0 ? t`前 ${rule.freeMinutes} 分钟免费` : '',
    rule.entryFee > 0 ? t`入场 ${formatCost(rule.entryFee)}` : '',
    rule.stepPrice > 0 ? t`每 ${rule.stepMinutes} 分钟 ${formatCost(rule.stepPrice)}` : '',
    rule.dailyCap > 0 ? t`封顶 ${formatCost(rule.dailyCap)}` : '',
  ].filter(Boolean).join(t`；`);
}

function tariffSummary(tariffs) {
  const today = new Intl.DateTimeFormat('sv-SE', { timeZone: 'Asia/Shanghai' }).format(new Date());
  const current = tariffs.filter(tariff => !tariff.from || tariff.from <= today).pop();
  if (!current) return t`${tariffs[0].from} 起生效`;
  return [t`其他时间 ${formatCost(current.costPerKwh)}`, ...current.periods.map(period =>
    (period.days === 'all' ? '' : TARIFF_DAYS.find(([value]) => value === period.days)[1] + ' ')
      + period.start + '–' + period.end + ' ' + formatCost(period.costPerKwh))].join(t`；`);
}

/** 拖动地图选位置：正中的圆点就是围栏中心，圆圈是半径。选好的坐标写进输入框，改输入框时地图跟着移动 */
function locationPicker(latInput, lngInput, radiusInput) {
  // 还没有坐标时显示全国
  const view = { ...toWorld(35, 105), zoom: 4 };
  const images = new Map();
  const tiles = make('div', { class: 'pick-tiles', 'aria-hidden': 'true' });
  const ring = make('i', { class: 'pick-ring', 'aria-hidden': 'true' });
  const zoomButton = (text, label, by) => make('button', { type: 'button', class: 'btn', text, 'aria-label': label, on: { click: () => zoom(by) } });
  const map = make('div', { class: 'pick-map', tabindex: '0', role: 'group', 'aria-label': t`在地图上选择围栏中心，可以拖动，或按方向键移动` },
    tiles, ring, make('i', { class: 'pick-pin', 'aria-hidden': 'true' }),
    make('div', { class: 'pick-zoom' }, zoomButton('+', t`放大`, 1), zoomButton('−', t`缩小`, -1)),
    make('small', { text: t`© 高德地图` }));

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
  const listStatus = make('p', { class: 'status-line', role: 'status', text: t`正在加载地理围栏…` });
  const listEl = make('div', { class: 'geofence-grid' });
  const parkingEl = make('section', { class: 'panel', hidden: true });
  const newButton = make('button', { type: 'button', class: 'btn primary needs-operate', text: t`新建围栏` });
  let activeDialog = null;

  function closeActiveDialog() {
    if (activeDialog && activeDialog.isConnected) activeDialog.close();
    activeDialog = null;
  }

  const page = make('div', { class: 'page' },
    pageHeader(t`地理围栏`, t`围栏内发生的充电或换电记录会按费率估算费用；坐标为 WGS-84。`, {
      onRefresh: requestRefresh,
      actions: [newButton],
    }),
    alertEl,
    noticeEl,
    make('section', { class: 'panel' },
      make('div', { class: 'panel-head' },
        make('div', {},
          make('h2', { text: t`围栏列表` }),
          make('p', { class: 'panel-sub', text: t`费用计算为叠加式：电量费 + 时长费 + 单次服务费。` }))),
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
        make('h2', { text: t`停车记录` }),
        make('p', { class: 'panel-sub', text: t`按两段行驶之间的停留估算，修改规则后全部重算。标注“约”的，是没有采到前后行驶，实际可能更长。` }))),
      make('p', { class: 'status-line', text: months.length
        ? months.slice(0, 3).map(([month, cost]) => month + ' ' + formatCost(cost)).join(t`；`)
        : t`还没有落在这些围栏内的停车` }),
      shown.length ? responsiveTable(
        [{ label: t`地点` }, { label: t`开始` }, { label: t`结束` }, { label: t`时长`, align: 'right' }, { label: t`费用`, align: 'right' }],
        shown.map(record => [
          { index: 0, content: record.geofenceName },
          { index: 1, content: formatDateTime(record.startAt) },
          { index: 2, content: record.endAt === null ? t`停放中` : formatDateTime(record.endAt) },
          { index: 3, content: (record.approximate ? t`约 ` : '') + formatDurationMin(record.minutes) },
          { index: 4, content: record.rented ? t`月租` : formatCost(record.cost) },
        ])) : '',
      parking.records.length > shown.length
        ? make('p', { class: 'panel-sub', text: t`只显示最近 ${PARKING_SHOWN} 条，共 ${parking.records.length} 条。` }) : '');
  }

  function openGeofenceDialog(fence) {
    closeActiveDialog();
    const editing = Boolean(fence);
    const nameInput = make('input', {
      type: 'text', name: 'name', maxlength: '80', required: true,
      value: fence?.name || '', placeholder: t`如 家附近充电站`,
    });
    const latInput = make('input', {
      type: 'number', name: 'lat', step: 'any', required: true, inputmode: 'decimal',
      value: fence?.lat ?? '', placeholder: t`如 31.2304`,
    });
    const lngInput = make('input', {
      type: 'number', name: 'lng', step: 'any', required: true, inputmode: 'decimal',
      value: fence?.lng ?? '', placeholder: t`如 121.4737`,
    });
    const radiusInput = make('input', {
      type: 'number', name: 'radiusM', step: 'any', required: true, inputmode: 'decimal',
      value: fence?.radiusM ?? '200', placeholder: t`如 200`,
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
      name: 'notes', maxlength: '500', rows: '3', placeholder: t`可选备注，最多 500 字`,
    });
    notesInput.value = fence?.notes || '';
    const picker = locationPicker(latInput, lngInput, radiusInput);
    const tariffs = tariffEditor(fence?.tariffs);
    const parking = parkingEditor(fence?.parking);
    const notifyInput = make('input', { type: 'checkbox', name: 'notify' });
    notifyInput.checked = Boolean(fence?.notify);
    const errorEl = make('div', { class: 'alert', role: 'alert', hidden: true });
    const cancelBtn = make('button', { type: 'button', class: 'btn', text: t`取消` });
    const submitBtn = make('button', { type: 'submit', class: 'btn primary', text: editing ? t`保存修改` : t`创建围栏` });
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
        submitBtn.textContent = t`保存中…`;
        const request = editing
          ? api('/api/geofences/' + encodeURIComponent(fence.id), { method: 'PUT', body: JSON.stringify(parsed.payload) })
          : api('/api/geofences', { method: 'POST', body: JSON.stringify(parsed.payload) });
        request.then(() => {
          if (!ctx.alive()) return;
          notifyParent('refresh-state');
          showMessage(noticeEl, editing ? t`地理围栏已更新` : t`地理围栏已创建`);
          dialog.close();
          void loadGeofences();
        }).catch(error => {
          if (!ctx.alive()) return;
          busy = false;
          submitBtn.disabled = false;
          cancelBtn.disabled = false;
          submitBtn.textContent = editing ? t`保存修改` : t`创建围栏`;
          showMessage(errorEl, error instanceof Error ? error.message : t`保存围栏失败`);
        });
      } },
    },
      picker.node,
      make('p', { class: 'field-hint', text: t`拖动或点选地图，让圆点落在围栏中心；圆圈是围栏范围。` }),
      make('div', { class: 'form-grid titled' },
        field(t`名称`, nameInput),
        field(t`纬度（WGS-84）`, latInput, t`-90 到 90`),
        field(t`经度（WGS-84）`, lngInput, t`-180 到 180`),
        field(t`半径（米）`, radiusInput, t`大于 0，最大 100000`),
        field(t`电费（元/度）`, kwhInput, t`按估算电量计费`),
        field(t`服务费（元/分钟）`, minuteInput, t`按补能时长计费`),
        field(t`单次服务费（元）`, feeInput, t`每次补能固定收取`),
        field(t`备注`, notesInput, t`最多 500 字`)),
      checkboxField(t`到达和离开时提醒我`, notifyInput, t`Mac 端发系统通知；填写了推送地址时同时推送。停车后立即提醒，行驶中需连续两次采样确认。`),
      tariffs.node,
      parking.node,
      make('p', { class: 'field-hint', text: t`三项费率相加；不使用某项时填 0。修改围栏后，历史记录费用会自动重算。` }),
      errorEl,
      make('div', { class: 'form-actions' }, cancelBtn, submitBtn));

    const dialog = make('dialog', { class: 'modal', 'aria-label': editing ? t`编辑地理围栏` : t`新建地理围栏` },
      make('div', { class: 'modal-body' },
        make('div', { class: 'modal-head' },
          make('h2', { text: editing ? t`编辑地理围栏` : t`新建地理围栏` }),
          make('button', { type: 'button', class: 'btn ghost', text: t`关闭`, 'aria-label': t`关闭对话框` })),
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
    const cancelBtn = make('button', { type: 'button', class: 'btn', text: t`取消` });
    const deleteBtn = make('button', { type: 'button', class: 'btn danger', text: t`确认删除` });
    let busy = false;

    const dialog = make('dialog', { class: 'modal', 'aria-label': t`删除地理围栏` },
      make('div', { class: 'modal-body' },
        make('div', { class: 'modal-head' },
          make('h2', { text: t`删除地理围栏` }),
          make('button', { type: 'button', class: 'btn ghost', text: t`关闭`, 'aria-label': t`关闭对话框` })),
        make('p', { text: t`确定删除“${fence.name}”吗？该围栏匹配过的补能记录会重新计算费用，历史记录不会删除。` }),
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
      deleteBtn.textContent = t`删除中…`;
      showMessage(errorEl, '');
      api('/api/geofences/' + encodeURIComponent(fence.id), { method: 'DELETE' }).then(() => {
        if (!ctx.alive()) return;
        notifyParent('refresh-state');
        showMessage(noticeEl, t`地理围栏已删除`);
        dialog.close();
        void loadGeofences();
      }).catch(error => {
        if (!ctx.alive()) return;
        busy = false;
        cancelBtn.disabled = false;
        deleteBtn.disabled = false;
        deleteBtn.textContent = t`确认删除`;
        showMessage(errorEl, error instanceof Error ? error.message : t`删除围栏失败`);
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
    const editBtn = make('button', { type: 'button', class: 'btn', text: t`编辑` });
    const deleteBtn = make('button', { type: 'button', class: 'btn danger', text: t`删除` });
    editBtn.addEventListener('click', () => openGeofenceDialog(fence));
    deleteBtn.addEventListener('click', () => openDeleteDialog(fence));
    actions.append(editBtn, deleteBtn);
    return make('article', { class: 'card geofence-card' },
      make('h3', { text: fence.name }),
      makeKv([
        [t`中心坐标（WGS-84）`, formatCoord(fence.lat, fence.lng)],
        [t`半径`, t`${formatNumber(fence.radiusM, 1)} 米`],
        [t`电费`, fence.tariffs?.length ? tariffSummary(fence.tariffs) : formatCost(fence.costPerKwh) + ' / kWh'],
        [t`服务费`, t`${formatCost(fence.costPerMinute)} / 分钟`],
        [t`单次服务费`, formatCost(fence.sessionFee)],
        [t`停车费`, fence.parking ? parkingSummary(fence.parking) : t`未设置`],
        [t`到达和离开提醒`, fence.notify ? t`已开启‖提醒` : t`未开启`],
      ]),
      fence.notes ? make('p', { class: 'geofence-notes', text: fence.notes }) : null,
      actions);
  }

  async function loadGeofences() {
    setPageAlert(alertEl, '');
    listStatus.textContent = t`正在加载地理围栏…`;
    listStatus.hidden = false;
    clearNode(listEl);
    try {
      const data = await api('/api/geofences');
      if (!ctx.alive()) return;
      const fences = Array.isArray(data.geofences) ? data.geofences : [];
      clearNode(listEl);
      if (!fences.length) {
        listStatus.textContent = t`暂无地理围栏`;
        listEl.append(emptyCard(t`还没有地理围栏`, t`新建围栏后，落在围栏范围内的补能记录会自动按费率估算费用。`));
        return;
      }
      listStatus.textContent = t`共 ${fences.length} 个地理围栏`;
      for (const fence of fences) listEl.append(renderGeofenceCard(fence));
      await loadParking(fences);
    } catch (error) {
      if (!ctx.alive()) return;
      setPageAlert(alertEl, error);
      listStatus.textContent = t`加载失败`;
      clearNode(listEl);
      listEl.append(retryCard(t`无法加载地理围栏`, errorMessage(error), () => { void loadGeofences(); }));
    }
  }

  newButton.addEventListener('click', () => openGeofenceDialog(null));
  await loadGeofences();
}

/* ---------- Settings page ---------- */

async function renderSettingsPage(ctx) {
  const alertEl = alertBox();
  const noticeEl = noticeBox();
  const loadStatus = make('p', { class: 'status-line', role: 'status', text: t`正在加载设置…` });
  const loadRetry = make('button', { type: 'button', class: 'btn', text: t`重试加载设置`, hidden: true });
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
      make('input', { type: 'date', 'aria-label': t`更换日期`, value: change.from || '' }),
      make('span', { text: t`起` }),
      make('input', { type: 'number', step: 'any', min: '0', max: '1000', inputmode: 'decimal', 'aria-label': t`新电池可用容量（kWh）`, value: change.usableKwh ?? '' }),
      make('span', { text: 'kWh' }),
      make('button', { type: 'button', class: 'btn ghost', text: t`删除`, 'aria-label': t`删除更换记录`, on: { click: () => row.remove() } }));
    changesList.append(row);
  };
  const lfpInput = make('input', { type: 'checkbox', name: 'lfpBattery' });
  const carSave = make('button', { type: 'submit', class: 'btn primary', text: t`保存车辆设置`, disabled: true });
  const carForm = make('form', { class: 'settings-form', novalidate: true },
    field(t`可用电池容量（kWh）`, usableInput, t`还没有蔚来的读数时，行程电耗和充电量按它计算。留空保持当前设置，默认 75 kWh。`),
    measuredNote,
    make('fieldset', { class: 'tariff-editor' },
      make('legend', { text: t`换过不同容量的电池（可选）` }),
      make('p', { class: 'field-hint', text: t`从更换日期起按新容量计算，之前的记录仍按原来的容量。同容量换电不用填写。` }),
      changesList,
      make('button', { type: 'button', class: 'btn', text: t`添加一次更换`, on: { click: () => addChange() } })),
    checkboxField(t`磷酸铁锂电池（LFP）`, lfpInput, t`「电池与续航」的充电建议会按这种电池给出。`),
    carError,
    carStatus,
    make('div', { class: 'form-actions' }, carSave));

  const page = make('div', { class: 'page' },
    pageHeader(t`车辆与电池`, t`每辆车分开保存，切换车辆后填写另一辆。`, { onRefresh: requestRefresh }),
    alertEl,
    noticeEl,
    loadRow,
    make('div', { class: 'settings-grid' },
      make('section', { class: 'panel' },
        make('div', { class: 'panel-head' },
          make('div', {},
            make('h2', { text: t`车辆设置` }),
            make('p', { class: 'panel-sub', text: t`用于当前车辆的能耗与续航估算。` }))),
        carForm)));
  ctx.container.append(page);

  let loaded = false;
  let carBusy = false;
  const entered = () => JSON.stringify([...carForm.querySelectorAll('input')].map(input => [input.checked, input.value]));
  let saved = entered();
  hasUnsaved = () => entered() !== saved;

  function setSaveDisabled(disabled) {
    carSave.disabled = disabled || !loaded || carBusy;
  }

  function populateCar(settings) {
    const s = settings || {};
    usableInput.value = finiteNumber(s.usableKwh) === null ? '' : String(s.usableKwh);
    clearNode(changesList);
    for (const change of s.capacityChanges || []) addChange(change);
    lfpInput.checked = Boolean(s.lfpBattery);
    saved = entered();
  }

  async function loadSettings({ silent = false } = {}) {
    if (!silent) {
      setPageAlert(alertEl, '');
      showMessage(noticeEl, '');
      loadStatus.textContent = t`正在加载设置…`;
      loadStatus.hidden = false;
      loadRetry.hidden = true;
    }
    try {
      const carData = await api('/api/car-settings');
      if (!ctx.alive()) return false;
      populateCar(carData.settings);
      const measured = finiteNumber(carData.measuredKwh);
      measuredNote.hidden = measured === null;
      measuredNote.textContent = measured === null ? '' : t`蔚来读到的当前电池约 ${formatNumber(measured, 1)} kWh，已用它计算；换电后会自动更新。`;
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
      loadStatus.textContent = silent ? '' : t`设置加载失败`;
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
        showMessage(carError, t`可用电池容量必须大于 0 且小于 1000 kWh`);
        return;
      }
      patch.usableKwh = usableKwh;
    }
    const sent = entered();
    carBusy = true;
    setSaveDisabled(true);
    carSave.textContent = t`保存中…`;
    api('/api/car-settings', { method: 'PUT', body: JSON.stringify(patch) }).then(async () => {
      if (!ctx.alive()) return;
      saved = sent;
      notifyParent('refresh-state');
      const reloaded = await loadSettings({ silent: true });
      if (!ctx.alive()) return;
      if (reloaded) {
        carStatus.textContent = t`车辆设置已保存`;
        showMessage(noticeEl, '');
      } else {
        carStatus.textContent = '';
        showMessage(noticeEl, t`车辆设置已保存，但设置重新加载失败，请点击“重试加载设置”。`);
      }
    }).catch(error => {
      if (!ctx.alive()) return;
      showMessage(carError, error instanceof Error ? error.message : t`保存车辆设置失败`);
    }).finally(() => {
      if (!ctx.alive()) return;
      carBusy = false;
      carSave.textContent = t`保存车辆设置`;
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
  const message = error instanceof ApiError ? error.message : t`页面加载失败，请刷新重试。`;
  ctx.container.replaceChildren(make('div', { class: 'page' },
    make('section', { class: 'panel fallback-card' },
      make('h1', { text: t`页面无法显示` }),
      make('div', { class: 'alert', role: 'alert', text: message }),
      make('div', { class: 'link-list' },
        make('button', {
          type: 'button', class: 'btn primary', text: t`重新加载`,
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
  hasUnsaved = () => false;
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
  if (hasUnsaved()) return true;
  if (document.querySelector('dialog.modal[open], .batch-bar:not([hidden])')) return true;
  const active = document.activeElement;
  return Boolean(active && active !== document.body && root.contains(active)
    && /^(INPUT|TEXTAREA|SELECT)$/.test(active.tagName));
}

function start() {
  if (!vehicleKey) {
    renderFatal(t`无法打开模块`, t`缺少车辆标识。请从 NIO Mate 看板重新进入此页面。`);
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
    // 等的这一会儿里也可能开始填写
    sampleTimer = setTimeout(() => { if (!shouldDeferSampleRefresh()) refreshCurrentView(); }, 350);
  });
  lastRawHash = location.hash.slice(1);
  const initial = resolveRoute(lastRawHash);
  renderCurrent(initial, { reset: true, notifyAccount: initial.route === 'account', scrollToTop: false });
}

start();
