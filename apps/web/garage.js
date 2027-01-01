import { locale, t } from './i18n.js';
import { chargeEnd, socText } from './modules/core.js';
const get = id => document.getElementById(id);
const models = new Set(['EC6', 'EC7', 'ES6', 'ES8', 'ES9', 'ET5', 'ET5T', 'ET7', 'ET9', 'L60', 'L80', 'L90', 'Firefly']);
const positions = [t`左前`, t`右前`, t`左后`, t`右后`];
const driving = [t`状态未知`, t`行驶中`, t`已驻车`, t`充电中`, t`换电中`];
const charging = [t`未充电`, t`充电中`, t`充电完成`, t`充电故障`];
const numbers = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });
const amount = (value, unit) => value == null ? '—' : numbers.format(value) + unit;
const closed = flag => flag == null ? '—' : flag ? t`已关闭` : t`已开启`;
const lock = flag => flag == null ? '—' : flag ? t`已锁车` : t`未锁车`;
const picture = model => models.has(model) ? '/cars/' + model + '.webp' : null;
/** NIO's picture of the car itself, or the model's picture when there is none or it fails to load. */
function drawCar(car, small, missing) {
  const image = new Image();
  const model = picture(car?.model);
  const sources = [car?.image && car.image + (small ? '&size=small' : ''), model && (small ? model.replace('.webp', '-small.webp') : model)]
    .filter(Boolean);
  if (!sources.length) return null;
  image.onerror = () => {
    sources.shift();
    if (sources.length) image.src = sources[0];
    else if (image.isConnected) missing(image);
  };
  image.fetchPriority = small ? 'low' : 'high';
  image.src = sources[0];
  return image;
}
let lastList = '';
let lastReading;
let lastCar;
let lastSample;
let refreshFeedback;
let reading;

/* 可以切换到的车：{ car, name, state, old } */
let choices = [];
let marked;
/* 现在这一页能不能把所有车合在一起看 */
let joins = false;
const alone = t`这一页只看单台车`;

/** 标出选中的车，'all' 是所有车；点击后先标出，不等服务端回应 */
export function markVehicle(key, joined = joins) {
  marked = key;
  joins = joined;
  get('car-name').textContent = key === 'all' ? t`所有车` : choices.find(({ car }) => car.key === key)?.name ?? t`选择车辆`;
  for (const card of get('car-cards').children) card.setAttribute('aria-pressed', String(card.dataset.key === key));
  const list = get('vehicles');
  for (const button of list.querySelectorAll('button')) {
    const selected = button.dataset.key === key;
    if (selected && list.scrollWidth > list.clientWidth && button.getAttribute('aria-pressed') !== 'true') {
      list.scrollLeft += button.getBoundingClientRect().left - list.getBoundingClientRect().left
        - (list.clientWidth - button.clientWidth) / 2;
    }
    button.setAttribute('aria-pressed', String(selected));
    if (button.dataset.key !== 'all') continue;
    button.disabled = !joins;
    button.title = joins ? '' : alone;
  }
}

/** 选车栏上的「所有车」，账号里有几辆车时才有 */
const listsEvery = () => choices.filter(({ old }) => !old).length > 1;
function everyButton(...content) {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'every';
  button.dataset.key = 'all';
  button.append(...content);
  return button;
}
const textIn = (tag, text) => Object.assign(document.createElement(tag), { textContent: text });

/** 车型能分清就用车型，同款的用车名，再重名就编号 */
export function carLabel(car, cars) {
  const same = cars.filter(item => item.model === car.model);
  const duplicates = same.filter(item => item.name === car.name);
  const title = same.length === 1 && car.model ? car.model : car.name;
  return duplicates.length > 1 ? title + ' · ' + (duplicates.indexOf(car) + 1) : title;
}

/* 「我的ES9」写成「我的 ES9」 */
const spaced = name => name.replace(/([一-鿿])(E[SCTLP]\d)/i, '$1 $2');
/** 手机顶部和「选择车辆」里有地方写全名；同款又重名的照样编号 */
export function fullName(car, cars) {
  const label = carLabel(car, cars);
  return spaced(label === car.model ? car.name : label);
}

/** 老伙伴的名字，没起名的就叫老伙伴 */
export function companionLabel(car, cars, label = carLabel) {
  const named = cars.map(item => ({ ...item, name: item.name || t`老伙伴` }));
  return label(named[cars.indexOf(car)], named);
}
/* 自己起的名字里有车型时，按那个车型配图 */
const modelIn = name => name?.toUpperCase().match(/E[SCT]\dT?|L[689]0/)?.[0];
const drawCompanion = car => drawCar({ ...car, model: car.model ?? modelIn(car.name) }, true, broken => broken.remove());

/** 切换栏里的老伙伴：平时不列，正在看的那位才出现，方便切回来；账号下没有车了就都列出来 */
export const shownCompanions = (cars, companions, key) => (cars.length ? companions.filter(car => car.key === key) : companions);

function renderVehicles(cars, companions, shown) {
  const list = get('vehicles');
  const former = shownCompanions(cars, companions, shown);
  const signature = JSON.stringify([...cars, null, ...former].map(car => car && [car.key, car.name, car.model, car.image, car.paused, car.expired]));
  if (lastList !== signature) {
    lastList = signature;
    list.replaceChildren();
    choices = [...cars.map(car => ({ car, name: fullName(car, cars), state: car.expired ? t`已停止更新` : car.paused ? t`已暂停` : '' })),
      ...former.map(car => ({ car, name: companionLabel(car, companions, fullName), state: car.name ? t`老伙伴` : '', old: true }))];
    // 只有一辆车时没有可切换的
    get('car-switch').hidden = !former.length && cars.length < 2;
    if (listsEvery()) list.append(everyButton(textIn('span', t`所有车`)));
    for (const { car, old } of choices) {
      const button = document.createElement('button');
      button.dataset.key = car.key;
      if (old) button.className = 'former';
      const image = old ? drawCompanion(car) : drawCar(car, true, broken => broken.remove());
      if (image) {
        image.alt = '';
        button.append(image);
      }
      const label = document.createElement('span');
      label.textContent = old ? companionLabel(car, companions) : carLabel(car, cars);
      if (car.paused) label.textContent += car.expired ? t` · 已停止更新` : t` · 已暂停`;
      button.title = old ? t`老伙伴${(car.name ? t`：${car.name}` : '')}` : car.name;
      button.append(label);
      list.append(button);
    }
  }
  markVehicle(shown);
}

/** 手机上点车名打开，一辆车一张卡片，和蔚来 APP 的「选择车辆」一样。charges 是每辆车的电量，读到后才写上 */
export function openCarSheet(charges) {
  const sheet = get('car-sheet');
  get('car-cards').replaceChildren(...choices.map(({ car, name, state, old }) => {
    const card = document.createElement('button');
    card.type = 'button';
    card.dataset.key = car.key;
    const text = document.createElement('span');
    const title = document.createElement('strong');
    title.textContent = name;
    const note = document.createElement('small');
    note.textContent = state;
    if (!state) void charges.then(all => { if (all.has(car.id)) note.textContent = t`电量 ${all.get(car.id)}%`; });
    text.append(title, note);
    card.append(text);
    const image = old ? drawCompanion(car) : drawCar(car, false, broken => broken.remove());
    if (image) {
      image.alt = '';
      card.append(image);
    }
    return card;
  }));
  if (listsEvery()) {
    const text = document.createElement('span');
    text.append(textIn('strong', t`所有车`), textIn('small', joins ? t`${choices.filter(({ old }) => !old).length} 辆车合在一起看` : alone));
    const card = everyButton(text);
    card.disabled = !joins;
    get('car-cards').prepend(card);
  }
  markVehicle(marked);
  sheet.showModal();
  sheet.querySelector('[aria-pressed=true]')?.scrollIntoView({ block: 'nearest' });
}

export function rows(id, entries) {
  const section = get(id);
  section.replaceChildren();
  for (const [label, value] of entries) {
    const row = document.createElement('div');
    const title = document.createElement('dt');
    title.textContent = label;
    const reading = document.createElement('dd');
    reading.textContent = value;
    row.append(title, reading);
    section.append(row);
  }
}

function renderOpenings(r) {
  const openDoors = r.doorsClosed.filter(value => value === false).length;
  const openWindows = r.windows.filter(value => value > 0).length;
  const complete = !r.doorsClosed.includes(null) && !r.windows.includes(null);
  const summary = get('opening-state');
  const warnings = [];
  if (openDoors) warnings.push(t`${openDoors} 扇门开启`);
  if (openWindows) warnings.push(t`${openWindows} 扇窗开启`);
  summary.classList.toggle('error', warnings.length > 0);
  summary.textContent = warnings.join(t`、`) || (complete ? t`全部关闭` : t`状态不全`);
  rows('opening-details', positions.map((label, i) => {
    const window = r.windows[i];
    const status = window == null ? '—' : window === 0 ? t`已关闭` : t`开启 ${amount(window, '%')}`;
    return [label, t`门${closed(r.doorsClosed[i])} · 窗${status}`];
  }));
}

/* 大字显示哪个续航，存在这台设备上；没选过时显示 CLTC */
const RANGE = 'nio-home-range';
let estimated;
function showsEstimate() {
  try { estimated ??= localStorage.getItem(RANGE) === 'estimated'; } catch { /* 这次打开仍然能切换 */ }
  return estimated ?? false;
}
export function switchRange() {
  estimated = !showsEstimate();
  try { localStorage.setItem(RANGE, estimated ? 'estimated' : 'cltc'); } catch { /* 这次打开仍然生效 */ }
  if (reading) renderBattery(reading);
}

/** 大字显示的续航和放在下面的另一个；车辆只给了一个时就显示那一个，不能切换 */
export function rangeView(r, wantsEstimate = showsEstimate()) {
  const both = [[t`CLTC 续航`, r.range], [t`实估续航`, r.actualRange]];
  if (wantsEstimate) both.reverse();
  const [shown, other] = both.filter(([, km]) => km != null);
  return { shown, other };
}

function renderBattery(r) {
  const { shown, other } = rangeView(r);
  const button = get('range-switch');
  button.hidden = !shown;
  button.disabled = !other;
  button.title = other ? t`切换到 ${other[0]}` : '';
  get('range').textContent = amount(shown?.[1], '');
  get('range-label').textContent = shown?.[0] ?? '';
  const battery = [[t`充电状态`, charging[r.charge] ?? '—']];
  if (other) battery.push([other[0], amount(other[1], ' km')]);
  battery.push([t`总里程`, amount(r.mileage, ' km')]);
  if (r.charge === 1) battery.push([t`充电功率`, amount(r.power == null ? null : r.power / 1000, ' kW')]);
  const full = chargeEnd(r.charge === 1, r.minutesLeft, r.sampledAt);
  if (full) battery.push([t`预计充满`, full]);
  rows('battery-info', battery);
}

function renderReadings(r) {
  reading = r;
  get('soc').textContent = socText(r.soc);
  get('battery').value = r.soc;
  renderBattery(r);
  get('drive-state').textContent = [r.upgrading ? t`升级中` : driving[r.state === 3 && r.charge != null && r.charge !== 1 ? 2 : r.state], r.locked == null ? '' : lock(r.locked)]
    .filter(Boolean).join(' · ');
  renderOpenings(r);
  rows('security', [[t`尾门`, closed(r.trunkClosed)], [t`前舱盖`, closed(r.hoodClosed)]]);
  rows('cabin', [
    [t`车内温度`, amount(r.inside, ' °C')], [t`车外温度`, amount(r.outside, ' °C')],
    [t`空调`, r.climate == null ? '—' : r.climate ? t`已开启‖空调` : t`已关闭‖空调`],
  ]);
  get('pressure-group').hidden = r.pressures.every(value => value == null);
  if (!get('pressure-group').hidden) {
    rows('pressures', positions.map((label, index) => [label, amount(r.pressures[index], ' bar')]));
  }
}

export function renderGarage(session, busy, time, wantedCar, companion) {
  const cars = session.vehicles;
  const car = cars.find(item => item.selected);
  const check = session.verification;
  const data = check?.reading;
  renderVehicles(cars, (session.companions ?? []).filter(item => !item.hidden), wantedCar || companion?.key || car?.key);
  const looks = [car?.model, car?.image].join(' ');
  if (lastCar !== car?.key || get('vehicle-art').dataset.looks !== looks) {
    lastCar = car?.key;
    lastSample = undefined;
    get('openings').open = false;
    const frame = get('vehicle-art');
    frame.replaceChildren();
    frame.dataset.looks = looks;
    const art = drawCar(car, false, () => { frame.hidden = true; });
    frame.hidden = !art;
    if (art) {
      art.id = 'model';
      art.alt = t`蔚来 ${(car.model || car.name)}`;
      frame.append(art);
    }
  }
  const title = car ? spaced(car.name) : t`我的车辆`;
  get('vehicle-name').textContent = title;
  document.title = title + ' · NIO Mate';
  get('energy').hidden = get('drive-state').hidden = get('instruments').hidden = !data;
  get('empty').hidden = Boolean(data);
  // 旧版服务器没有报警；暂停的车读数是旧的，不据此提示
  const warnings = (!car?.paused && data?.warnings) || [];
  get('car-warnings').hidden = !warnings.length;
  get('car-warnings').textContent = warnings.length ? t`车辆报警：${warnings.join(t`、`)}` : '';
  if (busy) clearTimeout(refreshFeedback);
  get('refresh-label').textContent = busy ? t`正在更新…` : t`刷新车况`;
  get('dashboard').setAttribute('aria-busy', String(busy));
  // 登录失效后读不到新的车况
  get('verify').hidden = session.result === 'reauth';
  if (!data) {
    lastReading = undefined;
    get('sample').textContent = '';
    const former = !car && session.companions?.some(item => !item.hidden);
    const missing = former ? t`账号下现在没有车，点上面的车名看以前的记录。` : check?.status === 'no-cars' ? t`当前账号下没有可用车辆。` : car?.expired ? t`还没有保存过这辆车的车况。` : t`暂时无法读取车况，请刷新或切换车辆。`;
    get('empty').textContent = busy ? t`正在读取车辆…` : missing;
    return;
  }
  const source = check.stale || car.expired ? t`上次车况` : check.source === 'widget' ? t`小组件` : t`实时车况`;
  const stamp = data.sampledAt ? t`采样于 ${time(data.sampledAt)}` : (check.stale ? t`更新失败于 ` : t`读取于 `) + time(check.at);
  get('sample').textContent = source + ' · ' + stamp;
  const signature = car.key + ':' + check.at;
  if (lastReading !== signature) {
    clearTimeout(refreshFeedback);
    if (lastSample && data.sampledAt && !busy) {
      get('refresh-label').textContent = data.sampledAt > lastSample ? t`车况已更新` : t`暂无新数据`;
      refreshFeedback = setTimeout(() => { get('refresh-label').textContent = t`刷新车况`; }, 3500);
    }
    lastSample = data.sampledAt;
    lastReading = signature;
    renderReadings(data);
  }
}
