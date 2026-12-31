import { cityOf, distanceKm, regionOf } from "../../apps/web/modules/core.js";
import type { ServiceOrder } from "./change";
import type { Track } from "./tracks";

export { cityOf, regionOf };
export type { Region } from "../../apps/web/modules/core.js";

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

/** “城市 · 地点”，拆不开时原样返回 */
export function shortAddress(address: string): string {
  const place = regionOf(address);
  return place ? [place.city ?? place.district, place.spot || (place.city && place.district)].filter(Boolean).join(" · ") : address;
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

/** 地点没有编号，用坐标区分：重新读取后，在列表里的位置会变 */
export const placeKey = (place: Place) => `${place.lat},${place.lng}`;

const USUAL_SHARE = 0.8;

/** 离去得最多的地点最近、合起来占八成停留次数的地点；偶尔跑一次长途，不会把地图的范围撑大 */
export function usualPlaces(places: Place[]): Place[] {
  const enough = places.reduce((sum, place) => sum + place.visits, 0) * USUAL_SHARE;
  const away = (place: Place) => distanceKm(places[0].lat, places[0].lng, place.lat, place.lng);
  let visits = 0;
  return [...places].sort((a, b) => away(a) - away(b)).filter(place => {
    const wanted = visits < enough;
    visits += place.visits;
    return wanted;
  });
}

export const PLACE_SORTS = {
  visits: { label: "按次数", value: (place: Place) => place.visits },
  minutes: { label: "按停留", value: (place: Place) => place.minutes },
  recent: { label: "按最近", value: (place: Place) => place.lastAt },
  loss: { label: "按掉电", value: (place: Place) => idlePerDay(place) ?? -1 },
};
export type PlaceSort = keyof typeof PLACE_SORTS;

/** 要列出的位置；`once` 是只去过或走过一次的，默认收起 */
export interface Listed { often: number[]; once: number[] }

const matcher = (query: string) => {
  const words = query.toLowerCase().split(/[\s·→]+/).filter(Boolean);
  return (text: string) => words.every(word => text.toLowerCase().includes(word));
};
const split = (found: number[], count: (i: number) => number, together: boolean): Listed => {
  const often = found.filter(i => count(i) > 1);
  return together || !often.length ? { often: found, once: [] } : { often, once: found.filter(i => count(i) <= 1) };
};

/** `texts` 是每个地点可以搜索的文字。搜索和按最近排序时，只去过一次的也直接列出 */
export function listPlaces(places: Place[], texts: string[], sort: PlaceSort, query: string): Listed {
  const { value } = PLACE_SORTS[sort];
  const matches = matcher(query);
  const found = places.map((_, i) => i).filter(i => matches(texts[i])).sort((a, b) => value(places[b]) - value(places[a]));
  return split(found, i => places[i].visits, !!query.trim() || sort === "recent");
}

/** 从一个地点出发又回到原处的不算路线 */
export function listRoutes(routes: Route[], texts: string[], query: string): Listed {
  const matches = matcher(query);
  const found = routes.map((_, i) => i).filter(i => routes[i].from !== routes[i].to && matches(`${texts[routes[i].from]} ${texts[routes[i].to]}`));
  return split(found, i => routes[i].count, !!query.trim());
}

/** 画在图上的路线：来回算一条，只走过一次的不画，否则线太密 */
export function mainRoutes(routes: Route[]): number[] {
  const drawn = new Set<string>();
  return routes.flatMap(({ from, to, count }, i) => {
    if (from === to || count < 2 || drawn.has(`${to}-${from}`)) return [];
    drawn.add(`${from}-${to}`);
    return [i];
  });
}

/** 行程两端离地点中心多远还算这个地点 */
const END_KM = 0.5;
/** 画出来的长度和实际里程差得多，是采样太少、抄了近路 */
const OFF = 0.15;
type Way = Track["points"];

const lengthOf = (way: Way) => way.reduce((sum, [lat, lng], i) => i ? sum + distanceKm(way[i - 1][0], way[i - 1][1], lat, lng) : 0, 0);

/** 每条路线实际怎么走：取里程居中的一次行程，这个方向没有时用回程的。没有可用轨迹的路线不在里面 */
export function routeWays(places: Place[], routes: Route[], tracks: Track[]): Map<number, Way> {
  const placeAt = ([lat, lng]: [number, number]) => {
    let [nearest, away] = [-1, END_KM];
    places.forEach((place, i) => {
      // 先粗略排除，几千次行程乘几百个地点，不用都算距离
      if (Math.abs(place.lat - lat) > 0.01 || Math.abs(place.lng - lng) > 0.02) return;
      const km = distanceKm(lat, lng, place.lat, place.lng);
      if (km <= away) [nearest, away] = [i, km];
    });
    return nearest;
  };
  const driven = new Map<string, Track[]>();
  for (const track of tracks) {
    if (Math.abs(lengthOf(track.points) / track.distanceKm - 1) > OFF) continue;
    const key = `${placeAt(track.points[0])}-${placeAt(track.points[track.points.length - 1])}`;
    driven.set(key, [...driven.get(key) ?? [], track]);
  }
  return new Map(routes.flatMap(({ from, to }, i): Array<[number, Way]> => {
    const trips = driven.get(`${from}-${to}`) ?? driven.get(`${to}-${from}`);
    return trips ? [[i, trips.sort((a, b) => a.distanceKm - b.distanceKm)[trips.length >> 1].points]] : [];
  }));
}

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
