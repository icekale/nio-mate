import { locale, t } from "../../apps/web/i18n.js";
import { distanceKm, metersToPixels } from "../../apps/web/modules/core.js";
import type { Place } from "./places";
import { monthEnd } from "./statistics";
import { shanghaiToday } from "./usage";

export type TariffDays = "all" | "weekday" | "weekend";
export interface TariffPeriod { days: TariffDays; start: string; end: string; costPerKwh: number }
/** 一版分时电价，`from` 是从哪天起；`costPerKwh` 是时段以外的 */
export interface Tariff { from?: string; costPerKwh: number; periods: TariffPeriod[] }
export interface ParkingRule { freeMinutes: number; stepMinutes: number; stepPrice: number; entryFee: number; dailyCap: number; monthlyFee: number }
export interface GeofenceInput {
  name: string; lat: number; lng: number; radiusM: number;
  costPerKwh: number; costPerMinute: number; sessionFee: number;
  tariffs: Tariff[];
  /** 充电不要钱。价格都没有填、也没有选免费时，花费是不知道 */
  free: boolean;
  parking: ParkingRule | null; notify: boolean; notes: string | null;
}
/** 服务器省略没有设置的几项 */
export type Geofence = Omit<GeofenceInput, "tariffs" | "free" | "parking" | "notify"> & Partial<Pick<GeofenceInput, "tariffs" | "free" | "parking" | "notify">> & { id: string; /** 是哪辆车的 */ vehicleId?: string };

/* ---------- 一句话写明价格，只写填过的 ---------- */

/** 电价可以有四位小数，不能四舍五入成两位 */
export const yuan = (value: number) => `¥${value.toLocaleString(locale, { minimumFractionDigits: Number.isInteger(value) ? 0 : 2, maximumFractionDigits: 4 })}`;
export const DAYS: Record<TariffDays, string> = { all: t`每天`, weekday: t`工作日`, weekend: t`周末` };
const joined = (parts: Array<string | false>) => parts.filter(Boolean).join(t`，`);

/** 现在用的是哪一版 */
export function tariffText(tariffs: Tariff[], today = shanghaiToday()): string {
  if (!tariffs.length) return "";
  const current = tariffs.filter(tariff => !tariff.from || tariff.from <= today).pop();
  if (!current) return t`${tariffs[0].from} 起按分时电价`;
  return joined([yuan(current.costPerKwh), ...current.periods.map(period =>
    `${period.days === "all" ? "" : `${DAYS[period.days]} `}${period.start}–${period.end} ${yuan(period.costPerKwh)}`)]);
}
export const extraText = ({ costPerMinute, sessionFee }: Pick<GeofenceInput, "costPerMinute" | "sessionFee">) =>
  joined([costPerMinute > 0 && t`每分钟 ${yuan(costPerMinute)}`, sessionFee > 0 && t`每次加 ${yuan(sessionFee)}`]);
export function parkingText(rule: ParkingRule | null | undefined): string {
  if (!rule) return "";
  if (rule.monthlyFee > 0) return t`月租 ${yuan(rule.monthlyFee)}`;
  return joined([rule.stepPrice > 0 && t`每 ${rule.stepMinutes} 分钟 ${yuan(rule.stepPrice)}`, rule.entryFee > 0 && t`入场 ${yuan(rule.entryFee)}`,
    rule.freeMinutes > 0 && t`前 ${rule.freeMinutes} 分钟免费`, rule.dailyCap > 0 && t`24 小时封顶 ${yuan(rule.dailyCap)}`]);
}
/** 知不知道在这里充电花多少；和服务器的规则相同 */
export const knowsPrice = (fence: Geofence) => !!fence.free || !!fence.tariffs?.length || [fence.costPerKwh, fence.costPerMinute, fence.sessionFee].some(price => price > 0);
export function priceText(fence: Geofence, today?: string): string {
  const power = fence.tariffs?.length ? t`电费 ${tariffText(fence.tariffs, today)}` : fence.costPerKwh > 0 ? t`电费 ${yuan(fence.costPerKwh)} / 度` : "";
  return [fence.free && t`充电免费`, power, extraText(fence), fence.parking && t`停车${parkingText(fence.parking)}`].filter(Boolean).join(" · ") || t`没有设置费用`;
}

/* ---------- 编辑 ---------- */

/** 输入框里的原文，填了一半也留着 */
export interface PeriodForm { days: TariffDays; start: string; end: string; costPerKwh: string }
export interface TariffForm { from: string; costPerKwh: string; periods: PeriodForm[] }
export type ParkingKind = "none" | "month" | "time";
type ParkingForm = Record<keyof ParkingRule, string> & { kind: ParkingKind };
export interface GeofenceForm {
  name: string; lat: string; lng: string; radiusM: string; costPerKwh: string; free: boolean; costPerMinute: string; sessionFee: string;
  tariffs: TariffForm[]; parking: ParkingForm; notify: boolean; notes: string;
}
/** 错误在收起的哪一项里；不在里面的没有 */
export type FoldId = "tariffs" | "extra" | "parking" | "notes" | "position";
interface Wrong { error: string; fold?: FoldId }

const text = (value: number | undefined) => value ? String(value) : "";
export const newPeriod = (): PeriodForm => ({ days: "all", start: "22:00", end: "08:00", costPerKwh: "" });
export const newTariff = (): TariffForm => ({ from: "", costPerKwh: "", periods: [newPeriod()] });

/** 新建时只有位置，可能还有名称 */
export function formOf(fence: Partial<Geofence>): GeofenceForm {
  const rule = fence.parking;
  return {
    name: fence.name ?? "", lat: fence.lat === undefined ? "" : fence.lat.toFixed(6), lng: fence.lng === undefined ? "" : fence.lng.toFixed(6), radiusM: String(fence.radiusM ?? 200),
    costPerKwh: text(fence.costPerKwh), free: !!fence.free, costPerMinute: text(fence.costPerMinute), sessionFee: text(fence.sessionFee),
    // 时间框填不了 24:00，写成第二天的 00:00
    tariffs: (fence.tariffs ?? []).map(tariff => ({ from: tariff.from ?? "", costPerKwh: String(tariff.costPerKwh),
      periods: tariff.periods.map(period => ({ ...period, end: period.end === "24:00" ? "00:00" : period.end, costPerKwh: String(period.costPerKwh) })) })),
    parking: { kind: !rule ? "none" : rule.monthlyFee > 0 ? "month" : "time", freeMinutes: text(rule?.freeMinutes), stepMinutes: text(rule?.stepMinutes), stepPrice: text(rule?.stepPrice),
      entryFee: text(rule?.entryFee), dailyCap: text(rule?.dailyCap), monthlyFee: text(rule?.monthlyFee) },
    notify: !!fence.notify, notes: fence.notes ?? "",
  };
}

const MOST = 100_000;
/** 没有填的是 `empty`，填错的是 null */
const amount = (value: string, empty: number | null = 0) => {
  if (!value.trim()) return empty;
  const number = Number(value);
  return number >= 0 && number <= MOST ? number : null;
};

export function tariffsOf(forms: TariffForm[]): { tariffs: Tariff[] } | Wrong {
  const wrong = (error: string): Wrong => ({ error, fold: "tariffs" });
  const tariffs: Tariff[] = [];
  for (const [index, form] of forms.entries()) {
    const label = t`第 ${index + 1} 版电价`;
    const base = amount(form.costPerKwh, null);
    if (base === null) return wrong(t`${label}的“其他时间”要填 0 到 100000 之间的数字，时段占满一天时填 0`);
    const periods: TariffPeriod[] = [];
    for (const period of form.periods) {
      const price = amount(period.costPerKwh, null);
      if (!period.start || !period.end || price === null) return wrong(t`${label}有时段没有填完整`);
      const end = period.end === "00:00" ? "24:00" : period.end;
      if (period.start === end) return wrong(t`${label}有时段的开始和结束时间相同`);
      periods.push({ ...period, end, costPerKwh: price });
    }
    if (tariffs.some(other => (other.from ?? "") === form.from)) return wrong(t`每版电价的生效日期不能相同`);
    tariffs.push({ ...(form.from && { from: form.from }), costPerKwh: base, periods });
  }
  return { tariffs: tariffs.sort((a, b) => (a.from ?? "") < (b.from ?? "") ? -1 : 1) };
}

export function parkingOf(form: ParkingForm): { parking: ParkingRule | null } | Wrong {
  const wrong = (error: string): Wrong => ({ error, fold: "parking" });
  const rule: ParkingRule = { freeMinutes: 0, stepMinutes: 0, stepPrice: 0, entryFee: 0, dailyCap: 0, monthlyFee: 0 };
  if (form.kind === "none") return { parking: null };
  if (form.kind === "month") {
    const rent = amount(form.monthlyFee);
    return rent ? { parking: { ...rule, monthlyFee: rent } } : wrong(t`请填写每月的停车费`);
  }
  for (const name of ["freeMinutes", "stepMinutes", "stepPrice", "entryFee", "dailyCap"] as const) {
    const number = amount(form[name]);
    if (number === null || name.endsWith("Minutes") && (number > 1440 || !Number.isInteger(number))) return wrong(name.endsWith("Minutes") ? t`停车费的分钟数要是 0 到 1440 之间的整数` : t`停车费要是 0 到 100000 之间的数字`);
    rule[name] = number;
  }
  if (!rule.stepPrice && !rule.entryFee) return wrong(t`请填写停车每次计多少元，或入场费`);
  if (rule.stepPrice && !rule.stepMinutes) return wrong(t`请填写停车每多少分钟计一次`);
  return { parking: rule };
}

export function inputOf(form: GeofenceForm): { input: GeofenceInput } | Wrong {
  const name = form.name.trim(), notes = form.notes.trim();
  if (!name || name.length > 80) return { error: t`请填写名称，最多 80 个字` };
  const [lat, lng] = [form.lat, form.lng].map(value => value.trim() ? Number(value) : NaN);
  if (!form.lat.trim() && !form.lng.trim()) return { error: t`请在地图上选择位置` };
  if (!(Math.abs(lat) <= 90 && Math.abs(lng) <= 180)) return { error: t`坐标不正确：纬度是 -90 到 90，经度是 -180 到 180`, fold: "position" };
  const radiusM = Number(form.radiusM);
  if (!(radiusM > 0 && radiusM <= MOST)) return { error: t`半径要大于 0，最大 100000 米` };
  const parking = parkingOf(form.parking);
  if ("error" in parking) return parking;
  if (notes.length > 500) return { error: t`备注最多 500 字`, fold: "notes" };
  const base = { name, lat, lng, radiusM, parking: parking.parking, notify: form.notify, notes: notes || null };
  if (form.free) return { input: { ...base, costPerKwh: 0, costPerMinute: 0, sessionFee: 0, tariffs: [], free: true } };
  const costPerKwh = amount(form.costPerKwh), costPerMinute = amount(form.costPerMinute), sessionFee = amount(form.sessionFee);
  if (costPerKwh === null) return { error: t`电费要是 0 到 100000 之间的数字` };
  if (costPerMinute === null || sessionFee === null) return { error: t`其他补能费用要是 0 到 100000 之间的数字`, fold: "extra" };
  const tariffs = tariffsOf(form.tariffs);
  if ("error" in tariffs) return tariffs;
  // 自己填了 0 的就是免费
  const free = form.costPerKwh.trim() !== "" && costPerKwh === 0 && !costPerMinute && !sessionFee && !tariffs.tariffs.length;
  return { input: { ...base, costPerKwh, costPerMinute, sessionFee, tariffs: tariffs.tariffs, free } };
}

/* ---------- 停车费用 ---------- */

/** 一次停车；`approximate` 是没有采到前后的行驶 */
export interface ParkingRecord { geofenceId: string; geofenceName: string; startAt: number; endAt: number | null; minutes: number; cost: number; rented: boolean; approximate: boolean }
export interface ParkingSummary { records: ParkingRecord[]; months: Record<string, number> }
/** 付月租的一个月合成一行，`stays` 是停了几次；按次付的一次一行 */
export type ParkingRow = { name: string; cost: number; minutes: number } & ({ stays: number } | { stay: ParkingRecord });
export interface ParkingMonth { month: string; cost: number; rows: ParkingRow[] }

const midnight = (day: string) => Date.parse(`${day}T00:00:00+08:00`);

/** 新的月份在前。跨月的停车，按次付的算在开始那个月，月租每个月都算，和服务器的合计一致 */
export function parkingMonths({ records, months }: ParkingSummary, fences: Geofence[], now: number): ParkingMonth[] {
  const rented = new Map<string, ParkingRecord[]>();
  for (const record of records) if (record.rented) rented.set(record.geofenceId, [...rented.get(record.geofenceId) ?? [], record]);
  return Object.entries(months).sort(([a], [b]) => a < b ? 1 : -1).map(([month, cost]) => {
    const from = midnight(`${month}-01`), to = midnight(monthEnd(month)) + 86_400_000;
    const rents = [...rented].flatMap(([id, all]) => {
      const within = all.filter(({ startAt, endAt }) => startAt < to && (endAt ?? now) >= from);
      const lasted = within.map(({ startAt, endAt }) => (Math.min(endAt ?? now, to) - Math.max(startAt, from)) / 60_000).filter(minutes => minutes >= 1);
      return within.length ? [{ name: within[0].geofenceName, cost: fences.find(fence => fence.id === id)?.parking?.monthlyFee ?? 0, minutes: lasted.reduce((a, b) => a + b, 0), stays: lasted.length }] : [];
    });
    // 只采到一次的停车是 0 分钟，也没有费用
    const stays = records.filter(stay => !stay.rented && stay.minutes > 0 && stay.startAt >= from && stay.startAt < to)
      .map(stay => ({ name: stay.geofenceName, cost: stay.cost, minutes: stay.minutes, stay }));
    return { month, cost, rows: [...rents, ...stays] };
  });
}

/* ---------- 地图 ---------- */

/** 圆圈的直径不超过 `height` 像素的最大缩放级别 */
export function zoomFor(radiusM: number, lat: number, height: number): number {
  let zoom = 17;
  while (zoom > 4 && 2 * metersToPixels(radiusM, lat, zoom) > height) zoom--;
  return zoom;
}

export type Side = "right" | "left" | "top" | "bottom";
type Box = [left: number, top: number, right: number, bottom: number];
const SIDES: Side[] = ["right", "left", "top", "bottom"];
/** 圆点占的半径，名称的高度 */
const DOT = 9, LINE = 28;

/** 名称写在圆点的哪一边，才不盖住别的名称和圆点，也不伸出地图；四边都不行的是 null，先不写。排在前面的先选 */
export function labelSides(spots: Array<{ x: number; y: number; width: number }>, size: { x: number; y: number }): Array<Side | null> {
  const dots = spots.map(({ x, y }): Box => [x - DOT, y - DOT, x + DOT, y + DOT]);
  const written: Box[] = [];
  const apart = (a: Box) => (b: Box) => a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1];
  return spots.map(({ x, y, width }, i) => {
    const boxes: Record<Side, Box> = {
      right: [x + DOT, y - LINE / 2, x + DOT + width, y + LINE / 2], left: [x - DOT - width, y - LINE / 2, x - DOT, y + LINE / 2],
      top: [x - width / 2, y - DOT - LINE, x + width / 2, y - DOT], bottom: [x - width / 2, y + DOT, x + width / 2, y + DOT + LINE],
    };
    const side = SIDES.find(key => {
      const box = boxes[key];
      return box[0] >= 0 && box[1] >= 0 && box[2] <= size.x && box[3] <= size.y && written.every(apart(box)) && dots.every((dot, j) => j === i || apart(box)(dot));
    });
    if (side) written.push(boxes[side]);
    return side ?? null;
  });
}

/** 离别的围栏这么远的，地图一开始不显示，免得一个外地的围栏把家附近的挤成一团 */
const FAR_KM = 50;
export function nearFences(fences: Geofence[]): Geofence[] {
  const away = (a: Geofence, b: Geofence) => distanceKm(a.lat, a.lng, b.lat, b.lng);
  const total = (fence: Geofence) => fences.reduce((sum, other) => sum + Math.min(away(fence, other), 1000), 0);
  const middle = fences.reduce((best, fence) => total(fence) < total(best) ? fence : best, fences[0]);
  return fences.filter(fence => away(fence, middle) <= FAR_KM);
}

/** 新建时从哪里开始选：最近去过、还没有围栏的地点；都有围栏时就是最近去过的 */
export function newestPlace(places: Place[]): Place | null {
  const newest = (list: Place[]) => list.reduce<Place | null>((best, place) => !best || place.lastAt > best.lastAt ? place : best, null);
  return newest(places.filter(place => !place.name)) ?? newest(places);
}
