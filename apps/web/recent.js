/* 首页要另外去读的：车现在的情况、免费换电还剩几次、最近动态、本月用车、账号里的每辆车 */
import { english, locale, t } from './i18n.js';
import { may } from './access.js';
import { carFacts, freeSwaps, parkedAt, stateLine } from './car-status.js';
import { chargePlan, planTones } from './dispatch.js';
import { carLabel, rows } from './garage.js';
import { createApi, importView, make, socText } from './modules/core.js';
import { pageFromHash } from './nav.js';

const DAY = 864e5;
const dayOf = ts => new Date(ts + 288e5).toISOString().slice(0, 10);
const shortDay = day => Number(day.slice(5, 7)) + '/' + Number(day.slice(8));
const number = value => value.toLocaleString(locale, { maximumFractionDigits: 1 });
function money(value) {
  const cents = Math.round(value * 100);
  return '¥' + (cents / 100).toLocaleString(locale, { minimumFractionDigits: cents % 100 ? 2 : 0 });
}
const join = parts => parts.filter(Boolean).join(' · ');

function daysAgo(ts, now) {
  const [day, today] = [dayOf(ts), dayOf(now)];
  const days = Math.round((Date.parse(today) - Date.parse(day)) / DAY);
  if (days < 7) return days <= 0 ? t`今天` : days === 1 ? t`昨天` : t`${days} 天前`;
  return (day.slice(0, 4) === today.slice(0, 4) ? '' : day.slice(0, 4) + '/') + shortDay(day);
}

const clock = ts => new Date(ts + 288e5).toISOString().slice(11, 16);
/** 两行：什么时候开的；从哪到哪、多远、用了多少电 */
function lastDrive(drive, now) {
  if (!drive) return [[t`上次行程`, t`还没有记录`]];
  const used = drive.startSoc == null || drive.endSoc == null ? 0 : drive.startSoc - drive.endSoc;
  const ends = [drive.startPlace || drive.startAddress, drive.endPlace || drive.endAddress];
  const at = drive.startAt && drive.endAt ? `${daysAgo(drive.startAt, now)} ${clock(drive.startAt)}–${clock(drive.endAt)}` : '—';
  return [[t`上次行程`, at],
    [!ends.every(Boolean) ? t`里程和耗电` : ends[0] === ends[1] ? ends[0] : ends.join(' → '),
      join([number(drive.distanceKm) + ' km', used > 0 && t`耗电 ${number(used)}%`])]];
}

function lastEnergy(session, now) {
  if (!session) return [t`上次补能`, t`还没有记录`];
  const charge = session.kind === 'charge';
  const hasEnergy = session.energySource === 'order' ? session.energyKwh != null : session.energyKwh > 0;
  return [charge ? t`上次充电` : t`上次换电`, join([daysAgo(session.startAt, now),
    hasEnergy && number(session.energyKwh) + ' kWh', session.cost != null && money(session.cost)])];
}

function monthOf(stats, now) {
  const month = dayOf(now).slice(0, 7);
  const total = stats.months.find(row => row.month === month);
  const bills = stats.bills.filter(bill => bill.day.startsWith(month));
  // 旧版服务器不在 bills 里列出按行程推算的充电，那些没有花费
  const estimated = (total?.chargeEstimatedCount ?? 0) - bills.filter(bill => bill.estimated).length;
  const count = bills.length + estimated;
  const unknown = bills.filter(bill => bill.cost === null).length + estimated;
  const first = stats.days.find(row => row.driveCount > 0)?.day;
  // 行程不是从月初开始记的，标明从哪天起；换电来自订单，整月都有
  const late = first?.startsWith(month) && Number(first.slice(8)) > 2;
  // 以前的充电要读完那时的行程才能推算，没读完时只从这一天算起
  const since = stats.chargesSince ?? stats.recordedSince;
  const charged = since?.startsWith(month) && Number(since.slice(8)) > 2 ? t`（${shortDay(since)} 起）` : '';
  return [
    [late ? t`${shortDay(first)} 起行驶` : t`行驶里程`, total?.driveCount ? t`${number(total.driveDistanceKm)} km · ${total.driveCount} 次` : t`还没有行程`],
    [t`充电和换电`, join([total?.chargeCount > 0 && t`充电 ${(total.chargeEstimatedCount ? t`约 ${number(Math.round(total.chargeEnergyKwh))} kWh` : t`${total.chargeCount} 次`)}${charged}`, total?.swapCount > 0 && t`换电 ${total.swapCount} 次`]) || t`还没有`],
    [t`补能花费`, count && unknown === count ? t`未记录`
      : join([money((total?.chargeCost ?? 0) + (total?.swapCost ?? 0)), unknown > 0 && (estimated || bills.some(bill => bill.estimated) ? t`有些未记录` : t`${unknown} 次未记录`)])],
  ];
}

/** 每辆车的电量，给「选择车辆」用；没读到的不在里面 */
export async function readCharges() {
  const tray = await createApi({ vehicleKey: key })('/api/tray').catch(() => null);
  return new Map((tray?.cars ?? []).filter(car => car.status?.soc_status?.soc != null).map(car => [car.id, socText(car.status.soc_status.soc)]));
}

function carRows(tray, settings) {
  const cars = tray.account.cars;
  return chargePlan(cars, tray.cars ?? [], settings).map(row => {
    const car = cars.find(item => item.id === row.id);
    const idle = car.expired ? t`已停止更新` : car.paused ? t`已暂停` : t`没有车况`;
    return { name: carLabel(car, cars), tag: row.tag === t`不排序` ? idle : row.tag, tone: planTones[row.tag] ?? '',
      value: row.soc === null ? '—' : join([socText(row.soc) + '%', row.km !== null && Math.round(row.km) + ' km']) };
  });
}

/** 最近动态、本月用车和每辆车要显示的文字。data 里还没读到的是 undefined，读取失败的是 null。 */
export function recentView(session, data, now) {
  const { dispatch, tray, drives, energy, stats } = data;
  const read = (values, show) => values.includes(null) ? t`读取失败` : values.includes(undefined) ? '…' : show();
  const vehicles = session.vehicles;
  const month = stats && monthOf(stats, now);
  const wait = read([stats], () => '');
  return {
    latest: [
      ...drives ? lastDrive(drives[0], now) : [[t`上次行程`, read([drives], () => '')]],
      energy ? lastEnergy(energy[0], now) : [t`上次补能`, read([energy], () => '')],
    ],
    month: month ?? [[t`行驶里程`, wait], [t`充电和换电`, wait], [t`补能花费`, wait]],
    title: t`我的${(!english && '两三四五六七八九十'[vehicles.length - 2] || ' ' + vehicles.length + ' ')}辆车`,
    cars: vehicles.length < 2 ? []
      : dispatch && tray ? carRows(tray, dispatch.settings)
        : vehicles.map(car => ({ name: carLabel(car, vehicles), tag: '', tone: '', value: read([dispatch, tray], () => '') })),
  };
}

let shown;
let data = {};
let key = '';
let sample;
let loadedAt = 0;
let request = 0;
let drawn = '';
let drawnFacts = '';

function drawImport(progress) {
  const card = document.getElementById('import');
  const view = importView(progress);
  card.hidden = !view;
  card.replaceChildren(...!view ? [] : [
    make('header', {}, make('h2', { id: 'import-title', text: t`正在导入以前的记录` }), make('span', { text: view.left })),
    make('p', { text: view.note }),
    make('ol', {}, view.steps.map((step, i) => make('li', {}, step.name, make('span', { text: step.state }),
      i === 3 && view.share !== null ? make('progress', { max: 1, value: view.share, 'aria-label': step.name }) : null))),
  ]);
}

/** 车名下面在做什么、停在哪里，和下面一排六项车况、免费换电。还没读到的写“…” */
function drawStatus() {
  const get = id => document.getElementById(id);
  const { vehicle } = data;
  const car = shown.vehicles.find(({ selected }) => selected);
  get('drive-state').textContent = vehicle === null ? t`读取失败` : stateLine(vehicle);
  const place = parkedAt(vehicle, data.dispatch?.cars.find(({ id }) => id === car?.id));
  const link = get('parked-at');
  link.hidden = !place;
  if (place) [link.textContent, link.href] = [place.text, place.href];
  const facts = carFacts(vehicle, car?.paused);
  const written = JSON.stringify([vehicle === undefined, facts]);
  if (drawnFacts !== written) {
    drawnFacts = written;
    rows('facts', facts.map(({ label, value }) => [label, vehicle === undefined ? '…' : value]));
    for (const [i, { warn }] of facts.entries()) get('facts').children[i].classList.toggle('warn', warn);
  }
  const swaps = freeSwaps(data.archive?.perk, car?.paused);
  const line = get('free-swaps');
  line.hidden = !swaps;
  if (swaps) {
    [line.children[0].textContent, line.children[1].textContent] = [swaps.label, swaps.value];
    line.classList.toggle('warn', swaps.warn);
  }
}

function draw() {
  drawStatus();
  const view = recentView(shown, data, Date.now());
  const signature = JSON.stringify(view);
  if (drawn === signature) return;
  drawn = signature;
  const get = id => document.getElementById(id);
  rows('latest', view.latest);
  rows('month', view.month);
  get('cars').hidden = !view.cars.length;
  get('cars-title').textContent = view.title;
  rows('car-list', view.cars.map(car => [car.name, car.value]));
  for (const [i, row] of [...get('car-list').children].entries()) {
    const { tag, tone } = view.cars[i];
    if (!tag) continue;
    const label = document.createElement('span');
    label.className = 'plan-tag';
    label.dataset.tone = tone;
    label.textContent = tag;
    row.firstElementChild.after(label);
  }
}

async function load() {
  const id = ++request;
  const api = createApi({ vehicleKey: key });
  const read = (path, name) => api(path).then(body => body[name], () => null);
  // 只看车况的访客没有最近动态和本月用车
  const all = may('all');
  const keep = values => { for (const [name, value] of Object.entries(values)) data[name] = (value || null) ?? data[name] ?? null; };
  // 车况先写出来，不等后面几项
  const now = api('/data/vehicle.json').catch(() => null).then(vehicle => {
    if (id !== request) return;
    keep({ vehicle });
    drawStatus();
  });
  const [progress, dispatch, tray, drives, energy, stats, archive] = await Promise.all([
    all && api('/api/import-progress').catch(() => null),
    read('/api/dispatch', 'dispatch'), api('/api/tray').catch(() => null), all && read('/api/drives?limit=1', 'drives'),
    all && read('/api/energy-sessions?limit=1', 'sessions'), all && read('/api/statistics', 'statistics'),
    all && read('/api/swap-archive', 'archive'),
  ]);
  if (id !== request) return;
  if (progress) drawImport(progress.progress);
  // 这次没读到的继续用上次的
  keep({ dispatch, tray, drives, energy, stats, archive });
  await now;
  if (id === request) draw();
}

let result;
/** 换车、有新采样、登录状态变了、从别的页面回来或过了一分钟就重新读取；不在首页时不读 */
export function renderRecent(session = shown) {
  shown = session;
  if (!session?.verification?.reading) return;
  if (pageFromHash(location.hash) !== 'home') { loadedAt = 0; return; }
  if (key !== session.workspaceKey) {
    key = session.workspaceKey;
    data = {};
    loadedAt = 0;
  }
  if (result !== session.result) loadedAt = 0;
  result = session.result;
  draw();
  if (sample === session.verification.at && Date.now() - loadedAt < 60_000) return;
  sample = session.verification.at;
  loadedAt = Date.now();
  void load();
}
