import assert from "node:assert/strict";
import test from "node:test";
import type { ServiceOrder } from "./change";
import { cityOf, idlePerDay, orderStops, reachablePlaces, visitedCities, type Place } from "./places";

test("cities come from complete addresses only", () => {
  assert.deepEqual(cityOf("浙江省宁波市某区某路 1 号"), { province: "浙江省", city: "宁波市" });
  assert.deepEqual(cityOf("上海市浦东新区某路"), { province: "上海市", city: "上海市" });
  assert.deepEqual(cityOf("云南省大理白族自治州大理市"), { province: "云南省", city: "大理白族自治州" });
  // 换电站名称里的方向不是去过的地方
  assert.equal(cityOf("东城方向G0示例高速西城服务区"), null);
  assert.equal(cityOf("浙江省"), null);
  const orders = [
    { resourceAddress: "浙江省杭州市某区", createTime: 50 }, { address: "示例体育中心", createTime: 1 },
    { extendInfo: { expected_service_location: { poi_address: "江苏省苏州市某区" } }, createTime: 30 }, { address: "浙江省宁波市某区", createTime: 20 },
  ] as unknown as ServiceOrder[];
  // 同一座城市的几个地点合在一起，取最早和最近的日期
  assert.deepEqual(visitedCities([...orderStops(orders), { address: "浙江省杭州市某路", firstAt: 10, lastAt: 40 }]), [
    { province: "浙江省", cities: [{ name: "宁波市", firstAt: 20, lastAt: 20 }, { name: "杭州市", firstAt: 10, lastAt: 50 }] },
    { province: "江苏省", cities: [{ name: "苏州市", firstAt: 30, lastAt: 30 }] },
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
