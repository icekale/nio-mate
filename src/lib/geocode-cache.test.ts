import assert from "node:assert/strict";
import test from "node:test";
import { mapCoordsFromGcj02 } from "./gcj02";
import { knownPlaceName, lookUpAddress } from "./geocode-cache";

test("车辆详情只用本机已有的地名，不发送当前位置", async () => {
  const here = { lat: 36.651, lng: 117.12 };
  const parked = { place: "公司", ...mapCoordsFromGcj02(here.lat, here.lng) };
  const requests: string[] = [];
  const original = globalThis.fetch;
  globalThis.fetch = (async (path: string) => {
    requests.push(path);
    return Response.json({ ok: true, states: [{ ...parked, place: "以前的名称" }, parked, { place: null, lat: null, lng: null }] });
  }) as typeof fetch;
  try {
    assert.equal(await knownPlaceName(here.lat, here.lng), "公司");
    assert.equal(await knownPlaceName(here.lat + 0.01, here.lng), null);
    assert.deepEqual([...new Set(requests)], ["/api/vehicle-states"]);
  } finally {
    globalThis.fetch = original;
  }
});

test("地图上没有这里的地名不算查询失败，可以接着查下一个", async () => {
  const original = globalThis.fetch;
  const answer = async (status: number, body: object) => {
    globalThis.fetch = (async () => Response.json(body, { status })) as typeof fetch;
    return lookUpAddress(36.651, 117.12);
  };
  try {
    assert.equal(await answer(200, { ok: true, address: "山东省济南市" }), "山东省济南市");
    assert.equal(await answer(404, { ok: false, error: "no_name", message: "没有" }), null);
    await assert.rejects(answer(502, { ok: false, error: "osm_geocode_failed", message: "无法连接" }), /无法连接/);
  } finally {
    globalThis.fetch = original;
  }
});
