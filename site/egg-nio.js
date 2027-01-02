// 蔚来的彩蛋「换电」，按下才加载，共用的东西在 drive.js。天色退回凌晨、电量见底，看一条更新亮一节电芯，天跟着亮；
// 看完以后电池包升上去，十颗螺栓依次拧紧，两边的日行灯亮起来。「蔚来」说的就是蔚蓝色的天空到来
drive.eggs.nio = (({ TAU, clamp, mix, ease, hash, css, hex, blend, toLab, toRgb, palette, darkness, glow, disc, scene, stage }) => {
const words = english ? {
  charge: 'Battery', end: () => 'Swapped, and it’s a new day.', out: 'Back', nth: n => `You’re number ${n.toLocaleString('en')} to drive out on a full battery.`,
  file: 'blue-sky.png', pocket: 'blue-sky-phone.png', picture: 'A road under a blue sky, with two pairs of slim white lights above it',
} : {
  charge: '电量', end: () => '换好了，天也亮了。', out: '回到页面', nth: n => `你是第 ${n.toLocaleString('en')} 位满电出发的人。`,
  file: '蔚蓝天空.png', pocket: '蔚蓝天空 手机.png', picture: '蓝天下的公路，天上有左右各两段细长的白色车灯',
};
const CELL = [47, 224, 214], SLATE = hex('#14213d');
// 整页的天，从上到下两种颜色。.4 到 .6 之间太阳出来，那一下走得快，不会停在字看不清的颜色上
const skies = [[0, '#0a1430', '#16294f'], [.4, '#1b2f5c', '#3a4a74'], [.6, '#a9c6e2', '#fbe2cd'], [1, '#8fc8ee', '#eaf6fc']].map(([at, ...pair]) => [at, pair.map(toLab)]);
const air = s => { const i = Math.max(0, skies.findLastIndex(([at]) => at < s)), [from, a] = skies[i], [to, b] = skies[i + 1]; return a.map((color, k) => toRgb(blend(color, b[k], clamp((s - from) / (to - from))))); };
const clock = [[0, 4.7], [.4, 6.2], [.6, 7.4], [1, 10.2]];
const hourAt = s => { const i = Math.max(0, clock.findLastIndex(([at]) => at < s)), [from, a] = clock[i], [to, b] = clock[i + 1]; return mix(a, b, clamp((s - from) / (to - from))); };

// 日行灯照实车：每边两段，沿着同一条斜线首尾相接，中间断开，外侧高、越往里越细。u 是半个车头宽的百分之一，grow 是从外往里亮到哪
const strips = [[1, .57, .07, .05], [.49, .06, .046, .02]], at = k => [36 + 58 * k, 13 - 15 * k];
const dashes = (c, x, y, u, grow, power = 1) => {
  for (const side of [-1, 1]) for (const [from, to, thick, thin] of strips) {
    const end = Math.max(to, 1 - grow); if (end >= from) continue;
    const half = k => mix(thin, thick, clamp((k - to) / (from - to))) * 50, corners = [[from, -1], [end, -1], [end - .03, 1], [from - .03, 1]].map(([k, edge]) => [x + side * u * at(k)[0], y + u * (at(k)[1] + edge * half(k))]);
    c.beginPath(); corners.forEach(corner => c.lineTo(...corner)); c.closePath(); c.lineJoin = 'round';
    for (let k = 14; k > 0; k--) { c.strokeStyle = css([214, 240, 255], .07 * power * (1 - k / 15)); c.lineWidth = u * k * 1.5; c.stroke(); }
    c.fillStyle = c.strokeStyle = css([255, 255, 255], power); c.lineWidth = u * .8; c.stroke(); c.fill();
  }
};
// 车头的轮廓，几根细线，grow 是画到哪
const outline = (c, x, y, u, grow) => {
  const lines = [[[-74, -30], [-64, -62, -54, -71, -44, -72], [-20, -76, 20, -76, 44, -72], [54, -71, 64, -62, 74, -30]], ...[-1, 1].flatMap(s => [[[s * 74, -30], [s * 90, -22, s * 99, -14, s * 101, 4], [s * 102, 20, s * 101, 34, s * 97, 48]], [[s * 84, -25], [s * 78, -6, s * 40, 4, 0, 4]]]), [[-66, -31], [-30, -36, 30, -36, 66, -31]]];
  c.save(); c.translate(x, y); c.scale(u, u); c.lineCap = 'round'; c.lineWidth = 1.5 / u; c.strokeStyle = css([255, 255, 255], .75); c.setLineDash([190 * grow, 400]);
  for (const [start, ...bends] of lines) { c.beginPath(); c.moveTo(...start); for (const bend of bends) c.bezierCurveTo(...bend); c.stroke(); }
  c.restore();
};
const day = ['#1f66b4', '#4a9ad8', '#a6d6f1', '#f1f8fa', '#ffffff', '#7fb2d2', '#cde5ef', '#4f93a4', '#0f4d60', '#ffe7bd', '#ffb648'].map(hex);

return ({ items, dash, still, ended: onEnd }) => {
  const on = stage(items, dash), { c } = on, total = items.length, back = Object.assign(document.createElement('div'), { className: 'air' });
  // lift 是看完以后过了几秒，dawn 是天亮到哪一步
  let going = false, show = 0, cells = [], landed = 0, lift = 0, dawn = 0, told = false, shown = '', busyUntil = 0;
  const pack = () => {
    const wide = Math.min(on.w - 40, 640), fit = Math.floor((wide - 20) / 8.5);
    // 排成几行：缺的格子最少的那种，缺的并成一块插头
    const rows = [2, 3, 4, 5, 6, 7, 8].filter(n => Math.ceil(total / n) <= fit).slice(0, 3).sort((a, b) => Math.ceil(total / a) * a - Math.ceil(total / b) * b)[0] ?? 8, cols = Math.ceil(total / rows), tall = clamp(48 / rows, 6, 15), high = rows * tall + 20;
    // 看完以后的位置：车头在上，电池包贴着车底，下面留给字和按钮
    const room = on.h * .93 - 150 - on.pin, u = clamp((room - high - 30) / 124, .6, wide / 204), gap = Math.max(0, room - 124 * u - high - 30) / 2, face = on.pin + gap + 12 + 76 * u;
    return { wide, rows, cols, tall, high, x: (on.w - wide) / 2, dock: on.h - high - 22, u, face, up: face + 48 * u + 30, step: (wide - 20) / cols };
  };
  const spot = (p, n) => [p.x + 10 + n % p.cols * p.step, 10 + Math.floor(n / p.cols) * p.tall];
  return {
    name: 'swaps', words, get on() { return going; }, get busy() { return going || show > .01; }, get rest() { return going && performance.now() > busyUntil; },
    get gauge() { return `${words.charge} <b>${Math.round(3 + 97 * landed / total)}%</b>`; },
    sky: () => { const hour = hourAt(dawn); return { hour, colors: palette('nio', hour), dark: darkness(hour) }; },
    flip(to) {
      going = to; told = false; root.classList.toggle('swapping', to); root.classList.remove('swapped', 'sunny');
      if (to) { cells = []; landed = lift = dawn = 0; shown = ''; on.open(); document.body.append(back); } else on.forget();
    },
    drop() { show = 0; on.close(); back.remove(); },
    draw(dt, now) {
      on.fit(); const { w, h, top } = on, step = dt / 1000, calm = still.matches, p = pack();
      show = calm ? +going : clamp(show + step * (going ? 1.8 : -2.4));
      if (going && show > .5) on.fresh(.8).forEach((mark, i, all) => cells.push({ n: cells.length, x: mark.x, y: Math.max(top, mark.y - scrollY), age: calm ? 9 : -i * Math.min(.1, 1.2 / all.length) }));
      landed = 0; for (const cell of cells) { cell.age += step; if (cell.age >= .8) landed++; }
      // 天亮到哪一步跟着电量走
      const part = landed / total, goal = part < .45 ? part / .45 * .4 : .6 + (part - .45) / .55 * .4, gap = goal - dawn;
      dawn = calm ? goal : dawn + Math.sign(gap) * Math.min(Math.abs(gap), step * (dawn > .39 && dawn < .6 ? .34 : .2 + Math.abs(gap) * 1.2));
      const full = going && landed === total && on.low && (lift > 0 || Math.abs(gap) < .02);
      lift = full ? calm ? 99 : lift + step : Math.max(0, Math.min(lift, 1) - step * 2.4);
      if (full && lift > 3.5 && !told) { told = true; onEnd(true); } else if (!full && told) { told = false; if (going) onEnd(false); }
      const [a, b] = air(dawn), paint = going ? `linear-gradient(${css(a)}, ${css(b)})` : '';
      if (paint && paint !== shown) { shown = paint; back.style.background = paint; root.style.setProperty('--air', css(a)); root.classList.toggle('sunny', dawn > .5); }
      root.classList.toggle('swapped', full && lift > .3); back.style.opacity = show;
      if (cells.some(cell => cell.age < 1.2) || Math.abs(gap) > .001 || show < 1 || lift > 0 || !going) busyUntil = now + 400;
      // 换好以后灯慢慢呼吸，半分钟后停
      if (lift > 30) busyUntil = 0;
      on.dock.style.height = lift > 0 ? `${h - top}px` : `${p.high + 22}px`;

      c.clearRect(0, 0, w, h); c.save(); c.beginPath(); c.rect(0, top, w, h); c.clip(); c.globalAlpha = 1;
      const rise = ease(lift / 1.1), y = mix(p.dock + (1 - ease(show)) * 120, p.up, rise);
      if (rise > 0) {
        const fill = c.createLinearGradient(0, top, 0, h); [[0, '#1f6bb8'], [.5, '#4f9fdb'], [1, '#c3e5f8']].forEach(([at, color]) => fill.addColorStop(at, css(hex(color), rise))); c.fillStyle = fill; c.fillRect(0, top, w, h);
        outline(c, w / 2, p.face, p.u, ease((lift - .35) / 1.1));
      }
      // 电池包底下垫一截天色，正文到这里淡掉
      if (rise < 1) { const fade = c.createLinearGradient(0, y - 46, 0, y + 4); fade.addColorStop(0, css(b, 0)); fade.addColorStop(1, css(b, show * (1 - rise))); c.fillStyle = fade; c.fillRect(0, y - 46, w, h); }
      // 升上去时缩到和车一样宽
      const fit = mix(1, 204 * p.u / p.wide, rise); c.save(); c.translate(w / 2, y); c.scale(fit, fit); c.translate(-w / 2, -y);
      c.globalAlpha = show; c.fillStyle = css(SLATE); c.strokeStyle = css([150, 180, 225], .55 * (1 - clamp(dawn * 2)) + .12); c.lineWidth = 1.5; c.beginPath(); c.roundRect(p.x, y, p.wide, p.high, 10); c.fill(); c.stroke();
      const sweep = lift > 2.6 ? (lift - 2.6) / .5 * 1.3 - .15 : -9;
      for (let n = 0; n < total; n++) {
        const [cx, cy] = spot(p, n), age = cells[n]?.age ?? -1, lit = clamp((age - .74) / .08), flash = Math.max(age > .74 ? 1 - (age - .74) / .45 : 0, 1 - Math.abs((cx - p.x) / p.wide - sweep) * 9, 0);
        c.fillStyle = css(blend(blend([44, 58, 92], CELL, lit), [255, 255, 255], flash * .75)); c.beginPath(); c.roundRect(cx + 1, y + cy + 1, p.step - 2, p.tall - 2, 2); c.fill();
      }
      const spare = p.rows * p.cols - total;
      if (spare) { const [cx, cy] = spot(p, total); c.fillStyle = css([74, 92, 134]); c.beginPath(); c.roundRect(cx + 1, y + cy + 1, p.step * spare - 2, p.tall - 2, 2); c.fill(); }
      c.globalAlpha = 1;
      // 还在路上的电芯：从那条更新前面飞进自己的格子
      for (const { n, x, y: from, age } of cells) if (age > 0 && age < .8 && going) {
        const t = age / .8, [cx, cy] = spot(p, n), go = ease(t) ** 1.15, px = mix(x, cx + p.step / 2, go) + Math.sin(t * Math.PI) * 34, py = mix(from, y + cy + p.tall / 2, t * t * (1.6 - .6 * t)), size = mix(13, p.step - 2, t);
        glow(c, CELL, px, py, 24, .75 * Math.sin(Math.min(1, t * 1.3) * Math.PI * .6)); c.save(); c.translate(px, py); c.rotate((1 - t) * 2.4 * (n % 2 ? 1 : -1)); c.fillStyle = css(CELL); c.beginPath(); c.roundRect(-size / 2, -4.5, size, 9, 2); c.fill(); c.restore();
      }
      // 十颗螺栓，一颗接一颗转着上去，拧紧时亮一下
      if (lift > 1.1) for (let i = 0; i < 10; i++) {
        const t = clamp((lift - 1.1 - i * .13) / .36); if (!t) continue;
        const above = i < 5, bx = p.x + p.wide * (i % 5 + .5) / 5, by = above ? y - 15 : y + p.high + 15, away = (1 - ease(t)) * 20, tick = t === 1 ? clamp(1 - (lift - 1.46 - i * .13) / .3) : 0;
        if (tick) glow(c, [255, 255, 255], bx, by, 30, tick * .8);
        c.save(); c.translate(bx, by + (above ? -away : away)); c.rotate(i * .5 + ease(t) * 9); c.scale(1 + tick * .25, 1 + tick * .25); c.fillStyle = css([255, 255, 255], t); c.beginPath(); for (let k = 0; k < 6; k++) c.lineTo(Math.cos(k * TAU / 6) * 7, Math.sin(k * TAU / 6) * 7); c.fill(); c.fillStyle = css(hex('#3f8fd2'), t); disc(c, 0, 0, 2.7); c.restore();
      }
      c.restore();
      if (lift > 3) { const t = lift - 3, pulse = t < .9 ? 1 : .93 + .07 * Math.cos((t - .9) * 1.6); dashes(c, w / 2, p.face, p.u, ease(t / .6), pulse); }
      c.restore();
    },
    paint(c, { w, h, tall, phone, look }) {
      scene(c, { ...look, hour: 7.2, colors: day, dark: 0, skin: 'nio' });
      dashes(c, w / 2, h * (phone ? .41 : tall ? .41 : .32), Math.min(w * .0043, h * .0036), 1);
    },
  };
};
})(drive);
