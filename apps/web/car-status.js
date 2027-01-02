/* 车现在的情况怎么写：在做什么、六项车况、停在哪里、免费换电还剩几次。网页首页、Mac 应用的概览、菜单栏面板和全部车况共用 */
import { locale, t } from './i18n.js';
import { standingText } from './dispatch.js';
import { chargeEnd } from './modules/core.js';

const DASH = '—';
const read = (block, key) => {
  const value = block?.[key];
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
};
const statusOf = data => data?.data?.status ?? {};

const doorKeys = [['door_ajar_front_left_status', t`左前门`], ['door_ajar_front_right_status', t`右前门`],
  ['door_ajar_rear_left_status', t`左后门`], ['door_ajar_rear_right_status', t`右后门`],
  ['tailgate_ajar_status', t`尾门`], ['engine_hood_ajar_status', t`前舱盖`]];
const windowKeys = [['win_front_left_posn', t`左前窗`], ['win_front_right_posn', t`右前窗`],
  ['win_rear_left_posn', t`左后窗`], ['win_rear_right_posn', t`右后窗`], ['sun_roof_posn', t`天窗`]];

/** 车窗和天窗开了多少（0–100）；没有上报，或更大的值（车不知道）时为 null */
export function windowOpen(block, key) {
  const value = read(block, key);
  return value === null || value > 100 ? null : value;
}

/** 没关好的门窗；这辆车没有上报时为 null */
export function openings(data) {
  const { door_status: doors, window_status: windows } = statusOf(data);
  const among = (keys, value, open) => {
    const known = keys.filter(([key]) => value(key) !== null);
    return known.length ? known.filter(([key]) => open(value(key))).map(([, label]) => label) : null;
  };
  return {
    doors: among(doorKeys, key => read(doors, key), value => value !== 1),
    windows: among(windowKeys, key => windowOpen(windows, key), value => value > 0),
  };
}

/** 报了的那几项里，有没有漏掉的门窗。天窗不算：有的车没有能开的天窗 */
function missing(data) {
  const { door_status: doors, window_status: windows } = statusOf(data);
  const part = values => values.includes(null) && values.some(value => value !== null);
  return part(doorKeys.map(([key]) => read(doors, key)))
    || part(windowKeys.filter(([key]) => key !== 'sun_roof_posn').map(([key]) => windowOpen(windows, key)));
}

/** 车机上正在显示的报警，用蔚来的文字；没有读到时为 null */
export function carWarnings(data) {
  const alarm = data?.data?.alarm;
  if (!Array.isArray(alarm)) return null;
  return [...new Set(alarm.flatMap(({ wti_info: info }) => info?.app_display?.trim() || info?.description?.trim() || []))];
}

export const chargeStateLabel = state => ({ 0: t`未充电`, 1: t`充电中`, 2: t`充电完成`, 3: t`充电故障` })[state] ?? t`状态 ${state}`;

/** 换电和安装新软件时蔚来都返回 4；`fota` 为 3（准备安装）或 4（正在安装）时是升级。
    停车后蔚来有时一直返回 3，没有在充电时按已驻车显示 */
export function vehicleStateLabel(state, charge, fota) {
  if (state === 4 && (fota === 3 || fota === 4)) return t`升级中`;
  if (state === 3 && charge != null && charge !== 1) return t`已驻车`;
  return { 0: t`未知`, 1: t`行驶中`, 2: t`已驻车`, 3: t`充电中`, 4: t`换电中` }[state] ?? t`状态 ${state}`;
}

/** 蔚来 API charging_power 单位为 W，展示为 kW */
export function formatChargingPowerKw(watts) {
  if (watts == null || !Number.isFinite(watts)) return DASH;
  return `${Math.round(watts / 100) / 10} kW`;
}

/** 温度最多一位小数；ES9 会返回 11.665751 这样的读数 */
export const degrees = (value, unit = '°') =>
  typeof value === 'number' && Number.isFinite(value) ? `${Math.round(value * 10) / 10}${unit}` : DASH;

/** 四个轮胎的胎压（bar）和胎温。没有上报或为 0 时是 null；界限和胎压提醒的默认值一样 */
export function tyreReadings(block) {
  return [[t`左前`, 'front_left'], [t`右前`, 'front_right'], [t`左后`, 'rear_left'], [t`右后`, 'rear_right']].map(([label, side]) => {
    const press = read(block, `${side}_wheel_press_bar`) || null;
    const temp = press === null ? null : read(block, `${side}_wheel_temp`);
    const [low, high, hot] = [press !== null && press < 2.2, press !== null && press > 3.4, temp !== null && temp > 75];
    return { label, press, temp, low, high, hot, warn: low || high || hot };
  });
}

/** 车现在在做什么：“已驻车 · 未充电”，充电时加上功率和几点充满 */
export function stateLine(data) {
  const { exterior_status: exterior, soc_status: battery, fota_status: fota } = statusOf(data);
  const [state, charge] = [read(exterior, 'vehicle_state'), read(battery, 'charge_state')];
  // 行驶和换电时不用再写“未充电”；充电时两边都是“充电中”
  const charging = charge === null || state === 1 || state === 4 ? '' : chargeStateLabel(charge);
  const power = charge === 1 ? read(battery, 'charging_power') : null;
  // 蔚来的时间多半是毫秒，有时是秒
  const sampled = read(battery, 'sample_time') ?? 0;
  const full = chargeEnd(charge === 1, read(battery, 'estimate_charge_time'), sampled < 1e11 ? sampled * 1000 : sampled);
  return [...new Set([state === null ? '' : vehicleStateLabel(state, charge, read(fota, 'fota_status')), charging,
    power ? formatChargingPowerKw(power) : '', full && t`预计充满 ${full}`])].filter(Boolean).join(' · ');
}

/** 停着的车才提醒没锁、没关；开车时开窗、没锁都很平常 */
export const isParked = data => [2, 3].includes(read(statusOf(data).exterior_status, 'vehicle_state'));

const names = list => list.length > 3 ? t`${list.slice(0, 3).join(t`、`)}等 ${list.length} 处` : list.join(t`、`);

function openingFact(data, parked) {
  const { doors, windows } = openings(data);
  const open = [...doors ?? [], ...windows ?? []];
  if (open.length) return { label: t`门窗`, value: names(open) + (parked ? t`没关` : t`开着‖门`), warn: parked };
  if (!doors && !windows) return { label: t`门窗`, value: DASH };
  if (missing(data)) return { label: t`门窗`, value: t`已上报的都关着` };
  return { label: t`门窗`, value: doors && windows ? t`全部关闭` : doors ? t`车门都关着` : t`车窗都关着` };
}

function tyreFact(data) {
  const tyres = tyreReadings(statusOf(data).tyre_status);
  const known = tyres.filter(tyre => tyre.press !== null);
  if (!known.length) return { label: t`胎压`, value: DASH };
  const odd = tyres.flatMap(({ label, press, temp, low, high, hot }) => [
    ...(low || high ? [`${label} ${press.toFixed(1)} bar ${low ? t`偏低` : t`偏高`}`] : []),
    ...(hot ? [t`${label}胎温 ${degrees(temp, '°C')} 偏高`] : []),
  ]);
  if (odd.length) return { label: t`胎压`, value: odd.join(t`、`), warn: true };
  const values = known.map(tyre => tyre.press.toFixed(1)).sort();
  const span = values[0] === values.at(-1) ? values[0] : `${values[0]}–${values.at(-1)}`;
  return { label: t`胎压`, value: `${span} bar${known.length === tyres.length ? t`，四轮正常` : ''}` };
}

/** 图下面的一排：锁、门窗、胎压、温度、报警、总里程。车没有上报的写“—”，不当作正常。
    `old` 是已暂停或登录失效的车，读数是旧的，不据此提醒 */
export function carFacts(data, old = false) {
  const status = statusOf(data);
  const parked = isParked(data);
  const lock = read(status.door_status, 'vehicle_lock_status');
  const [inside, outside] = [read(status.hvac_status, 'temperature'), read(status.hvac_status, 'outside_temperature')];
  const alarms = carWarnings(data);
  const mileage = read(status.exterior_status, 'mileage');
  const facts = [
    { label: t`车锁`, value: lock === null ? DASH : lock === 1 ? t`已上锁` : t`没锁`, warn: lock !== null && lock !== 1 && parked },
    openingFact(data, parked),
    tyreFact(data),
    { label: t`车内 / 车外`, value: inside === null && outside === null ? DASH : `${degrees(inside)} / ${degrees(outside)}` },
    { label: t`报警`, value: alarms === null ? DASH : alarms.length ? names(alarms) : t`没有`, warn: !!alarms?.length },
    { label: t`总里程`, value: mileage === null ? DASH : `${mileage.toLocaleString(locale)} km` },
  ];
  return facts.map(({ label, value, warn }) => ({ label, value, warn: !old && !!warn }));
}

export function isValidGps(lat, lng) {
  return Number.isFinite(lat) && Number.isFinite(lng) && (Math.abs(lat) >= 0.01 || Math.abs(lng) >= 0.01);
}

/** lat/lng 为蔚来 API 原始 GCJ-02 坐标 */
export const mapsUrl = (lat, lng) => `https://uri.amap.com/marker?position=${lng},${lat}&coordinate=gaode`;

/** 停在哪里、停了多久，点开是地图；没有位置或没有权限看位置时为 null。
    `standing` 是「车辆调度」里的这辆车 */
export function parkedAt(data, standing, now = Date.now()) {
  const { latitude, longitude } = statusOf(data).position_status ?? {};
  if (!isValidGps(latitude, longitude)) return null;
  const href = mapsUrl(latitude, longitude);
  if (!isParked(data) || !standing?.parkedSince) return { text: t`在地图上查看位置`, href };
  const since = standingText(standing, now);
  return { text: standing.place ? t`停在 ${standing.place} · ${since}` : t`停了 ${since}`, href };
}

/** 和到期提醒一样，最后 3 天才算快到期，见 expiring_swaps.rs */
const SOON = 3;

/** 车况下面的一行：免费换电还剩几次、哪天到期。`perk` 是换电档案里的权益；没有、不限次数或已经过期时为 null。
    `old` 是已暂停或登录失效的车，次数是旧的，不据此提醒 */
export function freeSwaps(perk, old = false, now = Date.now()) {
  if (perk?.left == null) return null;
  // 异地加电充电也算次数，照蔚来的叫法写
  const label = perk.name.includes('异地') ? t`异地加电‖首页` : t`免费换电`;
  if (!perk.last) return { label, value: perk.left ? t`还剩 ${perk.left} 次` : t`已用完`, warn: false };
  const today = Math.floor((now + 288e5) / 864e5);
  const days = Date.parse(perk.last) / 864e5 - today;
  if (days < 0) return null;
  const [year, month, date] = perk.last.split('-').map(Number);
  const day = year === new Date(today * 864e5).getUTCFullYear() ? t`${month} 月 ${date} 日` : t`${year} 年 ${month} 月 ${date} 日`;
  return { label, warn: !old && perk.left > 0 && days <= SOON,
    value: !perk.left ? t`已用完 · 这一期到 ${day}`
      : days === 0 ? t`还剩 ${perk.left} 次 · 今天到期`
        : days === 1 ? t`还剩 ${perk.left} 次 · 明天到期`
          : days <= SOON ? t`还剩 ${perk.left} 次 · 还有 ${days} 天到期`
            : t`还剩 ${perk.left} 次 · ${day}到期` };
}
