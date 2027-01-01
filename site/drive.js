// 更新页的公路，中英文更新页共用。往下滚就沿着路往回开：每个版本一块路牌，天色是它发布时的天色。
// 版本、时刻和条数都从页面的列表里读，发新版时只改列表，不用改这里
root.classList.add('drive');
const drive = (() => {
const say = english ? {
  auto: 'Drive', stop: 'Stop', taken: 'You took over',
  off: 'Lights off', on: 'Lights on', light: 'Firefly light',
  tale: 'Che Yin, a poor scholar in 4th-century China, read at night by a bag of fireflies. His surname is also the word for “car”.',
  end: total => `That’s all ${total}. You’d know these six lights anywhere.`, keep: 'Get the wallpaper', save: 'Download in 4K', shut: 'Close', hold: 'You can also touch and hold the picture to save it.', file: 'firefly-night.png', pocket: 'firefly-night-phone.png', nth: n => `You’re number ${n.toLocaleString('en')} to gather them all.`, size: 'Wallpaper size', phone: 'Phone', computer: 'Computer', tablet: 'Tablet', picture: 'A road at night with fireflies, and six round lights in the sky',
  date: (y, m, d) => `${d} ${['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'][m]}<span class="year"> ${y}</span> `,
} : {
  auto: '帮我开', stop: '停下', taken: '你已接管',
  off: '关灯', on: '开灯', light: '萤光',
  tale: '晋朝的车胤把萤火虫装进袋子，夜里照着读书。他还真姓车。',
  end: total => `${total} 条都看完了。这六盏灯，你应该认得。`, keep: '领一张壁纸', save: '下载 4K 原图', shut: '关闭', hold: '也可以长按图片保存。', file: '萤火虫夜路.png', pocket: '萤火虫夜路 手机.png', nth: n => `你是第 ${n.toLocaleString('en')} 位收齐萤火虫的人。`, size: '壁纸尺寸', phone: '手机', computer: '电脑', tablet: '平板', picture: '夜里的公路和萤火虫，天上有六盏圆灯',
  date: (y, m, d) => `<span class="year">${y} 年 </span>${m + 1} 月 ${d} 日 `,
};
const TAU = Math.PI * 2, clamp = (v, a = 0, b = 1) => Math.min(b, Math.max(a, v)), mix = (a, b, t) => a + (b - a) * t, ease = t => (t = clamp(t), t * t * (3 - 2 * t));
// 伪随机：同一个编号每次都得到一样的数，山、星星和萤火虫的位置才不会乱跳
const hash = n => { const s = Math.sin(n * 127.1 + 311.7) * 43758.5453; return s - Math.floor(s); };

// 颜色在 OKLab 里混合，蓝天变成晚霞的中间不会发灰
const hex = h => [1, 3, 5].map(i => parseInt(h.slice(i, i + 2), 16));
const toLab = h => {
  const [r, g, b] = hex(h).map(c => (c /= 255) > .04045 ? ((c + .055) / 1.055) ** 2.4 : c / 12.92);
  const l = Math.cbrt(.4122 * r + .5363 * g + .0515 * b), m = Math.cbrt(.2119 * r + .6807 * g + .1074 * b), s = Math.cbrt(.0883 * r + .2817 * g + .63 * b);
  return [.2105 * l + .7936 * m - .0041 * s, 1.978 * l - 2.4286 * m + .4506 * s, .0259 * l + .7828 * m - .8087 * s];
};
const toRgb = ([L, a, b]) => {
  const l = (L + .3963 * a + .2158 * b) ** 3, m = (L - .1056 * a - .0639 * b) ** 3, s = (L - .0894 * a - 1.2915 * b) ** 3;
  return [4.0767 * l - 3.3077 * m + .231 * s, -1.2685 * l + 2.6098 * m - .3413 * s, -.0042 * l - .7034 * m + 1.7076 * s].map(c => 255 * clamp(c > .0031308 ? 1.055 * c ** (1 / 2.4) - .055 : 12.92 * c));
};
const css = ([r, g, b], a = 1) => `rgb(${r | 0} ${g | 0} ${b | 0} / ${a.toFixed(3)})`;
const blend = (p, q, t) => p.map((v, i) => mix(v, q[i], t));

// 每套配色一天里的四种天色，dusk 就是首页那张公路插画的颜色。
// 依次是天空从上到下四色、日月、远山上下、丘陵远近、路远近
const looks = {
  nio: {
    night: '#060b1c #0d1733 #1a2c50 #33507f #dfe8ff #1d3157 #2b4674 #1b2e55 #080f20 #b98a4a #8a642f',
    dawn: '#2c4c7c #7f9cc0 #eebfa6 #ffe6c0 #ffd08a #6f8ab2 #b9b7c6 #5f7fa9 #1d3359 #ffe0ae #ffb648',
    day: '#7dbcd4 #a9d8e4 #d3eaef #f4f8fa #fff6d8 #86b3c4 #c9e0e6 #6fa9b3 #0d5660 #ffe0ae #ffad33',
    dusk: '#14213d #2b4470 #8d93ab #ffc98a #ffad33 #4a6089 #8c8fa6 #3f5a85 #111c35 #ffd79c #ffad33',
  },
  onvo: {
    night: '#140605 #2c0c07 #58170a #a13717 #ffe9d6 #47140a #7a2912 #43120a #150504 #c9a58a #8d6b55',
    dawn: '#8a3040 #d9705a #ffb48a #ffead2 #fff1dc #cf6b50 #ffc09e #bb5232 #4f160e #fffaf4 #ffe9d4',
    day: '#ffb98a #ffd3b3 #ffe9d6 #fdf6ee #ffffff #f3a377 #ffd6ba #e97f4a #a32d0b #fffdf9 #fff0e0',
    dusk: '#a01c08 #e04510 #ff9a5e #ffe3c8 #ffe3c8 #d9531f #ffb27e #c2340c #5f1004 #fff7ee #ffe3c8',
  },
  firefly: {
    night: '#080d28 #121c42 #283977 #5b55b8 #e9e4ff #31418c #5552b0 #26367a #090f2a #a9b85a #6f7c38',
    dawn: '#3f4496 #9183de #d9bdf2 #f8e8f4 #f6ffbd #a597ee #dcc9f7 #7a6dcd #27367a #f8ffcc #ebff68',
    day: '#ab9df5 #c9befd #e2dbff #f4f1ff #ffffff #ab9cf8 #dfd7ff #8f80e4 #43419f #fbffdc #ebff68',
    dusk: '#16224a #2d3f81 #7465cf #d0c7fe #ebff68 #b6a9fb #8472db #4858b0 #16224a #f6ffbd #ebff68',
  },
};
for (const look of Object.values(looks)) for (const time in look) look[time] = look[time].split(' ').map(toLab);
// 几点是什么天色，中间的时刻按比例混合。太阳的时间按一月的中国中部
const hours = [[0, 'night'], [5.4, 'night'], [7.1, 'dawn'], [9, 'day'], [15.2, 'day'], [17.5, 'dusk'], [19.4, 'night'], [24, 'night']];
const palette = (skin, hour) => {
  const i = hours.findLastIndex(([h]) => h <= hour), [from, a] = hours[i], [to, b] = hours[i + 1], t = ease((hour - from) / (to - from));
  return looks[skin][a].map((color, k) => blend(color, looks[skin][b][k], t));
};
const darkness = hour => hour > 12 ? ease((hour - 17.6) / 1.5) : 1 - ease((hour - 5.6) / 1.4);
// 车和车灯、路牌的颜色
const paint = {
  nio: { dot: '#00bebe', ring: '#ffffff', board: '#ffffff', ink: '#14213d', beam: '#ffcd78', sparks: ['#ffcd78', '#7fe0e0', '#ffffff'] },
  onvo: { dot: '#ff3d00', ring: '#ffffff', board: '#ffffff', ink: '#a01c08', beam: '#fff6ec', sparks: ['#ffe3c8', '#ff8a3d', '#ffc2d0'] },
  firefly: { dot: '#ebff68', ring: '#16224a', board: '#ebff68', ink: '#16224a', beam: '#f0ff82', sparks: ['#ebff68', '#d0c7fe', '#ffffff'] },
};
for (const set of Object.values(paint)) for (const name in set) set[name] = Array.isArray(set[name]) ? set[name].map(hex) : hex(set[name]);

// 地形，单位是米：路左右摆、上下起伏，离路越远山坡越高，路不会被挡住
const way = z => 40 * Math.sin(z / 118) + 24 * Math.sin(z / 61 + 1.3) + 9 * Math.sin(z / 33 + 4);
const ground = (x, z) => 8 * Math.sin(z / 92 + x / 340) + 6.4 * Math.sin(z / 43 - x / 260 + 2.1) + 1.6 * Math.sin(z / 21 + x / 80 + 4.2)
  + 34 * ease((Math.abs(x - way(z)) - 20) / 330) * (.8 + .45 * Math.sin(z / 120 + (x > way(z) ? 2 : 5)));
// 远山是两圈折线，尖峰和山谷交替
const ridge = (seed, n, low) => Array.from({ length: n * 2 }, (_, i) => [(i + .5 + (hash(seed + i) - .5) * .55) / (n * 2), i % 2 ? low * hash(seed + i + 90) : .55 + .45 * hash(seed + i + 50)]);
const ridges = [ridge(3, 9, .35), ridge(70, 15, .5)];
// 一团柔光，每种颜色先画好一张，用的时候贴上去
const glows = {};
const glow = (c, color, x, y, r, a) => {
  const pic = glows[color] ??= (() => {
    const made = Object.assign(document.createElement('canvas'), { width: 64, height: 64 }), g = made.getContext('2d'), fade = g.createRadialGradient(32, 32, 0, 32, 32, 32);
    for (const [at, alpha] of [[0, 1], [.18, .55], [.5, .13], [1, 0]]) fade.addColorStop(at, css(color, alpha));
    g.fillStyle = fade; g.fillRect(0, 0, 64, 64); return made;
  })();
  c.globalCompositeOperation = 'lighter'; c.globalAlpha = clamp(a); c.drawImage(pic, x - r, y - r, r * 2, r * 2); c.globalAlpha = 1; c.globalCompositeOperation = 'source-over';
};
const disc = (c, x, y, r) => { c.beginPath(); c.arc(x, y, r, 0, TAU); c.fill(); };

// 画一帧。at 是车开到哪里，hour 是几点，colors 是这一刻的天色，dark 是天有多黑，size 决定景物多大，clear 以上留给文字
const BACK = 118;
const scene = (c, { w, h, horizon, clear = 0, size: F, at, hour, colors, dark, skin, signs = [], big = 1, fine = 1, moon, party = 0, t = 0 }) => {
  const [s0, s1, s2, s3, light, far0, far1, hill0, hill1, road0, road1] = colors, set = paint[skin], room = Math.min(horizon - clear, F * 1.1);
  const eye = at - BACK, cx = mix(way(at), way(eye), .2), turn = (way(at + 110) - cx) / (BACK + 110) * .5;
  const bumps = [0, .2, .4, .6, .8, 1].map(part => { const z = mix(eye + 30, at, part); return ground(way(z), z); }), cy = Math.max(...bumps) * .7 + bumps[5] * .3 + 23;
  const X = (x, d) => w / 2 + F * ((x - cx) / d - turn), Y = (y, d) => horizon + F * (cy - y) / d;
  const sky = c.createLinearGradient(0, 0, 0, horizon);
  [[0, s0], [.45, s1], [.78, s2], [1, s3]].forEach(([stop, color]) => sky.addColorStop(stop, css(color)));
  c.fillStyle = sky; c.fillRect(0, 0, w, h);
  if (dark > .02) for (let i = 0; i < 150; i++) {
    const span = w * 1.1, x = ((hash(i) * 2 * span - turn * F * .6) % span + span) % span, y = hash(i + 400) ** 1.3 * horizon;
    c.fillStyle = css([255, 255, 255], dark * (.45 + .55 * hash(i + 800)) * (1 - y / horizon * .8)); disc(c, x, y, .35 + hash(i + 800) ** 5 * .8);
  }
  const shine = (x, y, r, a) => { const halo = c.createRadialGradient(x, y, r, x, y, r * 8); [[0, 1], [.4, .3], [1, 0]].forEach(([stop, k]) => halo.addColorStop(stop, css(light, a * k))); c.fillStyle = halo; c.fillRect(x - r * 8, y - r * 8, r * 16, r * 16); };
  const sun = (hour - 6.3) / 12.1;
  if (sun > 0 && sun < 1) {
    const x = w * mix(.14, .86, sun), y = horizon - F * .03 - Math.sin(sun * Math.PI) ** .8 * room * .74, r = F * .05, a = 1 - dark;
    shine(x, y, r, .4 * a); c.fillStyle = css(light, a); disc(c, x, y, r);
  }
  // 月亮按那一天的月相画，几点升起、几点落下也跟着月相走。phase 从新月算起，0.5 是满月
  const high = ((hour - 12 - moon * 24) % 24 + 36) % 24 - 12;
  if (dark > .05 && Math.abs(high) < 6) {
    const x = w * (.5 + high / 15), y = horizon - F * .1 - Math.cos(high / 12 * Math.PI) * room * .66, r = F * .042, bulge = Math.cos(moon * TAU), side = moon < .5;
    shine(x, y, r, .22 * dark); c.save(); c.translate(x, y); c.rotate(-.35); c.fillStyle = css(light, dark); c.beginPath(); c.arc(0, 0, r, -Math.PI / 2, Math.PI / 2, !side); c.ellipse(0, 0, Math.abs(bulge) * r, r, 0, Math.PI / 2, -Math.PI / 2, side === bulge > 0); c.fill(); c.restore();
  }
  ridges.forEach((peaks, near) => {
    const span = F * (near ? 4.2 : 4.8), tall = Math.min(F * .31, horizon * .6) * (near ? .52 : 1), move = F * (turn * (near ? 1 : .8) + at * (near ? .0004 : .0002)), base = horizon + F * .07;
    const fill = c.createLinearGradient(0, horizon - tall, 0, base); fill.addColorStop(0, css(blend(far0, far1, near ? .45 : 0))); fill.addColorStop(1, css(blend(far0, far1, near ? .8 : 1)));
    c.fillStyle = fill; c.beginPath(); c.moveTo(-9, base + 9);
    for (let n = Math.floor((move - w) / span) - 1; n <= Math.ceil((move + w) / span) + 1; n++) for (const [x, y] of peaks) c.lineTo(w / 2 + (x + n) * span - move, horizon - y * tall);
    c.lineTo(w + 9, base + 9); c.fill();
  });
  if (party > 0) fireworks(c, w, horizon, room, F, set.sparks, party, t);
  // 丘陵从远到近一条一条画，近处的山头自然挡住后面的路。每条只画到下一条为止，不重复涂
  const N = Math.round(clamp(F * .28, 84, 260) * fine), M = 34, near = 30, depth = Array.from({ length: N + 1 }, (_, i) => near * 57 ** (i / N)), haze = d => 1 - Math.exp(-(d - near) / 420), litAt = d => d > BACK - 9 ? dark * Math.exp(-((Math.max(0, d - BACK - 20) / 120) ** 2)) : 0;
  const rows = depth.map(d => { const half = (w / 2 + 20) * d / F, mid = cx + turn * d; return Array.from({ length: M + 1 }, (_, j) => Y(ground(mid + half * (j / M * 2 - 1), eye + d), d)); });
  const px = j => -20 + (w + 40) * j / M, on = (row, x) => { const j = clamp((x + 20) / (w + 40) * M, 0, M - .001); return mix(row[j | 0], row[(j | 0) + 1], j % 1); };
  const edge = (side, i) => { const x = X(way(eye + depth[i]) + side * 6.4, depth[i]); return [x, on(rows[i], x)]; };
  // 路的每一段上下各多画一点盖住接缝，顺着路边的方向延伸，边缘才不会错开
  const past = (from, to, by) => { const k = Math.min(by / Math.max(1, Math.abs(to[1] - from[1])), 2.5 / Math.max(1, Math.abs(to[0] - from[0]))); return [to[0] + (to[0] - from[0]) * k, to[1] + (to[1] - from[1]) * k]; };
  const things = roadside(eye + near, signs), look = { c, X, Y, set, dark, big, t, deep: hill1, skin };
  let next = things.length - 1;
  for (let i = N; i > 0; i--) {
    const d = depth[i], row = rows[i], below = rows[i - 1];
    c.fillStyle = css(blend(hill1, hill0, haze(d))); c.beginPath(); c.moveTo(px(0), row[0]);
    for (let j = 1; j <= M; j++) c.lineTo(px(j), row[j]);
    for (let j = M; j >= 0; j--) c.lineTo(px(j), i === 1 ? h + 2 : Math.max(row[j], below[j]) + 1.5);
    c.fill();
    const a = edge(-1, i), b = edge(1, i), q = edge(1, i - 1), r = edge(-1, i - 1);
    if (q[1] > b[1] - 1 || r[1] > a[1] - 1) {
      // 夜里只有车灯照到的一段是亮的
      const lit = dark * Math.exp(-(((d - BACK) / (d > BACK ? 110 : 15)) ** 2));
      c.fillStyle = css(blend(blend(road1, road0, haze(d)), set.beam, lit * .85), 1 - ease((d - 480) / 320)); c.beginPath();
      for (const [x, y] of [past(r, a, .7), past(q, b, .7), past(b, q, 1.3), past(a, r, 1.3)]) c.lineTo(x, y);
      c.fill();
    }
    for (; next >= 0 && things[next].z >= eye + depth[i - 1]; next--) {
      const { z, draw, n } = things[next], dist = z - eye;
      if (dist < d) draw({ ...look, z, n, d: dist, s: F / dist, hill: blend(hill1, hill0, haze(dist)), road: blend(road1, road0, haze(dist)), lit: litAt(dist) });
    }
  }
  // 光最后画，不会被近处的地面切掉一半；藏在山头后面的不画
  const front = rows.reduce((list, row) => [...list, row.map((y, j) => Math.min(y, list.at(-1)?.[j] ?? Infinity))], []);
  const seen = (x, y, d) => y < on(front[clamp(Math.ceil(Math.log(d / near) / Math.log(57) * N) - 1, 0, N)], x) + 1;
  if (dark > .1) for (let k = Math.floor((eye + 600) / 12); k * 12 > at; k--) for (const side of [-8.6, 8.6]) {
    const z = k * 12, d = z - eye, x = X(way(z) + side, d), y = Y(ground(way(z) + side, z) + 1.5, d), lit = litAt(d);
    if (lit > .12 && seen(x, y, d)) glow(c, set.beam, x, y, Math.max(.7, .42 * F / d) * 7, lit * .5);
  }
  if (skin === 'firefly') for (let n = Math.floor((eye + 420) / 8); n * 8 > eye + 34; n--) {
    const z = (n + hash(n)) * 8, d = z - eye, x0 = way(z) + (hash(n + .3) < .5 ? -1 : 1) * (9 + 62 * hash(n + .6) ** 1.6) + Math.sin(t * .6 + n) * 3, x = X(x0, d), y = Y(ground(x0, z) + 2 + 11 * hash(n + .8) ** 1.5 + Math.sin(t * .9 + n * 2.1) * 1.2, d);
    if (x > -99 && x < w + 99 && seen(x, y, d)) { const pulse = .35 + .65 * Math.max(0, Math.sin(t * 1.7 + hash(n + .1) * TAU)) ** 2; glow(c, LIME, x, y, Math.max(5, 4.6 * F / d), (.3 + .7 * dark) * pulse); c.fillStyle = css([235, 255, 110], .4 + .6 * pulse); disc(c, x, y, clamp(.45 * F / d, .9, F * .008)); }
  }
  car({ ...look, at, d: BACK, s: F / BACK });
};

// 路边的东西，每样知道自己在哪、怎么画
const roadside = (from, signs) => {
  const list = [];
  for (let k = Math.ceil(from / 12); k * 12 < from + 600; k++) list.push({ z: k * 12, draw: marks });
  for (const sign of signs) if (sign.z > from && sign.z < from + 1500) list.push({ z: sign.z, draw: board, n: sign });
  return list.sort((a, b) => a.z - b.z);
};
// 中线和两边的反光点
const marks = ({ c, X, Y, z, d, s, set, dark, lit, hill, road, deep }) => {
  const x = way(z), far = way(z + 5), y = Y(ground(x, z), d), up = Y(ground(far, z + 5), d + 5);
  if (up < y - .3) { c.fillStyle = css(deep, .3); c.beginPath(); c.moveTo(X(x - .35, d), y); c.lineTo(X(x + .35, d), y); c.lineTo(X(far + .35, d + 5), up); c.lineTo(X(far - .35, d + 5), up); c.fill(); }
  for (const side of [-8.6, 8.6]) {
    const px = X(x + side, d), py = Y(ground(x + side, z) + 1.5, d), r = Math.max(.7, .42 * s);
    c.fillStyle = css(blend(blend(hill, road, .75), set.beam, lit), mix(1, Math.max(.12, lit), dark)); disc(c, px, py, r);
  }
};
const board = ({ c, X, Y, z, n, d, s, set, big, dark, lit, hill, deep }) => {
  // 开过去的路牌很快淡掉，不挡住前面的路；太远的挤在一起看不清，也淡掉
  c.globalAlpha = ease((d - BACK + 30) / 26) * (1 - ease((d - 420) / 160)); if (c.globalAlpha < .02) return void (c.globalAlpha = 1);
  const x = way(z) + n.side * 20, k = s * big, size = 5.4 * k, left = X(x, d);
  c.font = `700 ${size}px RHR, ui-rounded, sans-serif`;
  const wide = c.measureText(n.text).width + size * 1.15, tall = size * 1.62, top = Y(ground(x, z), d) - 8.2 * k - tall;
  c.fillStyle = css(blend(hill, deep, .5)); for (const leg of [-.3, .3]) c.fillRect(left + leg * wide - .35 * k, top + tall - 1, .7 * k, 8.2 * k + 1);
  c.fillStyle = css(blend(deep, set.board, mix(1, .35 + .65 * lit, dark))); c.beginPath(); c.roundRect(left - wide / 2, top, wide, tall, size * .3); c.fill();
  c.fillStyle = css(set.ink); c.textAlign = 'center'; c.textBaseline = 'middle'; c.fillText(n.text, left, top + tall * .535); c.globalAlpha = 1;
};
// 车就是标志里的那个圆点，夜里前面有一片车灯的光
const car = ({ c, X, Y, at, d, s, set, dark, deep, skin }) => {
  const x = X(way(at), d), y = Y(ground(way(at), at), d), r = Math.max(6, 3.1 * s);
  if (dark > .02) { const ax = X(way(at + 52), d + 52), ay = Y(ground(way(at + 52), at + 52), d + 52), tall = Math.max(16 * s, y - ay); c.save(); c.translate(ax, y - tall * .8); c.scale(1, tall / (60 * s)); glow(c, set.beam, 0, 0, 60 * s, dark * .28 * clamp((y - ay) / (16 * s))); c.restore(); }
  c.fillStyle = css(deep, .35); c.beginPath(); c.ellipse(x, y + r * .25, r * 1.05, r * .42, 0, 0, TAU); c.fill();
  if (dark > .1) glow(c, set.beam, x, y - r * .8, r * 4.4, dark * .7);
  c.fillStyle = css(set.dot); c.strokeStyle = css(set.ring); c.lineWidth = r * .36; c.beginPath(); c.arc(x, y - r * .8, r, 0, TAU); c.fill(); c.stroke();
};
const LIME = [225, 255, 90];
// 跨年夜的烟花：每隔一会儿放一朵，位置和颜色由编号决定，所以不用记状态
const fireworks = (c, w, horizon, room, F, colors, party, t) => {
  const every = .6 / (1 + w / 900);
  for (let k = Math.floor((t - 2.2) / every); k <= t / every; k++) {
    const age = t - k * every; if (k < 0 || age > 2.2) continue;
    const reach = Math.min(F * .3, room * .42) * (.55 + .45 * hash(k + .5)), x = w * (.06 + .88 * hash(k + .2)), y = horizon - mix(reach * .9, Math.max(reach, room - reach * .9), .3 + .7 * hash(k + .7)), color = colors[Math.floor(hash(k + .9) * colors.length)], far = (1 - Math.exp(-3.6 * age)) * reach, fade = party * (1 - age / 2.2) ** 1.5;
    glow(c, color, x, y, reach * 2.4, party * .5 * Math.exp(-age * 2.6));
    c.lineCap = 'round'; c.lineWidth = Math.max(1, reach * .022);
    for (let j = 0; j < 40; j++) {
      const turn = j * 2.399 + k, out = far * (.3 + .7 * Math.sqrt(hash(j + k * 3))), fall = age * age * reach * .1, dx = Math.cos(turn), dy = Math.sin(turn), tail = reach * .2 * Math.exp(-age * 2.4);
      c.strokeStyle = css(color, fade * (.55 + .45 * Math.sin(age * 15 + j) ** 2)); c.beginPath(); c.moveTo(x + dx * out, y + dy * out + fall); c.lineTo(x + dx * Math.max(0, out - tail), y + dy * Math.max(0, out - tail) + fall); c.stroke();
    }
  }
};

// 关灯，只有萤火虫配色有：整页变黑，每条更新前面的圆点变成一只萤火虫飞起来，跟着鼠标或手指，靠它们的光看更新。
// 看过的越多，跟着的越多，光就越亮。全部收齐后排成车头的六个圆灯
const GLOOM = [9, 13, 38];
// 车头的灯：左右各三个圆环，上面两个、下面一个。位置以圆环半径为单位，wink 是左边三个睁开多少
const lamps = [-1, 1].flatMap(side => [[-1.5, 0], [1.5, 0], [0, 2.45]].map(([x, y]) => ({ x: side * 6.2 + x, y, side })));
const shine = (c, x, y, unit, power, wink = 1) => {
  c.globalCompositeOperation = 'lighter';
  for (const lamp of lamps) for (const [width, alpha] of [[1.1, .03], [.85, .035], [.64, .045], [.46, .06], [.32, .09], [.2, .18], [.1, .9]]) { c.strokeStyle = css([236, 255, 120], alpha * power); c.lineWidth = unit * width; c.beginPath(); c.ellipse(x + lamp.x * unit, y + lamp.y * unit, unit, unit * (lamp.side < 0 ? wink : 1), 0, 0, TAU); c.stroke(); }
  c.globalCompositeOperation = 'source-over';
};
const swarm = (items, dash, still, onEnd) => {
  const view = Object.assign(document.createElement('canvas'), { className: 'night' }), c = view.getContext('2d'), aim = { x: 0, y: 0, until: 0 }, total = items.length;
  const hole = Object.assign(document.createElement('canvas'), { width: 128, height: 128 }), g = hole.getContext('2d'), fade = g.createRadialGradient(64, 64, 0, 64, 64, 64);
  for (let at = 0; at <= 1; at += .1) fade.addColorStop(at, css([0, 0, 0], .62 * (Math.exp(-3.4 * at * at) - Math.exp(-3.4)) / (1 - Math.exp(-3.4))));
  g.fillStyle = fade; g.fillRect(0, 0, 128, 128); view.setAttribute('aria-hidden', 'true');
  let bugs = [], on = false, gloom = 0, ended = 0, spread = 1, w = 0, h = 0;
  const fit = () => { const ratio = Math.min(devicePixelRatio, 2); if (w === innerWidth && h === innerHeight) return; w = innerWidth; h = innerHeight; view.width = w * ratio; view.height = h * ratio; c.setTransform(ratio, 0, 0, ratio, 0, 0); };
  // 鼠标在哪光就在哪；手指会挡住字，所以停在手指上方一点。没有人碰时停在正文中间
  const point = (x, y, hold) => { aim.x = x; aim.y = y; aim.until = performance.now() + hold; };
  addEventListener('pointermove', e => { if (e.pointerType === 'mouse') point(e.clientX, e.clientY, 9e5); }, { passive: true });
  root.addEventListener('mouseleave', () => { aim.until = 0; });
  for (const name of ['touchstart', 'touchmove']) addEventListener(name, e => point(mix(e.touches[0].clientX, w / 2, .5), e.touches[0].clientY - 110, 900), { passive: true });
  return {
    get on() { return on; }, get busy() { return on || gloom > .01; }, get count() { return bugs.length; }, get ended() { return ended > 0; }, total,
    flip(to) {
      on = to; ended = 0; spread = 1; aim.until = 0;
      if (on) { bugs = []; fit(); document.body.append(view); } else for (const { item } of items) item.classList.remove('got');
    },
    draw(dt, now) {
      if (!this.busy) return view.remove();
      const t = now / 1000, step = dt / 1000, top = dash.getBoundingClientRect().bottom, free = now > aim.until, calm = still.matches;
      gloom = calm ? +on : clamp(gloom + step * (on ? 1.8 : -1.5)); fit();
      // 到了看得见的地方就飞起来，同一屏的一只接一只
      let wait = 0;
      if (on && gloom > .6) for (const mark of items) if (!mark.item.classList.contains('got') && mark.y - scrollY < top + (h - top) * .86) {
        mark.item.classList.add('got'); const n = bugs.length;
        bugs.push({ mark, n, x: mark.x, y: Math.max(top - 20, mark.y - scrollY), vx: 0, vy: 0, born: t + (calm ? -9 : .1 + .11 * wait++), pull: 5 + 9 * hash(n + .2), spin: (hash(n + .4) - .5) * .9, beat: 1.1 + hash(n + .6) * 1.3 });
      }
      const size = Math.min(54 + 27 * Math.sqrt(bugs.length), w * .4, (h - top) * .46), rest = { x: Math.min(w * .5, 560), y: top + (h - top) * .45 }, goal = free ? rest : { x: aim.x, y: Math.max(top + 24, aim.y) };
      // 全部收齐、都飞起来以后，排成车灯。往回滚一截就散开接着照路
      const all = bugs.length === total && bugs.every(bug => t > bug.born + 1.2), low = scrollY > document.documentElement.scrollHeight - h - 160;
      if (on && all && low) { if (!ended) { ended = t; onEnd(true); } } else if (ended && !low) { ended = 0; onEnd(false); }
      const unit = Math.min(25, w * .045), face = { x: w / 2, y: top + (h - top) * .36 }, blink = ended ? (t - ended - 2.4) % 5.2 : -1, squint = blink > 0 && blink < .5 ? Math.abs(blink / .25 - 1) : 1;
      c.clearRect(0, 0, w, h); c.globalAlpha = gloom * .97; c.fillStyle = css(GLOOM); c.fillRect(0, 0, w, h); c.globalAlpha = 1;
      for (const bug of bugs) {
        const awake = clamp((t - bug.born) / .5), away = t > bug.born + .7, home = bug.mark.y - scrollY; let x, y;
        if (!on) { x = bug.mark.x; y = home > top && home < h ? home : home < top ? -60 : h + 60; }
        else if (ended) { const lamp = lamps[bug.n % 6], turn = Math.floor(bug.n / 6) / Math.ceil((total - bug.n % 6) / 6) * TAU + t * .5; x = face.x + unit * (lamp.x + Math.cos(turn)); y = face.y + unit * (lamp.y + Math.sin(turn) * (lamp.side < 0 ? Math.max(.06, squint) : 1)); }
        else if (away) { const turn = bug.n * 2.399 + t * bug.spin, far = size * Math.sqrt((bug.n + .5) / bugs.length) * (1 + .16 * Math.sin(t * bug.beat + bug.n)); x = goal.x + Math.cos(turn) * far; y = goal.y + Math.sin(turn) * far * .8; }
        else { x = bug.mark.x; y = home; }
        if (calm || ended && t > ended + 1.3) { bug.x = x; bug.y = y; bug.vx = bug.vy = 0; }
        else if (on && !away) { bug.x = x + Math.sin(t * 9 + bug.n) * awake; bug.y = Math.max(top - 20, y) - ease((t - bug.born) / .7) * 7; }
        else {
          const pull = ended ? 26 : on ? bug.pull : 30, drag = 2 * Math.sqrt(pull) * (ended || !on ? .95 : .62), tug = Math.min(1, 620 / Math.max(1, Math.hypot(x - bug.x, y - bug.y)));
          bug.vx += ((x - bug.x) * pull * tug - bug.vx * drag + Math.sin(t * 3.1 + bug.n * 1.7) * 60) * step; bug.vy += ((y - bug.y) * pull * tug - bug.vy * drag + Math.cos(t * 2.7 + bug.n * 2.3) * 60) * step;
          bug.x += bug.vx * step; bug.y += bug.vy * step;
        }
        bug.a = awake * gloom * (ended ? .9 : .5 + .5 * Math.sin(t * bug.beat * 1.6 + bug.n * 1.9) ** 2);
      }
      // 一开始几只照一小片，越多照得越开
      spread = mix(spread, ended ? 0 : 1, 1 - Math.exp(-step * 4));
      const light = 104 + size * .42;
      c.globalCompositeOperation = 'destination-out';
      for (const { x, y, a } of bugs) { const r = light * (.86 + .14 * a); c.globalAlpha = clamp((a + .45) * spread); c.drawImage(hole, x - r, y - r, r * 2, r * 2); }
      c.globalCompositeOperation = 'source-over'; c.globalAlpha = 1;
      for (const { x, y, a } of bugs) { glow(c, LIME, x, y, mix(unit * .7, 17, spread), a * mix(.6, 1, spread)); c.fillStyle = css([248, 255, 200], clamp(a + .2)); disc(c, x, y, mix(unit * .1, 2, spread)); }
      // 排好以后灯亮起来
      if (ended) shine(c, face.x, face.y, unit, ease((t - ended - 1.3) / .7), Math.max(.06, squint));
    },
  };
};

// —— 接到页面上 ——
// 月亮走到哪一步：从一次已知的新月（2027 年 1 月 7 日 20:24 UTC）数起，一个来回 29.53 天
const moonAt = time => (((time - Date.UTC(2027, 0, 7, 20, 24)) / 864e5 / 29.530588853) % 1 + 1) % 1;
const beijing = time => new Date(time + 288e5), hourOf = time => (time + 288e5) / 36e5 % 24;

// 壁纸：夜里的公路，天上是六盏灯，比例正好是这台设备的屏幕，大小至少 4K。在电脑和平板上还可以领手机的，用常见的手机比例
const handheld = ({ width, height }) => Math.min(width, height) < 600;
// 长边至少 3840、短边至少 2160，屏幕更大就照屏幕。再大手机浏览器画不出来
const paperSize = (phone, screen, ratio) => {
  const own = phone === handheld(screen), sides = own ? [screen.width, screen.height] : [440, 956];
  // 手机横着拿，领到的也是竖的
  const [w, h] = phone ? sides.sort((a, b) => a - b) : sides;
  return { w, h, ratio: Math.min(Math.max(own ? ratio : 0, 3840 / Math.max(w, h), 2160 / Math.min(w, h)), Math.sqrt(15e6 / w / h)) };
};
const wallpaper = (phone, at, time) => {
  const { w, h, ratio } = paperSize(phone, screen, devicePixelRatio), view = Object.assign(document.createElement('canvas'), { width: Math.round(w * ratio), height: Math.round(h * ratio) }), c = view.getContext('2d'), tall = h > w, unit = Math.min(w * .046, h * .03), face = h * (phone ? .385 : tall ? .4 : .3);
  // 手机的路固定用挑好的一段：从左下角进来连着两个缓弯。锁屏的时间在最上面，灯排在它下面
  const look = phone ? { horizon: h * .63, size: Math.min(w * 1.4, h * .645), fine: 5, at: 2585 } : { horizon: h * (tall ? .64 : .62), size: tall ? w * 1.2 : h * .95, fine: 3, at };
  c.scale(ratio, ratio);
  scene(c, { w, h, clear: h * .2, hour: 3.4, colors: looks.firefly.night.map(toRgb), dark: 1, skin: 'firefly', moon: tall ? 0 : moonAt(time), t: 3.4, ...look });
  // 壁纸会放大了看，光晕用渐变画，不像动画里那样一圈一圈叠
  c.globalCompositeOperation = 'lighter';
  for (const lamp of lamps) {
    const x = w / 2 + lamp.x * unit, y = face + lamp.y * unit, r = unit * 1.7, halo = c.createRadialGradient(x, y, 0, x, y, r);
    for (let k = -14; k <= 14; k++) halo.addColorStop((20 + k) / 34, css([236, 255, 120], .5 * Math.exp(-Math.abs(k) / 3.4) * (1 - Math.abs(k) / 14)));
    c.fillStyle = halo; c.fillRect(x - r, y - r, r * 2, r * 2); c.strokeStyle = css([236, 255, 120], .9); c.lineWidth = unit * .1; c.beginPath(); c.arc(x, y, unit, 0, TAU); c.stroke();
  }
  return view;
};

const start = () => {
  const head = document.querySelector('.top'), log = document.querySelector('.log'), still = matchMedia('(prefers-reduced-motion: reduce)');
  const view = Object.assign(document.createElement('canvas'), { className: 'view' }), c = view.getContext('2d');
  view.setAttribute('aria-hidden', 'true'); head.prepend(view);
  const dash = Object.assign(document.createElement('div'), { className: 'dash', innerHTML: `<div class="wrap"><p class="roll" aria-hidden="true">v${['', '.', '', '.', ''].map(dot => dot || `<b><i>${[...'0123456789'].join('<br>')}</i></b>`.repeat(2)).join('')}</p><p class="clock" aria-hidden="true"></p><button type="button" class="auto" aria-pressed="false">${say.auto}</button><button type="button" class="lamp" aria-pressed="false">${say.off}</button></div>` });
  const tale = Object.assign(document.createElement('div'), { className: 'tale', hidden: true, innerHTML: `<p role="status"></p><p class="end"><button type="button" class="btn">${say.keep}</button><button type="button" class="btn plain">${say.on}</button></p>` });
  head.after(dash, tale);
  const clock = dash.querySelector('.clock'), slots = [...dash.querySelectorAll('.roll b')], auto = dash.querySelector('.auto'), lamp = dash.querySelector('.lamp');
  const stops = [...log.children].map((item, i) => ({ item, text: item.querySelector('h3').firstChild.data.replace('v', ''), time: Date.parse(item.querySelector('time').dateTime), side: i % 2 ? -1 : 1 }));
  const items = [...log.querySelectorAll('ul li')].map(item => ({ item }));

  // 量一遍位置：PER 是页面上一个像素在路上算几米
  const PER = .5, FROM = 372;
  let w = 0, full = 0, pic = 0, text = 0, line = 0, lack = 0;
  const measure = () => {
    const ratio = Math.min(devicePixelRatio, 2), box = head.getBoundingClientRect();
    w = box.width; full = box.height; root.style.setProperty('--full', `${full}px`); pic = parseFloat(getComputedStyle(dash).top) + 64;
    text = document.querySelector('.doc-head').getBoundingClientRect().bottom - box.top;
    // 改画布大小会把画面清空，所以没变就不改
    if (view.width !== Math.round(w * ratio) || view.height !== Math.round(full * ratio)) { view.width = Math.round(w * ratio); view.height = Math.round(full * ratio); c.setTransform(ratio, 0, 0, ratio, 0, 0); }
    line = pic + dash.offsetHeight - 64 + 70;
    for (const stop of stops) { stop.y = stop.item.getBoundingClientRect().top + scrollY; stop.z = FROM + (stop.y - stops[0].y) * PER; }
    for (const mark of items) { const at = mark.item.getBoundingClientRect(); mark.x = at.left - 14; mark.y = at.top + scrollY + 17; }
    // 页面滚到底时，最后一个版本也要能开到
    const end = document.documentElement.scrollHeight - innerHeight;
    lack = Math.max(0, stops.at(-1).y + 90 - end - line) / end;
  };

  let u, colors, dark = 0, last = 0, moved = 0, running = 0, driving = 0, shown = '', opening = !still.matches && scrollY < 40;
  const goal = () => {
    const at = scrollY * (1 + lack) + line, first = stops[0].y;
    return still.matches ? (stops.findLast(stop => stop.y <= at) ?? stops[0]).y : at < first ? first - 130 * (first - at) / (first - line) : at;
  };
  const frame = now => {
    running = 0;
    const dt = Math.min(60, now - last); last = now;
    const skin = root.dataset.skin, to = goal();
    if (driving) cruise(dt);
    // 刚打开时从后面一点开到第一块路牌，之后紧跟着滚动走
    if (u === undefined || still.matches) u = opening ? to - 300 : to; else u = mix(u, to, 1 - Math.exp(-dt / (opening ? 420 : 90)));
    if (opening && (Math.abs(to - u) < 3 || scrollY > 40)) opening = false;
    // 在哪两个版本之间。读一个版本的前一半时钟停在它发布的时刻，后一半才往回拨
    const i = Math.max(0, stops.findLastIndex(stop => stop.y <= u + 1)), a = stops[i], b = stops[i + 1], part = b ? ease(((u - a.y) / (b.y - a.y) - .45) / .55) : 0, time = b ? mix(a.time, b.time, part) : a.time, version = (part > .9 ? b : a).text;
    // 隔了好几天的版本之间最多过一夜，不然天色会一直闪
    const gap = b ? (a.time - b.time) / 36e5 : 0, back = gap > 30 ? 24 + gap % 24 : gap, hour = ((hourOf(a.time) - back * part) % 24 + 24) % 24;
    const want = flies.on ? looks.firefly.night : palette(skin, hour), deep = flies.on ? 1 : darkness(hour), pace = colors && !still.matches ? 1 - Math.exp(-dt / 200) : 1;
    colors = colors ? colors.map((color, k) => blend(color, want[k], pace)) : want; dark = mix(dark, deep, pace);
    const date = beijing(time), eve = Date.UTC(date.getUTCFullYear() + (date.getUTCMonth() > 5), 0, 1) - date.getTime(), party = Math.abs(eve) < 24e5 ? 1 - ease((Math.abs(eve) - 15e5) / 9e5) : 0;

    const hidden = clamp(scrollY, 0, full - pic), tuck = full > pic ? hidden / (full - pic) : 1, h = full - hidden, low = mix(Math.min(185, (full - text) * .58), pic * .48, tuck);
    c.save(); c.beginPath(); c.rect(0, hidden, w, h); c.clip(); c.translate(0, hidden);
    scene(c, { w, h, horizon: h - low, clear: Math.max(0, text - hidden), size: low * 3, at: FROM + (u - stops[0].y) * PER, hour, colors: colors.map(toRgb), dark, skin, signs: stops, big: 1.18, moon: moonAt(time), party, t: now / 1000 });
    c.restore();
    head.dataset.sky = colors[1][0] > .66 ? 'light' : 'dark';

    flies.draw(dt, now);
    const label = `${date.toISOString().slice(0, 10)}${Math.floor(hour * 60)}${version}${flies.on && flies.count}`;
    if (label !== shown && now - born > 120) {
      shown = label;
      const minute = Math.floor(hour * 60 + .01), digits = version.split('.').map(n => n.padStart(2)).join('');
      clock.innerHTML = flies.on ? `${say.light} <b>${flies.count} / ${flies.total}</b>` : `${say.date(date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate())}<b>${String(minute / 60 | 0).padStart(2, '0')}:${String(minute % 60).padStart(2, '0')}</b>`;
      slots.forEach((slot, k) => { slot.classList.toggle('none', digits[k] === ' '); if (digits[k] !== ' ') slot.style.setProperty('--n', digits[k]); });
    }
    // 还在动就接着画；停下以后只有萤火虫和烟花要继续，半分钟没人动也停
    const settling = !shown || Math.abs(to - u) > .2 || Math.abs(want[0][0] - colors[0][0]) > .002 || Math.abs(deep - dark) > .004;
    if (flies.busy && !still.matches || !still.matches && (settling || driving || (now - moved < 3e4 && (party > 0 || skin === 'firefly')))) wake();
  };
  const wake = () => { running ||= requestAnimationFrame(frame); };
  const stir = () => { moved = performance.now(); wake(); };

  // 自动开：匀速往下滚，自己滚一下或碰一下就停
  let spot = 0, off = 0;
  const cruise = dt => { const end = document.documentElement.scrollHeight - innerHeight; spot = Math.min(end, spot + driving * dt / 1000); scrollTo({ top: spot, behavior: 'instant' }); if (spot >= end) park(); };
  const park = word => {
    if (!driving) return;
    driving = 0; auto.setAttribute('aria-pressed', 'false'); auto.textContent = word ?? say.auto;
    if (word) setTimeout(() => { if (!driving) auto.textContent = say.auto; }, 2200);
  };
  auto.addEventListener('click', () => {
    if (driving) return park();
    const end = document.documentElement.scrollHeight - innerHeight; spot = scrollY > end - 40 ? 0 : scrollY;
    off = performance.now(); driving = Math.max(80, end / 55); auto.setAttribute('aria-pressed', 'true'); auto.textContent = say.stop; stir();
  });
  auto.hidden = still.matches;
  for (const name of ['wheel', 'touchstart', 'keydown']) addEventListener(name, e => { if (!auto.contains(e.target) && performance.now() - off > 400) park(say.taken); }, { passive: true });

  // 第几位收齐的。一台设备只数一次，只告诉服务器「又多一位」；数不到就不写。本地打开不数
  let nth = 0, asked, waiting = true;
  const rank = async () => {
    try { nth = +localStorage.getItem('fireflies'); } catch {}
    if (!nth && location.hostname === 'niomate.net') try {
      const reply = await fetch('https://niomate.net/api/fireflies', { method: 'POST' }); if (reply.ok) nth = (await reply.json()).total;
      localStorage.setItem('fireflies', nth);
    } catch {}
    waiting = false; tell();
  };
  // 还没答复时先占一行，来了按钮才不会往下跳
  const tell = () => { const line = document.querySelector('.paper .nth'); if (line) line.textContent = nth > 0 ? say.nth(nth) : waiting ? '\u00a0' : ''; };

  // 关灯和开灯
  let hush = 0;
  const flies = swarm(items, dash, still, done => { if (done) asked ??= rank(); clearTimeout(hush); tale.hidden = !done; tale.classList.toggle('done', done); tale.firstChild.textContent = done ? say.end(items.length) : ''; });
  const lights = off => {
    if (off === flies.on) return;
    flies.flip(off); root.classList.toggle('lights-off', off); lamp.setAttribute('aria-pressed', off); lamp.textContent = off ? say.on : say.off;
    clearTimeout(hush); tale.classList.remove('done'); tale.hidden = !off; tale.firstChild.textContent = off ? say.tale : ''; if (off) hush = setTimeout(() => { tale.hidden = true; }, 9000);
    stir();
  };
  lamp.addEventListener('click', () => lights(!flies.on));
  tale.querySelector('.plain').addEventListener('click', () => lights(false));
  tale.querySelector('.btn').addEventListener('click', () => {
    const own = handheld(screen), choice = own ? '' : `<p class="size" role="group" aria-label="${say.size}"><button type="button">${matchMedia('(hover: none)').matches ? say.tablet : say.computer}</button><button type="button">${say.phone}</button></p>`;
    const paper = Object.assign(document.createElement('dialog'), { className: 'paper', innerHTML: `<form method="dialog">${choice}<div></div><p class="nth"></p><p class="hold">${say.hold}</p><p><a class="btn" tabindex="0" autofocus>${say.save}</a><button class="btn plain">${say.shut}</button></p></form>` });
    const sizes = [...paper.querySelectorAll('.size button')], link = paper.querySelector('a'), box = paper.querySelector('div'), drawn = []; let now;
    // 存成原图要一会儿，先把画好的放上去，存好再换成可以长按保存的图片
    const draw = phone => { const view = wallpaper(phone, stops.at(-1).z + 150, stops[0].time), made = { view }; view.toBlob(blob => { made.view = Object.assign(new Image(), { alt: say.picture, src: made.url = URL.createObjectURL(blob) }); made.view.decode().then(() => { if (now === made) put(made); }); }); return made; };
    const put = made => { now = made; box.replaceChildren(made.view); if (made.url) link.href = made.url; else link.removeAttribute('href'); };
    const show = i => { const phone = own || i === 1; put(drawn[i] ??= draw(phone)); link.download = phone ? say.pocket : say.file; sizes.forEach((button, k) => button.setAttribute('aria-pressed', k === i)); };
    sizes.forEach((button, i) => button.addEventListener('click', () => show(i))); show(0);
    paper.addEventListener('close', () => { paper.remove(); for (const { url } of drawn) URL.revokeObjectURL(url); }); document.body.append(paper); tell(); paper.showModal();
  });
  addEventListener('keydown', e => { if (e.key === 'Escape' && !document.querySelector('.paper')) lights(false); });
  for (const name of ['pointermove', 'touchmove']) addEventListener(name, () => { if (flies.on) stir(); }, { passive: true });

  addEventListener('scroll', stir, { passive: true });
  // 量完马上画一帧，不等下一次刷新，画面才不会空一下
  const refit = () => {
    // 转动手机、换窗口大小以后直接停在新位置，不要开一段过去
    const before = [stops[0].y, stops.at(-1).y].join(); measure(); if (!opening && before !== [stops[0].y, stops.at(-1).y].join()) u = undefined;
    cancelAnimationFrame(running); moved = performance.now(); frame(moved);
  };
  new ResizeObserver(refit).observe(log);
  addEventListener('resize', refit);
  new MutationObserver(() => { if (root.dataset.skin !== 'firefly') lights(false); stir(); }).observe(root, { attributeFilter: ['data-skin'] });
  document.fonts.load('700 20px RHR', '0123456789.').then(stir);
  const born = still.matches ? -1e3 : performance.now();
  measure(); frame(performance.now());
};
return { start, palette, moonAt, paperSize, say };
})();
