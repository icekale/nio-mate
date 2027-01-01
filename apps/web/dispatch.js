/* 充电先后和停放时长，网页版首页和「车辆调度」共用，两处的结论始终一样 */

import { t } from './i18n.js';
const HOUR = 3600_000;

/** 能在家充的早点充；只能出门补能的等电量更低再提醒，免得白跑 */
export const dueBelow = settings => settings.chargeBelow ?? (settings.homeChargers === 0 ? 30 : 50);

export const planTones = { [t`先充`]: 'now', [t`该补能`]: 'now', [t`接着充`]: 'next', [t`充电中`]: 'charging' };

function waitText(minutes) {
  const [hours, rest] = [Math.floor(minutes / 60), Math.round(minutes % 60)];
  return [hours ? t`${hours} 小时` : '', rest || !hours ? t`${rest} 分钟` : ''].filter(Boolean).join(' ');
}

/** 该充的按电量从低到高排，正在充的排在最后并占用一个充电位 */
export function chargePlan(cars, readings, settings) {
  const below = dueBelow(settings);
  const known = cars.map(car => {
    const status = readings.find(row => row.id === car.id)?.status;
    const battery = status?.soc_status;
    return { car, soc: battery?.soc ?? null, km: battery?.remaining_actual_range ?? null, charging: battery?.charge_state === 1,
      minutes: battery?.estimate_charge_time ?? 0, driving: status?.exterior_status?.vehicle_state === 1 };
  });
  const active = known.filter(row => !row.car.paused && row.soc !== null);
  const charging = active.filter(row => row.charging).sort((a, b) => a.minutes - b.minutes);
  const waiting = active.filter(row => !row.charging).sort((a, b) => a.soc - b.soc);
  let free = Math.max(0, (settings.homeChargers ?? 1) - charging.length);
  const result = ({ car, soc, km }, tag, reason) => ({ id: car.id, name: car.name, soc, km, tag, reason });
  const plan = waiting.map(row => {
    const range = row.km === null ? '' : t`实际续航 ${Math.round(row.km)} km`;
    if (row.driving) return result(row, t`行驶中`, range);
    if (row.soc >= below) return result(row, t`不急`, range);
    if (settings.homeChargers === 0) return result(row, t`该补能`, range);
    if (free > 0) {
      free -= 1;
      return result(row, t`先充`, range);
    }
    return result(row, t`接着充`, [range, t`等前面的车充好`].filter(Boolean).join(t`，`));
  });
  const order = [t`先充`, t`该补能`, t`接着充`, t`不急`, t`行驶中`];
  plan.sort((a, b) => order.indexOf(a.tag) - order.indexOf(b.tag));
  return [...plan,
    ...charging.map(row => result(row, t`充电中`, row.minutes > 0 ? t`约 ${waitText(row.minutes)}后充满` : t`还不知道多久充满`)),
    ...known.filter(row => row.car.paused || row.soc === null)
      .map(row => result({ ...row, soc: null, km: null }, t`不排序`, row.car.unbound ? t`已解除绑定，读数是旧的` : row.car.expired ? t`登录已失效，读数是旧的` : row.car.paused ? t`已暂停自动读取，读数是旧的` : t`还没有车况`))];
}

export function standingText(car, now) {
  if (car.parkedSince === null) return '—';
  const hours = Math.max(0, (now - car.parkedSince) / HOUR);
  const text = hours < 1 ? t`不到 1 小时` : hours < 48 ? t`${Math.floor(hours)} 小时` : t`${Math.floor(hours / 24)} 天`;
  return car.atLeast && hours >= 1 ? t`至少 ${text}` : text;
}
