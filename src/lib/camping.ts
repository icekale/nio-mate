import { locale, t } from "../../apps/web/i18n.js";
import type { PosterData } from "../../apps/web/modules/poster.js";
import { fmtClock } from "./date-utils";
import { durationText, shortAddress } from "./places";
import { shanghaiToday } from "./usage";

/** 一次露营或对外放电，由服务器从采样算出；时间单位是分钟 */
export interface CampingRecord {
  startAt: number;
  /** 还开着时为 null */
  endAt: number | null;
  lastAt: number;
  lat: number;
  lng: number;
  place: string | null;
  /** 露营模式或对外放电开着的时间，中途关掉的不算 */
  minutes: number;
  campingMinutes: number;
  dischargeMinutes: number;
  nights: number;
  startSoc: number | null;
  endSoc: number | null;
  /** 用掉几个百分点，和对应的时间 */
  usedSoc: number;
  usedMinutes: number;
  /** 中途充过电；边充边用时看不出用了多少，不算在上面 */
  charged: boolean;
  usedKwh: number;
  /** 车辆没有上报功率时为 null */
  dischargeKwh: number | null;
  maxDischargeW: number | null;
  /** 车外最低和最高气温 */
  outside: [number, number] | null;
}

/** 用掉得太少时，电量的进位误差比用掉的还大 */
const MIN_MINUTES = 120;
const MIN_SOC = 1;
/** 1.5 升水从 20 °C 烧开约 0.14 度，加上水壶散掉的 */
const KETTLE_KWH = 0.16;

const number = (value: number, digits = 0) => value.toLocaleString(locale, { maximumFractionDigits: digits });
export const kwhText = (value: number) => `${number(value, 1)} kWh`;
export const percent = (value: number) => `${number(value, 1)}%`;
export const kilowatts = (watts: number) => `${number(watts / 1000, 1)} kW`;

/** 平均每小时用掉几个百分点；时间太短算不准，为 null */
export function hourlyUse(records: CampingRecord[]): number | null {
  const sum = (key: "usedMinutes" | "usedSoc") => records.reduce((total, record) => total + record[key], 0);
  return sum("usedMinutes") >= MIN_MINUTES && sum("usedSoc") >= MIN_SOC ? sum("usedSoc") / sum("usedMinutes") * 60 : null;
}

export interface Endurance {
  perHour: number;
  /** 按这一次算的，还是按以前露营的平均 */
  own: boolean;
  /** 用到百分之几还能撑几分钟 */
  left: Array<{ floor: number; minutes: number }>;
}

/** 正在露营或放电时，剩下的电还能撑多久；还算不出时为 null */
export function endurance(now: CampingRecord, before: CampingRecord[]): Endurance | null {
  const own = hourlyUse([now]);
  // 接的电器每次不同，只放电的不能拿以前的来推算
  const perHour = own ?? (now.campingMinutes > 0 ? hourlyUse(before.filter(record => record.campingMinutes > 0)) : null);
  const soc = now.endSoc;
  if (perHour === null || soc === null) return null;
  return { perHour, own: own !== null, left: [20, 10].filter(floor => soc > floor).map(floor => ({ floor, minutes: (soc - floor) / perHour * 60 })) };
}

const dayOf = (ts: number) => {
  const [, month, day] = shanghaiToday(ts).split("-").map(Number);
  return t`${month} 月 ${day} 日`;
};
/** 今天的只写几点 */
export const timeOf = (ts: number): string => shanghaiToday(ts) === shanghaiToday() ? fmtClock(ts) : `${dayOf(ts)} ${fmtClock(ts)}`;
/** 从什么时候到什么时候，同一天的日期只写一次 */
export const periodOf = ({ startAt, endAt }: CampingRecord): string => endAt === null ? t`${dayOf(startAt)} ${fmtClock(startAt)} 开始`
  : `${dayOf(startAt)} ${fmtClock(startAt)} – ${shanghaiToday(endAt) === shanghaiToday(startAt) ? "" : `${dayOf(endAt)} `}${fmtClock(endAt)}`;

export const titleOf = (record: CampingRecord): string => !record.campingMinutes && record.dischargeMinutes ? t`对外放电`
  : record.nights ? t`露营 ${record.nights} 晚` : t`露营`;

/** 分享图片的内容；地点只在车主选择后才写 */
export function campingPoster(record: CampingRecord, owner: string, place: boolean): PosterData {
  const year = shanghaiToday(record.startAt).slice(0, 4);
  const given = record.dischargeKwh ?? 0;
  const kettles = Math.floor(given / KETTLE_KWH);
  const low = record.outside?.map(Math.round);
  const [from, to] = [dayOf(record.startAt), dayOf(record.endAt ?? record.lastAt)];
  return {
    title: titleOf(record),
    subtitle: `${owner} · ${t`${year} 年 ${from === to ? from : `${from} – ${to}`}`}`,
    figures: [
      { label: t`开了多久`, value: durationText(record.minutes) },
      ...(record.usedSoc > 0 ? [{ label: t`用电`, value: kwhText(record.usedKwh) }] : []),
      ...(record.startSoc !== null && record.endSoc !== null ? [{ label: t`电量`, value: `${number(record.startSoc)}% → ${number(record.endSoc)}%` }] : []),
      ...(given > 0 ? [{ label: t`对外放电`, value: kwhText(given) }] : []),
      ...(record.maxDischargeW ? [{ label: t`最大功率`, value: kilowatts(record.maxDischargeW) }] : []),
      ...(low ? [{ label: t`车外气温`, value: low[0] === low[1] ? `${low[0]} °C` : `${low[0]} ~ ${low[1]} °C` }] : []),
    ],
    lines: [...(place && record.place ? [t`在 ${shortAddress(record.place)}`] : []), ...(kettles >= 2 ? [t`放出的电够烧开大约 ${kettles} 壶水`] : [])],
  };
}
