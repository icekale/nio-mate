import { distanceKm, drivenKm } from "../../apps/web/modules/core.js";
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

/** 离家过夜至少一晚、总里程至少 150 km 的出行；新的在前，不含已保存的 */
export function suggestJourneys(drives: DriveRecord[], saved: Journey[]): Array<{ from: string; to: string; km: number }> {
  const sorted = drives.filter(drive => drive.endLat != null && drive.endLng != null).sort((a, b) => a.startAt - b.startAt);
  if (!sorted.length) return [];
  // 凌晨四点前的行程算前一晚
  const evening = (time: number) => shanghaiToday(time - 4 * 3600_000);
  const nights: Array<{ day: string; lat: number; lng: number }> = [];
  const last = evening(Date.now());
  for (let i = 0; i < sorted.length; i++) {
    const until = i + 1 < sorted.length ? evening(sorted[i + 1].startAt) : last;
    for (let day = evening(sorted[i].endAt); day < until; day = nextDay(day)) nights.push({ day, lat: sorted[i].endLat!, lng: sorted[i].endLng! });
  }
  const near = (a: typeof nights[number], b: typeof nights[number], km: number) => distanceKm(a.lat, a.lng, b.lat, b.lng) <= km;
  const counts = nights.map(night => nights.filter(other => near(night, other, 1)).length);
  const home = nights[counts.indexOf(Math.max(...counts))];
  if (nights.length < 5) return [];

  const suggestions: Array<{ from: string; to: string; km: number }> = [];
  for (let i = 0; i < nights.length; i++) {
    if (near(nights[i], home, AWAY_KM)) continue;
    let end = i;
    while (end + 1 < nights.length && !near(nights[end + 1], home, AWAY_KM)) end += 1;
    const [from, to] = [nights[i].day, nextDay(nights[end].day)];
    const km = journeyDays({ from, to }, sorted, []).reduce((sum, row) => sum + row.km, 0);
    if (km >= MIN_KM && !saved.some(journey => journey.from <= to && journey.to >= from)) suggestions.push({ from, to, km });
    i = end;
  }
  return suggestions.reverse();
}
