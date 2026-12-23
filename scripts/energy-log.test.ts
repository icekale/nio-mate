import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import test, { after, before } from "node:test";
import {
  buildEnergySegments,
  calculateGeofenceCost,
  createGeofence,
  deleteGeofence,
  ensureEnergyBackfilled,
  getDriveDetail,
  getEnergySession,
  listEnergySessions,
  listGeofences,
  matchGeofence,
  overrideEnergyCost,
  recomputeEnergyCosts,
  summarizeEnergy,
  syncEnergyFromPositions,
  syncSwapOrders,
  syncSwapOrdersFromDb,
  updateGeofence,
  type EnergyScope,
  type GeofenceRecord,
} from "./energy-log.js";
import {
  haversineMeters,
  listDrives,
  recordVehicleLog,
  saveCarSettings,
  type VehicleLogPosition,
} from "./vehicle-log.js";
import { recordOrdersToDb } from "./analytics-store.js";
import { runChangeOnce } from "./fetch-change.js";
import { setDesktopSession } from "./nio-session.js";
import { startAppServer } from "./app-server.js";
import type { ServiceOrder } from "../src/lib/change.js";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-energy-"));
const MIN = 60 * 1000;
const HOUR = 60 * MIN;

before(() => {
  process.env.NIO_DATA_DIR = dir;
});

after(() => {
  delete process.env.NIO_DATA_DIR;
  fs.rmSync(dir, { recursive: true, force: true });
});

function pos(overrides: Partial<VehicleLogPosition>): VehicleLogPosition {
  return {
    profile: "p1", vehicleId: "v1", ts: 0, lat: 31.2, lng: 121.4, soc: 80, rangeKm: 400,
    actualRangeKm: 360, mileage: 1000, vehicleState: 2, chargeState: 0, chargingPowerW: 0,
    insideTemp: 22, outsideTemp: 15, softwareVersion: "2.0.0", ...overrides,
  };
}

function charging(overrides: Partial<VehicleLogPosition>): VehicleLogPosition {
  return pos({ vehicleState: 3, chargeState: 1, chargingPowerW: 7000, ...overrides });
}

function swapping(overrides: Partial<VehicleLogPosition>): VehicleLogPosition {
  return pos({ vehicleState: 4, chargeState: 0, chargingPowerW: 0, ...overrides });
}

function swapOrder(overrides: Partial<ServiceOrder> = {}): ServiceOrder {
  return {
    orderType: "pe_shaman_change",
    orderName: "换电",
    createTime: 1_760_000_000,
    orderStatus: "100",
    orderStatusName: "已完成",
    orderNo: "SW1",
    ...overrides,
  };
}

function recordAll(positions: VehicleLogPosition[]): void {
  for (const position of positions) recordVehicleLog(position);
}

// ---------------------------------------------------------------------------
// 纯函数：分段
// ---------------------------------------------------------------------------

test("buildEnergySegments computes charge energy from SOC delta, power and confidence", () => {
  const base = Date.UTC(2026, 5, 1, 2, 0, 0);
  const segments = buildEnergySegments([
    charging({ ts: base + 10 * MIN, soc: 50, chargingPowerW: 6000 }),
    charging({ ts: base, soc: 20, chargingPowerW: 0, lat: null, lng: null }),
    charging({ ts: base + 25 * MIN, soc: 70, chargingPowerW: 7500 }),
  ]);
  assert.equal(segments.length, 1);
  const segment = segments[0];
  assert.equal(segment.kind, "charge");
  assert.equal(segment.startAt, base);
  assert.equal(segment.endAt, base + 25 * MIN);
  assert.equal(segment.startSoc, 20);
  assert.equal(segment.endSoc, 70);
  assert.equal(segment.energyKwh, 37.5);
  assert.equal(segment.energySource, "soc_delta");
  assert.equal(segment.maxPowerW, 7500);
  assert.equal(segment.lat, 31.2);
  assert.equal(segment.lng, 121.4);
  assert.equal(segment.confidence, "high");
  assert.equal(segment.samples.length, 3);
  assert.equal(segment.samples[0].powerW, 0);
  assert.equal(segment.samples[1].powerW, 6000);

  const custom = buildEnergySegments([
    charging({ ts: base, soc: 20 }),
    charging({ ts: base + 10 * MIN, soc: 70 }),
  ], 100);
  assert.equal(custom[0].energyKwh, 50);
  assert.equal(custom[0].confidence, "medium");

  const noIncrease = buildEnergySegments([
    charging({ ts: base, soc: 50 }),
    charging({ ts: base + 10 * MIN, soc: 50 }),
  ]);
  assert.equal(noIncrease[0].energyKwh, null);
  assert.equal(noIncrease[0].energySource, "none");
  assert.equal(noIncrease[0].confidence, "low");
});

test("buildEnergySegments retains single-sample charge and splits on gaps and non-energy samples", () => {
  const base = Date.UTC(2026, 5, 1, 3, 0, 0);
  const single = buildEnergySegments([charging({ ts: base, soc: 40, chargingPowerW: 3000 })]);
  assert.equal(single.length, 1);
  assert.equal(single[0].startAt, base);
  assert.equal(single[0].endAt, base);
  assert.equal(single[0].endSoc, 40);
  assert.equal(single[0].energyKwh, null);
  assert.equal(single[0].energySource, "none");
  assert.equal(single[0].maxPowerW, 3000);
  assert.equal(single[0].confidence, "low");
  assert.equal(single[0].samples.length, 1);

  // 正好 2 小时不切分，超过 2 小时切分
  const gapSegments = buildEnergySegments([
    charging({ ts: base, soc: 20 }),
    charging({ ts: base + 2 * HOUR, soc: 40 }),
    charging({ ts: base + 4 * HOUR + MIN, soc: 60 }),
  ]);
  assert.equal(gapSegments.length, 2);
  assert.equal(gapSegments[0].endAt, base + 2 * HOUR);
  assert.equal(gapSegments[1].startAt, base + 4 * HOUR + MIN);

  // 非能量状态样本打断连续段
  const interrupted = buildEnergySegments([
    charging({ ts: base, soc: 20 }),
    pos({ ts: base + 5 * MIN, soc: 30, vehicleState: 2, chargeState: 0 }),
    charging({ ts: base + 10 * MIN, soc: 40 }),
  ]);
  assert.equal(interrupted.length, 2);
  assert.ok(interrupted.every((s) => s.samples.length === 1));
});

test("buildEnergySegments keeps swap state as first-class swap kind", () => {
  const base = Date.UTC(2026, 5, 1, 4, 0, 0);
  const segments = buildEnergySegments([
    // chargeState 同时为 1 时，换电状态仍然优先
    swapping({ ts: base, soc: 10, chargeState: 1 }),
    swapping({ ts: base + 5 * MIN, soc: 30, chargeState: 1 }),
    // 超过 30 分钟间隔切分
    swapping({ ts: base + 40 * MIN, soc: 50 }),
  ]);
  assert.equal(segments.length, 2);
  assert.ok(segments.every((s) => s.kind === "swap"));
  assert.equal(segments[0].energyKwh, 15);
  assert.equal(segments[0].energySource, "soc_delta");
  assert.equal(segments[0].maxPowerW, null);
  assert.equal(segments[0].confidence, "medium");
  assert.equal(segments[1].confidence, "low");
  assert.equal(segments[1].energyKwh, null);
  assert.equal(segments[1].energySource, "none");
});

// ---------------------------------------------------------------------------
// 位置同步
// ---------------------------------------------------------------------------

test("syncEnergyFromPositions stores charge and provisional swap sessions with samples", () => {
  const scope: EnergyScope = { profile: "p-charge", vehicleId: "v1" };
  const base = Date.UTC(2026, 5, 3, 2, 0, 0);
  saveCarSettings(scope.profile, scope.vehicleId, { usableKwh: 100 });
  recordAll([
    charging({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base, soc: 40, chargingPowerW: 7000 }),
    charging({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base + 15 * MIN, soc: 55, chargingPowerW: 9000 }),
    charging({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base + 30 * MIN, soc: 70, chargingPowerW: 10000 }),
  ]);
  const first = syncEnergyFromPositions(scope);
  assert.deepEqual(first, { charge: 1, swap: 0, samples: 3 });

  let listed = listEnergySessions(scope);
  assert.equal(listed.total, 1);
  const charge = listed.sessions[0];
  assert.equal(charge.id, `charge:${scope.profile}:${scope.vehicleId}:${base}`);
  assert.equal(charge.kind, "charge");
  assert.equal(charge.source, "positions");
  assert.equal(charge.startAt, base);
  assert.equal(charge.endAt, base + 30 * MIN);
  assert.equal(charge.durationMin, 30);
  assert.equal(charge.energyKwh, 30);
  assert.equal(charge.energySource, "soc_delta");
  assert.equal(charge.maxPowerW, 10000);
  assert.equal(charge.currency, "CNY");
  assert.equal(charge.cost, null);
  assert.equal(charge.costSource, "none");

  const swapBase = base + 2 * HOUR;
  recordAll([
    swapping({ profile: scope.profile, vehicleId: scope.vehicleId, ts: swapBase, soc: 10 }),
    swapping({ profile: scope.profile, vehicleId: scope.vehicleId, ts: swapBase + 5 * MIN, soc: 40 }),
  ]);
  const second = syncEnergyFromPositions(scope);
  assert.deepEqual(second, { charge: 1, swap: 1, samples: 5 });

  listed = listEnergySessions(scope);
  assert.equal(listed.total, 2);
  assert.equal(listed.sessions[0].kind, "swap");
  const provisional = listed.sessions[0];
  assert.equal(provisional.id, `swap:${scope.profile}:${scope.vehicleId}:pos:${swapBase}`);
  assert.equal(provisional.source, "positions");
  assert.equal(provisional.orderNo, null);
  assert.equal(provisional.energyKwh, 30);
  assert.equal(provisional.durationMin, 5);
  assert.equal(provisional.confidence, "medium");

  // 重复同步不产生重复会话
  syncEnergyFromPositions(scope);
  assert.equal(listEnergySessions(scope).total, 2);

  // from 窗口：前驱回溯保证跨越 from 的换电段不被截断，且不重复写入充电段
  const windowed = syncEnergyFromPositions(scope, { from: swapBase + 5 * MIN });
  assert.deepEqual(windowed, { charge: 0, swap: 1, samples: 2 });
  assert.equal(listEnergySessions(scope).total, 2);

  const detail = getEnergySession(scope, provisional.id);
  assert.ok(detail);
  assert.equal(detail.samples.length, 2);
  assert.equal(detail.samples[0].sampledAt, swapBase);
});

// ---------------------------------------------------------------------------
// 换电订单同步
// ---------------------------------------------------------------------------

test("syncSwapOrders parses completed orders, costs and ignores non-eligible orders", () => {
  const scope: EnergyScope = { profile: "p-swap", vehicleId: "v1" };
  const seconds = 1_760_000_000;
  const orders: ServiceOrder[] = [
    swapOrder({
      orderNo: "S1",
      orderStatus: "100",
      orderStatusName: "",
      createTime: seconds,
      resourceAddress: "上海欢乐谷蔚来换电站",
      priceCash: "0",
      extendInfo: { order_finish_info: { finish_time: seconds + 300 } },
    }),
    swapOrder({
      orderNo: "S2",
      orderStatus: 1000 as unknown as string,
      orderStatusName: "已完成",
      createTime: "1760001000000" as unknown as number,
      priceCash: "  ",
      extendInfo: { paymentInfo: [{ amount: 20.5, name: "电费" }, { amount: 10, name: "服务费" }, "bad"] },
    }),
    swapOrder({ orderNo: "S3", orderStatus: "255", orderStatusName: "已取消", createTime: seconds }),
    swapOrder({ orderNo: "S4", orderStatus: "30", orderStatusName: "订单已取消", createTime: seconds }),
    swapOrder({ orderNo: "S5", orderStatus: "30", orderStatusName: "进行中", createTime: seconds }),
    swapOrder({ orderNo: "CH1", orderType: "pe_shaman", orderStatus: "100", orderStatusName: "完成", createTime: seconds }),
    swapOrder({ orderNo: "   ", createTime: seconds }),
    swapOrder({ orderNo: "S6", createTime: "abc" as unknown as number }),
  ];
  const result = syncSwapOrders(orders, scope);
  assert.deepEqual(result, { upserted: 2, merged: 0, ignored: 6 });

  const list = listEnergySessions(scope);
  assert.equal(list.total, 2);
  const s2 = list.sessions[0];
  assert.equal(s2.id, `swap:${scope.profile}:${scope.vehicleId}:S2`);
  assert.equal(s2.startAt, 1_760_001_000_000);
  assert.equal(s2.endAt, null);
  assert.equal(s2.durationMin, null);
  assert.equal(s2.orderCost, 30.5);
  assert.equal(s2.cost, 30.5);
  assert.equal(s2.costSource, "order");
  assert.equal(s2.confidence, "low");

  const s1 = list.sessions[1];
  assert.equal(s1.id, `swap:${scope.profile}:${scope.vehicleId}:S1`);
  assert.equal(s1.kind, "swap");
  assert.equal(s1.source, "swap_order");
  assert.equal(s1.startAt, seconds * 1000);
  assert.equal(s1.endAt, (seconds + 300) * 1000);
  assert.equal(s1.durationMin, 5);
  assert.equal(s1.orderNo, "S1");
  assert.equal(s1.address, "上海欢乐谷");
  assert.equal(s1.stationName, "上海欢乐谷");
  assert.equal(s1.orderCost, 0);
  assert.equal(s1.cost, 0);
  assert.equal(s1.costSource, "order");
  assert.equal(s1.confidence, "medium");

  // 重复同步保持幂等
  assert.deepEqual(syncSwapOrders(orders, scope), { upserted: 2, merged: 0, ignored: 6 });
  assert.equal(listEnergySessions(scope).total, 2);
});

test("syncSwapOrders merges overlapping provisional swap and carries manual cost, notes and samples", () => {
  const scope: EnergyScope = { profile: "p-merge", vehicleId: "v1" };
  const base = Date.UTC(2026, 5, 4, 3, 0, 0);
  recordAll([
    swapping({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base, soc: 20 }),
    swapping({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base + 5 * MIN, soc: 60 }),
  ]);
  assert.deepEqual(syncEnergyFromPositions(scope), { charge: 0, swap: 1, samples: 2 });
  const provisionalId = `swap:${scope.profile}:${scope.vehicleId}:pos:${base}`;
  const overridden = overrideEnergyCost(scope, provisionalId, { cost: 88.8, notes: "  手动备注  " });
  assert.ok(overridden);
  assert.equal(overridden.cost, 88.8);
  assert.equal(overridden.costSource, "manual");
  assert.equal(overridden.notes, "手动备注");

  const order = swapOrder({
    orderNo: "ORD1",
    createTime: base / 1000,
    orderStatus: "100",
    orderStatusName: "完成",
    resourceAddress: "某换电站",
    extendInfo: { order_finish_info: { finish_time: (base + 5 * MIN) / 1000 } },
  });
  assert.deepEqual(syncSwapOrders([order], scope), { upserted: 1, merged: 1, ignored: 0 });

  let list = listEnergySessions(scope);
  assert.equal(list.total, 1);
  let merged = list.sessions[0];
  assert.equal(merged.id, `swap:${scope.profile}:${scope.vehicleId}:ORD1`);
  assert.equal(merged.orderNo, "ORD1");
  assert.equal(merged.startAt, base);
  assert.equal(merged.endAt, base + 5 * MIN);
  assert.equal(merged.durationMin, 5);
  assert.equal(merged.manualCost, 88.8);
  assert.equal(merged.cost, 88.8);
  assert.equal(merged.costSource, "manual");
  assert.equal(merged.notes, "手动备注");
  assert.equal(merged.energyKwh, 30);
  assert.equal(merged.startSoc, 20);
  assert.equal(merged.endSoc, 60);
  assert.equal(merged.confidence, "high");
  assert.equal(getEnergySession(scope, provisionalId), null);
  const detail = getEnergySession(scope, merged.id);
  assert.ok(detail);
  assert.equal(detail.samples.length, 2);

  // 再次同步不会复活临时会话，也不会丢失手动费用
  assert.deepEqual(syncSwapOrders([order], scope), { upserted: 1, merged: 0, ignored: 0 });
  list = listEnergySessions(scope);
  assert.equal(list.total, 1);
  merged = list.sessions[0];
  assert.equal(merged.manualCost, 88.8);
  assert.equal(merged.cost, 88.8);
  assert.equal(merged.notes, "手动备注");
  assert.equal(getEnergySession(scope, merged.id)?.samples.length, 2);
});

test("single-sample provisional merge stays coherent when a second swap sample arrives", () => {
  const scope: EnergyScope = { profile: "p-swap-seq", vehicleId: "v1" };
  const base = Date.UTC(2026, 6, 1, 3, 0, 0);
  const swapAt = base + MIN;
  const swapEnd = base + 4 * MIN;
  recordVehicleLog(swapping({ profile: scope.profile, vehicleId: scope.vehicleId, ts: swapAt, soc: 40 }));
  assert.deepEqual(syncEnergyFromPositions(scope), { charge: 0, swap: 1, samples: 1 });
  const provisionalId = `swap:${scope.profile}:${scope.vehicleId}:pos:${swapAt}`;
  const provisional = getEnergySession(scope, provisionalId)?.session;
  assert.ok(provisional);
  assert.equal(provisional.energyKwh, null);
  assert.equal(provisional.confidence, "low");

  // 单样本临时会话并入带 finishTime 的订单：没有 SOC 上升，不得升级为高置信度
  const order = swapOrder({
    orderNo: "SEQ1",
    createTime: base / 1000,
    extendInfo: { order_finish_info: { finish_time: (base + 5 * MIN) / 1000 } },
  });
  assert.deepEqual(syncSwapOrders([order], scope), { upserted: 1, merged: 1, ignored: 0 });
  const orderId = `swap:${scope.profile}:${scope.vehicleId}:SEQ1`;
  let detail = getEnergySession(scope, orderId);
  assert.ok(detail);
  assert.equal(detail.session.startSoc, 40);
  assert.equal(detail.session.endSoc, 40);
  assert.equal(detail.session.energyKwh, null);
  assert.equal(detail.session.energySource, "none");
  assert.equal(detail.session.confidence, "medium");
  assert.equal(detail.samples.length, 1);
  assert.equal(getEnergySession(scope, provisionalId), null);

  // 第二个换电样本到达：SOC/能量整组更新，采样按 sampledAt 合并，不产生重复会话
  recordVehicleLog(swapping({ profile: scope.profile, vehicleId: scope.vehicleId, ts: swapEnd, soc: 60 }));
  assert.deepEqual(syncEnergyFromPositions(scope), { charge: 0, swap: 0, samples: 2 });
  detail = getEnergySession(scope, orderId);
  assert.ok(detail);
  assert.equal(detail.session.startSoc, 40);
  assert.equal(detail.session.endSoc, 60);
  assert.equal(detail.session.energyKwh, 15);
  assert.equal(detail.session.energySource, "soc_delta");
  assert.equal(detail.session.confidence, "high");
  assert.deepEqual(detail.samples.map((sample) => sample.sampledAt), [swapAt, swapEnd]);
  assert.deepEqual(detail.samples.map((sample) => sample.soc), [40, 60]);
  assert.equal(listEnergySessions(scope).total, 1);

  // 再次同步幂等且不重复写采样
  assert.deepEqual(syncEnergyFromPositions(scope), { charge: 0, swap: 0, samples: 0 });
  assert.equal(getEnergySession(scope, orderId)?.samples.length, 2);
  assert.equal(listEnergySessions(scope).total, 1);
});

test("order-first enrichment repairs SOC/energy tuple and confidence from telemetry", () => {
  const scope: EnergyScope = { profile: "p-swap-enrich", vehicleId: "v1" };
  const base = Date.UTC(2026, 6, 2, 3, 0, 0);
  const orderId = `swap:${scope.profile}:${scope.vehicleId}:ENR1`;
  const order = swapOrder({
    orderNo: "ENR1",
    createTime: base / 1000,
    extendInfo: { order_finish_info: { finish_time: (base + 5 * MIN) / 1000 } },
  });
  assert.deepEqual(syncSwapOrders([order], scope), { upserted: 1, merged: 0, ignored: 0 });
  let session = getEnergySession(scope, orderId)?.session;
  assert.ok(session);
  assert.equal(session.startSoc, null);
  assert.equal(session.energyKwh, null);
  assert.equal(session.confidence, "medium");
  assert.equal(getEnergySession(scope, orderId)?.samples.length, 0);

  // 第一条换电样本：只有 SOC 观测，没有能量估算
  recordVehicleLog(swapping({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base + MIN, soc: 40 }));
  assert.deepEqual(syncEnergyFromPositions(scope), { charge: 0, swap: 0, samples: 1 });
  session = getEnergySession(scope, orderId)?.session;
  assert.ok(session);
  assert.equal(session.startSoc, 40);
  assert.equal(session.endSoc, 40);
  assert.equal(session.energyKwh, null);
  assert.equal(session.energySource, "none");
  assert.equal(session.confidence, "medium");

  // 第二条样本：完成真实 SOC 括号，SOC/能量整组更新且置信度升为 high
  recordVehicleLog(swapping({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base + 4 * MIN, soc: 60 }));
  assert.deepEqual(syncEnergyFromPositions(scope), { charge: 0, swap: 0, samples: 2 });
  const detail = getEnergySession(scope, orderId);
  assert.ok(detail);
  assert.equal(detail.session.startSoc, 40);
  assert.equal(detail.session.endSoc, 60);
  assert.equal(detail.session.energyKwh, 15);
  assert.equal(detail.session.energySource, "soc_delta");
  assert.equal(detail.session.confidence, "high");
  assert.equal(detail.samples.length, 2);
  assert.deepEqual(detail.samples.map((sample) => sample.soc), [40, 60]);
  assert.equal(listEnergySessions(scope).total, 1);

  // 无 finishTime 的订单：即使有真实 SOC 括号，也只有 medium
  const noFinishScope: EnergyScope = { profile: "p-swap-nofinish", vehicleId: "v1" };
  const nfBase = Date.UTC(2026, 6, 2, 6, 0, 0);
  const nfId = `swap:${noFinishScope.profile}:${noFinishScope.vehicleId}:NF1`;
  recordAll([
    swapping({ profile: noFinishScope.profile, vehicleId: noFinishScope.vehicleId, ts: nfBase + MIN, soc: 30 }),
    swapping({ profile: noFinishScope.profile, vehicleId: noFinishScope.vehicleId, ts: nfBase + 4 * MIN, soc: 50 }),
  ]);
  assert.deepEqual(syncEnergyFromPositions(noFinishScope), { charge: 0, swap: 1, samples: 2 });
  assert.deepEqual(
    syncSwapOrders([swapOrder({ orderNo: "NF1", createTime: nfBase / 1000 })], noFinishScope),
    { upserted: 1, merged: 1, ignored: 0 },
  );
  session = getEnergySession(noFinishScope, nfId)?.session;
  assert.ok(session);
  assert.equal(session.startSoc, 30);
  assert.equal(session.endSoc, 50);
  assert.equal(session.energyKwh, 15);
  assert.equal(session.confidence, "medium");
  // 仅来自临时候选的结束时间不能被位置同步误当作订单 finishAt
  syncEnergyFromPositions(noFinishScope);
  session = getEnergySession(noFinishScope, nfId)?.session;
  assert.ok(session);
  assert.equal(session.confidence, "medium");
});

test("non-increasing SOC bracket does not count as high-confidence evidence", () => {
  const scope: EnergyScope = { profile: "p-swap-flat", vehicleId: "v1" };
  const t1 = Date.UTC(2026, 6, 3, 3, 0, 0);
  const t2 = Date.UTC(2026, 6, 3, 5, 0, 0);
  recordAll([
    pos({ profile: scope.profile, vehicleId: scope.vehicleId, ts: t1 - 10 * MIN, soc: 50, vehicleState: 2 }),
    pos({ profile: scope.profile, vehicleId: scope.vehicleId, ts: t1 + 5 * MIN, soc: 50, vehicleState: 2 }),
    pos({ profile: scope.profile, vehicleId: scope.vehicleId, ts: t2 - 10 * MIN, soc: 60, vehicleState: 2 }),
    pos({ profile: scope.profile, vehicleId: scope.vehicleId, ts: t2 + 5 * MIN, soc: 50, vehicleState: 2 }),
  ]);
  const orders = [
    swapOrder({
      orderNo: "FLAT1",
      createTime: t1 / 1000,
      extendInfo: { order_finish_info: { finish_time: (t1 + 5 * MIN) / 1000 } },
    }),
    swapOrder({
      orderNo: "DOWN1",
      createTime: t2 / 1000,
      extendInfo: { order_finish_info: { finish_time: (t2 + 5 * MIN) / 1000 } },
    }),
  ];
  assert.deepEqual(syncSwapOrders(orders, scope), { upserted: 2, merged: 0, ignored: 0 });
  for (const orderNo of ["FLAT1", "DOWN1"]) {
    const session = getEnergySession(scope, `swap:${scope.profile}:${scope.vehicleId}:${orderNo}`)?.session;
    assert.ok(session);
    assert.equal(session.energyKwh, null);
    assert.equal(session.energySource, "none");
    assert.equal(session.confidence, "medium");
  }
});

test("swap orders never merge into overlapping charge sessions and suppress duplicate provisional swaps", () => {
  const scope: EnergyScope = { profile: "p-isolated", vehicleId: "v1" };
  const base = Date.UTC(2026, 5, 5, 3, 0, 0);
  recordAll([
    charging({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base, soc: 10 }),
    charging({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base + 5 * MIN, soc: 50 }),
  ]);
  assert.deepEqual(syncEnergyFromPositions(scope), { charge: 1, swap: 0, samples: 2 });
  const chargeId = `charge:${scope.profile}:${scope.vehicleId}:${base}`;

  const order = swapOrder({
    orderNo: "ORD2",
    createTime: base / 1000,
    priceCash: "25",
    extendInfo: { order_finish_info: { finish_time: (base + 5 * MIN) / 1000 } },
  });
  assert.deepEqual(syncSwapOrders([order], scope), { upserted: 1, merged: 0, ignored: 0 });

  let list = listEnergySessions(scope);
  assert.equal(list.total, 2);
  assert.deepEqual(new Set(list.sessions.map((s) => s.kind)), new Set(["charge", "swap"]));
  const charge = getEnergySession(scope, chargeId)?.session;
  assert.ok(charge);
  assert.equal(charge.kind, "charge");
  assert.equal(charge.orderCost, null);
  assert.equal(charge.cost, null);
  const swap = getEnergySession(scope, `swap:${scope.profile}:${scope.vehicleId}:ORD2`)?.session;
  assert.ok(swap);
  assert.equal(swap.kind, "swap");
  assert.equal(swap.orderCost, 25);
  assert.equal(swap.costSource, "order");

  // 订单存在时，同窗口的换电遥测不再创建临时换电会话
  const swapAt = base + 2 * HOUR;
  syncSwapOrders([swapOrder({
    orderNo: "ORD3",
    createTime: swapAt / 1000,
    priceCash: "12",
    extendInfo: { order_finish_info: { finish_time: (swapAt + 5 * MIN) / 1000 } },
  })], scope);
  recordAll([
    swapping({ profile: scope.profile, vehicleId: scope.vehicleId, ts: swapAt + MIN, soc: 20 }),
    swapping({ profile: scope.profile, vehicleId: scope.vehicleId, ts: swapAt + 4 * MIN, soc: 60 }),
  ]);
  const synced = syncEnergyFromPositions(scope);
  assert.equal(synced.swap, 0);
  assert.equal(synced.charge, 1);
  assert.equal(listEnergySessions(scope).total, 3);
  assert.equal(getEnergySession(scope, `swap:${scope.profile}:${scope.vehicleId}:pos:${swapAt + MIN}`), null);
});

test("syncSwapOrders skips a throwing order and guards non-string location fields without losing valid orders", () => {
  const scope: EnergyScope = { profile: "p-swap-malformed", vehicleId: "v1" };
  const base = Date.UTC(2026, 6, 6, 2, 0, 0);
  const valid1 = swapOrder({
    orderNo: "GOOD1",
    createTime: base / 1000,
    resourceAddress: "上海欢乐谷蔚来换电站",
    priceCash: "11",
  });
  // 历史/损坏数据：位置字段均为非字符串，不应抛错中断整批
  const badLocation = swapOrder({
    orderNo: "BAD-LOC",
    createTime: base / 1000 + 60,
    resourceAddress: { broken: true } as unknown as string,
    pickUpName: ["bad"] as unknown as string,
    returnName: { bad: 1 } as unknown as string,
    address: { bad: 2 } as unknown as string,
    priceCash: "12",
    extendInfo: {
      order_finish_info: { finish_time: (base + 60_000 + 5 * MIN) / 1000 },
      dealer_info: { dealer_name: { bad: 3 } },
    },
  });
  // 数字型地址按字符串收窄
  const numericAddress = swapOrder({
    orderNo: "BAD-NUM",
    createTime: base / 1000 + 120,
    resourceAddress: 12345 as unknown as string,
    priceCash: "13",
  });
  // 处理过程中抛错的订单应被单独跳过，不能回滚已处理的订单
  const throwing = swapOrder({
    orderNo: { toString() { throw new Error("corrupt orderNo"); } } as unknown as string,
    createTime: base / 1000 + 180,
    priceCash: "14",
  });
  const valid2 = swapOrder({
    orderNo: "GOOD2",
    createTime: base / 1000 + 240,
    resourceAddress: "南京蔚来换电站",
    priceCash: "15",
  });

  const result = syncSwapOrders([valid1, badLocation, numericAddress, throwing, valid2], scope);
  assert.deepEqual(result, { upserted: 4, merged: 0, ignored: 1 });

  const list = listEnergySessions(scope);
  assert.equal(list.total, 4);
  const byOrder = new Map(list.sessions.map((s) => [s.orderNo, s]));
  assert.equal(byOrder.get("GOOD1")?.address, "上海欢乐谷");
  assert.equal(byOrder.get("GOOD1")?.stationName, "上海欢乐谷");
  assert.equal(byOrder.get("GOOD1")?.orderCost, 11);
  assert.equal(byOrder.get("GOOD2")?.address, "南京");
  assert.equal(byOrder.get("GOOD2")?.stationName, "南京");
  assert.equal(byOrder.get("GOOD2")?.orderCost, 15);
  assert.ok(byOrder.get("BAD-LOC"));
  assert.equal(byOrder.get("BAD-LOC")?.address, null);
  assert.equal(byOrder.get("BAD-LOC")?.stationName, null);
  assert.equal(byOrder.get("BAD-LOC")?.orderCost, 12);
  assert.equal(byOrder.get("BAD-NUM")?.address, "12345");
  assert.equal(byOrder.get("BAD-NUM")?.orderCost, 13);
});

test("syncSwapOrders rolls back a partially written failing order via savepoint and keeps the batch", () => {
  const scope: EnergyScope = { profile: "p-swap-savepoint", vehicleId: "v1" };
  const base = Date.UTC(2026, 6, 9, 2, 0, 0);
  // 为失败订单提供附近采样，使其在写入会话后于采样写入阶段失败
  recordVehicleLog(pos({
    profile: scope.profile, vehicleId: scope.vehicleId, ts: base + 2 * MIN, soc: 50, vehicleState: 2,
  }));
  const failingId = `swap:${scope.profile}:${scope.vehicleId}:FAIL-SAMPLES`;
  const db = new DatabaseSync(path.join(dir, "nio-mate.db"));
  try {
    db.exec(`CREATE TRIGGER fail_failing_order_samples BEFORE INSERT ON energy_samples
      WHEN NEW.session_id = '${failingId}'
      BEGIN SELECT RAISE(ABORT, 'sample write failed'); END`);
    const orders = [
      swapOrder({
        orderNo: "OK-BEFORE",
        createTime: (base - HOUR) / 1000,
        resourceAddress: "前一站蔚来换电站",
        priceCash: "10",
        extendInfo: { order_finish_info: { finish_time: (base - HOUR + 5 * MIN) / 1000 } },
      }),
      swapOrder({
        orderNo: "FAIL-SAMPLES",
        createTime: base / 1000,
        resourceAddress: "失败站蔚来换电站",
        priceCash: "20",
        extendInfo: { order_finish_info: { finish_time: (base + 5 * MIN) / 1000 } },
      }),
      swapOrder({
        orderNo: "OK-AFTER",
        createTime: (base + HOUR) / 1000,
        resourceAddress: "后一站蔚来换电站",
        priceCash: "30",
        extendInfo: { order_finish_info: { finish_time: (base + HOUR + 5 * MIN) / 1000 } },
      }),
    ];
    const result = syncSwapOrders(orders, scope);
    assert.deepEqual(result, { upserted: 2, merged: 0, ignored: 1 });

    const list = listEnergySessions(scope);
    assert.deepEqual(list.sessions.map((s) => s.orderNo).sort(), ["OK-AFTER", "OK-BEFORE"]);
    assert.equal(getEnergySession(scope, failingId), null);
    const failedSamples = db.prepare(`SELECT COUNT(*) AS n FROM energy_samples WHERE session_id = ?`)
      .get(failingId) as { n: number };
    assert.equal(Number(failedSamples.n), 0);
  } finally {
    db.exec("DROP TRIGGER IF EXISTS fail_failing_order_samples");
    db.close();
  }
});

// ---------------------------------------------------------------------------
// 费用覆盖与地理围栏
// ---------------------------------------------------------------------------

test("manual cost survives re-sync and clears to the next cost precedence", () => {
  const scope: EnergyScope = { profile: "p-manual", vehicleId: "v1" };
  const base = Date.UTC(2026, 5, 6, 2, 0, 0);
  recordAll([
    charging({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base, soc: 20 }),
    charging({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base + 10 * MIN, soc: 40 }),
  ]);
  syncEnergyFromPositions(scope);
  const id = `charge:${scope.profile}:${scope.vehicleId}:${base}`;

  let updated = overrideEnergyCost(scope, id, { cost: 12.34, notes: " 备注1 " });
  assert.ok(updated);
  assert.equal(updated.manualCost, 12.34);
  assert.equal(updated.cost, 12.34);
  assert.equal(updated.costSource, "manual");
  assert.equal(updated.notes, "备注1");
  assert.equal(updated.orderCost, null);

  // 新增采样重新同步后，手动覆盖与备注保持不变
  recordVehicleLog(charging({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base + 20 * MIN, soc: 60 }));
  syncEnergyFromPositions(scope);
  updated = getEnergySession(scope, id)?.session ?? null;
  assert.ok(updated);
  assert.equal(updated.energyKwh, 30);
  assert.equal(updated.durationMin, 20);
  assert.equal(updated.manualCost, 12.34);
  assert.equal(updated.cost, 12.34);
  assert.equal(updated.costSource, "manual");
  assert.equal(updated.notes, "备注1");

  // 清除手动费用回到无费用；备注省略时保留
  updated = overrideEnergyCost(scope, id, { cost: null });
  assert.ok(updated);
  assert.equal(updated.manualCost, null);
  assert.equal(updated.cost, null);
  assert.equal(updated.costSource, "none");
  assert.equal(updated.notes, "备注1");

  // 围栏存在时，清除手动费用回落到围栏费用
  createGeofence(scope, {
    name: "家", lat: 31.2, lng: 121.4, radiusM: 500, costPerKwh: 1, costPerMinute: 0, sessionFee: 0.5,
  });
  updated = overrideEnergyCost(scope, id, { cost: 7.5 });
  assert.ok(updated);
  assert.equal(updated.costSource, "manual");
  updated = overrideEnergyCost(scope, id, { cost: null, notes: null });
  assert.ok(updated);
  assert.equal(updated.manualCost, null);
  assert.equal(updated.notes, null);
  assert.equal(updated.costSource, "geofence");
  assert.equal(updated.cost, 30.5);
  assert.ok(updated.geofenceId);
});

test("geofences use additive pricing, nearest match, radius boundaries and scope-isolated CRUD", () => {
  assert.equal(
    calculateGeofenceCost(10, 30, { costPerKwh: 1.2, costPerMinute: 0.5, sessionFee: 2 }),
    29,
  );
  assert.equal(
    calculateGeofenceCost(null, null, { costPerKwh: 1, costPerMinute: 1, sessionFee: 3 }),
    3,
  );

  const far = haversineMeters(31.21, 121.4, 31.2, 121.4);
  const fences: GeofenceRecord[] = [
    { id: "a", profile: "p", vehicleId: "v", name: "A", lat: 31.2, lng: 121.4, radiusM: far - 0.5, costPerKwh: 0, costPerMinute: 0, sessionFee: 0, notes: null, createdAt: 1, updatedAt: 1 },
    { id: "b", profile: "p", vehicleId: "v", name: "B", lat: 31.2, lng: 121.4, radiusM: far + 0.5, costPerKwh: 0, costPerMinute: 0, sessionFee: 0, notes: null, createdAt: 1, updatedAt: 1 },
  ];
  assert.equal(matchGeofence(fences, 31.21, 121.4)?.id, "b");
  assert.equal(matchGeofence(fences, 31.3, 121.4), null);
  assert.equal(matchGeofence(fences, null, 121.4), null);
  assert.equal(matchGeofence(fences, Number.NaN, 121.4), null);

  // 同一位置：更小半径胜出；距离半径都相同时最小 id 胜出
  const closer: GeofenceRecord[] = [
    { ...fences[0], id: "wide", radiusM: 1000 },
    { ...fences[0], id: "small", radiusM: 200 },
    { ...fences[0], id: "small2", radiusM: 200 },
  ];
  assert.equal(matchGeofence(closer, 31.2, 121.4)?.id, "small");

  const scope: EnergyScope = { profile: "p-geo", vehicleId: "v1" };
  const otherScope: EnergyScope = { profile: "p-other", vehicleId: "v1" };
  const base = Date.UTC(2026, 5, 7, 2, 0, 0);
  recordAll([
    charging({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base, soc: 0 }),
    charging({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base + 10 * MIN, soc: 20 }),
  ]);
  syncEnergyFromPositions(scope);
  const sessionId = `charge:${scope.profile}:${scope.vehicleId}:${base}`;

  const fenceA = createGeofence(scope, {
    name: "A", lat: 31.201, lng: 121.4, radiusM: 500,
    costPerKwh: 1.2, costPerMinute: 0.5, sessionFee: 2,
  });
  let session = getEnergySession(scope, sessionId)?.session;
  assert.ok(session);
  assert.equal(session.geofenceId, fenceA.id);
  assert.equal(session.geofenceName, "A");
  assert.equal(session.geofenceCost, 25);
  assert.equal(session.cost, 25);
  assert.equal(session.costSource, "geofence");

  const fenceB = createGeofence(scope, {
    name: "B", lat: 31.2, lng: 121.4, radiusM: 100,
    costPerKwh: 2, costPerMinute: 0.1, sessionFee: 1,
  });
  session = getEnergySession(scope, sessionId)?.session;
  assert.ok(session);
  assert.equal(session.geofenceId, fenceB.id);
  assert.equal(session.geofenceCost, 32);
  assert.equal(session.cost, 32);

  const renamed = updateGeofence(scope, fenceB.id, { name: "B2", costPerKwh: 3 });
  assert.ok(renamed);
  assert.equal(renamed.name, "B2");
  session = getEnergySession(scope, sessionId)?.session;
  assert.ok(session);
  assert.equal(session.geofenceName, "B2");
  assert.equal(session.geofenceCost, 47);
  assert.equal(session.cost, 47);

  assert.throws(() => updateGeofence(scope, fenceB.id, { radiusM: -1 }), /地理围栏参数无效/);

  // scope 隔离
  assert.equal(listGeofences(scope).length, 2);
  assert.deepEqual(listGeofences(otherScope), []);
  assert.equal(listGeofences({ profile: scope.profile, vehicleId: "v2" }).length, 0);
  assert.equal(updateGeofence(otherScope, fenceB.id, { name: "X" }), null);
  assert.equal(deleteGeofence(otherScope, fenceB.id), false);
  assert.equal(getEnergySession(otherScope, sessionId), null);
  assert.equal(overrideEnergyCost(otherScope, sessionId, { cost: 1 }), null);
  assert.equal(deleteGeofence(scope, "missing"), false);

  // 删除最近围栏后回落到上一个围栏
  assert.equal(deleteGeofence(scope, fenceB.id), true);
  session = getEnergySession(scope, sessionId)?.session;
  assert.ok(session);
  assert.equal(session.geofenceId, fenceA.id);
  assert.equal(session.geofenceCost, 25);
  assert.equal(session.cost, 25);

  // 删除全部围栏后清除围栏引用与费用
  assert.equal(deleteGeofence(scope, fenceA.id), true);
  session = getEnergySession(scope, sessionId)?.session;
  assert.ok(session);
  assert.equal(session.geofenceId, null);
  assert.equal(session.geofenceName, null);
  assert.equal(session.geofenceCost, null);
  assert.equal(session.cost, null);
  assert.equal(session.costSource, "none");
});

test("swap geofence enrichment stores telemetry location, SOC bracket energy, windowed samples and cost precedence", () => {
  const scope: EnergyScope = { profile: "p-swap-geofence", vehicleId: "v1" };
  const base = Date.UTC(2026, 6, 7, 2, 0, 0);
  saveCarSettings(scope.profile, scope.vehicleId, { usableKwh: 100 });
  const fence = createGeofence(scope, {
    name: "换电围栏", lat: 31.2, lng: 121.4, radiusM: 500,
    costPerKwh: 1.2, costPerMinute: 0.5, sessionFee: 2,
  });

  recordAll([
    // 在 SOC 括号 ±60m 内，但早于采样窗口 [start-5m, end+5m]
    pos({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base - 30 * MIN, soc: 5, lat: 31.25, lng: 121.45 }),
    // 换电前 SOC 观测（不在 [start, end] 窗口内，且不在围栏附近）
    pos({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base - 2 * MIN, soc: 20, lat: 31.25, lng: 121.45 }),
    // 换电站内的换电采样：位置应从此处选取
    swapping({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base + MIN, soc: 30, lat: 31.2005, lng: 121.4005 }),
    // 换电后 SOC 观测（采样窗口内，但不在 [start, end] 窗口内）
    pos({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base + 6 * MIN, soc: 60, lat: 31.25, lng: 121.45 }),
    // 晚于 end+5m，不应写入采样
    pos({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base + 15 * MIN, soc: 70, lat: 31.25, lng: 121.45 }),
  ]);

  const order = swapOrder({
    orderNo: "GEO1",
    createTime: base / 1000,
    resourceAddress: "测试换电站",
    priceCash: "30",
    extendInfo: { order_finish_info: { finish_time: (base + 5 * MIN) / 1000 } },
  });
  assert.deepEqual(syncSwapOrders([order], scope), { upserted: 1, merged: 0, ignored: 0 });
  const orderId = `swap:${scope.profile}:${scope.vehicleId}:GEO1`;
  const detail = getEnergySession(scope, orderId);
  assert.ok(detail);
  const session = detail.session;
  assert.equal(session.lat, 31.2005);
  assert.equal(session.lng, 121.4005);
  assert.equal(session.startSoc, 20);
  assert.equal(session.endSoc, 60);
  assert.equal(session.energyKwh, 40);
  assert.equal(session.energySource, "soc_delta");
  assert.equal(session.durationMin, 5);
  assert.equal(session.geofenceId, fence.id);
  assert.equal(session.geofenceName, "换电围栏");
  assert.equal(session.geofenceCost, 52.5); // 40 kWh * 1.2 + 5 min * 0.5 + 2
  assert.equal(session.orderCost, 30);
  assert.equal(session.manualCost, null);
  // 成本优先级：订单价优先于围栏价
  assert.equal(session.cost, 30);
  assert.equal(session.costSource, "order");
  assert.deepEqual(detail.samples.map((s) => s.sampledAt), [base - 2 * MIN, base + MIN, base + 6 * MIN]);
  assert.deepEqual(detail.samples.map((s) => s.soc), [20, 30, 60]);

  // 手动费用优先于订单价；清除后回落到订单价
  let updated = overrideEnergyCost(scope, orderId, { cost: 99 });
  assert.ok(updated);
  assert.equal(updated.cost, 99);
  assert.equal(updated.costSource, "manual");
  assert.equal(updated.orderCost, 30);
  assert.equal(updated.geofenceCost, 52.5);
  updated = overrideEnergyCost(scope, orderId, { cost: null });
  assert.ok(updated);
  assert.equal(updated.cost, 30);
  assert.equal(updated.costSource, "order");

  // 无订单费用的换电：围栏费用生效；手动费用清除后回落围栏费用
  const base2 = base + 2 * HOUR;
  recordAll([
    pos({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base2 - 2 * MIN, soc: 10, lat: 31.25, lng: 121.45 }),
    swapping({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base2 + MIN, soc: 25, lat: 31.2002, lng: 121.4002 }),
    pos({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base2 + 6 * MIN, soc: 40, lat: 31.25, lng: 121.45 }),
  ]);
  const freeOrder = swapOrder({
    orderNo: "GEO2",
    createTime: base2 / 1000,
    extendInfo: { order_finish_info: { finish_time: (base2 + 5 * MIN) / 1000 } },
  });
  assert.deepEqual(syncSwapOrders([freeOrder], scope), { upserted: 1, merged: 0, ignored: 0 });
  const geoId = `swap:${scope.profile}:${scope.vehicleId}:GEO2`;
  let geoSession = getEnergySession(scope, geoId)?.session;
  assert.ok(geoSession);
  assert.equal(geoSession.lat, 31.2002);
  assert.equal(geoSession.lng, 121.4002);
  assert.equal(geoSession.energyKwh, 30);
  assert.equal(geoSession.orderCost, null);
  assert.equal(geoSession.geofenceId, fence.id);
  assert.equal(geoSession.geofenceName, "换电围栏");
  assert.equal(geoSession.geofenceCost, 40.5); // 30 kWh * 1.2 + 5 min * 0.5 + 2
  assert.equal(geoSession.cost, 40.5);
  assert.equal(geoSession.costSource, "geofence");

  updated = overrideEnergyCost(scope, geoId, { cost: 5 });
  assert.ok(updated);
  assert.equal(updated.cost, 5);
  assert.equal(updated.costSource, "manual");
  updated = overrideEnergyCost(scope, geoId, { cost: null });
  assert.ok(updated);
  assert.equal(updated.cost, 40.5);
  assert.equal(updated.costSource, "geofence");
  assert.equal(updated.geofenceCost, 40.5);

  // 临时换电（仅遥测）同样命中围栏，手动费用清除后回落围栏费用
  const provScope: EnergyScope = { profile: "p-swap-geofence-pos", vehicleId: "v1" };
  saveCarSettings(provScope.profile, provScope.vehicleId, { usableKwh: 100 });
  const provFence = createGeofence(provScope, {
    name: "临时围栏", lat: 31.2, lng: 121.4, radiusM: 500,
    costPerKwh: 1, costPerMinute: 0, sessionFee: 1,
  });
  const pBase = Date.UTC(2026, 6, 7, 6, 0, 0);
  recordAll([
    swapping({ profile: provScope.profile, vehicleId: provScope.vehicleId, ts: pBase, soc: 10, lat: 31.2001, lng: 121.4001 }),
    swapping({ profile: provScope.profile, vehicleId: provScope.vehicleId, ts: pBase + 5 * MIN, soc: 30, lat: 31.2001, lng: 121.4001 }),
  ]);
  assert.deepEqual(syncEnergyFromPositions(provScope), { charge: 0, swap: 1, samples: 2 });
  const provId = `swap:${provScope.profile}:${provScope.vehicleId}:pos:${pBase}`;
  const provDetail = getEnergySession(provScope, provId);
  assert.ok(provDetail);
  assert.equal(provDetail.session.lat, 31.2001);
  assert.equal(provDetail.session.lng, 121.4001);
  assert.equal(provDetail.session.energyKwh, 20);
  assert.equal(provDetail.session.durationMin, 5);
  assert.equal(provDetail.session.geofenceId, provFence.id);
  assert.equal(provDetail.session.geofenceName, "临时围栏");
  assert.equal(provDetail.session.geofenceCost, 21); // 20 kWh * 1 + 1
  assert.equal(provDetail.session.cost, 21);
  assert.equal(provDetail.session.costSource, "geofence");
  assert.equal(provDetail.samples.length, 2);
  updated = overrideEnergyCost(provScope, provId, { cost: 8 });
  assert.ok(updated);
  assert.equal(updated.cost, 8);
  assert.equal(updated.costSource, "manual");
  updated = overrideEnergyCost(provScope, provId, { cost: null });
  assert.ok(updated);
  assert.equal(updated.cost, 21);
  assert.equal(updated.costSource, "geofence");
});

// ---------------------------------------------------------------------------
// 汇总、列表与范围隔离
// ---------------------------------------------------------------------------

test("summarizeEnergy and listEnergySessions keep charge and swap separate with filters and monthly buckets", () => {
  const scope: EnergyScope = { profile: "p-summary", vehicleId: "v1" };

  const charge1 = Date.UTC(2026, 4, 31, 15, 0, 0); // Asia/Shanghai 2026-05-31 23:00
  recordAll([
    charging({ profile: scope.profile, vehicleId: scope.vehicleId, ts: charge1, soc: 20 }),
    charging({ profile: scope.profile, vehicleId: scope.vehicleId, ts: charge1 + 30 * MIN, soc: 40 }),
  ]);

  const charge2 = Date.UTC(2026, 5, 30, 17, 0, 0); // Asia/Shanghai 2026-07-01 01:00
  recordVehicleLog(charging({ profile: scope.profile, vehicleId: scope.vehicleId, ts: charge2, soc: 50 }));

  const swapAt = Date.UTC(2026, 5, 10, 2, 0, 0); // Asia/Shanghai 2026-06-10 10:00
  recordAll([
    pos({ profile: scope.profile, vehicleId: scope.vehicleId, ts: swapAt - 20 * MIN, soc: 30, vehicleState: 2 }),
    pos({ profile: scope.profile, vehicleId: scope.vehicleId, ts: swapAt + 15 * MIN, soc: 50, vehicleState: 2 }),
  ]);

  syncEnergyFromPositions(scope);
  syncSwapOrders([
    swapOrder({
      orderNo: "SUM-SWAP",
      createTime: swapAt / 1000,
      priceCash: "35",
      extendInfo: { order_finish_info: { finish_time: (swapAt + 10 * MIN) / 1000 } },
    }),
  ], scope);

  const id1 = `charge:${scope.profile}:${scope.vehicleId}:${charge1}`;
  const id2 = `charge:${scope.profile}:${scope.vehicleId}:${charge2}`;
  overrideEnergyCost(scope, id1, { cost: 20 });
  overrideEnergyCost(scope, id2, { cost: 10 });

  const summary = summarizeEnergy(scope);
  assert.equal(summary.sessionCount, 3);
  assert.equal(summary.chargeCount, 2);
  assert.equal(summary.swapCount, 1);
  assert.equal(summary.energyKwh, 30);
  assert.equal(summary.chargeEnergyKwh, 15);
  assert.equal(summary.swapEnergyKwh, 15);
  assert.equal(summary.cost, 65);
  assert.equal(summary.chargeCost, 30);
  assert.equal(summary.swapCost, 35);
  assert.equal(summary.durationMin, 40);
  assert.equal(summary.chargeDurationMin, 30);
  assert.equal(summary.swapDurationMin, 10);
  assert.equal(summary.avgCostPerKwh, 2.17);
  assert.equal(summary.currency, "CNY");
  assert.equal(summary.from, null);
  assert.equal(summary.to, null);
  assert.deepEqual(summary.monthly.map((m) => m.month), ["2026-05", "2026-06", "2026-07"]);
  const june = summary.monthly[1];
  assert.equal(june.sessionCount, 1);
  assert.equal(june.chargeCount, 0);
  assert.equal(june.swapCount, 1);
  assert.equal(june.energyKwh, 15);
  assert.equal(june.cost, 35);
  assert.equal(june.durationMin, 10);

  const swapSummary = summarizeEnergy(scope, { kind: "swap" });
  assert.equal(swapSummary.sessionCount, 1);
  assert.equal(swapSummary.chargeCount, 0);
  assert.equal(swapSummary.swapCount, 1);
  assert.equal(swapSummary.energyKwh, 15);
  assert.equal(swapSummary.chargeEnergyKwh, 0);
  assert.equal(swapSummary.swapEnergyKwh, 15);
  assert.equal(swapSummary.cost, 35);
  assert.equal(swapSummary.chargeCost, 0);
  assert.equal(swapSummary.swapCost, 35);
  assert.equal(swapSummary.monthly.length, 1);
  assert.equal(swapSummary.monthly[0].month, "2026-06");

  const chargeSummary = summarizeEnergy(scope, { kind: "charge" });
  assert.equal(chargeSummary.chargeCount, 2);
  assert.equal(chargeSummary.swapCount, 0);
  assert.equal(chargeSummary.chargeEnergyKwh, 15);
  assert.equal(chargeSummary.chargeCost, 30);
  assert.equal(chargeSummary.avgCostPerKwh, 2);

  const ranged = summarizeEnergy(scope, { from: charge2, to: charge2 + 1 });
  assert.equal(ranged.sessionCount, 1);
  assert.equal(ranged.from, charge2);
  assert.equal(ranged.to, charge2 + 1);
  assert.equal(ranged.monthly[0].month, "2026-07");

  const all = listEnergySessions(scope);
  assert.equal(all.total, 3);
  assert.deepEqual(all.sessions.map((s) => s.startAt), [charge2, swapAt, charge1]);

  const page = listEnergySessions(scope, { limit: 1, offset: 1 });
  assert.equal(page.total, 3);
  assert.equal(page.sessions.length, 1);
  assert.equal(page.sessions[0].kind, "swap");

  const chargeOnly = listEnergySessions(scope, { kind: "charge" });
  assert.equal(chargeOnly.total, 2);
  assert.ok(chargeOnly.sessions.every((s) => s.kind === "charge"));

  const filtered = listEnergySessions(scope, { from: charge1, to: charge2 });
  assert.equal(filtered.total, 2);
  assert.ok(filtered.sessions.every((s) => s.startAt >= charge1 && s.startAt < charge2));

  const empty = summarizeEnergy({ profile: "p-no-sessions", vehicleId: "v1" });
  assert.equal(empty.sessionCount, 0);
  assert.equal(empty.cost, 0);
  assert.equal(empty.avgCostPerKwh, null);
  assert.deepEqual(empty.monthly, []);
  assert.equal(empty.currency, "CNY");
  assert.deepEqual(listEnergySessions({ profile: "p-no-sessions", vehicleId: "v1" }), { sessions: [], total: 0 });
});

test("profile and vehicle scope isolation plus drive detail", () => {
  const base = Date.UTC(2026, 5, 8, 2, 0, 0);
  const scopes: EnergyScope[] = [
    { profile: "p-scope", vehicleId: "v1" },
    { profile: "p-scope", vehicleId: "v2" },
    { profile: "p-scope2", vehicleId: "v1" },
  ];
  for (const scope of scopes) {
    recordVehicleLog(charging({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base, soc: 10 }));
    recordVehicleLog(charging({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base + 10 * MIN, soc: 30 }));
    syncEnergyFromPositions(scope);
  }
  for (const scope of scopes) {
    const list = listEnergySessions(scope);
    assert.equal(list.total, 1);
    assert.equal(list.sessions[0].profile, scope.profile);
    assert.equal(list.sessions[0].vehicleId, scope.vehicleId);
    const summary = summarizeEnergy(scope);
    assert.equal(summary.sessionCount, 1);
    assert.equal(summary.energyKwh, 15);
  }
  const id = `charge:p-scope:v1:${base}`;
  assert.ok(getEnergySession({ profile: "p-scope", vehicleId: "v1" }, id));
  assert.equal(getEnergySession({ profile: "p-scope", vehicleId: "v2" }, id), null);
  assert.equal(getEnergySession({ profile: "p-scope2", vehicleId: "v1" }, id), null);
  assert.equal(overrideEnergyCost({ profile: "p-scope", vehicleId: "v2" }, id, { cost: 1 }), null);

  // 行程详情
  const driveBase = Date.UTC(2026, 5, 9, 1, 0, 0);
  const driveScope: EnergyScope = { profile: "p-scope", vehicleId: "v1" };
  recordAll([
    pos({ profile: driveScope.profile, vehicleId: driveScope.vehicleId, ts: driveBase, lat: 31.2, lng: 121.4, vehicleState: 2 }),
    pos({ profile: driveScope.profile, vehicleId: driveScope.vehicleId, ts: driveBase + MIN, lat: 31.2, lng: 121.4, soc: 80, vehicleState: 1 }),
    pos({ profile: driveScope.profile, vehicleId: driveScope.vehicleId, ts: driveBase + 2 * MIN, lat: 31.21, lng: 121.41, soc: 79, vehicleState: 1 }),
    pos({ profile: driveScope.profile, vehicleId: driveScope.vehicleId, ts: driveBase + 3 * MIN, lat: 0, lng: 0, soc: 78, vehicleState: 1 }),
    pos({ profile: driveScope.profile, vehicleId: driveScope.vehicleId, ts: driveBase + 4 * MIN, lat: 31.22, lng: 121.42, soc: 78, vehicleState: 2 }),
  ]);
  const drives = listDrives(driveScope.profile, driveScope.vehicleId);
  assert.equal(drives.length, 1);
  const detail = getDriveDetail(driveScope, drives[0].id);
  assert.ok(detail);
  assert.equal(detail.drive.id, drives[0].id);
  assert.equal(detail.positions.length, 2);
  assert.ok(detail.positions.every((p) => p.lat !== 0 && p.lng !== 0));
  assert.deepEqual(detail.positions.map((p) => p.sampledAt), [driveBase + MIN, driveBase + 2 * MIN]);
  assert.equal(getDriveDetail({ profile: "p-scope", vehicleId: "v2" }, drives[0].id), null);
  assert.equal(getDriveDetail(driveScope, "missing-drive"), null);
});

// ---------------------------------------------------------------------------
// 回填与降级
// ---------------------------------------------------------------------------

test("ensureEnergyBackfilled materializes positions and swap orders once, and syncSwapOrdersFromDb attributes profile orders", () => {
  const scope: EnergyScope = { profile: "p-back", vehicleId: "v1" };
  const base = Date.UTC(2026, 5, 10, 2, 0, 0);
  recordVehicleLog(charging({ profile: scope.profile, vehicleId: scope.vehicleId, ts: base, soc: 20 }));
  recordOrdersToDb([
    swapOrder({ orderNo: "BK1", createTime: (base + 3 * HOUR) / 1000, priceCash: "18" }),
    swapOrder({ orderNo: "BK-CHARGE", orderType: "pe_shaman", createTime: (base + 4 * HOUR) / 1000 }),
  ], scope.profile);
  assert.equal(listEnergySessions(scope).total, 0);

  ensureEnergyBackfilled(scope);
  const list = listEnergySessions(scope);
  assert.equal(list.total, 2);
  assert.ok(list.sessions.some((s) => s.kind === "charge"));
  assert.ok(list.sessions.some((s) => s.kind === "swap" && s.orderNo === "BK1" && s.orderCost === 18));

  ensureEnergyBackfilled(scope);
  assert.equal(listEnergySessions(scope).total, 2);

  const dbScope: EnergyScope = { profile: "p-dborders", vehicleId: "default" };
  recordOrdersToDb([
    swapOrder({ orderNo: "DB1", createTime: (base + 5 * HOUR) / 1000 }),
    swapOrder({ orderNo: "DB2", orderType: "pe_shaman", createTime: (base + 6 * HOUR) / 1000 }),
  ], dbScope.profile);
  assert.equal(syncSwapOrdersFromDb(dbScope), 1);
  assert.equal(syncSwapOrdersFromDb(dbScope), 1);
  const dbList = listEnergySessions(dbScope);
  assert.equal(dbList.total, 1);
  assert.equal(dbList.sessions[0].orderNo, "DB1");
});

test("ensureEnergyBackfilled skips unchanged zero-session scopes until new positions or orders arrive", () => {
  const posScope: EnergyScope = { profile: "p-back-zero-pos", vehicleId: "v1" };
  const base = Date.UTC(2026, 6, 8, 2, 0, 0);
  // 仅停车采样：不会产生充电/换电会话
  recordAll([
    pos({ profile: posScope.profile, vehicleId: posScope.vehicleId, ts: base, soc: 70, vehicleState: 2 }),
    pos({ profile: posScope.profile, vehicleId: posScope.vehicleId, ts: base + 5 * MIN, soc: 69, vehicleState: 2 }),
  ]);
  ensureEnergyBackfilled(posScope);
  assert.equal(listEnergySessions(posScope).total, 0);

  const markerSql = `SELECT positions_count, positions_max_at, orders_count, orders_max_updated, checked_at
    FROM energy_backfill_state WHERE profile = ? AND vehicle_id = ?`;
  const db = new DatabaseSync(path.join(dir, "nio-mate.db"));
  try {
    let marker = db.prepare(markerSql).get(posScope.profile, posScope.vehicleId) as Record<string, unknown> | undefined;
    assert.ok(marker);
    assert.equal(Number(marker.positions_count), 2);
    assert.equal(Number(marker.positions_max_at), base + 5 * MIN);
    assert.equal(Number(marker.orders_count), 0);

    // 指纹未变时再次回填应直接短路，不重写标记
    db.prepare(`UPDATE energy_backfill_state SET checked_at = ? WHERE profile = ? AND vehicle_id = ?`)
      .run(424242, posScope.profile, posScope.vehicleId);
    ensureEnergyBackfilled(posScope);
    marker = db.prepare(markerSql).get(posScope.profile, posScope.vehicleId) as Record<string, unknown> | undefined;
    assert.equal(Number(marker?.checked_at), 424242);

    // 新充电采样到达：指纹变化，重新扫描并生成会话
    const chargeAt = base + HOUR;
    recordAll([
      charging({ profile: posScope.profile, vehicleId: posScope.vehicleId, ts: chargeAt, soc: 30 }),
      charging({ profile: posScope.profile, vehicleId: posScope.vehicleId, ts: chargeAt + 10 * MIN, soc: 50 }),
    ]);
    ensureEnergyBackfilled(posScope);
    marker = db.prepare(markerSql).get(posScope.profile, posScope.vehicleId) as Record<string, unknown> | undefined;
    assert.ok(marker);
    assert.notEqual(Number(marker.checked_at), 424242);
    assert.equal(Number(marker.positions_count), 4);
    assert.equal(Number(marker.positions_max_at), chargeAt + 10 * MIN);
    const sessions = listEnergySessions(posScope);
    assert.equal(sessions.total, 1);
    assert.equal(sessions.sessions[0].kind, "charge");
    assert.equal(sessions.sessions[0].startAt, chargeAt);

    // 仅订单范围：只有未完成订单时不产生会话，标记同样短路
    const orderScope: EnergyScope = { profile: "p-back-zero-order", vehicleId: "v1" };
    recordOrdersToDb([
      swapOrder({ orderNo: "PENDING1", orderStatus: "30", orderStatusName: "进行中", createTime: base / 1000 }),
    ], orderScope.profile);
    ensureEnergyBackfilled(orderScope);
    assert.equal(listEnergySessions(orderScope).total, 0);
    let orderMarker = db.prepare(markerSql).get(orderScope.profile, orderScope.vehicleId) as Record<string, unknown> | undefined;
    assert.ok(orderMarker);
    assert.equal(Number(orderMarker.orders_count), 1);
    assert.equal(Number(orderMarker.positions_count), 0);
    db.prepare(`UPDATE energy_backfill_state SET checked_at = ? WHERE profile = ? AND vehicle_id = ?`)
      .run(313131, orderScope.profile, orderScope.vehicleId);
    ensureEnergyBackfilled(orderScope);
    orderMarker = db.prepare(markerSql).get(orderScope.profile, orderScope.vehicleId) as Record<string, unknown> | undefined;
    assert.equal(Number(orderMarker?.checked_at), 313131);

    // 新完成订单到达：指纹变化，重新扫描并生成会话
    recordOrdersToDb([
      swapOrder({ orderNo: "DONE1", createTime: (base + 2 * HOUR) / 1000, priceCash: "20" }),
    ], orderScope.profile);
    ensureEnergyBackfilled(orderScope);
    orderMarker = db.prepare(markerSql).get(orderScope.profile, orderScope.vehicleId) as Record<string, unknown> | undefined;
    assert.ok(orderMarker);
    assert.notEqual(Number(orderMarker.checked_at), 313131);
    assert.equal(Number(orderMarker.orders_count), 2);
    const orderSessions = listEnergySessions(orderScope);
    assert.equal(orderSessions.total, 1);
    assert.equal(orderSessions.sessions[0].orderNo, "DONE1");
  } finally {
    db.close();
  }
});

test("domain functions fall back safely when SQLite is unavailable", () => {
  const previous = process.env.NIO_DATA_DIR;
  const blocker = path.join(dir, "not-a-directory");
  fs.writeFileSync(blocker, "block");
  process.env.NIO_DATA_DIR = blocker;
  const scope: EnergyScope = { profile: "p-broken", vehicleId: "v1" };
  try {
    assert.deepEqual(listEnergySessions(scope), { sessions: [], total: 0 });
    const summary = summarizeEnergy(scope);
    assert.equal(summary.sessionCount, 0);
    assert.equal(summary.energyKwh, 0);
    assert.equal(summary.avgCostPerKwh, null);
    assert.deepEqual(summary.monthly, []);
    assert.deepEqual(listGeofences(scope), []);
    assert.equal(getEnergySession(scope, "x"), null);
    assert.equal(getDriveDetail(scope, "x"), null);
    assert.equal(overrideEnergyCost(scope, "x", { cost: 1 }), null);
    assert.deepEqual(syncEnergyFromPositions(scope), { charge: 0, swap: 0, samples: 0 });
    assert.deepEqual(syncSwapOrders([swapOrder()], scope), { upserted: 0, merged: 0, ignored: 0 });
    assert.equal(syncSwapOrdersFromDb(scope), 0);
    assert.doesNotThrow(() => ensureEnergyBackfilled(scope));
    assert.doesNotThrow(() => recomputeEnergyCosts(scope));
    assert.equal(deleteGeofence(scope, "x"), false);
    assert.equal(updateGeofence(scope, "x", { name: "n" }), null);
    assert.doesNotThrow(() => createGeofence(scope, { name: "离线", lat: 31.2, lng: 121.4, radiusM: 100 }));
  } finally {
    process.env.NIO_DATA_DIR = previous;
  }
});

// ---------------------------------------------------------------------------
// 采集链路集成与 HTTP API
// ---------------------------------------------------------------------------

test("fetch-change repeated persistLedger keeps swap orders idempotent", async (t) => {
  const previousData = process.env.NIO_DATA_DIR;
  const dataDir = fs.mkdtempSync(path.join(dir, "change-int-"));
  process.env.NIO_DATA_DIR = dataDir;
  process.env.NIO_APP_MODE = "electron";
  process.env.NIO_CHANGE_API_MODE = "cursor";
  process.env.NIO_CHANGE_ACCESS_TOKEN = "test-token";
  delete process.env.NIO_CHANGE_API_URL;
  setDesktopSession(null);
  t.mock.method(globalThis, "fetch", async () => Response.json({
    resultCode: "0000",
    resultData: {
      data: [swapOrder({
        orderNo: "INT1",
        createTime: 1_770_000_000,
        orderStatus: 100 as unknown as string,
        orderStatusName: "完成",
        priceCash: "15",
      })],
      hasMore: false,
    },
  }));
  try {
    await runChangeOnce();
    const scope: EnergyScope = { profile: "local", vehicleId: "default" };
    let list = listEnergySessions(scope);
    assert.equal(list.total, 1);
    assert.equal(list.sessions[0].orderNo, "INT1");
    assert.equal(list.sessions[0].orderCost, 15);

    await runChangeOnce();
    list = listEnergySessions(scope);
    assert.equal(list.total, 1);
    assert.equal(getEnergySession(scope, list.sessions[0].id)?.session.orderNo, "INT1");
  } finally {
    setDesktopSession(null);
    process.env.NIO_DATA_DIR = previousData;
    delete process.env.NIO_CHANGE_API_MODE;
    delete process.env.NIO_CHANGE_ACCESS_TOKEN;
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

test("HTTP API exposes energy sessions, cost override, geofences and drive detail", async () => {
  const previousData = process.env.NIO_DATA_DIR;
  const apiData = fs.mkdtempSync(path.join(dir, "api-data-"));
  const envFile = path.join(dir, "api.env");
  fs.writeFileSync(envFile, "");
  const handle = await startAppServer({ staticDir: dir, dataDir: apiData, envFile });
  const base = `http://127.0.0.1:${handle.port}`;
  const seedScope: EnergyScope = { profile: "local", vehicleId: "default" };
  const jsonRequest = (method: string, body?: unknown) => ({
    method,
    headers: { "Content-Type": "application/json" },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
  try {
    let res = await fetch(`${base}/api/energy-summary?kind=bad`);
    assert.equal(res.status, 400);
    assert.equal(((await res.json()) as { error: string }).error, "无效的能源类型");

    res = await fetch(`${base}/api/energy-summary?from=100&to=100`);
    assert.equal(res.status, 400);
    assert.equal(((await res.json()) as { error: string }).error, "时间范围无效");

    res = await fetch(`${base}/api/energy-sessions?limit=0`);
    assert.equal(res.status, 400);
    assert.equal(((await res.json()) as { error: string }).error, "分页参数无效");

    res = await fetch(`${base}/api/energy-sessions`, { method: "POST" });
    assert.equal(res.status, 405);
    assert.equal(((await res.json()) as { error: string }).error, "method_not_allowed");

    res = await fetch(`${base}/api/geofences`, jsonRequest("POST", { name: "", lat: 0, lng: 0, radiusM: 1 }));
    assert.equal(res.status, 400);
    assert.equal(((await res.json()) as { error: string }).error, "地理围栏参数无效");

    res = await fetch(`${base}/api/geofences`, jsonRequest("POST", {
      name: " API 围栏 ", lat: 31.2, lng: 121.4, radiusM: 500,
      costPerKwh: 1, costPerMinute: 0, sessionFee: 0.5,
    }));
    assert.equal(res.status, 201);
    const created = (await res.json()) as { ok: boolean; geofence: GeofenceRecord };
    assert.equal(created.ok, true);
    assert.equal(created.geofence.name, "API 围栏");
    const fenceId = created.geofence.id;

    res = await fetch(`${base}/api/geofences/${encodeURIComponent(fenceId)}`, jsonRequest("PUT", { name: "API 围栏 2" }));
    assert.equal(res.status, 200);
    assert.equal(((await res.json()) as { geofence: GeofenceRecord }).geofence.name, "API 围栏 2");

    res = await fetch(`${base}/api/geofences/${encodeURIComponent(fenceId)}`, jsonRequest("PUT", { unknown: 1 }));
    assert.equal(res.status, 400);
    assert.equal(((await res.json()) as { error: string }).error, "地理围栏参数无效");

    res = await fetch(`${base}/api/geofences/%E0%A4%A`, { method: "DELETE" });
    assert.equal(res.status, 400);

    res = await fetch(`${base}/api/geofences`);
    assert.equal(res.status, 200);
    assert.equal(((await res.json()) as { geofences: GeofenceRecord[] }).geofences.length, 1);

    // 写入位置后首次 GET 触发回填
    const chargeAt = Date.UTC(2026, 5, 11, 2, 0, 0);
    recordVehicleLog(charging({ profile: seedScope.profile, vehicleId: seedScope.vehicleId, ts: chargeAt, soc: 0 }));
    recordVehicleLog(charging({ profile: seedScope.profile, vehicleId: seedScope.vehicleId, ts: chargeAt + 10 * MIN, soc: 20 }));
    res = await fetch(`${base}/api/energy-sessions`);
    assert.equal(res.status, 200);
    const listBody = (await res.json()) as {
      ok: boolean; sessions: Array<{ id: string; cost: number | null; costSource: string }>; total: number; limit: number; offset: number;
    };
    assert.equal(listBody.ok, true);
    assert.equal(listBody.total, 1);
    assert.equal(listBody.limit, 100);
    assert.equal(listBody.offset, 0);
    const sessionId = listBody.sessions[0].id;
    assert.equal(listBody.sessions[0].costSource, "geofence");

    res = await fetch(`${base}/api/energy-sessions/${encodeURIComponent(sessionId)}`);
    assert.equal(res.status, 200);
    const detailBody = (await res.json()) as { session: { id: string }; samples: unknown[] };
    assert.equal(detailBody.session.id, sessionId);
    assert.equal(detailBody.samples.length, 2);

    res = await fetch(`${base}/api/energy-sessions/${encodeURIComponent(sessionId)}/cost`, jsonRequest("PUT", { cost: 9.99, notes: " api " }));
    assert.equal(res.status, 200);
    const costBody = (await res.json()) as { session: { cost: number; costSource: string; notes: string } };
    assert.equal(costBody.session.cost, 9.99);
    assert.equal(costBody.session.costSource, "manual");
    assert.equal(costBody.session.notes, "api");

    res = await fetch(`${base}/api/energy-sessions/${encodeURIComponent(sessionId)}/cost`, jsonRequest("POST", { cost: null }));
    assert.equal(res.status, 200);
    assert.equal(((await res.json()) as { session: { costSource: string } }).session.costSource, "geofence");

    res = await fetch(`${base}/api/energy-sessions/${encodeURIComponent(sessionId)}/cost`, jsonRequest("PUT", {}));
    assert.equal(res.status, 400);
    assert.equal(((await res.json()) as { error: string }).error, "费用必须是非负数字");

    res = await fetch(`${base}/api/energy-sessions/${encodeURIComponent(sessionId)}/cost`, jsonRequest("PUT", { cost: 1, notes: "x".repeat(501) }));
    assert.equal(res.status, 400);
    assert.equal(((await res.json()) as { error: string }).error, "备注过长");

    res = await fetch(`${base}/api/energy-sessions/${encodeURIComponent(sessionId)}/cost`, jsonRequest("PUT", { cost: 1 }));
    await fetch(`${base}/api/energy-sessions/${encodeURIComponent(sessionId)}/cost`, jsonRequest("PUT", { cost: null }));

    res = await fetch(`${base}/api/energy-sessions/missing/cost`, jsonRequest("PUT", { cost: 1 }));
    assert.equal(res.status, 404);
    assert.equal(((await res.json()) as { error: string }).error, "not_found");

    res = await fetch(`${base}/api/energy-summary?kind=charge`);
    assert.equal(res.status, 200);
    const summaryBody = (await res.json()) as { summary: { chargeCount: number; sessionCount: number } };
    assert.equal(summaryBody.summary.sessionCount, 1);
    assert.equal(summaryBody.summary.chargeCount, 1);

    // 行程详情接口
    const driveBase = Date.UTC(2026, 5, 12, 1, 0, 0);
    recordVehicleLog(pos({ profile: seedScope.profile, vehicleId: seedScope.vehicleId, ts: driveBase, soc: 80, vehicleState: 1 }));
    recordVehicleLog(pos({ profile: seedScope.profile, vehicleId: seedScope.vehicleId, ts: driveBase + 2 * MIN, lat: 31.21, lng: 121.41, soc: 78, vehicleState: 1 }));
    recordVehicleLog(pos({ profile: seedScope.profile, vehicleId: seedScope.vehicleId, ts: driveBase + 12 * MIN, lat: 31.22, lng: 121.42, soc: 76, vehicleState: 1 }));
    recordVehicleLog(pos({ profile: seedScope.profile, vehicleId: seedScope.vehicleId, ts: driveBase + 13 * MIN, lat: 31.22, lng: 121.42, soc: 76, vehicleState: 2 }));
    res = await fetch(`${base}/api/drives`);
    assert.equal(res.status, 200);
    const drivesBody = (await res.json()) as { drives: Array<{ id: string }> };
    assert.equal(drivesBody.drives.length, 1);
    res = await fetch(`${base}/api/drives/${encodeURIComponent(drivesBody.drives[0].id)}`);
    assert.equal(res.status, 200);
    const driveDetail = (await res.json()) as { drive: { id: string }; positions: unknown[] };
    assert.equal(driveDetail.drive.id, drivesBody.drives[0].id);
    assert.ok(driveDetail.positions.length >= 2);
    res = await fetch(`${base}/api/drives/missing`);
    assert.equal(res.status, 404);

    res = await fetch(`${base}/api/geofences/${encodeURIComponent(fenceId)}`, { method: "DELETE" });
    assert.equal(res.status, 200);
    assert.deepEqual(await res.json(), { ok: true, id: fenceId });
    res = await fetch(`${base}/api/geofences/${encodeURIComponent(fenceId)}`, { method: "DELETE" });
    assert.equal(res.status, 404);

    res = await fetch(`${base}/api/energy-sessions`, jsonRequest("PUT", {}) );
    assert.equal(res.status, 405);
  } finally {
    await handle.close();
    process.env.NIO_DATA_DIR = previousData;
    fs.rmSync(apiData, { recursive: true, force: true });
  }
});
