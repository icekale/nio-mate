import { distanceKm } from "../../apps/web/modules/core.js";

export type Point = [lat: number, lng: number];

const MOST = 12;
/** 比这还短的一小段多半是定位在飘，方向不可信 */
const SHORT_KM = 0.008;

/** 沿着路线放几个箭头，说明往哪边开。`turn` 是从正北顺时针转多少度 */
export function arrowsAlong(line: Point[]): { at: Point; turn: number }[] {
  const steps = line.slice(1).map((to, i) => [line[i], to] as const);
  const every = Math.ceil(steps.length / MOST);
  const spread = steps.filter(([from, to], i) => i % every === 0 && distanceKm(...from, ...to) >= SHORT_KM);
  // 整条路线都很短时也放一个
  return (spread.length ? spread : steps.slice(0, 1)).map(([[lat, lng], [toLat, toLng]]) => {
    const at: Point = [(lat + toLat) / 2, (lng + toLng) / 2];
    // 越往北，同样的经度差越短
    const east = (toLng - lng) * Math.cos(at[0] * Math.PI / 180), north = toLat - lat;
    return { at, turn: (Math.atan2(east, north) * 180 / Math.PI + 360) % 360 };
  });
}
