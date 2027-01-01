import { t } from "../../apps/web/i18n.js";
import { distanceKm, drivenKm } from "../../apps/web/modules/core.js";
import { drivingHabits, periodTotal, type VehicleStatistics } from "./statistics";
import type { DriveRecord } from "./timeline";
import { shanghaiToday } from "./usage";

/* 按真实行程算的 MBTI，只图一乐。分界线是对着几辆车一年的记录定的，没有和其他车主比较过。 */

/** 太少的行程说明不了习惯 */
const MIN_TRIPS = 30;
const LONG_KM = 30;
const USUAL_PLACES = 5;
const SAME_PLACE_KM = 0.3;
/** 出门时间前后差这么多分钟以内算准点 */
const ON_TIME = 30;

export interface TypeAxis {
  /** 算出来的字母，和另一头的字母 */
  letter: string;
  other: string;
  name: string;
  /** 离中间多远，0 是正中，1 是一头到底 */
  strength: number;
  /** 依据的数字 */
  fact: string;
}
export interface CarType {
  code: string;
  name: string;
  line: string;
  axes: TypeAxis[];
  /** 出门偏早或偏晚时的一个标签 */
  hours: string | null;
}
/** 算不出来时给出原因 */
export type CarTypeResult = { type: CarType; missing: null } | { type: null; missing: string };

const NAMES: Record<string, [string, string]> = {
  ISTJ: [t`通勤标兵`, t`每天差不多的时间出门，走同一条路，开得四平八稳。`],
  ISFJ: [t`熟路快手`, t`路线和时间都很固定，起步倒是一点不含糊。`],
  ISTP: [t`街坊老司机`, t`常去的就那几个地方，几点去看心情。`],
  ISFP: [t`街角小钢炮`, t`活动范围不大，动静不小。`],
  INTJ: [t`城市测绘员`, t`准点出门，不慌不忙，把附近没去过的地方一个个补齐。`],
  INFJ: [t`准点探店王`, t`时间很固定，地方总在换，去得还挺急。`],
  INTP: [t`漫游观察员`, t`没有固定时间，也没有固定去处，慢慢逛。`],
  INFP: [t`街头游侠`, t`想到哪儿去哪儿，绿灯一亮就走。`],
  ESTJ: [t`长途班车`, t`准点发车，跑得远，路线从不改。`],
  ESFJ: [t`双城快线`, t`两头跑，路很熟，电门也很熟。`],
  ESTP: [t`高速老朋友`, t`远路常跑，说走就走，开得稳稳当当。`],
  ESFP: [t`周末拉力赛`, t`说走就走，跑得远，也跑得欢。`],
  ENTJ: [t`远征队长`, t`目的地常换，出发时间不变。`],
  ENFJ: [t`开路先锋`, t`准时出发，去没去过的地方，脚下还很有劲。`],
  ENTP: [t`地图玩家`, t`没计划，没去过，正好去看看。`],
  ENFP: [t`野生旅行家`, t`临时起意，往远处开，电门踩得干脆。`],
};

const clock = (time: number) => new Date(time + 8 * 3600_000);
const percent = (part: number) => `${Math.round(part * 100)}%`;

/** 到得最多的几个地方占全部到达的多少；没有位置的不算 */
function usualShare(drives: DriveRecord[]): number | null {
  const places: Array<{ lat: number; lng: number; count: number }> = [];
  let all = 0;
  for (const { endLat, endLng } of drives) {
    if (endLat === null || endLng === null) continue;
    all += 1;
    const known = places.find(place => Math.abs(place.lat - endLat) < 0.01 && distanceKm(place.lat, place.lng, endLat, endLng) <= SAME_PLACE_KM);
    if (known) known.count += 1; else places.push({ lat: endLat, lng: endLng, count: 1 });
  }
  if (all < MIN_TRIPS) return null;
  return places.map(place => place.count).sort((a, b) => b - a).slice(0, USUAL_PLACES).reduce((sum, count) => sum + count, 0) / all;
}

/** 每天第一次出门，最集中的一小时里占多少天；凌晨 4 点前算前一天 */
function onTimeShare(drives: DriveRecord[]): number {
  const first = new Map<string, number>();
  for (const { startAt } of drives) {
    const time = clock(startAt - 4 * 3600_000);
    const [day, minute] = [time.toISOString().slice(0, 10), time.getUTCHours() * 60 + time.getUTCMinutes()];
    first.set(day, Math.min(first.get(day) ?? Infinity, minute));
  }
  const minutes = [...first.values()].sort((a, b) => a - b);
  let most = 0;
  for (let from = 0, to = 0; to < minutes.length; to++) {
    while (minutes[to] - minutes[from] > 2 * ON_TIME) from += 1;
    most = Math.max(most, to - from + 1);
  }
  return most / minutes.length;
}

/** `year` 为空时看全部 */
export function carType(drives: DriveRecord[], statistics: VehicleStatistics, year: string): CarTypeResult {
  const trips = drives.filter(drive => shanghaiToday(drive.startAt).startsWith(year));
  if (trips.length < MIN_TRIPS) return { type: null, missing: t`有 ${MIN_TRIPS} 次行程后才算得出来，现在有 ${trips.length} 次。` };
  const usual = usualShare(trips);
  if (usual === null) return { type: null, missing: t`行程的地点还没有读到，暂时算不出来。` };
  const habits = drivingHabits(periodTotal(statistics, year));
  if (!habits) return { type: null, missing: t`还没有急加速、急减速和急转弯的记录，暂时算不出来。` };

  const km = trips.reduce((sum, drive) => sum + drivenKm(drive), 0);
  const long = trips.reduce((sum, drive) => sum + (drivenKm(drive) >= LONG_KM ? drivenKm(drive) : 0), 0) / km;
  const harsh = habits.accelerations + habits.brakings + habits.turns;
  const onTime = onTimeShare(trips);
  /** 达到 `middle` 时取 `high` 这一头 */
  const axis = (value: number, middle: number, [high, highName]: string[], [low, lowName]: string[], fact: string): TypeAxis => {
    const upper = value >= middle;
    const strength = Math.min(1, Math.abs(value - middle) / middle);
    return { letter: upper ? high : low, other: upper ? low : high, name: upper ? highName : lowName, strength, fact };
  };
  const axes = [
    axis(long, 0.4, ["E", t`爱跑远路`], ["I", t`就近转转`], t`单程 ${LONG_KM} km 以上的占里程的 ${percent(long)}`),
    axis(1 - usual, 0.25, ["N", t`爱换地方`], ["S", t`常走老路`], t`${percent(usual)} 的行程去的是最常去的 ${USUAL_PLACES} 个地方`),
    axis(harsh, 1.5, ["F", t`脚下有劲`], ["T", t`开得平稳`], t`每百公里急加速、急减速和急转弯共 ${harsh.toFixed(1)} 次`),
    axis(onTime, 0.45, ["J", t`准点出门`], ["P", t`说走就走‖性格`], t`${percent(onTime)} 的日子在同一个小时里出门`),
  ];
  const code = axes.map(row => row.letter).join("");
  const [name, line] = NAMES[code];
  const share = (hours: (hour: number) => boolean) => trips.filter(drive => hours(clock(drive.startAt).getUTCHours())).length / trips.length;
  const hours = share(hour => hour >= 21 || hour < 5) >= 0.15 ? t`夜行` : share(hour => hour >= 5 && hour < 8) >= 0.2 ? t`早起` : null;
  return { type: { code, name, line, axes, hours }, missing: null };
}
