import { distanceKm } from "../../apps/web/modules/core.js";
import type { ServiceOrder } from "./change";

export interface Place {
  name: string | null;
  address: string | null;
  lat: number;
  lng: number;
  visits: number;
  minutes: number;
  idleSoc: number;
  /** `idleSoc` 对应的停放时间；旧版服务器没有 */
  idleMinutes?: number;
  firstAt: number;
  lastAt: number;
  arrivals: number[];
}
export interface Route { from: number; to: number; count: number; averageKm: number; averageMinutes: number }
export interface PlaceHistory {
  places: Place[];
  routes: Route[];
  /** 以前的行程里还没有读到路线的次数；旧版服务器没有 */
  unmapped?: number;
}
export interface ParkingSpot { spot: string; photo: string | null; savedAt: number; moved: boolean }

const REGION = /^(?:中国)?(北京市|天津市|上海市|重庆市|内蒙古自治区|广西壮族自治区|西藏自治区|宁夏回族自治区|新疆维吾尔自治区|香港特别行政区|澳门特别行政区|[\u4e00-\u9fa5]{2,3}省)([\u4e00-\u9fa5]{2,8}?(?:市|自治州|地区|盟))?/;

/** 从完整地址里取城市；换电站的“某某方向高速服务区”这类名称没有行政区，不猜 */
export function cityOf(address: string | null | undefined): { province: string; city: string } | null {
  const match = address?.trim().match(REGION);
  if (!match) return null;
  const [, province, city] = match;
  if (/市$|特别行政区$/.test(province)) return { province, city: province };
  return city ? { province, city } : null;
}

/** 在一个地址的第一次和最近一次 */
export interface Stop { address: string; firstAt: number; lastAt: number }

/** 订单里出现过的地址，日期为下单时间 */
export function orderStops(orders: ServiceOrder[]): Stop[] {
  return orders.flatMap(order => {
    const location = order.extendInfo?.expected_service_location as { poi_address?: unknown } | undefined;
    return [order.address, order.resourceAddress, location?.poi_address].filter((text): text is string => typeof text === "string")
      .map(address => ({ address, firstAt: order.createTime, lastAt: order.createTime }));
  });
}

export interface VisitedCity { name: string; firstAt: number; lastAt: number }

/** 去过的城市，按省归类，城市多的省在前 */
export function visitedCities(stops: Stop[]): Array<{ province: string; cities: VisitedCity[] }> {
  const provinces = new Map<string, Map<string, VisitedCity>>();
  for (const { address, firstAt, lastAt } of stops) {
    const place = cityOf(address);
    if (!place) continue;
    const cities = provinces.get(place.province) ?? new Map<string, VisitedCity>();
    const known = cities.get(place.city);
    provinces.set(place.province, cities.set(place.city, {
      name: place.city, firstAt: Math.min(firstAt, known?.firstAt ?? firstAt), lastAt: Math.max(lastAt, known?.lastAt ?? lastAt),
    }));
  }
  return [...provinces].map(([province, cities]) => ({ province, cities: [...cities.values()].sort((a, b) => a.name < b.name ? -1 : 1) }))
    .sort((a, b) => b.cities.length - a.cities.length || a.province.localeCompare(b.province));
}

export const durationText = (minutes: number) => minutes < 60 ? `${Math.round(minutes)} 分钟`
  : minutes < 48 * 60 ? `${(minutes / 60).toFixed(1)} 小时` : `${(minutes / 1440).toFixed(1)} 天`;

/** 停放一天平均掉多少电；停得太短算不准 */
export const idlePerDay = (place: Place) => {
  const minutes = place.idleMinutes ?? place.minutes;
  return minutes >= 12 * 60 ? place.idleSoc / minutes * 1440 : null;
};

/** 道路一般比直线长三成左右 */
const DETOUR = 1.3;
const HERE_KM = 0.3;

export interface Reach { place: Place; km: number; measured: boolean; oneWay: number; roundTrip: number }

/** 从现在的位置到常去地点，单程和往返后还剩多少电量（%，不够时为负数）。
 *  走过的路用行程记录的平均里程，没走过的按直线距离估算 */
export function reachablePlaces(history: PlaceHistory, here: { lat: number; lng: number }, soc: number, fullKm: number): Reach[] {
  const away = history.places.map(place => distanceKm(here.lat, here.lng, place.lat, place.lng));
  const nearest = away.indexOf(Math.min(...away));
  const start = away[nearest] <= HERE_KM ? nearest : -1;
  const recorded = (from: number, to: number) => history.routes.find(route => route.from === from && route.to === to && route.averageKm > 0)?.averageKm;
  return history.places.flatMap((place, i) => {
    if (away[i] <= HERE_KM) return [];
    const [there, back] = [recorded(start, i), recorded(i, start)];
    const km = there ?? back ?? away[i] * DETOUR;
    const left = (distance: number) => soc - distance / fullKm * 100;
    return [{ place, km, measured: there !== undefined || back !== undefined, oneWay: left(km), roundTrip: left(km + (back ?? km)) }];
  });
}
