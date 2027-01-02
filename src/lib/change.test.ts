import assert from "node:assert/strict";
import test from "node:test";
import { analyzeServiceOrders, orderAmount, orderLocation, orderStatusTone, type ServiceOrder } from "./change";

const order = (more: Partial<ServiceOrder>): ServiceOrder => ({ orderNo: "1", orderType: "pe_shaman_change", orderName: "", orderStatus: "", orderStatusName: "", createTime: 0, ...more });

test("状态按编号或文字判断", () => {
  assert.deepEqual([order({ orderStatus: "100" }), order({ orderStatusName: "已取消" }), order({ orderStatusName: "服务进行中" }), order({ orderStatusName: "已终止" }), order({})].map(orderStatusTone),
    ["success", "danger", "warning", "danger", "neutral"]);
});

test("灵活升级只算完成的，399 元以内是日租", () => {
  const upgrade = (priceCash: string, orderStatus = "100") => order({ orderType: "battery_flexible_upgrade", priceCash, orderStatus });
  const found = analyzeServiceOrders({ resultCode: "", resultDesc: "", resultData: { total: null, hasMore: false, data: [upgrade("99"), upgrade("399"), upgrade("980"), upgrade("980", "255"), order({ createTime: 9 })] } });
  assert.deepEqual([found.upgradeCount, found.upgradeCompleted, found.upgradeDayCount, found.upgradeMonthCount, found.upgradeSpent], [4, 3, 2, 1, 1478]);
  assert.deepEqual(found.byType.map(({ label, count }) => [label, count]), [["灵活升级", 4], ["换电", 1]]);
  assert.equal(found.lastOrderTime, 9);
});

test("地点和花费按能找到的写", () => {
  assert.equal(orderLocation(order({ resourceAddress: "蔚来换电站 济南奥体" })), "济南奥体");
  assert.equal(orderLocation(order({ pickUpName: "甲地", returnName: "乙地" })), "甲地 → 乙地");
  assert.equal(orderLocation(order({ extendInfo: { expected_service_location: { poi_address: "东门" } } })), "东门");
  assert.equal(orderLocation(order({})), "—");
  assert.equal(orderAmount(order({ extendInfo: { paymentInfo: [{ name: "服务费", amount: 30 }, { name: "电费", amount: 50.5 }] } })), "¥80.50");
  assert.equal(orderAmount(order({ priceCash: "88", payment: { paid: 0, coveredBy: "券" } })), "免费（原价 ¥88.00）");
});
