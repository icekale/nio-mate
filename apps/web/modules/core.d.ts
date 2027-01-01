export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string);
}

export function apiErrorMessage(status: number, serverMessage?: string): string;
export function extractServerMessage(data: unknown): string;

export interface ApiFetchResponse {
  ok: boolean;
  status: number;
  json(): Promise<unknown>;
}

export type ApiFetch = (path: string, init?: RequestInit) => Promise<ApiFetchResponse>;

export function createApi(options?: {
  vehicleKey?: string | null;
  fetchImpl?: ApiFetch;
}): (path: string, init?: RequestInit) => Promise<Record<string, any>>;

export function appendChildren(node: any, children: any): any;
export function make(tag: string, props?: Record<string, any>, ...children: any[]): any;
export function svgEl(tag: string, attrs?: Record<string, any>, ...children: any[]): any;
export function pageHeader(
  title: string,
  subtitle?: string,
  options?: { onRefresh?: (() => void) | null; actions?: any[]; headingTag?: string },
): any;

export function navigateTarget(target: string, win?: any): "parent" | "self";

export interface LinkCardSpec {
  title: string;
  message?: string;
  links?: Array<[string, string, boolean?]>;
}

export function linkCardForRoute(route: string): LinkCardSpec;
export function renderLinkCard(spec: LinkCardSpec): any;
export function renderDetailsPage(ctx: any): void;
export function renderLegacyFallback(ctx: any, route: string): void;

export function resolveRoute(rawHash?: string | null): { route: string; source: string };
/** 轨迹上的一点；车速（km/h）、功率（kW）和海拔（米）只有蔚来的轨迹有 */
export interface TrackPoint { sampledAt: number; lat: number; lng: number; speed?: number; power?: number; height?: number; assist?: number }
export function toGpx(trips: Array<{
  name: string;
  drive: { startLat?: number | null; startLng?: number | null; endLat?: number | null; endLng?: number | null };
  positions: TrackPoint[];
}>): { count: number; text: string } | null;
export function saveInApp(name: string, file: Blob, app?: {
  beginSave(name: string, type: string): number;
  writeSave(id: number, base64: string): void;
  endSave(id: number): void;
}): Promise<void> | null;
export function newerApp(current: string, latest?: string, app?: { version?: () => string }): string;
export interface SessionLike {
  kind: string; source: string; startAt: number; endAt: number | null; durationMin: number | null; startSoc: number | null; endSoc: number | null;
  energyKwh: number | null; energySource?: string; cost: number | null; costSource: string; stationName: string | null; geofenceName: string | null; address: string | null; notes: string | null;
}
/** 换电只付了一部分或没有付钱时的原价和抵扣 */
export interface SwapDiscount { price: number; coveredBy: string | null; benefit: boolean }
export function swapPrice(session: { discount?: SwapDiscount }, paid: number | null): { price: number; saved: number; kind: string; name: string } | null;
export function energySourceLabel(session: Partial<Pick<SessionLike, "source" | "energySource">>): string;
export interface EnergyPart { count: number; energy: number; cost: number; minutes: number }
export function energyTotals(sessions: Array<Pick<SessionLike, "kind" | "energyKwh" | "cost" | "durationMin"> & { source?: string }>): EnergyPart & { charge: EnergyPart; swap: EnergyPart; guessed: number; average: number | null };
export function sessionRows(sessions: SessionLike[], time: (at: number) => string): Array<Array<string | number | null | undefined>>;
export function toCsv(rows: Array<Array<string | number | null | undefined>>): string;

export interface DriveLike {
  id: string;
  distanceKm: number;
  durationMin: number;
  startSoc?: number | null;
  endSoc?: number | null;
  startMileage?: number | null;
  endMileage?: number | null;
  energyKwh?: number | null;
  avgSpeedKmh?: number | null;
  outsideTempAvg?: number | null;
  startLat?: number | null;
  startLng?: number | null;
  endLat?: number | null;
  endLng?: number | null;
  startPlace?: string | null;
  startAddress?: string | null;
  endPlace?: string | null;
  endAddress?: string | null;
  note?: string | null;
  fromNio?: boolean;
  legs?: unknown[];
}
export function noteBlocks(text: string | null | undefined): Array<{ kind: "heading" | "item" | "text"; text: string; level?: number }>;
export function distanceKm(lat1: number, lng1: number, lat2: number, lng2: number): number;
export function driveSpeeds(positions: TrackPoint[]): Array<{ sampledAt: number; speed: number }>;
export function drivenKm(drive: DriveLike): number;
type Limits = Array<string | number | null>;
export function matchesDrive(drive: DriveLike, filter: { text?: string; km?: Limits; speed?: Limits; per100?: Limits }): boolean;
/** `/api/import-progress`：还没读的订单、月份和行程数 */
export interface ImportProgress {
  orders: number; months: number; lists: number; tripsRead: number; trips: number;
  /** 行程总数还不知道时为 null */
  secondsLeft: number | null;
  /** 只有 Mac 版自己读取时为 true */
  keepOpen: boolean;
}
export interface ImportView { left: string; note: string; steps: Array<{ name: string; state: string }>; share: number | null }
export function importView(progress: ImportProgress | null | undefined): ImportView | null;
export function consumption(drive: DriveLike): number | null;
export function median(values: number[]): number;

/** 蔚来测得的一段行程；太短的不读 */
export interface TripEnergy {
  startAt: number;
  endAt: number;
  distanceKm: number;
  /** 整段用掉的度数 */
  kwh: number;
  /** 其中行驶占百分之几，其余是空调、座舱和电子设备 */
  driving: number | null;
  /** 键为每档车速的下限（km/h） */
  speeds: Record<string, { km: number; kwh: number }>;
}
export interface TripEnergies {
  trips: TripEnergy[];
  /** 每个版本是什么时候装上的，新的在前 */
  updates: Array<{ version: string; name: string | null; at: number }>;
  /** 同一段路上用 NOP+ 和自己开的电耗差；两种都开过的路不够长时为 null，旧版服务器没有 */
  nop?: NopEnergy | null;
}
export interface NopEnergy {
  km: number;
  trips: number;
  /** 百分之几，低于 0 为 NOP+ 更省；看不出差别时为 null */
  change: number | null;
  /** 误差，百分点 */
  margin: number;
}
export interface SpeedBand { from: number; to: number | null; km: number; per100: number }
export interface UpdateChange {
  version: string;
  before: { trips: number; km: number; per100: number };
  after: { trips: number; km: number; per100: number };
  /** 相同车速下，行驶多用（正）或少用（负）百分之几；没有足够的相同车速时为 null */
  sameSpeed: number | null;
}
export function speedBands(trips: TripEnergy[], since?: number): SpeedBand[];
export function updateChanges(energies: TripEnergies, now?: number): UpdateChange[];
export function updateStep(step: number | null | undefined, done?: number | null): string;
export function driveInsights(drive: DriveLike, drives: DriveLike[]): Array<{ label: string; tone: string; text: string }>;
export function socText(value: number | null | undefined): string;
export function chargeEndClock(charging: boolean, minutes: number | null | undefined, sampledAt: number | null | undefined): string;
export function chargeEnd(charging: boolean, minutes: number | null | undefined, sampledAt: number | null | undefined): string;
export function sameRoute(a: DriveLike, b: DriveLike): boolean;
export function gcj02ToWgs84(lng: number, lat: number): { lat: number; lng: number };
export function mapCoordsFromGcj02(lat: number, lng: number): { lat: number; lng: number };
export function wgs84ToGcj02(lng: number, lat: number): { lat: number; lng: number };
export const TILE_URL: string;
export const TILE_SIZE: number;
export function toWorld(lat: number, lng: number): { x: number; y: number };
export function fromWorld(x: number, y: number): { lat: number; lng: number };
export function tilesFor(originX: number, originY: number, width: number, height: number, zoom: number): Array<{ x: number; y: number; url: string }>;
export function metersToPixels(meters: number, lat: number, zoom: number): number;
export function speedShares(positions: TrackPoint[], legs?: Array<{ startAt: number; endAt: number }>): Array<{ color: string; label: string; minutes: number; share: number }>;
export function usedAssist(positions: TrackPoint[]): boolean;
export function fitView(world: Array<{ x: number; y: number }>, width: number, height: number, pad?: number): { x: number; y: number; zoom: number };
export function routeColors(positions: TrackPoint[], by?: "speed" | "assist"): {
  runs: Array<{ color: string; from: number; to: number }>;
  legend: Array<{ color: string; label: string }>;
};
export interface DriveAxis { stretches: Array<{ from: number; to: number }>; at(time: number): number; time(at: number): number }
export function axisOf(stretches: DriveAxis["stretches"]): DriveAxis;
export function driveAxis(positions: TrackPoint[], startAt: number, endAt: number, legs?: Array<{ startAt: number; endAt: number }>): DriveAxis;
export function nearestIndex(list: Array<{ sampledAt: number }>, time: number): number;
export function axisTicks(low: number, high: number): number[];

/** 行政区都是短名；`spot` 是行政区后面的地点名 */
export interface Region { province: string; city: string | null; district: string | null; spot: string }
export function cityOf(address: string | null | undefined): { province: string; city: string } | null;
export function regionOf(address: string | null | undefined): Region | null;
export function shortAddress(address: string): string;
export function driveEnds(drive: Pick<DriveLike, "startPlace" | "startAddress" | "endPlace" | "endAddress">): [string, string] | null;
export function recentDates(range: string, day: string): { from: string; to: string };
export function askDriveDates(from: string, to: string): void;
export function takeDriveDates(): { range?: string; from?: string; to?: string };
export function dayTitle(day: string, today: string, thisYear?: string): string;
