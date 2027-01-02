import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { gcj02ToWgs84, mapCoordsFromGcj02, wgs84ToGcj02 } from "../apps/web/modules/core.js";

/** 公开的地标和范围的边上；同一份也用来检查 crates/nio-fetch/src/vehicle.rs */
const points = JSON.parse(readFileSync(new URL("../fixtures/coordinates.json", import.meta.url), "utf8")) as Array<[number, number, number, number]>;

test("蔚来的坐标换成 GPS 坐标，再换回来仍在原处", () => {
  for (const [lat, lng, wgsLat, wgsLng] of points) {
    assert.deepEqual(mapCoordsFromGcj02(lat, lng), { lat: wgsLat, lng: wgsLng });
    const back = wgs84ToGcj02(wgsLng, wgsLat);
    assert.ok(Math.abs(back.lat - lat) < 1e-5 && Math.abs(back.lng - lng) < 1e-5, `${lat},${lng}`);
  }
});

test("没有坐标时照原样，不变成别的地方", () => {
  assert.deepEqual(mapCoordsFromGcj02(NaN, 110), { lat: NaN, lng: 110 });
  assert.deepEqual(wgs84ToGcj02(Infinity, 30), { lat: 30, lng: Infinity });
  assert.notDeepEqual(gcj02ToWgs84(116.4, 39.9), { lat: 39.9, lng: 116.4 });
});
