import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import type { ChangeResponse, ServiceOrder } from "./change";
import { showCar, showEveryCar } from "./local-api";
import { fetchCarMaintenance, fetchOrderCars, fetchOrders, joinOrders, orderCarName, ordersOfCar, ordersPerCar, refreshOrders, type OrderCar } from "./order-cars";

const native = globalThis.fetch;
afterEach(() => { globalThis.fetch = native; showCar(""); showEveryCar(false); });

const order = (orderNo: string, vehicleId?: string, more = {}) => ({ orderNo, vehicleId, ...more }) as ServiceOrder;
const list = (data: ServiceOrder[], serviceTime = 1): ChangeResponse => ({ resultCode: "success", resultDesc: "", resultData: { data, total: data.length, hasMore: false }, serviceTime });
const numbers = (orders: ServiceOrder[]) => orders.map(item => item.orderNo).join("");

const session = { session: {
  vehicles: [{ id: "a", key: "ka", name: "我的 ES8", model: "ES8", account: "nio", selected: true }, { id: "b", key: "kb", name: "我的 ET7", model: "ET7", account: "nio" },
    { id: "c", key: "kc", name: "我的 L90", model: "L90", account: "onvo" }, { id: "d", key: "kd", name: "萤火虫", model: "Firefly", account: "old", expired: true }],
  companions: [{ id: "s", key: "ks", name: null, model: "ET5" }],
} };
/** 记下每个请求是问哪辆车的 */
function serve(answer: (path: string, car: string | null) => unknown) {
  const asked: string[] = [];
  globalThis.fetch = (async (path: string, init?: RequestInit) => {
    const car = new Headers(init?.headers).get("X-Vehicle");
    const name = path.split("?")[0]!;
    if (name !== "/api/session") asked.push(`${init?.method ?? "GET"} ${name} ${car}`);
    const body = name === "/api/session" ? session : answer(name, car);
    return body instanceof Response ? body : Response.json(body);
  }) as typeof fetch;
  return asked;
}

test("看一辆车时只有它的订单；没写是哪辆车的，只有一辆车时才算它的", async () => {
  serve(() => ({}));
  showCar("kb");
  const cars = await fetchOrderCars();
  assert.deepEqual(cars.map(car => [car.name, car.shown, car.former]), [["ES8", false, false], ["ET7", true, false], ["L90", false, false], ["Firefly", false, false], ["ET5", false, true]]);
  const orders = [order("1", "a"), order("2", " b "), order("3"), order("4", "s")];
  assert.equal(numbers(ordersOfCar(orders, cars)), "2");
  assert.equal(numbers(ordersOfCar(orders, [{ ...cars[0]!, shown: true }])), "13");
  // 旧版服务器不写老伙伴的编号：它的订单服务器已经挑好了
  assert.equal(numbers(ordersOfCar(orders, [cars[0]!, { ...cars[4]!, id: "", shown: true }])), "1234");
});

test("看所有车时写明每笔订单是哪辆车的，认不出来的也说明", async () => {
  serve(() => ({}));
  const cars = await fetchOrderCars();
  const orders = [order("1", "a"), order("2", "b"), order("3", "b"), order("4"), order("5", "gone")];
  assert.deepEqual(orders.map(item => orderCarName(item, cars)), ["ES8", "ET7", "ET7", undefined, "不在账号里的车"]);
  assert.deepEqual(ordersPerCar(orders, cars), { counts: [["ET7", 2], ["ES8", 1], ["不在账号里的车", 1]], unnamed: 1 });
});

test("几份订单合成一份，同一笔只留最近同步的", () => {
  const joined = joinOrders([list([order("1", "a", { orderStatusName: "进行中" }), order("2")], 1), list([order("1", "a", { orderStatusName: "已完成" }), order("3")], 2)])!;
  assert.equal(joined.resultData.total, 3);
  assert.equal(joined.resultData.data.find(item => item.orderNo === "1")!.orderStatusName, "已完成");
  assert.equal(joinOrders([]), null);
});

test("看所有车时每辆车都问，看一辆时只问一次", async () => {
  const asked = serve((_, car) => car === "kc" ? new Response("{}", { status: 404 }) : list([order(car ?? "")]));
  const cars = await fetchOrderCars();
  showCar("ka");
  assert.equal(numbers((await fetchOrders(cars))!.resultData.data), "ka");
  assert.deepEqual(asked.splice(0), ["GET /data/change.json ka"]);
  showEveryCar(true);
  // 还没有订单的账号不影响别的
  assert.equal((await fetchOrders(cars))!.resultData.total, 4);
  assert.deepEqual(asked.map(line => line.split(" ")[2]), ["ka", "kb", "kc", "kd", "ks"]);
});

test("所有车的维保按日期排，写明是哪辆车的，没写车的只列一次", async () => {
  const days: Record<string, string> = { ka: "2026-03-01", kb: "2026-05-01" };
  serve((_, car) => ({ records: [...days[car!] ? [{ orderNo: car, day: days[car!] }] : [], { orderNo: "same", day: "2026-04-01" }] }));
  const cars = await fetchOrderCars();
  showEveryCar(true);
  assert.deepEqual((await fetchCarMaintenance(cars)).map(row => [row.orderNo, row.car!.name]), [["kb", "ET7"], ["same", "ES8"], ["ka", "ES8"]]);
  const one: OrderCar[] = cars.slice(0, 1);
  assert.equal((await fetchCarMaintenance(one)).some(row => row.car), false);
});

test("刷新订单时每个还能登录的账号读一次，一个没读到其余的照样读", async () => {
  const asked = serve((_, car) => car === "kb" ? new Response(JSON.stringify({ error: "超时" }), { status: 500 }) : {});
  showEveryCar(true);
  await assert.rejects(refreshOrders(), /超时/);
  assert.deepEqual(asked, ["POST /api/fetch-change kb", "POST /api/fetch-change kc"]);
  asked.length = 0;
  showEveryCar(false);
  showCar("ka");
  await refreshOrders();
  assert.deepEqual(asked, ["POST /api/fetch-change ka"]);
});
