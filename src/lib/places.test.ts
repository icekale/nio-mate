import assert from "node:assert/strict";
import test from "node:test";
import type { ServiceOrder } from "./change";
import { cityOf, idlePerDay, orderAddresses, reachablePlaces, visitedCities, type Place } from "./places";

test("cities come from complete addresses only", () => {
  assert.deepEqual(cityOf("山东省济宁市任城区某路 1 号"), { province: "山东省", city: "济宁市" });
  assert.deepEqual(cityOf("上海市浦东新区某路"), { province: "上海市", city: "上海市" });
  assert.deepEqual(cityOf("云南省大理白族自治州大理市"), { province: "云南省", city: "大理白族自治州" });
  // 换电站名称里的方向不是去过的地方
  assert.equal(cityOf("大庆方向G45大广高速周口东服务区"), null);
  assert.equal(cityOf("山东省"), null);
  const orders = [
    { resourceAddress: "山东省济南市某区" }, { address: "济宁体育中心" },
    { extendInfo: { expected_service_location: { poi_address: "江苏省苏州市某区" } } }, { address: "山东省济宁市某区" },
  ] as unknown as ServiceOrder[];
  assert.deepEqual(visitedCities(orderAddresses(orders)), [
    { province: "山东省", cities: ["济南市", "济宁市"].sort() }, { province: "江苏省", cities: ["苏州市"] },
  ]);
});

test("the daily loss needs half a day of parking", () => {
  const place = (minutes: number) => ({ minutes, idleSoc: 2 }) as Place;
  assert.equal(idlePerDay(place(60)), null);
  assert.equal(idlePerDay(place(2880)), 1);
});

test("往返电量优先用走过的里程，没走过的按直线距离估算", () => {
  const place = (lat: number) => ({ lat, lng: 120 }) as Place;
  const history = {
    places: [place(30), place(30.2), place(30.5)],
    routes: [{ from: 0, to: 1, count: 2, averageKm: 30, averageMinutes: 40 }, { from: 1, to: 0, count: 1, averageKm: 50, averageMinutes: 60 }],
  };
  const [driven, far, ...rest] = reachablePlaces(history, { lat: 30.001, lng: 120 }, 50, 200);
  assert.deepEqual([driven.km, driven.measured, driven.oneWay, driven.roundTrip], [30, true, 35, 10]);
  assert.equal(far.measured, false);
  assert.ok(far.km > 71 && far.km < 73 && far.roundTrip < 0, `${far.km}`);
  assert.equal(rest.length, 0, "the place where the car stands is left out");
});
