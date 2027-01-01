import { t } from "../../apps/web/i18n.js";
import { TILE_SIZE, TILE_URL } from "../../apps/web/modules/core.js";
import { wgs84ToGcj02 } from "./gcj02";

export const MAP_TILES = {
  url: TILE_URL,
  tileSize: TILE_SIZE,
  zoomOffset: 1,
  attribution: t`&copy; <a href="https://www.amap.com/">高德地图</a>`,
  subdomains: ["1", "2", "3", "4"],
  maxZoom: 18,
};

/** 本机保存 WGS-84 坐标，高德底图使用 GCJ-02 */
export function mapPoint(lat: number, lng: number): [number, number] {
  const point = wgs84ToGcj02(lng, lat);
  return [point.lat, point.lng];
}
