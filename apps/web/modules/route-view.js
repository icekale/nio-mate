/* 一次行程的路线图和沿途曲线，以及充电曲线。指着曲线或路线上的一点，两边同时标出那一刻，并写出读数。 */

import { locale, t } from '../i18n.js';
import {
  axisOf,
  axisTicks,
  distanceKm,
  driveAxis,
  driveSpeeds,
  fitView,
  make,
  nearestIndex,
  routeColors,
  speedShares,
  svgEl,
  tilesFor,
  toWorld,
  usedAssist,
} from './core.js';

/** 曲线左边留给刻度的宽度，和右边的空 */
const [LEFT, RIGHT] = [40, 8];
const [MIN_ZOOM, MAX_ZOOM] = [4, 18];
/** 路线先按这个缩放级别画好，拖动和缩放时只变换，不用重新计算每个点 */
const BASE = 256 * 2 ** 12;

const clamp = (value, low, high) => Math.min(high, Math.max(low, value));
// `|| 0` 去掉 -0
const number = (value, digits = 0) => (Math.round(value * 10 ** digits) / 10 ** digits || 0).toLocaleString(locale);
const clockText = time => new Date(time + 8 * 3600_000).toISOString().slice(11, 16);
const dateText = time => { const [month, date] = new Date(time + 8 * 3600_000).toISOString().slice(5, 10).split('-').map(Number); return month + '/' + date; };
const known = value => typeof value === 'number' && Number.isFinite(value);

/** 高德底图上的路线，可以拖动和缩放。`onPoint` 收到指着的轨迹点序号，离开时为 null */
function drawMap(positions, onPoint) {
  const world = positions.map(({ lat, lng }) => toWorld(lat, lng));
  const middle = fitView(world, 640, 360);
  const view = { ...middle };
  const images = new Map();
  let moved = false;

  const tiles = make('div', { class: 'map-tiles', 'aria-hidden': 'true' });
  const lines = svgEl('g');
  const mark = (name, radius) => svgEl('circle', { class: name, r: radius });
  const [start, end, dot] = [mark('drive-start', 7), mark('drive-end', 7), mark('drive-dot', 8)];
  dot.style.display = 'none';
  const readout = make('div', { class: 'map-readout', hidden: true });
  const hint = make('div', { class: 'map-hint', 'aria-hidden': 'true', text: t`用两根手指移动地图` });
  const button = (text, label, click) => make('button', { type: 'button', class: 'btn', text, 'aria-label': label, title: label, on: { click } });
  const whole = button(t`全程`, t`看整条路线`, () => { moved = false; fit(); });
  const node = make('div', { class: 'route-map', role: 'group', tabindex: '0', 'aria-label': t`行程路线图，共 ${positions.length} 个轨迹点。可以拖动和缩放，方向键移动，加减号缩放` },
    tiles, svgEl('svg', { class: 'map-lines', 'aria-hidden': 'true' }, lines, start, end, dot),
    readout, hint,
    make('div', { class: 'map-tools' }, button('+', t`放大`, () => zoomBy(1)), button('−', t`缩小`, () => zoomBy(-1)), whole),
    make('small', { text: t`© 高德地图` }));

  const sizeNow = () => 256 * 2 ** view.zoom;
  /** 轨迹点在画面上的位置 */
  const spot = index => ({
    x: (world[index].x - view.x) * sizeNow() + node.clientWidth / 2,
    y: (world[index].y - view.y) * sizeNow() + node.clientHeight / 2,
  });
  const put = (circle, index) => { const { x, y } = spot(index); circle.setAttribute('cx', x.toFixed(1)); circle.setAttribute('cy', y.toFixed(1)); };

  /** 换了缩放级别后，旧的底图垫在下面，等新的都载入了再去掉 */
  function tidy() {
    const level = Math.round(view.zoom);
    if ([...images.values()].some(tile => tile.level === level && !tile.ready)) return;
    for (const [url, tile] of images) if (tile.level !== level) { tile.image.remove(); images.delete(url); }
  }

  let shown = null;
  function draw() {
    const [width, height] = [node.clientWidth, node.clientHeight];
    if (!width || !height) return;
    const [level, size] = [Math.round(view.zoom), sizeNow()];
    const scale = 2 ** (view.zoom - level);
    const [left, top] = [view.x * size - width / 2, view.y * size - height / 2];
    const needed = new Set();
    for (const { x, y, url } of tilesFor(left / scale, top / scale, width / scale, height / scale, level)) {
      needed.add(url);
      if (images.has(url)) continue;
      const tile = { level, x: x + left / scale, y: y + top / scale, ready: false };
      const done = () => { tile.ready = true; tidy(); };
      // 偶尔有一块下载不到，过一会儿再试一次
      let tries = 0;
      const again = () => { if (tries++) done(); else setTimeout(() => { tile.image.src = url + '&again=1'; }, 800); };
      tile.image = make('img', { alt: '', draggable: 'false', on: { load: done, error: again } });
      tile.image.src = url;
      tiles.append(tile.image);
      images.set(url, tile);
    }
    for (const [url, tile] of images) {
      if (tile.level === level && !needed.has(url)) { tile.image.remove(); images.delete(url); continue; }
      const k = 2 ** (view.zoom - tile.level);
      const [x, y] = [tile.x * k - left, tile.y * k - top];
      tile.image.style.transform = k === 1 ? 'translate(' + Math.round(x) + 'px,' + Math.round(y) + 'px)' : 'translate(' + x + 'px,' + y + 'px) scale(' + k + ')';
      tile.image.style.zIndex = tile.level === level ? 1 : 0;
    }
    tidy();
    lines.setAttribute('transform', 'translate(' + ((middle.x - view.x) * size + width / 2) + ' ' + ((middle.y - view.y) * size + height / 2) + ') scale(' + size / BASE + ')');
    put(start, 0);
    put(end, world.length - 1);
    if (shown !== null) put(dot, shown);
    whole.hidden = !moved;
  }
  function fit() {
    if (!node.clientWidth) return;
    Object.assign(view, fitView(world, node.clientWidth, node.clientHeight));
    draw();
  }
  function moveBy(dx, dy) {
    moved = true;
    view.x += dx / sizeNow();
    view.y += dy / sizeNow();
    draw();
  }
  /** 缩放时 `x`、`y` 处的地点不动 */
  function zoomBy(by, x = node.clientWidth / 2, y = node.clientHeight / 2) {
    const zoom = clamp(view.zoom + by, MIN_ZOOM, MAX_ZOOM);
    const [before, after] = [sizeNow(), 256 * 2 ** zoom];
    moved = true;
    view.x += (x - node.clientWidth / 2) * (1 / before - 1 / after);
    view.y += (y - node.clientHeight / 2) * (1 / before - 1 / after);
    view.zoom = zoom;
    draw();
  }

  /** 离画面上这个位置最近的轨迹点；都太远时为 null */
  function nearest(x, y, within) {
    const [cx, cy, size] = [view.x + (x - node.clientWidth / 2) / sizeNow(), view.y + (y - node.clientHeight / 2) / sizeNow(), sizeNow()];
    let [best, index] = [(within / size) ** 2, null];
    world.forEach((point, i) => {
      const away = (point.x - cx) ** 2 + (point.y - cy) ** 2;
      if (away < best) [best, index] = [away, i];
    });
    return index;
  }
  const inside = event => { const box = node.getBoundingClientRect(); return { x: event.clientX - box.left, y: event.clientY - box.top }; };

  // 鼠标：按住拖动，指着路线看读数。滚轮留给页面滚动，按住 Ctrl 或 ⌘ 才缩放；Chrome 的触控板双指开合也走这里
  let drag = null;
  node.addEventListener('pointerdown', event => {
    if (event.button || event.target.closest('button')) return;
    drag = { x: event.clientX, y: event.clientY, moved: false };
    if (event.pointerType !== 'touch') node.setPointerCapture(event.pointerId);
  });
  node.addEventListener('pointermove', event => {
    if (event.pointerType === 'touch') {
      if (drag && Math.hypot(drag.x - event.clientX, drag.y - event.clientY) > 8) drag.moved = true;
      return;
    }
    if (!drag) {
      const { x, y } = inside(event);
      onPoint(event.target.closest('button') ? null : nearest(x, y, 18));
      return;
    }
    const [dx, dy] = [drag.x - event.clientX, drag.y - event.clientY];
    if (!drag.moved && Math.hypot(dx, dy) < 4) return;
    drag = { x: event.clientX, y: event.clientY, moved: true };
    moveBy(dx, dy);
  });
  node.addEventListener('pointerup', event => {
    if (drag && !drag.moved && event.pointerType === 'touch') { const { x, y } = inside(event); onPoint(nearest(x, y, 30)); }
    drag = null;
  });
  node.addEventListener('pointercancel', () => { drag = null; });
  node.addEventListener('pointerleave', event => { if (event.pointerType !== 'touch') onPoint(null); });
  node.addEventListener('dblclick', event => { if (!event.target.closest('button')) { const { x, y } = inside(event); zoomBy(1, x, y); } });
  node.addEventListener('wheel', event => {
    if (!event.ctrlKey && !event.metaKey) return;
    event.preventDefault();
    const { x, y } = inside(event);
    zoomBy(clamp(-event.deltaY / (event.deltaMode ? 3 : 100), -1, 1), x, y);
  }, { passive: false });
  node.addEventListener('keydown', event => {
    if (event.target !== node || event.ctrlKey || event.metaKey || event.altKey) return;
    const step = { ArrowLeft: [-60, 0], ArrowRight: [60, 0], ArrowUp: [0, -60], ArrowDown: [0, 60] }[event.key];
    const by = { '+': 1, '=': 1, '-': -1 }[event.key];
    if (!step && !by) return;
    event.preventDefault();
    if (step) moveBy(...step);
    else zoomBy(by);
  });

  // 手指：一根手指滚动页面，两根手指移动和缩放地图
  let pair = null;
  let hiding = 0;
  const pairOf = ([a, b]) => { const box = node.getBoundingClientRect(); return { x: (a.clientX + b.clientX) / 2 - box.left, y: (a.clientY + b.clientY) / 2 - box.top, apart: Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY) }; };
  node.addEventListener('touchstart', event => {
    pair = event.touches.length === 2 ? pairOf(event.touches) : null;
    if (pair) { drag = null; node.classList.remove('hinting'); }
  }, { passive: true });
  node.addEventListener('touchmove', event => {
    if (event.touches.length < 2) {
      if (!drag?.moved) return;
      node.classList.add('hinting');
      clearTimeout(hiding);
      hiding = setTimeout(() => node.classList.remove('hinting'), 900);
      return;
    }
    if (event.cancelable) event.preventDefault();
    const now = pairOf(event.touches);
    if (pair) {
      moveBy(pair.x - now.x, pair.y - now.y);
      if (pair.apart > 0 && now.apart > 0) zoomBy(Math.log2(now.apart / pair.apart), now.x, now.y);
    }
    pair = now;
  }, { passive: false });
  node.addEventListener('touchend', event => { if (event.touches.length < 2) pair = null; });
  // Safari 和 Mac 应用里触控板双指开合是另一种事件；iPhone 上也有，那里已经由上面处理
  let zoomed = 0;
  node.addEventListener('gesturestart', event => { event.preventDefault(); zoomed = view.zoom; });
  node.addEventListener('gesturechange', event => {
    event.preventDefault();
    if (pair) return;
    const { x, y } = inside(event);
    zoomBy(zoomed + Math.log2(event.scale) - view.zoom, x, y);
  });

  new ResizeObserver(() => { if (moved) draw(); else fit(); }).observe(node);

  return {
    node,
    paint(runs) {
      const at = world.map(({ x, y }) => ((x - middle.x) * BASE).toFixed(2) + ',' + ((y - middle.y) * BASE).toFixed(2));
      lines.replaceChildren(svgEl('polyline', { class: 'drive-casing', points: at.join(' ') }),
        ...runs.map(({ color, from, to }) => svgEl('polyline', { class: 'drive-run', stroke: color, points: at.slice(from, to + 1).join(' ') })));
    },
    show(index, text) {
      shown = index;
      dot.style.display = index === null ? 'none' : '';
      readout.hidden = index === null;
      readout.textContent = text;
      if (index !== null && node.clientWidth) put(dot, index);
    },
  };
}

/** 上下排列、共用一条时间轴的曲线。`onTime` 收到指着的时间，离开时为 null */
function drawCurves(rows, axis, { label: name, onTime, onKey }) {
  const caption = make('span');
  const cursor = make('i', { class: 'curve-cursor', 'aria-hidden': 'true', hidden: true }, caption);
  const times = svgEl('svg', { class: 'curve-times', 'aria-hidden': 'true', height: 18 });
  const parts = rows.map(row => {
    const value = make('span', { class: 'curve-value', text: row.idle });
    const dot = svgEl('circle', { class: 'curve-dot', r: 4 });
    dot.style.display = 'none';
    const svg = svgEl('svg', { class: 'curve-plot', 'aria-hidden': 'true', height: row.height });
    return { row, value, dot, svg, node: make('div', { class: 'curve ' + row.tone }, make('div', { class: 'curve-head' }, make('strong', { text: row.title }), make('span', { class: 'inline-note', text: row.unit }), value), svg) };
  });
  const node = make('div', { class: 'route-curves', role: 'slider', tabindex: '0', 'aria-label': t`${name}，左右方向键移动` }, parts.map(part => part.node), times, cursor);

  let inner = 0;
  const xOf = time => LEFT + axis.at(time) * inner;
  const yOf = ({ ticks, height }, value) => 5 + (1 - (value - ticks[0]) / (ticks[ticks.length - 1] - ticks[0])) * (height - 10);

  function draw() {
    const width = node.clientWidth;
    if (!width || width - LEFT - RIGHT === inner) return;
    inner = width - LEFT - RIGHT;
    const breaks = axis.stretches.slice(1).map(({ from }) => xOf(from).toFixed(1));
    for (const { row, svg, dot } of parts) {
      const { ticks, list, height } = row;
      const base = yOf(row, clamp(0, ticks[0], ticks[ticks.length - 1])).toFixed(1);
      // 停车前后不连线
      const pieces = axis.stretches.map(({ from, to }) => list.filter(({ sampledAt }) => sampledAt >= from && sampledAt <= to)).filter(piece => piece.length)
        .map(piece => piece.map(({ sampledAt, value }) => xOf(sampledAt).toFixed(1) + ' ' + yOf(row, value).toFixed(1)));
      svg.setAttribute('width', width);
      svg.replaceChildren(
        ...ticks.flatMap(tick => {
          const y = yOf(row, tick).toFixed(1);
          const label = svgEl('text', { class: 'curve-tick', x: LEFT - 8, y: Number(y) + 3.5, 'text-anchor': 'end' });
          label.textContent = number(tick, 1);
          return [svgEl('line', { class: 'curve-grid' + (tick === 0 && ticks[0] < 0 ? ' zero' : ''), x1: LEFT, x2: width - RIGHT, y1: y, y2: y }), label];
        }),
        ...breaks.map(x => svgEl('line', { class: 'curve-break', x1: x, x2: x, y1: 0, y2: height })),
        svgEl('path', { class: 'curve-area', d: pieces.map(piece => 'M' + piece[0].split(' ')[0] + ' ' + base + 'L' + piece.join('L') + 'L' + piece[piece.length - 1].split(' ')[0] + ' ' + base + 'Z').join('') }),
        svgEl('path', { class: 'curve-line', d: pieces.map(piece => 'M' + piece.join('L')).join('') }),
        dot);
    }
    const label = (x, text, anchor) => { const item = svgEl('text', { class: 'curve-tick', x, y: 13, 'text-anchor': anchor }); item.textContent = text; return item; };
    times.setAttribute('width', width);
    if (axis.stretches.length > 1) {
      // 合并过的行程，每一段写日期；太窄的不写
      let free = LEFT;
      times.replaceChildren(...axis.stretches.flatMap(({ from, to }) => {
        const [left, right] = [xOf(from), xOf(to)];
        if (left < free || right - left < 30) return [];
        free = left + 34;
        return [label(left + 2, dateText(from), 'start')];
      }));
    } else {
      const count = inner < 360 ? 2 : 4;
      times.replaceChildren(...Array.from({ length: count + 1 }, (_, i) => label(LEFT + inner * i / count, clockText(axis.time(i / count)), i === 0 ? 'start' : i === count ? 'end' : 'middle')));
    }
    if (current !== null) show(current);
  }

  let current = null;
  /** `texts` 不传时只移动位置 */
  function show(time, texts, moment) {
    current = time;
    cursor.hidden = time === null;
    if (moment) caption.textContent = moment;
    if (time !== null) {
      cursor.style.transform = 'translateX(' + xOf(time).toFixed(1) + 'px)';
      // 靠近两头时文字往里放
      caption.style.transform = 'translateX(' + -100 * clamp((axis.at(time) - 0.15) / 0.7, 0, 1) + '%)';
    }
    parts.forEach(({ row, value, dot }, i) => {
      if (texts || time === null) value.textContent = time === null ? row.idle : texts[i];
      value.classList.toggle('now', time !== null);
      dot.style.display = time === null ? 'none' : '';
      if (time === null) return;
      const sample = row.list[nearestIndex(row.list, time)];
      dot.setAttribute('cx', xOf(sample.sampledAt).toFixed(1));
      dot.setAttribute('cy', yOf(row, sample.value).toFixed(1));
    });
  }

  const timeAt = event => axis.time(clamp((event.clientX - node.getBoundingClientRect().left - LEFT) / inner, 0, 1));
  // 手指左右滑动看读数，上下滑动仍然滚动页面
  let touched = false;
  node.addEventListener('pointerdown', event => { touched = event.pointerType === 'touch'; });
  node.addEventListener('pointermove', event => { if (event.pointerType !== 'touch' || touched) onTime(timeAt(event)); });
  node.addEventListener('pointerup', event => { if (touched) onTime(timeAt(event)); touched = false; });
  node.addEventListener('pointercancel', () => { touched = false; });
  node.addEventListener('pointerleave', event => { if (event.pointerType !== 'touch') onTime(null); });
  node.addEventListener('blur', () => onTime(null));
  node.addEventListener('keydown', event => { if (!event.ctrlKey && !event.metaKey && !event.altKey && onKey(event.key)) event.preventDefault(); });
  new ResizeObserver(draw).observe(node);
  return { node, show };
}

function shareBar(positions, legs) {
  const shares = speedShares(positions, legs);
  return shares.length ? make('div', { class: 'speed-shares' }, make('h4', { text: t`速度分布` }),
    make('div', { class: 'speed-bar', 'aria-hidden': 'true' }, shares.map(row => make('i', { style: 'background:' + row.color + ';flex-grow:' + row.share }))),
    make('ul', { class: 'speed-list' }, shares.map(row => make('li', {},
      make('span', { class: 'swatch', style: 'background:' + row.color }),
      make('span', { text: row.label.replace(/^\S+/, '$& km/h') }),
      make('strong', { text: Math.round(row.share * 100) + '%' }),
      make('small', { text: minutesText(row.minutes) }))))) : null;
}
const minutesText = minutes => { const total = Math.max(1, Math.round(minutes)); return total < 60 ? t`${total} 分钟` : t`${Math.floor(total / 60)} 小时${(total % 60 ? t` ${total % 60} 分钟` : '')}`; };

const listOf = (from, key) => from.filter(sample => known(sample[key])).map(sample => ({ sampledAt: sample.sampledAt, value: sample[key] }));
/** 收集曲线：读数不到 `least` 个的不画。刻度 `ticks` 和没有指着时写什么 `idle` 按最低和最高的读数算 */
function collect() {
  const rows = [];
  return { rows, add(list, least, row) {
    if (list.length < least) return;
    const values = list.map(({ value }) => value);
    const [low, high] = [Math.min(...values), Math.max(...values)];
    rows.push({ list, text: value => number(value) + ' ' + row.unit, ...row, ticks: row.ticks(low, high), idle: row.idle(low, high) });
  } };
}
const ends = list => [list[0], list[list.length - 1]].map(({ value }) => number(value, 1) + '%').join(' → ');

/** 有哪几条曲线：没有数据的不画。`samples` 是自己的采样，只有它有电量 */
function curveRows(positions, samples) {
  const { rows, add } = collect();
  add(listOf(driveSpeeds(positions), 'speed'), 2, { title: t`车速`, unit: 'km/h', tone: 'speed', height: 96, ticks: (_, high) => axisTicks(0, high), idle: (_, high) => t`最高 ${number(high)}` });
  add(listOf(positions, 'power'), 2, { title: t`功率`, unit: 'kW', tone: 'power', height: 88, ticks: (low, high) => axisTicks(Math.min(0, low), Math.max(1, high)), idle: (low, high) => t`最高 ${number(high)}${(low < 0 ? t`，回收最高 ${number(-low)}` : '')}` });
  add(listOf(positions, 'height'), 2, { title: t`海拔`, unit: t`米`, tone: 'height', height: 68, ticks: (low, high) => axisTicks(low, Math.max(high, low + 40)), idle: (low, high) => number(low) + '–' + number(high) });
  const soc = listOf(samples, 'soc');
  add(soc, 3, { title: t`电量`, unit: '%', tone: 'soc', height: 68, ticks: (low, high) => axisTicks(Math.max(0, Math.min(low, high - 4)), high), idle: () => ends(soc), text: value => number(value, 1) + '%' });
  return rows;
}

/** 一次充电的功率、电量、电压和电流，共用一条时间轴；换电只画电量。采样不够画时为 null */
export function chargeView({ samples, startAt, endAt, charge }) {
  if (samples.length < 2) return null;
  const { rows, add } = collect();
  const power = samples.map(sample => ({ ...sample, kw: known(sample.powerW) ? sample.powerW / 1000 : null }));
  const [first, last] = [samples[0].sampledAt, samples[samples.length - 1].sampledAt];
  const soc = listOf(samples, 'soc');
  if (charge) add(listOf(power, 'kw'), 2, { title: t`功率`, unit: 'kW', tone: 'charge', height: 110, ticks: (_, high) => axisTicks(0, Math.max(1, high)), idle: (_, high) => t`最高 ${number(high, 1)} kW`, text: value => number(value, 1) + ' kW' });
  add(soc, 2, { title: t`电量`, unit: '%', tone: 'soc', height: 88, ticks: () => [0, 50, 100], idle: () => ends(soc), text: value => number(value, 1) + '%' });
  // 电压只在很窄的范围里变化，从 0 画起会成一条直线
  if (charge) add(listOf(samples, 'voltage'), 2, { title: t`电压`, unit: 'V', tone: 'height', height: 68, ticks: (low, high) => axisTicks(low, Math.max(high, low + 10)), idle: (low, high) => number(low) + '–' + number(high) + ' V' });
  if (charge) add(listOf(samples, 'current'), 2, { title: t`电流`, unit: 'A', tone: 'power', height: 68, ticks: (low, high) => axisTicks(Math.min(0, low), Math.max(1, high)), idle: (low, high) => t`最高 ${number(Math.max(high, -low))} A` });
  if (!rows.length) return null;

  const from = Math.min(startAt, first);
  const axis = axisOf([{ from, to: Math.max(endAt ?? 0, last) }]);
  let point = null;
  const show = index => {
    if (index === point) return;
    point = index;
    if (index === null) return void curves.show(null);
    const time = samples[index].sampledAt;
    const texts = rows.map(row => row.text(row.list[nearestIndex(row.list, time)].value));
    const minutes = Math.max(0, Math.round((time - from) / 60_000));
    const moment = clockText(time) + (charge && minutes ? t` · 已充 ${minutesText(minutes)}` : '');
    curves.show(time, texts, moment);
    curves.node.setAttribute('aria-valuenow', index);
    curves.node.setAttribute('aria-valuetext', [moment, ...rows.map((row, i) => row.title + ' ' + texts[i])].join(t`，`));
  };
  const curves = drawCurves(rows, axis, {
    label: charge ? t`充电曲线` : t`换电前后的电量`, onTime: time => show(time === null ? null : nearestIndex(samples, time)), onKey: keysOf(() => point, samples.length - 1, show),
  });
  describe(curves.node, samples.length - 1);
  return make('div', {}, curves.node, make('p', { class: 'chart-note', text: t`每 5 分钟采样一次。${(!charge ? '' : rows.some(row => row.title === '电压') ? t`电压和电流是电池一侧的读数。` : t`电压和电流从 2026 年 12 月 27 日更新后的充电开始记录。`)}` }));
}

/** 两次充电在相同电量下的功率，横轴是电量。有一次采样不够时为 null */
export function powerBySoc(samples, others) {
  const [now, other] = [samples, others].map(list => list.filter(sample => known(sample.soc) && known(sample.powerW)).map(({ soc, powerW }) => ({ x: soc, y: powerW / 1000 })).sort((a, b) => a.x - b.x));
  if (now.length < 2 || other.length < 2) return null;
  const all = [...now, ...other];
  const [low, high] = [Math.min(...all.map(({ x }) => x)), Math.max(...all.map(({ x }) => x))];
  const ticks = axisTicks(0, Math.max(1, ...all.map(({ y }) => y)));
  const [height, top] = [150, ticks[ticks.length - 1]];
  const svg = svgEl('svg', { class: 'curve-plot', role: 'img', 'aria-label': t`两次充电在相同电量下的功率，单位千瓦`, height: height + 18 });
  const node = make('div', { class: 'curve charge power-by-soc' }, svg);
  const draw = () => {
    const width = node.clientWidth;
    if (!width) return;
    const x = value => LEFT + (value - low) / (high - low || 1) * (width - LEFT - RIGHT), y = value => 5 + (1 - value / top) * (height - 10);
    const label = (left, bottom, text, anchor) => { const item = svgEl('text', { class: 'curve-tick', x: left, y: bottom, 'text-anchor': anchor }); item.textContent = text; return item; };
    const line = (points, name) => svgEl('path', { class: name, d: 'M' + points.map(point => x(point.x).toFixed(1) + ' ' + y(point.y).toFixed(1)).join('L') });
    svg.setAttribute('width', width);
    svg.replaceChildren(
      ...ticks.flatMap(tick => [svgEl('line', { class: 'curve-grid', x1: LEFT, x2: width - RIGHT, y1: y(tick), y2: y(tick) }), label(LEFT - 8, y(tick) + 3.5, number(tick, 1), 'end')]),
      ...[0, 0.5, 1].map(at => label(LEFT + at * (width - LEFT - RIGHT), height + 13, number(low + at * (high - low)) + '%', ['start', 'middle', 'end'][at * 2])),
      line(other, 'curve-line other'), line(now, 'curve-line'));
  };
  new ResizeObserver(draw).observe(node);
  return node;
}

/** 左右方向键在 0 到 `last` 之间移动，Escape 放开 */
function keysOf(at, last, show) {
  const step = Math.max(1, Math.round(last / 60));
  return key => {
    const point = at();
    if (key === 'Escape' && point !== null) { show(null); return true; }
    const to = { ArrowLeft: (point ?? step) - step, ArrowRight: (point ?? -step) + step, Home: 0, End: last }[key];
    if (to === undefined) return false;
    show(clamp(to, 0, last));
    return true;
  };
}
/** 读屏软件读到的范围 */
function describe(node, last) {
  for (const [name, value] of [['aria-valuemin', 0], ['aria-valuemax', last], ['aria-valuenow', 0], ['aria-valuetext', t`还没有选时刻`]]) node?.setAttribute(name, value);
}

/**
 * 路线图、图例、曲线、速度分布和数据说明；`positions` 至少两个点。
 * `by` 是路线按什么上色，用过辅助驾驶时可以切换，切换后告诉 `onBy`。
 */
export function routeView({ positions, samples = [], startAt, endAt, distance, legs, by, onBy }) {
  const measured = positions.some(position => known(position.speed));
  const assisted = usedAssist(positions);
  const axis = driveAxis(positions, startAt, endAt, legs);
  const rows = positions.length >= 3 ? curveRows(positions, samples) : [];
  // 到每个点时开了多远：轨迹比实际走过的短一点，按总里程折算
  const along = [0];
  positions.slice(1).forEach((to, i) => along.push(along[i] + distanceKm(positions[i].lat, positions[i].lng, to.lat, to.lng)));
  const whole = along[along.length - 1] || 1;
  const drivenAt = index => number(along[index] / whole * distance, 1) + ' km';

  let point = null;
  const show = index => {
    if (index === point) return;
    point = index;
    if (index === null) {
      map.show(null, '');
      curves?.show(null);
      return;
    }
    const time = positions[index].sampledAt;
    const texts = rows.map(row => row.text(row.list[nearestIndex(row.list, time)].value));
    const when = (axis.stretches.length > 1 ? dateText(time) + ' ' : '') + clockText(time);
    map.show(index, [when, drivenAt(index), ...(rows.length ? [texts[0]] : [])].join(' · '));
    curves?.show(time, texts, when + ' · ' + drivenAt(index));
    curves?.node.setAttribute('aria-valuenow', index);
    curves?.node.setAttribute('aria-valuetext', [when, t`已开 ${drivenAt(index)}`, ...rows.map((row, i) => row.title + ' ' + texts[i])].join(t`，`));
  };
  const map = drawMap(positions, show);
  const curves = rows.length ? drawCurves(rows, axis, {
    label: t`沿途读数`,
    onTime: time => show(time === null ? null : nearestIndex(positions, time)),
    onKey: keysOf(() => point, positions.length - 1, show),
  }) : null;
  describe(curves?.node, positions.length - 1);

  const legend = make('div', { class: 'map-legend' });
  const paint = kind => {
    const { runs, legend: colors } = routeColors(positions, kind);
    map.paint(runs);
    legend.replaceChildren(
      ...[['drive-start-swatch', t`起点`], ['drive-end-swatch', t`终点`]].map(([name, text]) => make('span', { class: 'legend-item' }, make('span', { class: 'swatch ' + name }), text)),
      ...colors.map(({ color, label }) => make('span', { class: 'legend-item' }, make('span', { class: 'swatch', style: 'background:' + color }), label)),
      make('span', { class: 'inline-note', text: kind === 'assist' ? t`蔚来记录的状态` : 'km/h' + (measured ? '' : t`，两次采样之间的平均速度`) }));
  };
  const first = assisted ? by : 'speed';
  const choices = assisted ? [['speed', t`车速`], ['assist', t`辅助驾驶`]].map(([kind, text]) => make('button', {
    type: 'button', text, 'aria-pressed': String(kind === first), on: { click: event => {
      for (const choice of choices) choice.setAttribute('aria-pressed', String(choice === event.currentTarget));
      paint(kind);
      onBy(kind);
    } },
  })) : [];
  paint(first);

  const has = tone => rows.some(row => row.tone === tone);
  const notes = [
    measured ? t`车速是车辆的车速，约 10 秒一个点，来自蔚来的行程记录。` : t`车速是相邻两次采样之间的平均速度，不是瞬时车速；采样间隔越长，速度分布越粗略。`,
    has('power') && t`功率低于 0 时是在回收电量。约 10 秒一个点，瞬间的峰值可能没有记到。`,
    has('height') && t`海拔按路线查地形数据估算，桥和隧道按两端拉平。`,
    has('soc') && t`电量是车辆上报的剩余电量。`,
    t`共 ${positions.length} 个轨迹点。`,
  ].filter(Boolean);
  return make('section', { class: 'route-view' },
    make('div', { class: 'map-head' }, make('h4', { text: t`路线轨迹` }),
      assisted ? make('div', { class: 'segmented', role: 'group', 'aria-label': t`路线颜色` }, choices) : null),
    map.node, legend,
    curves?.node,
    rows.length ? shareBar(positions, legs) : null,
    make('details', { class: 'route-notes' }, make('summary', { text: t`数据说明` }), notes.map(text => make('p', { class: 'chart-note', text }))));
}
