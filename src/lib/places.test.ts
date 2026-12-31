import assert from "node:assert/strict";
import test from "node:test";
import type { ServiceOrder } from "./change";
import { cityOf, idlePerDay, listPlaces, listRoutes, mainRoutes, orderStops, reachablePlaces, routeWays, usualPlaces, visitedCities, type Place } from "./places";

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

test("一次长途不会把常去的范围撑大", () => {
  const place = (lat: number, visits: number) => ({ lat, lng: 121, visits }) as Place;
  const [home, work, shop, far] = [place(31, 50), place(31.1, 40), place(31.05, 3), place(40, 4)];
  assert.deepEqual(usualPlaces([home, work, far, shop]), [home, shop, work]);
  assert.deepEqual(usualPlaces([]), []);
});

test("只去过一次的地点收起，搜索和按最近排序时直接列出", () => {
  const place = (visits: number, lastAt: number) => ({ visits, lastAt }) as Place;
  const places = [place(9, 20), place(4, 10), place(1, 30)];
  const texts = ["家", "杭州 · 示范路 1 号 浙江省杭州市示范区示范路 1 号", "苏州 · 演示路 江苏省苏州市演示区演示路"];
  assert.deepEqual(listPlaces(places, texts, "visits", ""), { often: [0, 1], once: [2] });
  assert.deepEqual(listPlaces(places, texts, "recent", ""), { often: [2, 0, 1], once: [] });
  // 标题里的写法和完整地址里的区名都能搜到
  assert.deepEqual(listPlaces(places, texts, "visits", "苏州 · 演示").often, [2]);
  assert.deepEqual(listPlaces(places, texts, "visits", "示范区").often, [1]);
  assert.deepEqual(listPlaces([place(1, 5)], ["家"], "visits", ""), { often: [0], once: [] });
});

test("路线按实际走过的路画，抄近路的轨迹不用", () => {
  const places = [{ lat: 31, lng: 121 }, { lat: 31.1, lng: 121 }, { lat: 31, lng: 121.2 }] as Place[];
  const route = (from: number, to: number) => ({ from, to, count: 2, averageKm: 20, averageMinutes: 30 });
  // 从家绕到东边再到公司，约 22 公里；直线只有 11 公里
  const around = (east: number): Array<[number, number]> => [[31.001, 121], [31.001, 121 + east], [31.1, 121 + east], [31.1, 121]];
  const usual = { startAt: 2, distanceKm: 22, points: around(0.06) };
  const tracks = [
    { startAt: 1, distanceKm: 30, points: around(0.1) }, usual, { startAt: 3, distanceKm: 19, points: around(0.04) },
    { startAt: 4, distanceKm: 22, points: [[31, 121], [31.1, 121]] as Array<[number, number]> },
  ];
  const ways = routeWays(places, [route(0, 1), route(1, 0), route(0, 2)], tracks);
  assert.equal(ways.get(0), usual.points);
  // 回程没有轨迹时用去程的；两个方向都没有的不编
  assert.equal(ways.get(1), usual.points);
  assert.equal(ways.has(2), false);
});

test("起点和终点相同的不算常走路线", () => {
  const route = (from: number, to: number, count: number) => ({ from, to, count, averageKm: 5, averageMinutes: 9 });
  const routes = [route(0, 0, 8), route(0, 1, 6), route(1, 0, 1)];
  assert.deepEqual(listRoutes(routes, ["家", "公司"], ""), { often: [1], once: [2] });
  assert.deepEqual(listRoutes(routes, ["家", "公司"], "公司").often, [1, 2]);
  // 图上来回只画一条线
  assert.deepEqual(mainRoutes([...routes, route(1, 2, 4), route(2, 1, 3)]), [1, 3]);
});
