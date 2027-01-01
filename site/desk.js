// 首页首屏的演示桌面，中英文主页共用，样式在 desk.css。显示什么、点了以后怎么样，都照着 Mac 应用（src/TrayPanel.tsx、src/components/TrayCar.tsx）
// 两种语言的字。英文照抄 apps/web/lang/en.js，测试会逐条核对
const deskWords = {
  zh: {
    comma: '，', firefly: '萤火虫', mine: car => car === 'Firefly' ? '我的萤火虫' : `我的 ${car}`, picture: car => `${car} 外观图`,
    lowAlert: '车辆电量偏低', lowText: (soc, km) => `当前电量 ${soc}%，实际续航 ${km} km`, openAlert: '车辆未上锁', openText: '车辆已驻车但尚未上锁，请确认后锁车',
    which: '显示哪辆车', all: '全部', battery: soc => `电量 ${soc}%`, range: km => `续航 ${km}`, actual: km => `实际 ${km}`, full: time => `${time} 充满`,
    parked: '已驻车', charging: '充电中', locked: '已上锁', unlocked: '未上锁', warnOpen: '未锁车', warnLow: '电量偏低',
    checkin: '签到', checkedIn: '今日已签', days: '连续 36 天', points: '1,280 积分', rewards: '福利', due: '1 份奖励待领', check: '检查', checking: '检查中…', checked: '福利任务已重新检查',
    now: '刚刚', minutes: '2 分钟前', hour: '1 小时前', read: (car, when) => `${car} ${when}读取`, refresh: car => `刷新 ${car}`, refreshing: car => `已开始刷新 ${car}`, switched: car => `已切换到 ${car}`,
    open: '打开看板', hide: '收起面板', hideNote: '真的应用里是退出，这里只收起面板', close: '关闭看板', cars: '我的车辆', board: '看板', home: '车辆概览', synced: '上次同步 11:52', syncedNow: '刚刚同步', place: '停在 公司 · 3 小时', more: '全部车况',
    pages: ['概览', '行程', '补能', '统计', '福利'], notCharging: '未充电', fullAt: '预计充满',
    lock: '车锁', doors: '门窗', closed: '全部关闭', tyres: '胎压', temps: '车内 / 车外', warnings: '报警', none: '没有', odometer: '总里程',
    latest: '最近动态', trip: '上次行程', tripAt: '今天 08:16–08:50', route: '家 → 公司', swap: '上次换电', swapAt: '6 天前', month: '本月用车', driven: '行驶里程', energy: '充电和换电', swaps: n => `换电 ${n} 次`, cost: '补能花费',
  },
  en: {
    comma: ', ', firefly: 'Firefly', mine: car => `My ${car}`, picture: car => `${car} exterior`,
    lowAlert: 'Battery low', lowText: (soc, km) => `Battery at ${soc}%, actual range ${km} km`, openAlert: 'Car not locked', openText: 'The car is parked but not locked. Please check and lock it',
    which: 'Which car to show', all: 'All', battery: soc => `Battery ${soc}%`, range: km => `Range ${km}`, actual: km => `Actual ${km}`, full: time => `Full at ${time}`,
    parked: 'Parked', charging: 'Charging', locked: 'Locked', unlocked: 'Unlocked', warnOpen: 'Unlocked', warnLow: 'Battery low',
    checkin: 'Check-in', checkedIn: 'Checked in', days: '36 days in a row', points: '1,280 points', rewards: 'Rewards', due: '1 reward to collect', check: 'Check', checking: 'Checking…', checked: 'Reward tasks checked again',
    now: 'just now', minutes: '2 min ago', hour: '1 h ago', read: (car, when) => `${car}, read ${when}`, refresh: car => `Refresh ${car}`, refreshing: car => `Refreshing ${car}`, switched: car => `Switched to ${car}`,
    open: 'Open dashboard', hide: 'Close panel', hideNote: 'In the real app this quits it. Here it only closes the panel', close: 'Close dashboard', cars: 'My cars', board: 'Dashboard', home: 'Overview', synced: 'Last synced 11:52', syncedNow: 'Last synced just now', place: 'Parked at Work · 3 h', more: 'Full status',
    pages: ['Overview', 'Trips', 'Energy', 'Statistics', 'Rewards'], notCharging: 'Not charging', fullAt: 'Full at',
    lock: 'Lock', doors: 'Doors & windows', closed: 'All closed', tyres: 'Tyre pressure', temps: 'Inside / outside', warnings: 'Warnings', none: 'None', odometer: 'Odometer',
    latest: 'Recent activity', trip: 'Last trip', tripAt: 'Today 08:16–08:50', route: 'Home → Work', swap: 'Last swap', swapAt: '6 days ago', month: 'This month', driven: 'Distance driven', energy: 'Charging and swaps', swaps: n => `swapped ${n}×`, cost: 'Energy cost',
  },
};
// 在 <head> 里载入，紧跟在桌面后面调用，页面出现时已经画好
function drawDesk() {
  const w = deskWords[english ? 'en' : 'zh'];
  const $ = id => document.getElementById(id), skin = () => document.documentElement.dataset.skin;
  // far 是满电续航，wait 是充满还要多少分钟
  const garage = {
    nio: [{ label: 'ES6', pic: 'car-es6.webp', soc: 75, far: 600, wait: 161, odo: '19,294', month: ['770 km', 3, '¥207.27'] }, { label: 'ET5', pic: 'car-et5.webp', soc: 58, far: 590, wait: 270, odo: '24,481', month: ['642 km', 2, '¥151.80'] }],
    onvo: [{ label: 'L60', pic: 'car-l60.webp', soc: 75, far: 600, wait: 128, odo: '19,294', month: ['770 km', 3, '¥207.27'] }, { label: 'L90', pic: 'car-l90.webp', soc: 62, far: 605, wait: 277, odo: '8,320', month: ['642 km', 2, '¥151.80'] }],
    firefly: [{ label: 'Firefly', pic: 'car-firefly.webp', soc: 75, far: 420, wait: 90, odo: '6,180', month: ['516 km', 2, '¥118.40'] }],
  };
  const alerts = { low: car => [w.lowAlert, w.lowText(car.soc, car.actual)], unlocked: () => [w.openAlert, w.openText] };
  let chosen = 0, all = false, way = 'parked', whose = 0, read = w.minutes, checked = w.hour, busy = '', toast = '', toastTimer, bannerTimer, opener;

  // 选的车况只发生在当时选中的那辆车上，另一辆还是停好的
  const look = (car, i) => {
    const now = i === whose ? way : 'parked', soc = now === 'low' ? 18 : car.soc, range = Math.round(car.far * soc / 100), end = 11 * 60 + 54 + car.wait;
    return { ...car, name: w.mine(car.label), i, soc, range, actual: Math.floor(range * .81), low: now === 'low', charging: now === 'charging', unlocked: now === 'unlocked', full: `${Math.floor(end / 60)}:${String(end % 60).padStart(2, '0')}` };
  };
  const tones = car => (car.low ? ' low' : '') + (car.unlocked ? ' ajar' : '');
  const icon = d => `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${d}"/></svg>`;
  const lock = car => `<svg viewBox="0 0 16 16" aria-hidden="true"><rect x="3.2" y="7" width="9.6" height="6.6" rx="1.8"/><path d="${car.unlocked ? 'M5.4 7V4.6a2.6 2.6 0 0 1 5-1' : 'M5.4 7V5.1a2.6 2.6 0 0 1 5.2 0V7'}"/></svg>`;
  const bolt = '<svg viewBox="0 0 10 14" aria-hidden="true"><path d="M6.2 0 .8 8h3.4L3.4 14 9.2 5.6H5.6z"/></svg>';
  const number = car => `<strong>${car.soc}<small>%</small></strong>`, bar = car => `<span class="bar"><i style="width:${car.soc}%"></i></span>`;
  const tile = (car, job) => {
    const line = car.unlocked ? w.warnOpen : car.charging ? w.full(car.full) : w.actual(`${car.actual} km`);
    return `<button type="button" class="tile${tones(car)}" data-do="${job}" aria-label="${[car.label, w.battery(car.soc), w.range(`${car.range} km`), car.unlocked ? w.unlocked : w.locked, line, ...job === 'widget' ? [w.open] : []].join(w.comma)}"><span class="cap"><b>${car.label}</b><span class="lock">${lock(car)}</span></span><span class="pic"><img src=${img}${car.pic} alt=""></span><span class="read">${number(car)}<span>${car.range} km</span></span>${bar(car)}<span class="line${car.charging ? ' charge' : ''}">${car.charging ? bolt : ''}${line}</span></button>`;
  };

  function draw() {
    const cars = garage[skin()].map(look), car = cars[chosen], wait = busy ? ' disabled' : '', due = other => other !== car && !all && (other.unlocked ? w.warnOpen : other.low ? w.warnLow : '');
    const held = document.activeElement?.dataset?.do;
    $('menu-soc').textContent = `${car.soc}%`;
    $('panel').innerHTML = (cars.length > 1 ? `<div class="seg" role="group" aria-label="${w.which}">${cars.map(other => `<button type="button" data-do="car-${other.i}" aria-pressed="${!all && other === car}"${due(other) ? ` aria-label="${other.label}${w.comma}${due(other)}"` : ''}>${other.label}${due(other) ? '<i></i>' : ''}</button>`).join('')}<button type="button" data-do="all" aria-pressed="${all}">${w.all}</button></div>` : '')
      + (all ? `<div class="both">${cars.map(other => tile(other, `tile-${other.i}`)).join('')}</div>`
        : `<div class="one${tones(car)}"><div><div class="num">${number(car)}<b>${car.range} km</b><span>${w.actual(`${car.actual} km`)}</span></div><img src=${img}${car.pic} alt="${w.picture(car.label)}"></div>${bar(car)}<div class="state">${car.charging ? `<span class="charge">${bolt}${w.full(car.full)}${w.comma}7.0 kW</span>` : `<span>${w.parked}</span>`}<span class="lock">${lock(car)}${car.unlocked ? w.unlocked : w.locked}</span></div></div>`)
      + (skin() === 'nio' ? `<div class="lines"><p><em>${w.checkin}</em>${w.checkedIn}<small>${w.days}</small><span>${w.points}</span></p><p><em>${w.rewards}</em><b class="due">${w.due}</b><small>${checked}</small><button type="button" class="link" data-do="check"${wait}>${busy === 'check' ? w.checking : w.check}</button></p></div>` : '')
      + `<div class="foot"><button type="button" class="icon${busy === 'refresh' ? ' turning' : ''}" data-do="refresh" aria-label="${w.refresh(car.label)}" title="${w.refresh(car.label)}"${wait}>${icon('M20 10a8 8 0 1 0-1 7M20 4v6h-6')}</button><span role="status"${toast ? ' class="done"' : ''}>${toast || w.read(car.label, read)}</span><button type="button" class="open" data-do="board">${w.open}</button><button type="button" class="icon" data-do="quit" aria-label="${w.hide}" title="${w.hideNote}">${icon('M12 3v9M6.5 6.8a7.5 7.5 0 1 0 11 0')}</button></div>`;
    $('widget').innerHTML = tile(car, 'widget');
    const facts = (name, rows) => `<div><h3>${name}</h3><dl>${rows.map(([key, value]) => `<div><dt>${key}</dt><dd>${value}</dd></div>`).join('')}</dl></div>`;
    const pages = [['', 'M3 9h7V3H3zM14 3h7v10h-7zM3 13h7v8H3zM14 17h7v4h-7z'], ['href="#ride-demo"', 'm3 5 6-2 6 2 6-2v16l-6 2-6-2-6 2zM9 3v16M15 5v16'], ['href="features.html#cost"', 'M3 7h15v10H3zM21 10.5v3M12 9l-3 3.5h3L9 16'], ['href="#money"', 'M4 20V10h4v10zM10 20V4h4v16zM16 20v-7h4v7zM2 20h20'], ...skin() === 'nio' ? [['href="guide.html#rewards"', 'M4 11h16v10H4zM3 7h18v4H3zM12 7v14M12 7c-5 0-5.5-4-3-4 2 0 3 2 3 4Zm0 0c5 0 5.5-4 3-4-2 0-3 2-3 4Z']] : []];
    $('board').innerHTML = `<div class="side-bar"><div class="lights"><button type="button" data-do="close" aria-label="${w.close}"></button><i></i><i></i></div><h3>${w.cars}</h3><nav aria-label="${w.cars}">${cars.map(other => `<button type="button" data-do="pick-${other.i}" aria-pressed="${other === car}"><img src=${img}${other.pic} alt="">${other.label === 'Firefly' ? w.firefly : other.label}</button>`).join('')}</nav><h3>${w.board}</h3><nav class="pages" aria-label="${w.board}">${pages.map(([to, d], i) => `<a ${i ? to : 'aria-current="page"'}>${icon(d)}${w.pages[i]}</a>`).join('')}</nav></div>
      <div class="over"><p><b>${w.home}</b>${read === w.now ? w.syncedNow : w.synced}</p><div class="stage${tones(car)}"><div><b>${car.name}</b><span>${car.charging ? `${w.charging} · 7 kW` : `${w.parked} · ${w.notCharging}`}</span><span>${car.charging ? `${w.fullAt} ${car.full}` : w.place}</span><span class="soc">${number(car)}${car.range} km</span>${bar(car)}</div><img src=${img}${car.pic} alt="${w.picture(car.name)}"></div>
      <dl class="now">${[[w.lock, car.unlocked ? w.unlocked : w.locked, car.unlocked], [w.doors, w.closed], [w.tyres, '2.5–2.6 bar'], [w.temps, '21.5° / 7°'], [w.warnings, w.none], [w.odometer, `${car.odo} km`]].map(([key, value, warn]) => `<div${warn ? ' class="warn"' : ''}><dt>${key}</dt><dd>${value}</dd></div>`).join('')}</dl>
      <div class="facts">${facts(w.latest, [[w.trip, w.tripAt], [w.route, '16 km'], [w.swap, w.swapAt]])}${facts(w.month, [[w.driven, car.month[0]], [w.energy, w.swaps(car.month[1])], [w.cost, car.month[2]]])}</div><a href="guide.html#car">${w.more} ›</a></div>`;
    if (held) document.querySelector(`#desk [data-do="${held}"]`)?.focus({ preventScroll: true });
  }
  const show = (id, on) => { $(id).classList.toggle('shut', !on); if (id === 'panel') $('menu-icon').setAttribute('aria-expanded', on); };
  function say(text) { toast = text; clearTimeout(toastTimer); toastTimer = setTimeout(() => { toast = ''; draw(); }, 2600); draw(); }
  // 真的应用要等服务器，这里等一下再说做好了
  function work(job, text, done) { busy = job; draw(); setTimeout(() => { busy = ''; done(); say(text); }, 900); }
  function choose(i) { all = false; if (i === chosen) return draw(); chosen = i; say(w.switched(garage[skin()][i].label)); }
  function board(on) {
    if (on) { opener = document.activeElement?.dataset.do; show('banner', false); }
    show('board', on); show('panel', !on); $('desk').classList.toggle('busy', on);
    document.querySelector(`#desk [data-do="${on ? 'close' : opener}"]`)?.focus({ preventScroll: true });
  }
  function alarm() {
    const text = alerts[way]?.(look(garage[skin()][whose], whose));
    clearTimeout(bannerTimer); show('banner', text); if (!text) return;
    $('banner').querySelector('p').innerHTML = `<b>${text[0]}</b>${text[1]}`; bannerTimer = setTimeout(show, 8000, 'banner', false);
  }
  $('desk').addEventListener('click', e => {
    const job = e.target.closest('[data-do]')?.dataset.do, [kind, i] = job?.split('-') ?? [];
    if (e.target.closest('#menu-icon')) show('panel', $('panel').classList.contains('shut'));
    else if (['car', 'tile', 'pick'].includes(kind)) choose(+i);
    else if (kind === 'all') { all = true; draw(); }
    else if (kind === 'refresh') work(kind, w.refreshing(garage[skin()][chosen].label), () => { read = w.now; });
    else if (kind === 'check') work(kind, w.checked, () => { checked = w.now; });
    else if (['board', 'widget', 'close'].includes(kind)) board(kind !== 'close');
    else if (kind === 'quit') { show('panel', false); $('menu-icon').focus({ preventScroll: true }); }
    else if (e.target.closest('#board a[href^="#"]')) board(false);
  });
  $('desk').addEventListener('keydown', e => { if (e.key === 'Escape' && !$('board').classList.contains('shut')) board(false); });
  $('ways').addEventListener('click', e => {
    const button = e.target.closest('[data-way]'); if (!button) return;
    way = button.dataset.way; whose = chosen; read = w.now;
    for (const other of $('ways').querySelectorAll('button')) other.setAttribute('aria-pressed', other === button);
    if ($('board').classList.contains('shut')) show('panel', true);
    draw(); alarm();
  });
  $('ways').hidden = false;
  // 换了配色就换成那一家的车
  new MutationObserver(() => { chosen = whose = 0; all = false; toast = ''; draw(); show('banner', false); }).observe(document.documentElement, { attributeFilter: ['data-skin'] });
  // 另外两家的车图等页面载入完再读，换过去时不会空一下
  addEventListener('load', () => { for (const car of Object.values(garage).flat()) new Image().src = img + car.pic; });
  draw();
}
