/* 车主自己上传的照片：去掉白底，有几个角度时左右拖动或点按钮换。网页首页和 Mac 应用共用 */
import { t } from './i18n.js';

export const photoAngles = [
  { id: 'side', label: t`侧面` },
  { id: 'front45', label: t`前 45°` },
  { id: 'rear45', label: t`后 45°` },
  { id: 'front', label: t`正前` },
  { id: 'rear', label: t`正后` },
];

/** `key` 是哪辆车的 */
export const photoUrl = (angle, version, key) => `/api/vehicle-photos/${angle}?v=${version}` + (key ? '&vehicle=' + key : '');

const DRAG_ORDER = ['front', 'front45', 'side', 'rear45', 'rear'];
const DRAG_STEP_PX = 64;
export const orderedPhotoAngles = available => DRAG_ORDER.filter(angle => available.includes(angle));
export function angleAfterHorizontalDrag(ordered, initial, deltaX) {
  if (ordered.length < 2) return initial;
  const next = Math.max(0, ordered.indexOf(initial)) + Math.round(-deltaX / DRAG_STEP_PX);
  return ordered[Math.max(0, Math.min(ordered.length - 1, next))] ?? initial;
}

const cutoutCache = new Map();
const CUTOUT_CACHE_LIMIT = photoAngles.length;

function cachedCutout(url) {
  const cached = cutoutCache.get(url);
  if (!cached) return null;
  cutoutCache.delete(url);
  cutoutCache.set(url, cached);
  return cached;
}

function rememberCutout(url, job) {
  cutoutCache.set(url, job);
  while (cutoutCache.size > CUTOUT_CACHE_LIMIT) {
    const oldest = cutoutCache.keys().next().value;
    if (typeof oldest !== 'string') break;
    cutoutCache.delete(oldest);
  }
  void job.catch(() => {
    if (cutoutCache.get(url) === job) cutoutCache.delete(url);
  });
  return job;
}

/**
 * 去掉和图片边缘连着的白底，车身里的反光不动。
 * 白底附近的浅灰（地面阴影）按亮度变成半透明。
 */
function cutoutWhiteBackground(url) {
  const cached = cachedCutout(url);
  if (cached) return cached;
  const job = new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => {
      const scale = Math.min(1, 1400 / img.naturalWidth);
      const w = Math.round(img.naturalWidth * scale);
      const h = Math.round(img.naturalHeight * scale);
      const canvas = document.createElement('canvas');
      canvas.width = w;
      canvas.height = h;
      const ctx = canvas.getContext('2d', { willReadFrequently: true });
      if (!ctx) {
        resolve(url);
        return;
      }
      ctx.drawImage(img, 0, 0, w, h);
      const data = ctx.getImageData(0, 0, w, h);
      const p = data.data;
      const isBackground = i => {
        const r = p[i], g = p[i + 1], b = p[i + 2];
        const min = Math.min(r, g, b);
        return min > 168 && Math.max(r, g, b) - min < 20;
      };
      const seen = new Uint8Array(w * h);
      const queue = new Int32Array(w * h);
      let head = 0;
      let tail = 0;
      const push = (x, y) => {
        const k = y * w + x;
        if (seen[k] || !isBackground(k * 4)) return;
        seen[k] = 1;
        queue[tail++] = k;
      };
      for (let x = 0; x < w; x++) {
        push(x, 0);
        push(x, h - 1);
      }
      for (let y = 0; y < h; y++) {
        push(0, y);
        push(w - 1, y);
      }
      while (head < tail) {
        const k = queue[head++];
        const x = k % w;
        const y = (k - x) / w;
        if (x > 0) push(x - 1, y);
        if (x < w - 1) push(x + 1, y);
        if (y > 0) push(x, y - 1);
        if (y < h - 1) push(x, y + 1);
      }
      for (let k = 0; k < w * h; k++) {
        if (!seen[k]) continue;
        const i = k * 4;
        const min = Math.min(p[i], p[i + 1], p[i + 2]);
        const alpha = Math.max(0, Math.min(1, (252 - min) / 84));
        p[i] = p[i + 1] = p[i + 2] = 10;
        p[i + 3] = Math.round(alpha * alpha * 170);
      }
      ctx.putImageData(data, 0, 0);
      resolve(canvas.toDataURL('image/png'));
    };
    img.onerror = () => reject(new Error(t`图片加载失败`));
    img.src = url;
  });
  return rememberCutout(url, job);
}

const shown = new WeakMap();
/** 在 `box` 里显示照片，返回有没有照片；同样的照片不重画。没有照片时清空 */
export function showPhotos(box, photos, key) {
  const angles = photoAngles.filter(({ id }) => photos?.[id]);
  const signature = JSON.stringify([key, angles.map(({ id }) => [id, photos[id]])]);
  if (shown.get(box) === signature) return angles.length > 0;
  shown.set(box, signature);
  box.replaceChildren();
  if (!angles.length) return false;

  const several = angles.length > 1;
  const frame = document.createElement('div');
  frame.className = several ? 'own-photo several' : 'own-photo';
  const buttons = document.createElement('div');
  buttons.className = 'own-angles';
  buttons.setAttribute('role', 'group');
  buttons.setAttribute('aria-label', t`照片角度`);
  let angle;
  const choose = next => {
    if (next === angle) return;
    angle = next;
    for (const button of buttons.children) button.setAttribute('aria-pressed', String(button.dataset.angle === next));
    const address = photoUrl(next, photos[next], key);
    // 去不掉白底时显示原来的照片
    void cutoutWhiteBackground(address).catch(() => address).then(src => {
      if (angle !== next) return;
      const image = new Image();
      image.alt = t`车辆照片`;
      image.draggable = false;
      image.src = src;
      frame.replaceChildren(image);
    });
  };
  box.append(frame);
  if (several) {
    for (const { id, label } of angles) {
      const button = document.createElement('button');
      button.type = 'button';
      button.dataset.angle = id;
      button.textContent = label;
      button.onclick = () => choose(id);
      buttons.append(button);
    }
    box.append(buttons);
    let drag = null;
    frame.onpointerdown = event => {
      if (!event.isPrimary || (event.pointerType === 'mouse' && event.button !== 0)) return;
      drag = { pointer: event.pointerId, x: event.clientX, angle };
      frame.setPointerCapture(event.pointerId);
    };
    frame.onpointermove = event => {
      if (drag?.pointer === event.pointerId) choose(angleAfterHorizontalDrag(orderedPhotoAngles(angles.map(({ id }) => id)), drag.angle, event.clientX - drag.x));
    };
    frame.onpointerup = frame.onpointercancel = () => { drag = null; };
  }
  choose(angles[0].id);
  return true;
}
