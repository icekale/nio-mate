import assert from "node:assert/strict";
import test from "node:test";
import { findOrders, orderAmount, orderDetailLines, orderYears, shortStationName, type ServiceOrder } from "./change";
import { batteryStays, costOf, earlierBatteries, gapText, longTrips, perkReview, swapBill, swapBills, swapCosts, usualGap, type Swap } from "./swap-archive";

const HOUR = 3600_000;
const swaps = (...hours: number[]): Swap[] => hours.map(hour => ({ startAt: hour * HOUR, station: "站", cost: hour === 0 ? null : 90 }));

test("长途途中的连续换电算一趟，不影响平时的间隔", () => {
  // 平时每 8 天一次；第 24 天起一趟 4 次；最后一天内换了 2 次不算长途
  const all = swaps(0, 192, 384, 576, 582, 600, 610, 802, 1000, 1005);
  assert.deepEqual(longTrips(all).map(run => run.map(swap => swap.startAt / HOUR)), [[576, 582, 600, 610]]);
  assert.equal(gapText(usualGap(all)!), "8 天");
  assert.equal(costOf(all), 9 * 90);
  assert.equal(usualGap(swaps(5)), null);
  assert.deepEqual([gapText(20 * 60_000), gapText(5.9 * HOUR), gapText(53.4 * 24 * HOUR)], ["20 分钟", "6 小时", "53 天"]);
});

test("换电的账：原价等于自费加省下的，省下的分成车主权益和优惠券、补贴", () => {
  const costs = swapCosts([{ cost: 90 }, { cost: 0, saved: 140.18, benefit: true }, { cost: 0, saved: 82.89 }, { cost: 27.89, saved: 100, benefit: false },
    { cost: 0, saved: null, benefit: false }, { cost: null }]);
  assert.deepEqual(costs, { count: 6, full: 440.96, paid: 117.89, saved: 323.07, benefit: 223.07, coupon: 100, free: 3, unpriced: 1, unknown: 1 });
});

test("服务订单：用权益的换电按实付算，仍能看到原价", () => {
  const order = (more: Partial<ServiceOrder>) => ({ orderType: "pe_shaman_change", orderStatus: "100", createTime: 1, priceCash: "127.89", payDesc: "¥ 127.89", ...more }) as ServiceOrder;
  const orders = [order({ payment: { paid: 0, coveredBy: "终身免费换电权益" } }), order({ payment: { paid: 50, coveredBy: "加电补贴" } }),
    order({ isRight: true, payDesc: "¥ 127.89 + 车主权益支付" }), order({})];
  assert.deepEqual(orders.map(orderAmount), ["免费（原价 ¥127.89）", "¥50.00（原价 ¥127.89）", "¥ 127.89 + 车主权益支付", "¥ 127.89"]);
});

test("服务订单按年份和写的字找，几个词都要对得上", () => {
  const order = (orderNo: string, day: string, orderName: string, resourceAddress: string) => ({ orderNo, orderName, resourceAddress, orderType: orderName, createTime: Date.parse(`${day}T12:00+08:00`), orderStatusName: "已完成" }) as ServiceOrder;
  const orders = [order("SO3", "2026-05-01", "换电服务", "东湖公园 蔚来换电站"), order("SO2", "2025-12-30", "充电", "东湖公园"), order("SO1", "2025-03-01", "换电服务", "城北体育中心")];
  const found = (year: number, text: string) => findOrders(orders, year, text).map(({ orderNo }) => orderNo);
  assert.deepEqual(orderYears(orders), [2026, 2025]);
  assert.deepEqual(found(0, ""), ["SO3", "SO2", "SO1"]);
  assert.deepEqual(found(2025, ""), ["SO2", "SO1"]);
  assert.deepEqual(found(0, " 东湖  换电 "), ["SO3"]);
  assert.deepEqual(found(2025, "so1"), ["SO1"]);
  assert.deepEqual(found(2026, "城北"), []);
});

test("服务订单的详情不写蔚来完成后也不更新的「正在匹配专员接单」", () => {
  const extendInfo = { welcome_message: "请耐心等待，正在匹配专员接单", dealer_info: { dealer_name: "示例服务中心", dealer_address: "示例路 1 号" } };
  const lines = orderDetailLines({ orderNo: "1", orderType: "nsom_so_maintenance", orderStatusName: "服务已完成", createTime: 1, extendInfo } as unknown as ServiceOrder);
  assert.deepEqual(lines.map(line => line.value), ["1", "示例服务中心 示例路 1 号"]);
});

test("站名去掉前后的“蔚来换电站”", () => {
  assert.equal(shortStationName("蔚来换电站 城北体育中心"), "城北体育中心");
  assert.equal(shortStationName("东湖公园 蔚来换电站"), "东湖公园");
});

test("每次换电算出补了几度和每度的价钱，每块电池算出里程、电耗和容量", () => {
  const at = (day: string) => Date.parse(`${day}+08:00`);
  const swap = (day: string, cost: number | null, before: number, after: number, odometerKm: number, arrivalKm = 10): Swap => ({
    startAt: at(day), station: "站", cost, reading: { before: { soc: before, kwh: before * 0.9 }, after: { soc: after, kwh: after * 0.9 }, odometerKm, arrival: { km: arrivalKm, kwh: arrivalKm / 5 } },
  });
  const swaps = [
    { startAt: at("2026-10-01T09:00"), station: "站", cost: 80 }, swap("2026-10-05T09:00", 126, 10, 90, 5000),
    swap("2026-10-05T14:00", null, 30, 90, 5270, 200), swap("2026-10-10T09:00", 54, 30, 90, 5500),
  ];
  const near = (value: number, expected: number) => assert.ok(Math.abs(value - expected) < 0.005, `${value} ≠ ${expected}`);
  const bill = swapBill(swaps[1], 0.5)!;
  near(bill.kwh, 72); near(bill.perKwh!, 1.75); near(bill.extra!, 90);
  assert.deepEqual([swapBill(swaps[0]), swapBill(swaps[2], 0.5)!.perKwh, swapBill(swaps[2], 0.5)!.extra], [null, null, null]);
  assert.equal(swapBill({ ...swaps[1], cost: 0 }, 0.5)!.perKwh, 0);
  // 不知道费用的那次不算进平均
  const all = swapBills(swaps, 0.5)!;
  assert.equal(all.count, 2); near(all.perKwh, 180 / 126); near(all.extra!, 117);

  const days = { "2026-10-05": { km: 300, kwh: 90 }, "2026-10-06": { km: 40, kwh: 8 }, "2026-10-08": { km: 60, kwh: 12 }, "2026-10-10": { km: 50, kwh: 30 } };
  const [current, week, hours, first] = batteryStays({ swaps, stations: [], days, odometerKm: 5512 }, at("2026-10-11T09:00"));
  assert.deepEqual([current.to, current.km, current.consumption], [null, 12, null]);
  assert.equal(week.km, 230); near(week.consumption!, 20); near(week.capacityKwh!, 90);
  assert.equal(hours.km, 270); near(hours.consumption!, 20);
  assert.deepEqual([first.km, first.consumption, first.capacityKwh], [null, null, null]);

  // 现在这块、容量不明的和另一种容量的都不拿来比
  const stay = (from: number, to: number | null, capacityKwh: number | null) => ({ from, to, km: null, consumption: null, capacityKwh });
  const stays = [stay(6, null, 73), stay(5, 6, 72.8), stay(4, 5, null), stay(3, 4, 97), stay(2, 3, 73.3), stay(1, 2, 74)];
  assert.deepEqual(earlierBatteries(stays, 73, 2), [{ from: 2, kwh: 73.3 }, { from: 5, kwh: 72.8 }]);
});

test("换电均价含只有订单的免费换电，订单的零度或负数保留在单笔记录里", () => {
  const free: Swap = { startAt: 1, station: null, cost: 0, energyKwh: 60, energySource: "order" };
  const paid: Swap = { ...free, startAt: 2, cost: 20, energyKwh: 40,
    reading: { before: { soc: 50, kwh: 45 }, after: { soc: 90, kwh: 81 }, odometerKm: 500, arrival: { km: 15, kwh: 3 } } };
  const losses = [0, -1.3].map(energyKwh => ({ ...paid, energyKwh }));
  assert.deepEqual(swapBill(free, 0.5), { kwh: 60, perKwh: 0, extra: -30 });
  assert.deepEqual(swapBill(paid, 0.5), { kwh: 40, perKwh: 0.5, extra: 0 });
  for (const swap of losses) assert.deepEqual(swapBill(swap, 0.5), { kwh: swap.energyKwh, perKwh: null, extra: null });
  assert.equal(swapBills(losses), null);
  assert.deepEqual(swapBills([free, paid, ...losses, { ...free, cost: null }], 0.5), { count: 2, kwh: 100, perKwh: 0.2, extra: -30 });
  assert.equal(batteryStays({ swaps: [paid], stations: [] })[0].capacityKwh, 90);
});

test("免费次数：只算这一期的，标出电还多就用掉的和在市区站花的钱", () => {
  const swap = (day: string, station: string, cost: number, saved: number | null, soc: number): Swap => ({
    startAt: Date.parse(`${day}T10:00+08:00`), station, cost, saved,
    reading: { before: { soc, kwh: soc }, after: { soc: 93, kwh: 93 }, odometerKm: 1, arrival: { km: 10, kwh: 2 } },
  });
  const swaps = [
    swap("2026-05-19", "北京方向示例高速东山服务区", 0, 80, 70), swap("2026-05-20", "北京方向示例高速东山服务区", 0, 40, 62),
    swap("2026-09-26", "城北体育中心", 115, null, 12), swap("2026-09-27", "南京方向示例高速西山停车区", 0, 110, 12),
    swap("2026-09-28", "北京方向示例高速东山服务区", 60, null, 40),
  ];
  const perk = { name: "全年异地加电", count: 12, highwayOnly: true, first: "2026-05-20", last: "2027-05-19", used: 2, left: 10 };
  const review = perkReview(swaps, perk);
  assert.deepEqual([review.saved, review.early.map(row => row.saved), review.city], [150, [40], { count: 1, cost: 115 }]);
  // 不限次数时电还多也不亏；市区也能用时不提市区站
  const lifetime = perkReview(swaps, { ...perk, count: null, highwayOnly: false, first: null, last: null, left: null });
  assert.deepEqual([lifetime.saved, lifetime.early, lifetime.city.count], [230, [], 0]);
  // 优惠券和加电补贴不算权益，别的权益不占这里的次数
  const others = [{ coveredBy: "加电补贴", benefit: false }, { coveredBy: "免费换电权益", benefit: true }].map(more => ({ ...swaps[1], ...more }));
  assert.deepEqual([perkReview([...swaps, ...others], perk).saved, perkReview(others, { ...perk, count: null }).saved], [150, 40]);
  // 每月几次的免费换电在订单里写着名字，异地加电不占它的次数
  assert.equal(perkReview([...swaps, ...others], { ...perk, name: "免费换电", count: 6, highwayOnly: false }).saved, 40);
});
