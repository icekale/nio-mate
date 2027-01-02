// 萤火虫的彩蛋「关灯」，按下才加载，共用的东西在 drive.js。整页变黑，每条更新前面的圆点变成一只萤火虫飞起来，跟着鼠标或手指，靠它们的光看更新。
// 看过的越多，跟着的越多，光就越亮。全部收齐后排成车头的六个圆灯
drive.eggs.firefly = (({ TAU, clamp, mix, ease, hash, css, toRgb, looks, glow, disc, scene, stage, moonAt, LIME }) => {
const words = english ? {
  light: 'Firefly light', tale: 'Che Yin, a poor scholar in 4th-century China, read at night by a bag of fireflies. His surname is also the word for “car”.',
  end: total => `That’s all ${total}. You’d know these six lights anywhere.`, out: 'Lights on', nth: n => `You’re number ${n.toLocaleString('en')} to gather them all.`,
  file: 'firefly-night.png', pocket: 'firefly-night-phone.png', picture: 'A road at night with fireflies, and six round lights in the sky',
} : {
  light: '萤光', tale: '晋朝的车胤把萤火虫装进袋子，夜里照着读书。他还真姓车。',
  end: total => `${total} 条都看完了。这六盏灯，你应该认得。`, out: '开灯', nth: n => `你是第 ${n.toLocaleString('en')} 位收齐萤火虫的人。`,
  file: '萤火虫夜路.png', pocket: '萤火虫夜路 手机.png', picture: '夜里的公路和萤火虫，天上有六盏圆灯',
};
const GLOOM = [9, 13, 38], night = looks.firefly.night;
// 车头的灯：左右各三个圆环，上面两个、下面一个。位置以圆环半径为单位，wink 是左边三个睁开多少
const lamps = [-1, 1].flatMap(side => [[-1.5, 0], [1.5, 0], [0, 2.45]].map(([x, y]) => ({ x: side * 6.2 + x, y, side })));
const shine = (c, x, y, unit, power, wink = 1) => {
  c.globalCompositeOperation = 'lighter';
  for (const lamp of lamps) for (const [width, alpha] of [[1.1, .03], [.85, .035], [.64, .045], [.46, .06], [.32, .09], [.2, .18], [.1, .9]]) { c.strokeStyle = css([236, 255, 120], alpha * power); c.lineWidth = unit * width; c.beginPath(); c.ellipse(x + lamp.x * unit, y + lamp.y * unit, unit, unit * (lamp.side < 0 ? wink : 1), 0, 0, TAU); c.stroke(); }
  c.globalCompositeOperation = 'source-over';
};
return ({ items, dash, still, ended: onEnd }) => {
  const on = stage(items, dash), { c } = on, aim = { x: 0, y: 0, until: 0 }, total = items.length;
  const hole = Object.assign(document.createElement('canvas'), { width: 128, height: 128 }), g = hole.getContext('2d'), fade = g.createRadialGradient(64, 64, 0, 64, 64, 64);
  for (let at = 0; at <= 1; at += .1) fade.addColorStop(at, css([0, 0, 0], .62 * (Math.exp(-3.4 * at * at) - Math.exp(-3.4)) / (1 - Math.exp(-3.4))));
  g.fillStyle = fade; g.fillRect(0, 0, 128, 128);
  let bugs = [], lit = false, gloom = 0, ended = 0, spread = 1;
  // 鼠标在哪光就在哪；手指会挡住字，所以停在手指上方一点。没有人碰时停在正文中间
  const point = (x, y, hold) => { aim.x = x; aim.y = y; aim.until = performance.now() + hold; };
  addEventListener('pointermove', e => { if (e.pointerType === 'mouse') point(e.clientX, e.clientY, 9e5); }, { passive: true });
  root.addEventListener('mouseleave', () => { aim.until = 0; });
  for (const name of ['touchstart', 'touchmove']) addEventListener(name, e => point(mix(e.touches[0].clientX, on.w / 2, .5), e.touches[0].clientY - 110, 900), { passive: true });
  return {
    name: 'fireflies', words, get on() { return lit; }, get busy() { return lit || gloom > .01; },
    get gauge() { return `${words.light} <b>${bugs.length} / ${total}</b>`; },
    sky: () => ({ colors: night, dark: 1 }),
    flip(to) { lit = to; ended = 0; spread = 1; aim.until = 0; root.classList.toggle('lights-off', lit); if (lit) { bugs = []; on.open(); } else on.forget(); },
    drop() { gloom = 0; on.close(); },
    paint(c, { w, h, tall, phone, look, time }) {
      const unit = Math.min(w * .046, h * .03), face = h * (phone ? .385 : tall ? .4 : .3);
      scene(c, { ...look, hour: 3.4, colors: night.map(toRgb), dark: 1, skin: 'firefly', moon: tall ? 0 : moonAt(time) });
      // 壁纸会放大了看，光晕用渐变画，不像动画里那样一圈一圈叠
      c.globalCompositeOperation = 'lighter';
      for (const lamp of lamps) {
        const x = w / 2 + lamp.x * unit, y = face + lamp.y * unit, r = unit * 1.7, halo = c.createRadialGradient(x, y, 0, x, y, r);
        for (let k = -14; k <= 14; k++) halo.addColorStop((20 + k) / 34, css([236, 255, 120], .5 * Math.exp(-Math.abs(k) / 3.4) * (1 - Math.abs(k) / 14)));
        c.fillStyle = halo; c.fillRect(x - r, y - r, r * 2, r * 2); c.strokeStyle = css([236, 255, 120], .9); c.lineWidth = unit * .1; c.beginPath(); c.arc(x, y, unit, 0, TAU); c.stroke();
      }
    },
    draw(dt, now) {
      on.fit(); const { w, h, top } = on, t = now / 1000, step = dt / 1000, free = now > aim.until, calm = still.matches;
      gloom = calm ? +lit : clamp(gloom + step * (lit ? 1.8 : -1.5));
      // 到了看得见的地方就飞起来，同一屏的一只接一只
      let wait = 0;
      if (lit && gloom > .6) for (const mark of on.fresh(.86)) {
        const n = bugs.length;
        bugs.push({ mark, n, x: mark.x, y: Math.max(top - 20, mark.y - scrollY), vx: 0, vy: 0, born: t + (calm ? -9 : .1 + .11 * wait++), pull: 5 + 9 * hash(n + .2), spin: (hash(n + .4) - .5) * .9, beat: 1.1 + hash(n + .6) * 1.3 });
      }
      const size = Math.min(54 + 27 * Math.sqrt(bugs.length), w * .4, (h - top) * .46), rest = { x: Math.min(w * .5, 560), y: top + (h - top) * .45 }, goal = free ? rest : { x: aim.x, y: Math.max(top + 24, aim.y) };
      // 全部收齐、都飞起来以后，排成车灯。往回滚一截就散开接着照路
      const all = bugs.length === total && bugs.every(bug => t > bug.born + 1.2), { low } = on;
      if (lit && all && low) { if (!ended) { ended = t; onEnd(true); } } else if (ended && !low) { ended = 0; onEnd(false); }
      const unit = Math.min(25, w * .045), face = { x: w / 2, y: top + (h - top) * .36 }, blink = ended ? (t - ended - 2.4) % 5.2 : -1, squint = blink > 0 && blink < .5 ? Math.abs(blink / .25 - 1) : 1;
      c.clearRect(0, 0, w, h); c.globalAlpha = gloom * .97; c.fillStyle = css(GLOOM); c.fillRect(0, 0, w, h); c.globalAlpha = 1;
      for (const bug of bugs) {
        const awake = clamp((t - bug.born) / .5), away = t > bug.born + .7, home = bug.mark.y - scrollY; let x, y;
        if (!lit) { x = bug.mark.x; y = home > top && home < h ? home : home < top ? -60 : h + 60; }
        else if (ended) { const lamp = lamps[bug.n % 6], turn = Math.floor(bug.n / 6) / Math.ceil((total - bug.n % 6) / 6) * TAU + t * .5; x = face.x + unit * (lamp.x + Math.cos(turn)); y = face.y + unit * (lamp.y + Math.sin(turn) * (lamp.side < 0 ? Math.max(.06, squint) : 1)); }
        else if (away) { const turn = bug.n * 2.399 + t * bug.spin, far = size * Math.sqrt((bug.n + .5) / bugs.length) * (1 + .16 * Math.sin(t * bug.beat + bug.n)); x = goal.x + Math.cos(turn) * far; y = goal.y + Math.sin(turn) * far * .8; }
        else { x = bug.mark.x; y = home; }
        if (calm || ended && t > ended + 1.3) { bug.x = x; bug.y = y; bug.vx = bug.vy = 0; }
        else if (lit && !away) { bug.x = x + Math.sin(t * 9 + bug.n) * awake; bug.y = Math.max(top - 20, y) - ease((t - bug.born) / .7) * 7; }
        else {
          const pull = ended ? 26 : lit ? bug.pull : 30, drag = 2 * Math.sqrt(pull) * (ended || !lit ? .95 : .62), tug = Math.min(1, 620 / Math.max(1, Math.hypot(x - bug.x, y - bug.y)));
          bug.vx += ((x - bug.x) * pull * tug - bug.vx * drag + Math.sin(t * 3.1 + bug.n * 1.7) * 60) * step; bug.vy += ((y - bug.y) * pull * tug - bug.vy * drag + Math.cos(t * 2.7 + bug.n * 2.3) * 60) * step;
          bug.x += bug.vx * step; bug.y += bug.vy * step;
        }
        bug.a = awake * gloom * (ended ? .9 : .5 + .5 * Math.sin(t * bug.beat * 1.6 + bug.n * 1.9) ** 2);
      }
      // 一开始几只照一小片，越多照得越开
      spread = mix(spread, ended ? 0 : 1, calm ? 1 : 1 - Math.exp(-step * 4));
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
})(drive);
