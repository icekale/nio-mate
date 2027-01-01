/* 分享图片：一次行程、一次充电，以及成就页的海报（光轨和 MBTI 在 src/lib/posters.ts）。地点、路线和花费只在车主选择后才画上去。 */

import { locale, t } from '../i18n.js';
import { consumption, drivenKm, driveSpeeds, toWorld } from './core.js';

const THEMES = {
  light: { back: '#f6f3ec', card: '#fffdf8', text: '#1c1b19', muted: '#7a756b', accent: '#00807f' },
  dark: { back: '#0e1116', card: '#171b22', text: '#f2f4f7', muted: '#98a1ae', accent: '#3dd6d0' },
  glow: { back: '#16224a', card: '#1f2f6b', text: '#ffffff', muted: '#bdb6ee', accent: '#ebff68' },
  warm: { back: '#ffe3d1', card: '#fffaf5', text: '#1c1410', muted: '#6e6058', accent: '#e23c00' },
};
export const posterStyles = [
  { id: 'light', label: t`纸感` }, { id: 'dark', label: t`深空灰` }, { id: 'glow', label: t`夜光` }, { id: 'warm', label: t`暖橙` },
];
/** 没选过样式时按页面的皮肤 */
export const skinStyle = () => ({ firefly: 'glow', onvo: 'warm' })[document.documentElement.dataset.skin] ?? 'light';
export const posterColors = theme => THEMES[theme];
const WIDTH = 1080;
const PAD = 84;
const INNER = WIDTH - 2 * PAD;
const FONT = '-apple-system, "PingFang SC", "Microsoft YaHei", sans-serif';
const PATH_HEIGHT = 520;
const CURVE_HEIGHT = 400;
const BARS_HEIGHT = 420;

const number = (value, digits = 0) => value.toLocaleString(locale, { maximumFractionDigits: digits });
const known = value => typeof value === 'number' && Number.isFinite(value);
const day = ts => {
  const [year, month, date] = new Date(ts + 8 * 3600_000).toISOString().slice(0, 10).split('-').map(Number);
  return t`${year} 年 ${month} 月 ${date} 日`;
};
const duration = minutes => {
  const total = Math.max(1, Math.round(minutes));
  const [hours, rest] = [Math.floor(total / 60), total % 60];
  return hours ? t`${hours} 小时${(rest ? t` ${rest} 分` : '')}` : t`${rest} 分钟`;
};
const soc = record => known(record.startSoc) && known(record.endSoc)
  ? [{ label: t`电量`, value: number(record.startSoc, 1) + '% → ' + number(record.endSoc, 1) + '%' }] : [];
const curveOf = (label, unit, points) => points.length >= 3 && points.some(point => point.y > 0) ? { label, unit, points } : null;

/** 一次行程的图片内容 */
export function drivePoster(drive, positions, { curve = true, route = false, places = false } = {}) {
  const used = consumption(drive);
  const ends = [drive.startPlace || drive.startAddress, drive.endPlace || drive.endAddress];
  return {
    title: t`行驶 ${number(drivenKm(drive), 1)} km`,
    subtitle: day(drive.startAt),
    figures: [
      { label: t`时长`, value: duration(drive.durationMin) },
      ...(known(drive.avgSpeedKmh) ? [{ label: t`平均速度`, value: number(drive.avgSpeedKmh) + ' km/h' }] : []),
      ...soc(drive),
      ...(used === null ? [] : [{ label: t`百公里电耗`, value: number(used, 1) + ' kWh' }]),
    ],
    lines: places && ends.some(Boolean) ? ends.map((name, i) => (i ? t`到 ` : t`从 `) + (name || t`其他地点`)) : [],
    curve: curve ? curveOf(t`速度`, 'km/h', driveSpeeds(positions).map(({ sampledAt, speed }) => ({ x: sampledAt, y: speed }))) : null,
    path: route && positions.length >= 2 ? positions.map(({ lat, lng }) => toWorld(lat, lng)) : null,
  };
}

/** 一次充电的图片内容 */
export function chargePoster(session, samples, { curve = true, places = false, cost = false } = {}) {
  const energy = known(session.energyKwh) && session.energyKwh > 0 ? session.energyKwh : null;
  const place = session.stationName || session.geofenceName;
  return {
    title: energy === null ? t`一次充电` : t`充入 ${number(energy, 1)} kWh`,
    subtitle: day(session.startAt),
    figures: [
      ...(session.durationMin > 0 ? [{ label: t`时长`, value: duration(session.durationMin) }] : []),
      ...soc(session),
      ...(energy !== null && session.durationMin > 0 ? [{ label: t`平均功率`, value: number(energy / session.durationMin * 60, 1) + ' kW' }] : []),
      ...(session.maxPowerW > 0 ? [{ label: t`最大功率`, value: number(session.maxPowerW / 1000, 1) + ' kW' }] : []),
      ...(cost && known(session.cost) ? [{ label: t`花费`, value: '¥' + number(session.cost, 2) }] : []),
    ],
    lines: places && place ? [t`在 ${place}`] : [],
    curve: curve ? curveOf(t`功率`, 'kW', samples.filter(sample => known(sample.powerW)).map(sample => ({ x: sample.sampledAt, y: sample.powerW / 1000 }))) : null,
    path: null,
  };
}

/** 写一行字；放不下时先缩小到 `smallest`，还放不下就截断 */
export function write(ctx, value, x, y, size, color, { weight = 400, width = INNER, smallest = size, align = 'left' } = {}) {
  const set = () => { ctx.font = weight + ' ' + size + 'px ' + FONT; return ctx.measureText(value).width > width; };
  while (set() && size > smallest) size -= 2;
  let shown = value;
  while (shown.length > 1 && ctx.measureText(shown).width > width) shown = shown.slice(0, -2) + '…';
  ctx.fillStyle = color;
  ctx.textAlign = align;
  ctx.fillText(shown, x, y);
}

export const toPng = canvas => new Promise((resolve, reject) =>
  canvas.toBlob(blob => blob ? resolve(blob) : reject(new Error(t`无法生成图片`)), 'image/png'));

/** 生成一张 PNG；高度随内容变化 */
export function drawPoster({ title, subtitle, figures, lines, curve, path, bars }, theme) {
  const colors = THEMES[theme];
  const rows = Math.ceil(figures.length / 2);
  const canvas = document.createElement('canvas');
  canvas.width = WIDTH;
  canvas.height = 420 + rows * 200 + (path ? PATH_HEIGHT : 0) + (curve ? CURVE_HEIGHT : 0) + (bars ? BARS_HEIGHT : 0) + lines.length * 62 + (lines.length ? 70 : 0) + 130;
  const ctx = canvas.getContext('2d');
  const text = (...args) => write(ctx, ...args);
  const line = (points, width) => {
    ctx.beginPath();
    points.forEach(({ x, y }, i) => i ? ctx.lineTo(x, y) : ctx.moveTo(x, y));
    Object.assign(ctx, { strokeStyle: colors.accent, lineWidth: width, lineJoin: 'round', lineCap: 'round' });
    ctx.stroke();
  };
  const rule = y => {
    ctx.globalAlpha = 0.3;
    ctx.fillStyle = colors.muted;
    ctx.fillRect(PAD, y, INNER, 2);
    ctx.globalAlpha = 1;
  };

  ctx.fillStyle = colors.back;
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.fillStyle = colors.card;
  ctx.beginPath();
  ctx.roundRect(36, 36, WIDTH - 72, canvas.height - 72, 44);
  ctx.fill();
  ctx.fillStyle = colors.accent;
  ctx.fillRect(PAD, 130, 72, 10);
  text(title, PAD, 236, 76, colors.text, { weight: 700, smallest: 52 });
  text(subtitle, PAD, 306, 34, colors.muted);
  figures.forEach((figure, i) => {
    const x = PAD + i % 2 * (INNER / 2);
    const y = 440 + Math.floor(i / 2) * 200;
    text(figure.label, x, y, 32, colors.muted, { width: 430 });
    text(figure.value, x, y + 78, 68, colors.text, { weight: 700, width: 430, smallest: 44 });
  });
  let top = 440 + rows * 200;

  if (path) {
    const [xs, ys] = [path.map(point => point.x), path.map(point => point.y)];
    const [left, right, high, low] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
    const box = PATH_HEIGHT - 120;
    const scale = Math.min((INNER - 40) / (right - left || 1e-9), box / (low - high || 1e-9));
    const points = path.map(({ x, y }) => ({
      x: WIDTH / 2 + (x - (left + right) / 2) * scale, y: top + box / 2 + (y - (high + low) / 2) * scale,
    }));
    line(points, 9);
    for (const [point, fill] of [[points[0], colors.card], [points[points.length - 1], colors.accent]]) {
      ctx.beginPath();
      ctx.arc(point.x, point.y, 15, 0, 2 * Math.PI);
      ctx.fillStyle = fill;
      ctx.fill();
      ctx.stroke();
    }
    top += PATH_HEIGHT;
  }

  if (curve) {
    const [first, last] = [curve.points[0].x, curve.points[curve.points.length - 1].x];
    const most = Math.max(...curve.points.map(point => point.y));
    const [head, base] = [top + 50, top + CURVE_HEIGHT - 110];
    const points = curve.points.map(({ x, y }) => ({
      x: PAD + (x - first) / (last - first || 1) * INNER, y: base - Math.max(0, y) / most * (base - head),
    }));
    text(curve.label, PAD, top, 32, colors.muted);
    text(t`最高约 ${number(most, most < 100 ? 1 : 0)} ${curve.unit}`, WIDTH - PAD, top, 32, colors.muted, { align: 'right' });
    ctx.beginPath();
    ctx.moveTo(points[0].x, base);
    for (const { x, y } of points) ctx.lineTo(x, y);
    ctx.lineTo(points[points.length - 1].x, base);
    ctx.globalAlpha = 0.14;
    ctx.fillStyle = colors.accent;
    ctx.fill();
    ctx.globalAlpha = 1;
    rule(base);
    line(points, 6);
    top += CURVE_HEIGHT;
  }

  if (bars) {
    const most = Math.max(...bars.values);
    const [head, base, step] = [top + 60, top + BARS_HEIGHT - 150, INNER / bars.values.length];
    text(bars.label, PAD, top, 32, colors.muted);
    text(t`最多 ${number(most)} ${bars.unit}`, WIDTH - PAD, top, 32, colors.muted, { align: 'right' });
    ctx.fillStyle = colors.accent;
    bars.values.forEach((value, i) => {
      if (!(value > 0)) return;
      const height = Math.max(4, value / most * (base - head));
      ctx.beginPath();
      ctx.roundRect(PAD + i * step + step * 0.18, base - height, step * 0.64, height, Math.min(8, height / 2));
      ctx.fill();
    });
    rule(base);
    bars.names.forEach((name, i) => text(name, PAD + (i + 0.5) * step, base + 44, 26, colors.muted, { width: step, align: 'center' }));
    top += BARS_HEIGHT;
  }

  if (lines.length) rule(top - 40);
  lines.forEach((value, i) => text(value, PAD, top + 40 + i * 62, 34, colors.text));
  text('NIO Mate', PAD, canvas.height - 90, 30, colors.accent, { weight: 700 });
  return toPng(canvas);
}
