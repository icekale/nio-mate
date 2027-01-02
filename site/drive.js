// 更新页的公路，中英文更新页共用。往下滚就沿着路往回开：每个版本一块路牌，天色是它发布时的天色。
// 版本、时刻和条数都从页面的列表里读，发新版时只改列表，不用改这里
// 每个品牌藏了一个彩蛋：看一条更新收一样东西，收齐了有结尾和壁纸。各在一个 egg-*.js 里，按下才加载，地址写在页面引用这个文件的那一行
root.classList.add('drive');
const drive = (() => {
const files = globalThis.document?.currentScript?.dataset, eggs = {};
const say = english ? {
  auto: 'Drive', stop: 'Stop', taken: 'You took over',
  go: { nio: 'Swap', onvo: 'Load up', firefly: 'Lights off' }, back: { nio: 'Cancel', onvo: 'Unload', firefly: 'Lights on' },
  keep: 'Get the wallpaper', save: 'Download in 4K', shut: 'Close', hold: 'You can also touch and hold the picture to save it.', size: 'Wallpaper size', phone: 'Phone', computer: 'Computer', tablet: 'Tablet',
  date: (y, m, d) => `${d} ${['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'][m]}<span class="year"> ${y}</span> `,
} : {
  auto: '帮我开', stop: '停下', taken: '你已接管',
  go: { nio: '换电', onvo: '装车', firefly: '关灯' }, back: { nio: '不换了', onvo: '不装了', firefly: '开灯' },
  keep: '领一张壁纸', save: '下载 4K 原图', shut: '关闭', hold: '也可以长按图片保存。', size: '壁纸尺寸', phone: '手机', computer: '电脑', tablet: '平板',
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
const scene = (c, { w, h, horizon, clear = 0, size: F, at, hour, colors, dark, skin, signs = [], big = 1, fine = 1, moon, party = 0, t = 0, bare }) => {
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
  if (!bare) car({ ...look, at, d: BACK, s: F / BACK });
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

// 彩蛋共用：盖在正文上面的画布、刚看到的几条、有没有滚到底。top 是读数那一栏现在的下沿，pin 是它停住以后的；横着拿的手机它不停住，就是 0。画布不接鼠标和手指，底下的 dock 挡住被盖住的链接，页面照样能滚
const stage = (items, dash) => {
  const view = Object.assign(document.createElement('canvas'), { className: 'cover' }), dock = Object.assign(document.createElement('div'), { className: 'dock' }); view.setAttribute('aria-hidden', 'true');
  const on = {
    c: view.getContext('2d'), dock, w: 0, h: 0, top: 0, pin: 0,
    fit() {
      on.top = Math.max(0, dash.getBoundingClientRect().bottom); if (on.w === innerWidth && on.h === innerHeight) return;
      const ratio = Math.min(devicePixelRatio, 2); on.w = innerWidth; on.h = innerHeight; const { position, top } = getComputedStyle(dash); on.pin = position === 'sticky' ? parseFloat(top) + dash.offsetHeight : 0; view.width = on.w * ratio; view.height = on.h * ratio; on.c.setTransform(ratio, 0, 0, ratio, 0, 0);
    },
    open() { on.fit(); document.body.append(view, dock); }, close() { view.remove(); dock.remove(); },
    fresh(share) { return items.filter(mark => !mark.item.classList.contains('got') && mark.y - scrollY < on.top + (on.h - on.top) * share).map(mark => { mark.item.classList.add('got'); return mark; }); },
    forget() { for (const { item } of items) item.classList.remove('got'); },
    get low() { return scrollY > document.documentElement.scrollHeight - on.h - 160; },
  };
  return on;
};

// —— 接到页面上 ——
// 月亮走到哪一步：从一次已知的新月（2027 年 1 月 7 日 20:24 UTC）数起，一个来回 29.53 天
const moonAt = time => (((time - Date.UTC(2027, 0, 7, 20, 24)) / 864e5 / 29.530588853) % 1 + 1) % 1;
const beijing = time => new Date(time + 288e5), hourOf = time => (time + 288e5) / 36e5 % 24;

// 壁纸的比例正好是这台设备的屏幕，大小至少 4K。在电脑和平板上还可以领手机的，用常见的手机比例
const handheld = ({ width, height }) => Math.min(width, height) < 600;
// 长边至少 3840、短边至少 2160，屏幕更大就照屏幕。再大手机浏览器画不出来
const paperSize = (phone, screen, ratio) => {
  const own = phone === handheld(screen), sides = own ? [screen.width, screen.height] : [440, 956];
  // 手机横着拿，领到的也是竖的
  const [w, h] = phone ? sides.sort((a, b) => a - b) : sides;
  return { w, h, ratio: Math.min(Math.max(own ? ratio : 0, 3840 / Math.max(w, h), 2160 / Math.min(w, h)), Math.sqrt(15e6 / w / h)) };
};
const wallpaper = (phone, at, draw) => {
  const { w, h, ratio } = paperSize(phone, screen, devicePixelRatio), view = Object.assign(document.createElement('canvas'), { width: Math.round(w * ratio), height: Math.round(h * ratio) }), c = view.getContext('2d'), tall = h > w;
  // 手机的路固定用挑好的一段：从左下角进来连着两个缓弯。锁屏的时间在最上面，主角排在它下面
  const look = phone ? { horizon: h * .63, size: Math.min(w * 1.4, h * .645), fine: 5, at: 2585 } : { horizon: h * (tall ? .64 : .62), size: tall ? w * 1.2 : h * .95, fine: 3, at };
  c.scale(ratio, ratio); draw(c, { w, h, tall, phone, look: { w, h, clear: h * .2, t: 3.4, moon: 0, ...look } });
  return view;
};

const start = () => {
  const head = document.querySelector('.top'), log = document.querySelector('.log'), still = matchMedia('(prefers-reduced-motion: reduce)');
  const view = Object.assign(document.createElement('canvas'), { className: 'view' }), c = view.getContext('2d');
  view.setAttribute('aria-hidden', 'true'); head.prepend(view);
  const dash = Object.assign(document.createElement('div'), { className: 'dash', innerHTML: `<div class="wrap"><p class="roll" aria-hidden="true">v${['', '.', '', '.', ''].map(dot => dot || `<b><i>${[...'0123456789'].join('<br>')}</i></b>`.repeat(2)).join('')}</p><p class="clock" aria-hidden="true"></p><button type="button" class="auto" aria-pressed="false">${say.auto}</button><button type="button" class="egg" aria-pressed="false"></button></div>` });
  const tale = Object.assign(document.createElement('div'), { className: 'tale', hidden: true, innerHTML: `<p role="status"></p><p class="end"><button type="button" class="btn">${say.keep}</button><button type="button" class="btn plain"></button></p>` });
  head.after(dash, tale);
  const clock = dash.querySelector('.clock'), slots = [...dash.querySelectorAll('.roll b')], auto = dash.querySelector('.auto'), knob = dash.querySelector('.egg');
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
    const own = egg?.on && egg.sky?.(), clockHour = own?.hour ?? hour, want = own?.colors ?? palette(skin, clockHour), deep = own?.dark ?? darkness(clockHour), pace = colors && !still.matches ? 1 - Math.exp(-dt / 200) : 1;
    colors = colors ? colors.map((color, k) => blend(color, want[k], pace)) : want; dark = mix(dark, deep, pace);
    const date = beijing(time), eve = Date.UTC(date.getUTCFullYear() + (date.getUTCMonth() > 5), 0, 1) - date.getTime(), party = Math.abs(eve) < 24e5 ? 1 - ease((Math.abs(eve) - 15e5) / 9e5) : 0;

    const hidden = clamp(scrollY, 0, full - pic), tuck = full > pic ? hidden / (full - pic) : 1, h = full - hidden, low = mix(Math.min(185, (full - text) * .58), pic * .48, tuck);
    c.save(); c.beginPath(); c.rect(0, hidden, w, h); c.clip(); c.translate(0, hidden);
    scene(c, { w, h, horizon: h - low, clear: Math.max(0, text - hidden), size: low * 3, at: FROM + (u - stops[0].y) * PER + (own?.drive ?? 0), hour: clockHour, colors: colors.map(toRgb), dark, skin, signs: stops, big: 1.18, moon: moonAt(time), party, t: now / 1000 });
    c.restore();
    head.dataset.sky = colors[1][0] > .66 ? 'light' : 'dark';

    if (egg?.busy) egg.draw(dt, now);
    // 淡完就收走，不挡住底下的链接
    if (egg && !egg.busy) egg.drop();
    const gauge = egg?.on && egg.gauge, label = `${date.toISOString().slice(0, 10)}${Math.floor(hour * 60)}${version}${gauge}`;
    if (label !== shown && now - born > 120) {
      shown = label;
      const minute = Math.floor(hour * 60 + .01), digits = version.split('.').map(n => n.padStart(2)).join('');
      clock.innerHTML = gauge || `${say.date(date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate())}<b>${String(minute / 60 | 0).padStart(2, '0')}:${String(minute % 60).padStart(2, '0')}</b>`;
      slots.forEach((slot, k) => { slot.classList.toggle('none', digits[k] === ' '); if (digits[k] !== ' ') slot.style.setProperty('--n', digits[k]); });
    }
    // 还在动就接着画；停下以后只有萤火虫和烟花要继续，半分钟没人动也停
    const settling = !shown || Math.abs(to - u) > .2 || Math.abs(want[0][0] - colors[0][0]) > .002 || Math.abs(deep - dark) > .004;
    if (egg?.busy && !egg.rest && !still.matches || !still.matches && (settling || driving || (now - moved < 3e4 && (party > 0 || skin === 'firefly')))) wake();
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

  // 第几位收齐的，每个彩蛋分开数。一台设备只数一次，只告诉服务器「又多一位」；数不到就不写。本地打开不数
  const rank = async egg => {
    const { name } = egg; let nth = 0;
    try { nth = +localStorage.getItem(name); } catch {}
    if (!nth && location.hostname === 'niomate.net') try {
      const reply = await fetch(`https://niomate.net/api/fireflies${name === 'fireflies' ? '' : `?of=${name}`}`, { method: 'POST' }); if (reply.ok) nth = (await reply.json()).total;
      localStorage.setItem(name, nth);
    } catch {}
    egg.nth = nth; tell();
  };
  // 还没答复时先占一行，来了按钮才不会往下跳
  const tell = () => { const line = document.querySelector('.paper .nth'); if (line) line.textContent = egg.nth > 0 ? egg.words.nth(egg.nth) : egg.nth === undefined ? '\u00a0' : ''; };

  // 彩蛋：按下开始，再按、按 Esc 或换配色就停
  const made = {}; let egg, hush = 0;
  const label = () => { const { skin } = root.dataset; knob.textContent = egg?.on ? say.back[skin] : say.go[skin]; knob.setAttribute('aria-pressed', !!egg?.on); };
  const ended = done => { if (done && !egg.asked) { egg.asked = true; rank(egg); } clearTimeout(hush); tale.hidden = !done; tale.classList.toggle('done', done); tale.firstChild.textContent = done ? egg.words.end(items.length) : ''; tale.querySelector('.plain').textContent = egg.words.out; };
  const quit = () => { if (!egg?.on) return; egg.flip(false); clearTimeout(hush); tale.classList.remove('done'); tale.hidden = true; label(); stir(); };
  const play = async () => {
    const { skin } = root.dataset;
    if (!eggs[skin]) try { await new Promise((done, fail) => document.head.append(Object.assign(document.createElement('script'), { src: files[skin], onload: done, onerror: fail }))); } catch { return; }
    // 等的时候又按了一次，或者换了配色
    if (egg?.on || root.dataset.skin !== skin) return;
    egg?.drop(); egg = made[skin] ??= eggs[skin]({ items, dash, still, ended });
    egg.flip(true); label(); const { tale: opening } = egg.words; if (opening) { tale.hidden = false; tale.firstChild.textContent = opening; hush = setTimeout(() => { tale.hidden = true; }, 9000); }
    stir();
  };
  knob.addEventListener('click', () => egg?.on ? quit() : play());
  tale.querySelector('.plain').addEventListener('click', quit);
  tale.querySelector('.btn').addEventListener('click', () => {
    const own = handheld(screen), { words } = egg, choice = own ? '' : `<p class="size" role="group" aria-label="${say.size}"><button type="button">${matchMedia('(hover: none)').matches ? say.tablet : say.computer}</button><button type="button">${say.phone}</button></p>`;
    const paper = Object.assign(document.createElement('dialog'), { className: 'paper', innerHTML: `<form method="dialog">${choice}<div></div><p class="nth"></p><p class="hold">${say.hold}</p><p><a class="btn" tabindex="0" autofocus>${say.save}</a><button class="btn plain">${say.shut}</button></p></form>` });
    const sizes = [...paper.querySelectorAll('.size button')], link = paper.querySelector('a'), box = paper.querySelector('div'), drawn = []; let now;
    // 存成原图要一会儿，先把画好的放上去，存好再换成可以长按保存的图片
    const draw = phone => { const view = wallpaper(phone, stops.at(-1).z + 150, (c, more) => egg.paint(c, { ...more, time: stops[0].time })), made = { view }; view.toBlob(blob => { made.view = Object.assign(new Image(), { alt: words.picture, src: made.url = URL.createObjectURL(blob) }); made.view.decode().then(() => { if (now === made) put(made); }); }); return made; };
    const put = made => { now = made; box.replaceChildren(made.view); if (made.url) link.href = made.url; else link.removeAttribute('href'); };
    const show = i => { const phone = own || i === 1; put(drawn[i] ??= draw(phone)); link.download = phone ? words.pocket : words.file; sizes.forEach((button, k) => button.setAttribute('aria-pressed', k === i)); };
    sizes.forEach((button, i) => button.addEventListener('click', () => show(i))); show(0);
    paper.addEventListener('close', () => { paper.remove(); for (const { url } of drawn) URL.revokeObjectURL(url); }); document.body.append(paper); tell(); paper.showModal();
  });
  addEventListener('keydown', e => { if (e.key === 'Escape' && !document.querySelector('.paper')) quit(); });
  for (const name of ['pointermove', 'pointerdown', 'touchmove']) addEventListener(name, () => { if (egg?.on) stir(); }, { passive: true });

  addEventListener('scroll', stir, { passive: true });
  // 量完马上画一帧，不等下一次刷新，画面才不会空一下
  const refit = () => {
    // 转动手机、换窗口大小以后直接停在新位置，不要开一段过去
    const before = [stops[0].y, stops.at(-1).y].join(); measure(); if (!opening && before !== [stops[0].y, stops.at(-1).y].join()) u = undefined;
    cancelAnimationFrame(running); moved = performance.now(); frame(moved);
  };
  new ResizeObserver(refit).observe(log);
  addEventListener('resize', refit);
  label();
  new MutationObserver(() => { quit(); label(); stir(); }).observe(root, { attributeFilter: ['data-skin'] });
  document.fonts.load('700 20px RHR', '0123456789.').then(stir);
  const born = still.matches ? -1e3 : performance.now();
  measure(); frame(performance.now());
};
return { start, palette, moonAt, paperSize, say, eggs, TAU, clamp, mix, ease, hash, css, hex, blend, toLab, toRgb, looks, darkness, glow, disc, scene, stage, LIME };
})();
