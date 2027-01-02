// 乐道的彩蛋「装车」，按下才加载，共用的东西在 drive.js。看一条更新掉一件行李进前备箱，会滚会堆，能用鼠标抓起来扔；
// 看完以后车开到中间关盖子，第一下关不上，弹出一只皮球，再压一下才合上，然后出发
drive.eggs.onvo = (({ TAU, clamp, mix, ease, hash, css, hex, blend, looks, toRgb, glow, scene, stage }) => {
const words = english ? {
  load: 'Loaded', end: total => `All ${total} packed, with room to spare.`, out: 'Back', nth: n => `You’re number ${n.toLocaleString('en')} to fit it all in.`,
  file: 'family-trip.png', pocket: 'family-trip-phone.png', picture: 'A family car on a morning road, with luggage piled high on its roof',
} : {
  load: '装了', end: total => `${total} 件都装下了。真能装。`, out: '回到页面', nth: n => `你是第 ${n.toLocaleString('en')} 位全装下的人。`,
  file: '一家人出发.png', pocket: '一家人出发 手机.png', picture: '早晨的公路上，一家人的车顶堆满了行李',
};
const P = { orange: '#ff5a1f', red: '#c0300d', dark: '#5d1808', yellow: '#ffc145', cream: '#fff3e4', teal: '#2f8f8b', green: '#6fa04b', blue: '#3d6fb0', pink: '#f59ab0', brown: '#b87333', tan: '#f0d2a8' };
const fill = (c, color, path) => { c.fillStyle = color; c.beginPath(); path(c); c.fill(); }, line = (c, color, width, path) => { c.strokeStyle = color; c.lineWidth = width; c.lineCap = c.lineJoin = 'round'; c.beginPath(); path(c); c.stroke(); };
const dot = (x, y, r) => c => { c.moveTo(x + r, y); c.arc(x, y, r, 0, TAU); }, star = (r, k) => [Math.sin(k * TAU / 5) * r, -Math.cos(k * TAU / 5) * r];
// 十二种行李，都画在半径是 1 的圆里
const BALL = 1, things = [
  c => { line(c, P.dark, .13, c => c.roundRect(-.3, -1, .6, .5, .12)); fill(c, P.orange, c => c.roundRect(-.72, -.7, 1.44, 1.5, .2)); line(c, P.red, .1, c => { for (const x of [-.34, 0, .34]) { c.moveTo(x, -.45); c.lineTo(x, .55); } }); },
  c => { fill(c, P.cream, dot(0, 0, .9)); fill(c, P.dark, c => { for (let k = 0; k < 5; k++) c.lineTo(...star(.34, k)); }); line(c, P.dark, .09, c => { for (let k = 0; k < 5; k++) { c.moveTo(...star(.34, k)); c.lineTo(...star(.86, k)); } }); line(c, P.dark, .08, dot(0, 0, .88)); },
  c => { for (const [color, r] of [[P.green, 1], [P.cream, .86], [P.red, .76]]) fill(c, color, c => c.arc(0, -.4, r, 0, Math.PI)); fill(c, P.dark, c => { for (const [x, y] of [[-.38, -.12], [0, .12], [.38, -.12], [-.16, -.22], [.18, -.2]]) { c.moveTo(x, y); c.ellipse(x, y, .05, .09, 0, 0, TAU); } }); },
  c => { fill(c, P.teal, c => { c.moveTo(0, -.85); c.lineTo(1, .75); c.lineTo(-1, .75); }); fill(c, P.dark, c => { c.moveTo(0, -.3); c.lineTo(.36, .75); c.lineTo(-.36, .75); }); },
  c => { fill(c, P.yellow, c => { c.moveTo(0, -.95); c.lineTo(.7, -.1); c.lineTo(0, .85); c.lineTo(-.7, -.1); }); fill(c, P.orange, c => { c.moveTo(0, -.95); c.lineTo(.7, -.1); c.lineTo(0, -.1); c.moveTo(0, .85); c.lineTo(-.7, -.1); c.lineTo(0, -.1); }); },
  c => { fill(c, P.blue, c => c.roundRect(-.85, -.3, 1.7, 1.05, .14)); fill(c, P.cream, c => c.roundRect(-.94, -.58, 1.88, .38, .12)); line(c, P.cream, .1, c => { c.moveTo(-.4, .22); c.lineTo(.4, .22); }); },
  c => { fill(c, P.brown, c => { for (const x of [-.56, .56]) dot(x, -.56, .3)(c); dot(0, 0, .84)(c); }); fill(c, P.tan, c => c.ellipse(0, .28, .38, .3, 0, 0, TAU)); fill(c, P.dark, c => { dot(-.3, -.12, .1)(c); dot(.3, -.12, .1)(c); c.moveTo(.13, .17); c.ellipse(0, .17, .13, .09, 0, 0, TAU); }); },
  c => { line(c, P.pink, .48, dot(0, 0, .66)); c.lineCap = 'butt'; c.strokeStyle = P.cream; for (const k of [.3, 1.87, 3.44, 5.01]) { c.beginPath(); c.arc(0, 0, .66, k, k + .42); c.stroke(); } },
  c => { fill(c, P.green, c => c.roundRect(-.4, -.55, .8, 1.45, .18)); fill(c, P.cream, c => c.roundRect(-.3, -.98, .6, .42, .1)); fill(c, P.yellow, c => c.rect(-.4, 0, .8, .24)); },
  c => { fill(c, P.dark, c => { c.roundRect(-.92, -.5, 1.84, 1.25, .18); c.roundRect(-.35, -.76, .7, .4, .1); }); fill(c, P.cream, dot(0, .12, .44)); fill(c, P.blue, dot(0, .12, .28)); fill(c, P.yellow, c => c.rect(.52, -.34, .22, .14)); },
  c => { fill(c, P.yellow, c => { dot(-.06, .28, .62)(c); dot(.22, -.42, .42)(c); }); fill(c, P.orange, c => { c.moveTo(.58, -.54); c.lineTo(1, -.38); c.lineTo(.58, -.24); }); fill(c, P.dark, dot(.32, -.52, .08)); line(c, P.orange, .09, c => c.arc(-.18, .22, .26, .2, 2.6)); },
  c => { fill(c, P.red, c => c.rect(-.78, -.5, 1.56, 1.32)); fill(c, P.yellow, c => { c.rect(-.14, -.5, .28, 1.32); c.rect(-.78, .02, 1.56, .26); }); line(c, P.yellow, .15, c => { c.ellipse(-.25, -.69, .25, .16, .4, 0, TAU); c.moveTo(.49, -.69); c.ellipse(.25, -.69, .25, .16, -.4, 0, TAU); }); },
];
const kindOf = n => n * 7 % things.length;
const sprites = [];
const thing = (c, kind, x, y, r, turn, sharp) => {
  c.save(); c.translate(x, y); c.rotate(turn);
  if (sharp) { c.scale(r, r); things[kind](c); } else {
    const pic = sprites[kind] ??= (() => { const made = Object.assign(document.createElement('canvas'), { width: 160, height: 160 }), g = made.getContext('2d'); g.translate(80, 80); g.scale(70, 70); things[kind](g); return made; })();
    c.drawImage(pic, -r * 80 / 70, -r * 80 / 70, r * 160 / 70, r * 160 / 70);
  }
  c.restore();
};

// 车的正面，照大车的比例简画，不是哪一款，也没有标志。单位：车宽 378，y = 0 是前备箱的前沿，往上是负的
const RIM = -112, SKIN = '#ff4a12', LIGHT = '#ff7d4a', DEEP = '#4d1206';
const cabin = (c, a) => {
  if (a <= 0) return;
  c.save(); c.globalAlpha = a;
  for (const side of [-1, 1]) fill(c, '#a82a08', c => c.roundRect(side * 176 - 17, RIM - 34, 34, 21, 9));
  fill(c, '#d93a0a', c => { c.moveTo(-164, RIM + 6); c.bezierCurveTo(-148, RIM - 50, -132, RIM - 100, -98, RIM - 106); c.quadraticCurveTo(0, RIM - 118, 98, RIM - 106); c.bezierCurveTo(132, RIM - 100, 148, RIM - 50, 164, RIM + 6); });
  const glass = c => { c.moveTo(-145, RIM + 4); c.bezierCurveTo(-132, RIM - 44, -118, RIM - 86, -90, RIM - 92); c.quadraticCurveTo(0, RIM - 102, 90, RIM - 92); c.bezierCurveTo(118, RIM - 86, 132, RIM - 44, 145, RIM + 4); };
  fill(c, '#3c0e05', glass); c.beginPath(); glass(c); c.clip();
  // 两个孩子坐后排，从中间露出来；前排两个大人
  for (const [x, y, r, hair, face] of [[-22, -52, 15, '#2b0a04', '#e8a77c'], [24, -50, 14, '#7a3a12', '#f0b88f']]) { fill(c, '#8a2c10', c => c.ellipse(x, RIM + y + r * 2.5, r * 1.5, r * 1.4, 0, 0, TAU)); fill(c, face, dot(x, RIM + y, r)); fill(c, hair, c => c.arc(x, RIM + y - 1.5, r + 1.5, Math.PI, TAU)); for (const e of [-.38, .38]) fill(c, '#3c0e05', dot(x + e * r, RIM + y + r * .25, 1.6)); line(c, '#3c0e05', 1.5, c => c.arc(x, RIM + y + r * .35, r * .36, .4, Math.PI - .4)); }
  for (const [x, y, r, hair, face, coat] of [[-78, -48, 22, '#2b0a04', '#f0b88f', '#2f8f8b'], [78, -46, 21, '#5a2410', '#f5c49e', '#ffc145']]) { fill(c, coat, c => c.ellipse(x, RIM + y + r * 2.5, r * 1.7, r * 1.5, 0, 0, TAU)); fill(c, face, dot(x, RIM + y, r)); fill(c, hair, c => c.arc(x, RIM + y - 2, r + 2, Math.PI, TAU)); for (const e of [-.38, .38]) fill(c, '#3c0e05', dot(x + e * r, RIM + y + r * .2, 2)); line(c, '#3c0e05', 1.8, c => c.arc(x, RIM + y + r * .35, r * .36, .4, Math.PI - .4)); }
  fill(c, 'rgb(255 255 255 / 10%)', c => { c.moveTo(-60, RIM - 110); c.lineTo(-10, RIM - 110); c.lineTo(-70, RIM + 10); c.lineTo(-120, RIM + 10); });
  c.restore();
};
const well = c => { fill(c, '#e0410c', c => c.roundRect(-181, RIM - 10, 362, -RIM + 40, [26, 26, 0, 0])); fill(c, DEEP, c => c.roundRect(-169, RIM, 338, -RIM + 40, [16, 16, 0, 0])); };
// 盖子：open 是 1 时立起来，看到的是里面；快放平时看到的是外面，挡住行李
const lid = (c, open, front) => {
  const y = mix(-2, RIM - 104, open), half = mix(187, 146, open), outside = y > RIM - 8; if (outside !== front) return;
  const shape = c => { c.moveTo(-178, RIM - 8); c.quadraticCurveTo(0, RIM - 8 - (outside ? 9 * (1 - open) : 0), 178, RIM - 8); c.lineTo(half, y + 10 * open); c.quadraticCurveTo(0, y - 22 * open + 4 * (1 - open), -half, y + 10 * open); c.closePath(); };
  if (!outside) { fill(c, '#8f2208', shape); line(c, SKIN, 8, shape); return; }
  const shade = c.createLinearGradient(0, RIM - 12, 0, 0); shade.addColorStop(0, '#ff9468'); shade.addColorStop(.5, LIGHT); shade.addColorStop(1, SKIN); fill(c, shade, shape);
  for (const side of [-1, 1]) line(c, 'rgb(160 40 8 / 45%)', 2, c => { c.moveTo(side * 128, RIM - 6); c.quadraticCurveTo(side * 140, mix(RIM, y, .6), side * 150, y); });
};
const nose = (c, lamps) => {
  for (const side of [-1, 1]) fill(c, '#2a0a04', c => c.roundRect(side * 146 - 25, 50, 50, 48, 9));
  fill(c, SKIN, c => c.roundRect(-189, -8, 378, 86, [14, 14, 32, 32])); fill(c, LIGHT, c => c.roundRect(-189, -8, 378, 8, [14, 14, 0, 0]));
  fill(c, '#5d1808', c => c.roundRect(-189, 46, 378, 9, 2)); fill(c, '#7a1e08', c => c.roundRect(-104, 61, 208, 17, [4, 4, 0, 0]));
  for (const side of [-1, 1]) {
    fill(c, '#5d1808', c => { c.moveTo(side * 92, 27); c.lineTo(side * 180, 21); c.lineTo(side * 176, 35); c.lineTo(side * 100, 38); });
    fill(c, '#5d1808', c => { c.moveTo(side * 82, 20); c.lineTo(side * 182, 6); c.lineTo(side * 184, 15); c.lineTo(side * 88, 24); });
    fill(c, css(blend([255, 214, 190], [255, 255, 255], lamps)), c => { c.moveTo(side * 90, 19.5); c.lineTo(side * 180, 7.5); c.lineTo(side * 181, 12.5); c.lineTo(side * 93, 22); });
    if (lamps > 0) { glow(c, [255, 240, 220], side * 140, 15, 110, lamps * .75); glow(c, [255, 255, 255], side * 140, 15, 46, lamps * .9); }
  }
};

// 行李都当成圆的来算：往下落，互相推开，不出箱子。坐标跟着车走
const WALL = 166, G = 1500, H = 1 / 120;
const solve = (bodies, { floor, ceil, far }) => {
  for (const b of bodies) if (!b.held) {
    const vx = (b.x - b.px) * (b.air ? 1 : .992), vy = (b.y - b.py) * (b.air ? 1 : .992); b.px = b.x; b.py = b.y; b.x += vx; b.y += vy + G * H * H; b.a += b.air ? b.spin * H : 0; b.touch = false;
    if (b.air && (b.air -= H) <= 0) b.air = 0;
  } else { b.px = b.x; b.py = b.y; b.x = b.held.x; b.y = b.held.y; }
  for (let pass = 0; pass < 5; pass++) {
    for (let i = 0; i < bodies.length; i++) { const a = bodies[i]; if (a.air) continue; for (let j = i + 1; j < bodies.length; j++) {
      const b = bodies[j]; if (b.air) continue;
      const dx = b.x - a.x, dy = b.y - a.y, near = (a.r + b.r) * .92; if (dx > near || dx < -near || dy > near || dy < -near) continue;
      const d = Math.hypot(dx, dy) || .01, push = (near - d) / d * .5; if (push <= 0) continue;
      const ka = a.held ? 0 : b.held ? 1 : .5, kb = 1 - ka; a.x -= dx * push * ka * 1.7; a.y -= dy * push * ka * 1.7; b.x += dx * push * kb * 1.7; b.y += dy * push * kb * 1.7; a.touch = b.touch = true;
    } }
    for (const b of bodies) if (!b.air && !b.held) {
      // 用鼠标扔出去的可以飞到屏幕边上，落到箱口高度时自己蹦回来
      const side = (b.free ? Math.max(WALL, far) : WALL) - b.r; if (Math.abs(b.x) > side) { b.x = Math.sign(b.x) * side; b.touch = !b.free; }
      if (b.free && b.y > RIM - 24 && b.y > b.py) { b.free = Math.abs(b.x) > WALL - b.r; if (b.free) { b.y = RIM - 24; b.py = b.y + 6.5; b.px = b.x + b.x * 1.02 * H; } }
      if (b.y > floor - b.r) { b.y = floor - b.r; b.touch = true; } if (b.y < ceil + b.r) b.y = ceil + b.r;
    }
  }
  let most = 0;
  for (const b of bodies) {
    if (b.touch && !b.held) { const vx = b.x - b.px, vy = b.y - b.py; b.a += vx / b.r * .6; const slow = Math.abs(vx) + Math.abs(vy) < .12 ? .5 : .9; b.px = b.x - clamp(vx, -1.6, 1.6) * slow; b.py = b.y - clamp(vy, -1.4, 9) * slow; }
    most = Math.max(most, b.air || b.held ? 9 : Math.abs(b.x - b.px) + Math.abs(b.y - b.py));
  }
  return most;
};
const sizeFor = n => Math.min(25, Math.sqrt(332 * -RIM * 1.34 * .82 / Math.PI / 1.1 / Math.max(n, 1)));
const sizeOf = n => .86 + .34 * hash(n + .3);

const dawn = looks.onvo.dawn;
return ({ items, dash, still, ended: onEnd }) => {
  const on = stage(items, dash), { c } = on, total = items.length;
  // lift 是看完以后过了几秒。shut 之后盖子合上了
  let going = false, show = 0, bodies = [], lift = 0, told = false, size = 25, left = 0, busyUntil = 0, grab, scrolled = 0;
  const SHUT = 3.05;
  const spot = rise => {
    const { w, h, pin } = on, k = Math.min((w - 24) / 378, 1.3, Math.max(.5, (h * .93 - 116 - pin) / 322)), dock = Math.min(k, h * .17 / 144), low = h - 32 * dock, high = Math.min(pin + (h - pin) * .6, h * .93 - 116 - 98 * k);
    return { k: mix(dock, k, rise), x: w / 2, y: mix(low + (1 - ease(show)) * 150 * dock, high, rise) };
  };
  // 盖子开多大：先立起来，落下去被顶住弹开，再压一下合上
  const lidAt = t => t < 1.2 ? ease(t / 1) : t < 1.55 ? mix(1, .1, ((t - 1.2) / .35) ** 2) : t < 1.95 ? mix(.1, .62, 1 - (1 - (t - 1.55) / .4) ** 2) : t < 2.7 ? .62 + .03 * Math.sin((t - 1.95) * 14) * Math.exp(-(t - 1.95) * 4) : t < SHUT ? mix(.62, 0, ((t - 2.7) / (SHUT - 2.7)) ** 2) : 0;
  const local = e => { const { k, x, y } = spot(0); return { x: (e.clientX - x) / k, y: (e.clientY - y) / k }; };
  const under = at => bodies.findLast(b => !b.air && Math.hypot(b.x - at.x, b.y - at.y) < b.r * 1.15);
  const { dock } = on;
  // 鼠标抓起来扔，手指点一下就蹦起来（手指要留着滚页面）
  dock.addEventListener('pointerdown', e => { if (lift) return; const at = local(e), b = under(at); if (e.pointerType === 'mouse' && b) { grab = { b, trail: [[performance.now(), at]] }; b.held = at; dock.setPointerCapture(e.pointerId); dock.classList.add('grab'); } });
  dock.addEventListener('pointermove', e => { if (grab) { const at = local(e); grab.b.held = at; grab.trail.push([performance.now(), at]); if (grab.trail.length > 6) grab.trail.shift(); } else if (e.pointerType === 'mouse') dock.style.cursor = !lift && under(local(e)) ? 'grab' : ''; });
  const drop = () => { if (!grab) return; const { b, trail } = grab, [t0, from] = trail[0], [t1, to] = trail.at(-1), time = Math.max(.016, (t1 - t0) / 1000), still = performance.now() - t1 > 90; b.held = undefined; b.free = true; b.px = b.x - (still ? 0 : clamp((to.x - from.x) / time, -1400, 1400) * H); b.py = b.y - (still ? 0 : clamp((to.y - from.y) / time, -1500, 1200) * H); grab = undefined; dock.classList.remove('grab'); };
  dock.addEventListener('pointerup', drop); dock.addEventListener('pointercancel', drop);
  dock.addEventListener('click', e => { if (lift) return; const at = local(e); for (const b of bodies) { const d = Math.hypot(b.x - at.x, b.y - at.y); if (!b.air && d < 62) { b.py += 5.2 * (1 - d / 80); b.px += (at.x - b.x) * .03; } } });
  return {
    name: 'packs', words, get on() { return going; }, get busy() { return going || show > .01; }, get rest() { return going && performance.now() > busyUntil; },
    get gauge() { return `${words.load} <b>${bodies.filter(b => !b.air).length} / ${total}</b>`; },
    // 关上以后，上面那幅画里的车也开出去
    sky: () => lift > 0 ? { hour: 7.3, drive: 900 * ease((lift - SHUT - .5) / 24) } : null,
    flip(to) { going = to; told = false; drop(); root.classList.toggle('packing', to); root.classList.remove('packed'); if (to) { bodies = []; lift = left = 0; scrolled = scrollY; on.open(); } else on.forget(); },
    drop() { show = 0; on.close(); },
    draw(dt, now) {
      on.fit(); const { w, h, top } = on, step = dt / 1000, calm = still.matches;
      show = calm ? +going : clamp(show + step * (going ? 2 : -2.4));
      const was = spot(0);
      if (going && show > .6) on.fresh(.74).forEach((mark, i, all) => {
        const n = bodies.length + i, x = (mark.x - was.x) / was.k, y = (Math.max(top - 10, mark.y - scrollY) - was.y) / was.k, aim = (hash(n + .7) - .5) * 250, wait = calm ? 0 : i * Math.min(.13, 1.4 / all.length), time = .68 + clamp((RIM - y) / 1500, 0, .45);
        mark.body = { n, kind: kindOf(n), x, y, px: x, py: y, r: 15, a: 0, wait, aim, time, spin: (hash(n + .1) - .5) * 9 };
      });
      for (const mark of items) if (mark.body) {
        const b = mark.body; if ((b.wait -= step) > 0) continue;
        if (calm) { b.x = b.px = b.aim; b.y = b.py = RIM - 40 - 30 * (b.n % 20); } else { b.px = b.x - (b.aim - b.x) / b.time * H; b.py = b.y - ((RIM - 30 - b.y) / b.time - G * b.time / 2) * H; b.air = b.time; }
        bodies.push(b); mark.body = undefined;
      }
      size = mix(size, sizeFor(bodies.length), calm ? 1 : 1 - Math.exp(-step * 5));
      const waiting = items.some(mark => mark.body), full = going && bodies.length === total && !waiting && on.low && (lift > 0 || bodies.every(b => !b.air));
      if (full && grab) drop();
      lift = full ? calm ? 99 : lift + step : Math.max(0, Math.min(lift, 1) - step * 2.2);
      if (full && lift > SHUT + .5 && !told) { told = true; onEnd(true); } else if (!full && told) { told = false; if (going) onEnd(false); }
      root.classList.toggle('packed', full && lift > .3);
      const rise = ease(lift / 1), open = lift ? lidAt(lift) : 0, press = clamp((lift - 1.2) / .35), { k, x, y } = spot(rise);
      on.dock.style.height = lift ? `${h - top}px` : `${h - was.y - (RIM - 30) * was.k}px`;
      // 滚页面时箱子里跟着晃
      const shake = clamp(scrollY - scrolled, -60, 60); scrolled = scrollY;
      if (shake && !lift) for (const b of bodies) if (!b.air) { b.py += Math.abs(shake) * .012 * hash(b.n + now); b.px += shake * .012 * (hash(b.n * 3 + now) - .5); }
      // 弹出去的皮球，先不和别的碰
      const ball = lift > 1.5 && lift < 2.75 ? bodies.find(b => b.kind === BALL) : undefined, room = { floor: 6 + 16 * press, ceil: press ? mix(RIM - 90, RIM + 2, press) : -1e4, far: w / 2 / k };
      for (const b of bodies) b.r += (size * sizeOf(b.n) * (lift > 2.7 ? .9 : 1) - b.r) * (b.air ? step * 3 : calm ? 1 : Math.min(1, step * 12));
      left = Math.min(left + step, .05); let most = 0;
      if (calm) for (let n = 0; n < 260; n++) most = solve(bodies, room); else for (; left >= H; left -= H) most = solve(bodies.filter(b => b !== ball), room);
      if (most > .05 || waiting || show < 1 || !going || lift > 0 || shake) busyUntil = now + 700;
      if (lift > 30) busyUntil = 0;

      c.clearRect(0, 0, w, h); c.save(); c.beginPath(); c.rect(0, top, w, h); c.clip();
      if (rise > 0) { const sky = c.createLinearGradient(0, top, 0, h); [[0, '#ff9a5e'], [.6, '#ffcfa6'], [1, '#ffe9d3']].forEach(([at, color]) => sky.addColorStop(at, css(hex(color), rise))); c.fillStyle = sky; c.fillRect(0, top, w, h); }
      if (rise < 1) { const edge = was.y + RIM * k, fade = c.createLinearGradient(0, edge - 60, 0, edge); fade.addColorStop(0, css([253, 246, 238], 0)); fade.addColorStop(1, css([253, 246, 238], show * (1 - rise))); c.fillStyle = fade; c.fillRect(0, edge - 60, w, h); }
      const slam = lift > SHUT ? Math.exp(-(lift - SHUT) * 5) * Math.cos((lift - SHUT) * 22) : lift > 1.55 && lift < 2.7 ? .5 * Math.exp(-(lift - 1.55) * 6) * Math.cos((lift - 1.55) * 22) : 0, idle = lift > SHUT + 1 && !calm ? Math.sin(now / 90) * .5 : 0;
      c.save(); c.translate(x, y); c.scale(k, k);
      if (rise > 0) fill(c, css([120, 40, 10], .22 * rise), c => c.ellipse(0, 96, 200, 11, 0, 0, TAU));
      c.translate(0, 96); c.scale(1, 1 - slam * .05); c.translate(0, -96 + idle);
      cabin(c, clamp(rise * 3 - 1.6)); if (lift) lid(c, open, false);
      const draw = b => thing(c, b.kind, b.x, b.y, b.r * 1.05, b.a), out = b => b.air || b.held || b.y < RIM - 20;
      well(c); for (const b of bodies) if (b !== ball && (!out(b) || press)) draw(b);
      if (lift) lid(c, open, true);
      // 合上以后闪两下灯，和锁车一样
      const t = lift - SHUT - .25, blink = lift > 90 ? 1 : t < 0 ? 0 : t < .6 ? +(t % .3 < .16) : ease((t - .6) / .4);
      nose(c, blink); if (!press) for (const b of bodies) if (out(b)) draw(b);
      if (ball) { const t = (lift - 1.5) / 1.25; thing(c, BALL, mix(30, 62, t) + Math.sin(t * Math.PI) * 56, RIM + 20 - Math.sin(t * Math.PI) * 196, 17, t * 9); }
      c.restore(); c.restore();
    },
    paint(c, { w, h, tall, phone, look }) {
      scene(c, { ...look, hour: 7.3, colors: dawn.map(toRgb), dark: 0, skin: 'onvo', bare: true });
      // 车停在路上，行李堆到车顶上，越往上越窄
      const k = Math.min(w * (tall ? .62 : .25), h * .44) / 378, x = w / 2, y = h * (phone ? .84 : .86) - 98 * k, roof = RIM - 104, load = [];
      // 行李堆多高按画面留出的地方算，手机锁屏的时间在最上面
      const size = Math.min(24, Math.sqrt(190 * (y / k + roof - h * (phone ? .31 : .13) / k) * 1.05 / Math.PI / 1.1 / total));
      for (let n = 0; n < total; n++) load.push({ n, kind: kindOf(n), r: size * sizeOf(n), a: (hash(n + .1) - .5) * 1.1, x: (hash(n + .7) - .5) * 200, y: roof - 20 - n * size * .42 });
      for (let i = 0; i < 500; i++) { for (const b of load) b.y += 1.1; for (let a = 0; a < total; a++) for (let b = a + 1; b < total; b++) { const p = load[a], q = load[b], dx = q.x - p.x, dy = q.y - p.y, d = Math.hypot(dx, dy) || 1, over = (p.r + q.r) * .9 - d; if (over > 0) { p.x -= dx / d * over / 2; p.y -= dy / d * over / 2; q.x += dx / d * over / 2; q.y += dy / d * over / 2; } } for (const b of load) { const half = Math.max(40, 128 - (roof - b.y) * .16); b.x = clamp(b.x, b.r - half, half - b.r); b.y = Math.min(b.y, roof - b.r + 4); } }
      c.save(); c.translate(x, y); c.scale(k, k);
      fill(c, css([70, 16, 6], .3), c => c.ellipse(0, 96, 205, 12, 0, 0, TAU)); for (const b of load) thing(c, b.kind, b.x, b.y, b.r * 1.03, b.a, true);
      line(c, '#5d1808', 5, c => { c.moveTo(-112, roof + 3); c.lineTo(112, roof + 3); }); cabin(c, 1); well(c); lid(c, 0, true); nose(c, .6); c.restore();
    },
  };
};
})(drive);
