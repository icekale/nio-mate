import { wgs84ToGcj02 } from "./gcj02";

/** 高德底图。OpenStreetMap 的公共服务器会拒绝本应用的请求，在国内也不稳定。 */
export const MAP_TILES = {
  url: "https://webrd0{s}.is.autonavi.com/appmaptile?lang=zh_cn&size=1&scale=1&style=7&x={x}&y={y}&z={z}",
  attribution: '&copy; <a href="https://www.amap.com/">高德地图</a>',
  subdomains: ["1", "2", "3", "4"],
  maxZoom: 18,
};

/** 本机保存 WGS-84 坐标，高德底图使用 GCJ-02 */
export function mapPoint(lat: number, lng: number): [number, number] {
  const point = wgs84ToGcj02(lng, lat);
  return [point.lat, point.lng];
}
