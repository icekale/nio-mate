import { chargeEnd, socText } from './modules/core.js';
const get = id => document.getElementById(id);
const models = new Set(['EC6', 'EC7', 'ES6', 'ES8', 'ES9', 'ET5', 'ET5T', 'ET7', 'ET9', 'L60', 'L80', 'L90', 'Firefly']);
const positions = ['左前', '右前', '左后', '右后'];
const driving = ['状态未知', '行驶中', '已驻车', '充电中', '换电中'];
const charging = ['未充电', '充电中', '充电完成', '充电故障'];
const numbers = new Intl.NumberFormat('zh-CN', { maximumFractionDigits: 1 });
const amount = (value, unit) => value == null ? '—' : numbers.format(value) + unit;
const closed = flag => flag == null ? '—' : flag ? '已关闭' : '已开启';
const lock = flag => flag == null ? '—' : flag ? '已锁车' : '未锁车';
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

/** 标出选中的车；点击后先标出，不等服务端回应 */
export function markVehicle(key) {
  const list = get('vehicles');
  for (const button of list.querySelectorAll('button')) {
    const selected = button.dataset.key === key;
    if (selected && list.scrollWidth > list.clientWidth && button.getAttribute('aria-pressed') !== 'true') {
      list.scrollLeft += button.getBoundingClientRect().left - list.getBoundingClientRect().left
        - (list.clientWidth - button.clientWidth) / 2;
    }
    button.setAttribute('aria-pressed', String(selected));
  }
}

/** 车型能分清就用车型，同款的用车名，再重名就编号 */
export function carLabel(car, cars) {
  const same = cars.filter(item => item.model === car.model);
  const duplicates = same.filter(item => item.name === car.name);
  const title = same.length === 1 && car.model ? car.model : car.name;
  return duplicates.length > 1 ? title + ' · ' + (duplicates.indexOf(car) + 1) : title;
}

/** 老伙伴的名字，没起名的就叫老伙伴 */
export function companionLabel(car, cars) {
  const named = cars.map(item => ({ ...item, name: item.name || '老伙伴' }));
  return carLabel(named[cars.indexOf(car)], named);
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
    for (const car of [...cars, ...former]) {
      const old = former.includes(car);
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
      if (car.paused) label.textContent += car.expired ? ' · 已停止更新' : ' · 已暂停';
      button.title = old ? '老伙伴' + (car.name ? '：' + car.name : '') : car.name;
      button.append(label);
      list.append(button);
    }
  }
  markVehicle(shown);
}

const month = at => new Date(at + 288e5).toISOString().slice(0, 7).replace('-', '/');
let lastFormer = '';
/** 「我的账号」里的老伙伴，点一位就去看它的记录 */
export function renderCompanions(companions) {
  const signature = JSON.stringify(companions.map(car => [car.key, car.name, car.model, car.image, car.firstAt, car.lastAt]));
  if (lastFormer === signature) return;
  lastFormer = signature;
  get('companions').hidden = !companions.length;
  get('companion-list').replaceChildren(...companions.map(car => {
    const button = document.createElement('button');
    button.type = 'button';
    button.dataset.key = car.key;
    const image = drawCompanion(car);
    if (image) image.alt = '';
    const label = document.createElement('span');
    label.textContent = car.name ? companionLabel(car, companions) : '还没起名字';
    const time = document.createElement('small');
    time.textContent = month(car.firstAt) + ' – ' + month(car.lastAt);
    button.append(...[image, label, time].filter(Boolean));
    return button;
  }));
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
  if (openDoors) warnings.push(openDoors + ' 扇门开启');
  if (openWindows) warnings.push(openWindows + ' 扇窗开启');
  summary.classList.toggle('error', warnings.length > 0);
  summary.textContent = warnings.join('、') || (complete ? '全部关闭' : '状态不全');
  rows('opening-details', positions.map((label, i) => {
    const window = r.windows[i];
    const status = window == null ? '—' : window === 0 ? '已关闭' : '开启 ' + amount(window, '%');
    return [label, '门' + closed(r.doorsClosed[i]) + ' · 窗' + status];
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
  const both = [['CLTC 续航', r.range], ['实估续航', r.actualRange]];
  if (wantsEstimate) both.reverse();
  const [shown, other] = both.filter(([, km]) => km != null);
  return { shown, other };
}

function renderBattery(r) {
  const { shown, other } = rangeView(r);
  const button = get('range-switch');
  button.hidden = !shown;
  button.disabled = !other;
  button.title = other ? '切换到 ' + other[0] : '';
  get('range').textContent = amount(shown?.[1], '');
  get('range-label').textContent = shown?.[0] ?? '';
  const battery = [['充电状态', charging[r.charge] ?? '—']];
  if (other) battery.push([other[0], amount(other[1], ' km')]);
  battery.push(['总里程', amount(r.mileage, ' km')]);
  if (r.charge === 1) battery.push(['充电功率', amount(r.power == null ? null : r.power / 1000, ' kW')]);
  const full = chargeEnd(r.charge === 1, r.minutesLeft, r.sampledAt);
  if (full) battery.push(['预计充满', full]);
  rows('battery-info', battery);
}

function renderReadings(r) {
  reading = r;
  get('soc').textContent = socText(r.soc);
  get('battery').value = r.soc;
  renderBattery(r);
  get('drive-state').textContent = [r.upgrading ? '升级中' : driving[r.state === 3 && r.charge != null && r.charge !== 1 ? 2 : r.state], r.locked == null ? '' : lock(r.locked)]
    .filter(Boolean).join(' · ');
  renderOpenings(r);
  rows('security', [['尾门', closed(r.trunkClosed)], ['前舱盖', closed(r.hoodClosed)]]);
  rows('cabin', [
    ['车内温度', amount(r.inside, ' °C')], ['车外温度', amount(r.outside, ' °C')],
    ['空调', r.climate == null ? '—' : r.climate ? '已开启' : '已关闭'],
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
      art.alt = '蔚来 ' + (car.model || car.name);
      frame.append(art);
    }
  }
  const title = car ? car.name.replace(/([一-鿿])(E[SCTLP]\d)/i, '$1 $2') : '我的车辆';
  get('vehicle-name').textContent = title;
  document.title = title + ' · NIO Mate';
  get('energy').hidden = get('drive-state').hidden = get('instruments').hidden = !data;
  get('empty').hidden = Boolean(data);
  // 旧版服务器没有报警；暂停的车读数是旧的，不据此提示
  const warnings = (!car?.paused && data?.warnings) || [];
  get('car-warnings').hidden = !warnings.length;
  get('car-warnings').textContent = warnings.length ? '车辆报警：' + warnings.join('、') : '';
  if (busy) clearTimeout(refreshFeedback);
  get('refresh-label').textContent = busy ? '正在更新…' : '刷新车况';
  get('dashboard').setAttribute('aria-busy', String(busy));
  // 登录失效后读不到新的车况
  get('verify').hidden = session.result === 'reauth';
  if (!data) {
    lastReading = undefined;
    get('sample').textContent = '';
    const former = !car && session.companions?.some(item => !item.hidden);
    const missing = former ? '账号下现在没有车，点上面的车名看以前的记录。' : check?.status === 'no-cars' ? '当前账号下没有可用车辆。' : car?.expired ? '还没有保存过这辆车的车况。' : '暂时无法读取车况，请刷新或切换车辆。';
    get('empty').textContent = busy ? '正在读取车辆…' : missing;
    return;
  }
  const source = check.stale || car.expired ? '上次车况' : check.source === 'widget' ? '小组件' : '实时车况';
  const stamp = data.sampledAt ? '采样于 ' + time(data.sampledAt) : (check.stale ? '更新失败于 ' : '读取于 ') + time(check.at);
  get('sample').textContent = source + ' · ' + stamp;
  const signature = car.key + ':' + check.at;
  if (lastReading !== signature) {
    clearTimeout(refreshFeedback);
    if (lastSample && data.sampledAt && !busy) {
      get('refresh-label').textContent = data.sampledAt > lastSample ? '车况已更新' : '暂无新数据';
      refreshFeedback = setTimeout(() => { get('refresh-label').textContent = '刷新车况'; }, 3500);
    }
    lastSample = data.sampledAt;
    lastReading = signature;
    renderReadings(data);
  }
}
