import { t } from "../../apps/web/i18n.js";
import { clock } from "../../apps/web/access.js";
import { distanceKm, drivenKm } from "../../apps/web/modules/core.js";
import { regionOf, shortAddress, type Region } from "./places";
import type { DriveRecord, EnergySessionRecord } from "./timeline";
import { shanghaiToday } from "./usage";

export interface Journey { id: string; name: string; from: string; to: string; note: string }
export interface JourneyDay { day: string; drives: DriveRecord[]; sessions: EnergySessionRecord[]; km: number; minutes: number; cost: number }

const DAY = 86_400_000;
/** 离家这么远过夜才算出行 */
const AWAY_KM = 30;
const MIN_KM = 150;
const nextDay = (day: string) => new Date(Date.parse(day) + DAY).toISOString().slice(0, 10);

/** 旅途里有记录的每一天 */
export function journeyDays(journey: Pick<Journey, "from" | "to">, drives: DriveRecord[], sessions: EnergySessionRecord[]): JourneyDay[] {
  const days = new Map<string, JourneyDay>();
  const at = (time: number) => {
    const day = shanghaiToday(time);
    if (day < journey.from || day > journey.to) return null;
    const row = days.get(day) ?? { day, drives: [], sessions: [], km: 0, minutes: 0, cost: 0 };
    days.set(day, row);
    return row;
  };
  for (const drive of drives) {
    const row = at(drive.startAt);
    if (!row) continue;
    row.drives.push(drive);
    row.km += drivenKm(drive);
    row.minutes += drive.durationMin;
  }
  for (const session of sessions) {
    const row = at(session.startAt);
    if (!row) continue;
    row.sessions.push(session);
    row.cost += session.cost ?? 0;
  }
  const byTime = (a: { startAt: number }, b: { startAt: number }) => a.startAt - b.startAt;
  for (const row of days.values()) { row.drives.sort(byTime); row.sessions.sort(byTime); }
  return [...days.values()].sort((a, b) => a.day.localeCompare(b.day));
}

/** 停下来补能，在这个时间以内整段都算补能；停得更久多半是过夜 */
const REFILL_MIN = 120;

/** 从第一次出发到最后一次到达，行驶、补能和停车各多少分钟，以及行驶电耗（kWh/100 km，没有耗电记录时为 null） */
export function journeyTimes(days: JourneyDay[]): { driving: number; refilling: number; parked: number; per100: number | null } {
  const drives = days.flatMap(row => row.drives).sort((a, b) => a.startAt - b.startAt);
  const minutes = (from: number, to: number) => Math.max(0, to - from) / 60_000;
  const measured = drives.filter(drive => !drive.fromNio || drive.energyKwh !== null);
  const [km, kwh] = [measured.reduce((sum, drive) => sum + drivenKm(drive), 0), measured.reduce((sum, drive) => sum + (drive.energyKwh ?? 0), 0)];
  const stops = drives.slice(1).map((next, i) => ({ until: next.startAt, minutes: minutes(drives[i].endAt, next.startAt), refilling: 0 }));
  for (const session of days.flatMap(row => row.sessions)) {
    // 换电订单在开进站的路上就下了，所以算在接下来的那次停车里
    const stop = stops.find(row => row.until > session.startAt);
    if (stop) stop.refilling = stop.minutes <= REFILL_MIN ? stop.minutes : Math.min(stop.minutes, stop.refilling + (session.durationMin ?? 0));
  }
  const refilling = stops.reduce((sum, stop) => sum + stop.refilling, 0);
  return {
    driving: drives.reduce((sum, drive) => sum + minutes(drive.startAt, drive.endAt), 0),
    refilling, parked: stops.reduce((sum, stop) => sum + stop.minutes, 0) - refilling,
    per100: km >= 5 && kwh > 0 ? kwh / km * 100 : null,
  };
}

/** 自动认出的旅途不保存，编号以此开头 */
const AUTO = "auto-";
export const isAuto = (journey: Pick<Journey, "id">) => journey.id.startsWith(AUTO);

interface Stay { day: string; lat: number; lng: number; address: string | null }
const apart = (a: Stay, b: Stay) => distanceKm(a.lat, a.lng, b.lat, b.lng);
const stayAt = (day: string, drive: DriveRecord): Stay => ({ day, lat: drive.endLat!, lng: drive.endLng!, address: drive.endAddress ?? null });
const placed = (drives: DriveRecord[]) => drives.filter(drive => drive.endLat != null && drive.endLng != null);

/** 每晚停在哪里，从旧到新 */
function nightsOf(drives: DriveRecord[], now: number): Stay[] {
  const sorted = placed(drives).sort((a, b) => a.startAt - b.startAt);
  // 凌晨四点前的行程算前一晚
  const evening = (time: number) => shanghaiToday(time - 4 * 3600_000);
  return sorted.flatMap((drive, i) => {
    const nights: Stay[] = [];
    const until = i + 1 < sorted.length ? evening(sorted[i + 1].startAt) : evening(now);
    for (let day = evening(drive.endAt); day < until; day = nextDay(day)) nights.push(stayAt(day, drive));
    return nights;
  });
}

/** 住得最多的地方；一样多时 `first` 说了算 */
function mostNights(nights: Stay[], first: (a: Stay, b: Stay) => number = () => 0): Stay | undefined {
  const counts = new Map(nights.map(night => [night, nights.filter(other => apart(night, other) <= 1).length]));
  return [...nights].sort((a, b) => counts.get(b)! - counts.get(a)! || first(a, b))[0];
}

/** 外地写城市，本市写区县；不归市管的县前面加省 */
function placeName(place: Region, home: Region | null): string | null {
  if (!place.city) return place.district && place.province + place.district;
  return place.city === home?.city ? place.district : place.city;
}

function nameOf(place: Stay | undefined, home: Stay | undefined, from: string): string {
  const region = regionOf(place?.address);
  return (region && placeName(region, regionOf(home?.address))) ?? t`${Number(from.slice(5, 7))} 月 ${Number(from.slice(8))} 日出行`;
}

/** 这几天的旅途叫什么：在外面住得最多的地方，当天来回的取最远的地方，不知道地名时用日期 */
export function journeyName(span: Pick<Journey, "from" | "to">, drives: DriveRecord[], now = clock()): string {
  const nights = nightsOf(drives, now);
  const home = mostNights(nights);
  if (!home) return nameOf(undefined, home, span.from);
  const farther = (a: Stay, b: Stay) => apart(b, home) - apart(a, home);
  const away = (stays: Stay[]) => stays.filter(stay => stay.day >= span.from && stay.day <= span.to && apart(stay, home) > AWAY_KM);
  const stops = away(placed(drives).map(drive => stayAt(shanghaiToday(drive.startAt), drive))).sort(farther);
  return nameOf(mostNights(away(nights), farther) ?? stops[0], home, span.from);
}

/** 离家过夜至少一晚、总里程至少 150 km 的出行；新的在前，不含和已保存的重叠的 */
export function findJourneys(drives: DriveRecord[], saved: Journey[], now = clock()): Journey[] {
  const nights = nightsOf(drives, now);
  const home = mostNights(nights);
  if (!home || nights.length < 5) return [];
  const away = nights.map(night => apart(night, home) > AWAY_KM);
  const found: Journey[] = [];
  for (let i = 0; i < nights.length; i++) {
    if (!away[i]) continue;
    let end = i;
    while (away[end + 1]) end += 1;
    const [from, to] = [nights[i].day, nextDay(nights[end].day)];
    const km = journeyDays({ from, to }, drives, []).reduce((sum, row) => sum + row.km, 0);
    if (km >= MIN_KM && !saved.some(journey => journey.from <= to && journey.to >= from)) {
      const farther = (a: Stay, b: Stay) => apart(b, home) - apart(a, home);
      found.push({ id: AUTO + from, name: nameOf(mostNights(nights.slice(i, end + 1), farther), home, from), from, to, note: "" });
    }
    i = end;
  }
  return found.reverse();
}

/** 依次停过的城市，不重复，不含出发的城市；不归市管的县写县名 */
export function citiesOnTheWay(days: JourneyDay[]): string[] {
  const drives = days.flatMap(row => row.drives);
  const name = (address: string | null | undefined) => { const place = regionOf(address); return place && (place.city ?? place.district); };
  const start = name(drives[0]?.startAddress);
  return [...new Set(drives.map(drive => name(drive.endAddress)))].filter((city): city is string => Boolean(city) && city !== start);
}

/** 行程到了哪里：围栏名，或“城市 · 地点” */
export const arrivedAt = (drive: DriveRecord): string | null => drive.endPlace ?? (drive.endAddress ? shortAddress(drive.endAddress) : null);

/** 车外气温从多少到多少，没有记录时为 null */
export function outsideRange(drives: DriveRecord[]): string | null {
  const temps = drives.flatMap(drive => drive.outsideTempAvg ?? []).map(Math.round);
  if (!temps.length) return null;
  const [low, high] = [Math.min(...temps), Math.max(...temps)];
  return low === high ? `${low}°C` : t`${low}～${high}°C`;
}
