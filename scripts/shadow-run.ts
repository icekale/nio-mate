/**
 * 影子回放执行器（D13）：读取场景 manifest，在临时 NIO_DATA_DIR 中重放 TS 领域写路径，
 * 并把查询结果投影为固定字段的 canonical JSON 快照。
 *
 * 必须通过 scripts/shadow-compare.ts#runTsScenario 或等价命令启动：
 *   TZ=Asia/Shanghai NIO_SHADOW_NOW=<ms> NIO_DATA_DIR=<tmp> \
 *     node --import tsx --import ./scripts/shadow-preload.ts scripts/shadow-run.ts <manifest> <out>
 */
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { isDirectCliInvocation } from "./cli-main.js";
import { queryAnalyticsDb, recordOrdersToDb } from "./analytics-store.js";
import {
  createGeofence,
  ensureEnergyBackfilled,
  getDriveDetail,
  getEnergySession,
  listEnergySessions,
  listGeofences,
  overrideEnergyCost,
  summarizeEnergy,
  syncEnergyFromPositions,
  syncSwapOrdersFromDb,
  type DrivePositionSample,
  type EnergyKind,
  type EnergyListQuery,
  type EnergySampleRecord,
  type EnergyScope,
  type EnergySessionRecord,
  type EnergySummary,
  type EnergySummaryBucket,
  type GeofenceInput,
  type GeofenceRecord,
} from "./energy-log.js";
import {
  listDrives,
  listSoftwareUpdates,
  listVehicleStates,
  recordVehicleLog,
  type DriveRecord,
  type SoftwareUpdateRecord,
  type VehicleLogPosition,
  type VehicleStateRecord,
} from "./vehicle-log.js";
import type { ServiceOrder } from "../src/lib/change.js";

const SUPPORTED_TZ = "Asia/Shanghai";

export const SHADOW_STEP_OPS = [
  "recordVehicleLog",
  "recordOrdersToDb",
  "createGeofence",
  "syncEnergyFromPositions",
  "syncSwapOrdersFromDb",
  "ensureEnergyBackfilled",
  "overrideEnergyCost",
] as const;
export type ShadowStepOp = (typeof SHADOW_STEP_OPS)[number];

export const SHADOW_QUERY_TYPES = [
  "listDrives",
  "listVehicleStates",
  "listSoftwareUpdates",
  "listEnergySessions",
  "getEnergySession",
  "summarizeEnergy",
  "listGeofences",
  "getDriveDetail",
  "energyBackfillState",
] as const;
export type ShadowQueryType = (typeof SHADOW_QUERY_TYPES)[number];

export interface ShadowStep {
  op: ShadowStepOp;
  scope?: EnergyScope;
  positions?: VehicleLogPosition[];
  orders?: ServiceOrder[];
  input?: GeofenceInput;
  from?: number;
  id?: string;
  cost?: number | null;
  notes?: string | null;
}

export interface ShadowListQuery {
  kind?: EnergyKind;
  from?: number;
  to?: number;
  limit?: number;
  offset?: number;
}

export interface ShadowSummaryQuery {
  kind?: EnergyKind;
  from?: number;
  to?: number;
}

export interface ShadowQuery {
  name: string;
  type: ShadowQueryType;
  scope?: EnergyScope;
  id?: string;
  limit?: number;
  query?: ShadowListQuery | ShadowSummaryQuery;
}

export interface ShadowManifest {
  scenario: string;
  tz: string;
  now: number;
  description?: string;
  scope: EnergyScope;
  steps: ShadowStep[];
  queries: ShadowQuery[];
}

export interface ShadowBackfillState {
  profile: string;
  vehicleId: string;
  positionsCount: number;
  positionsMaxAt: number | null;
  ordersCount: number;
  ordersMaxUpdated: number | null;
  checkedAt: number;
}

export interface ShadowSnapshot {
  scenario: string;
  tz: string;
  now: number;
  outputs: Record<string, unknown>;
}

function fail(message: string): never {
  throw new Error(`shadow manifest: ${message}`);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function readString(value: unknown, label: string): string {
  if (typeof value !== "string" || value.trim() === "") fail(`${label} 必须是非空字符串`);
  return value;
}

function readFiniteNumber(value: unknown, label: string): number {
  if (typeof value !== "number" || !Number.isFinite(value)) fail(`${label} 必须是有限数字`);
  return value;
}

function readInteger(value: unknown, label: string): number {
  const n = readFiniteNumber(value, label);
  if (!Number.isSafeInteger(n)) fail(`${label} 必须是安全整数`);
  return n;
}

function readNullableNumber(value: unknown, label: string): number | null {
  if (value === null) return null;
  return readFiniteNumber(value, label);
}

function parseScope(value: unknown, label: string): EnergyScope {
  if (!isRecord(value)) fail(`${label} 必须是 { profile, vehicleId } 对象`);
  const profile = readString(value.profile, `${label}.profile`);
  const vehicleId = readString(value.vehicleId, `${label}.vehicleId`);
  return { profile, vehicleId };
}

function parsePosition(value: unknown, label: string): VehicleLogPosition {
  if (!isRecord(value)) fail(`${label} 必须是对象`);
  let profile: string | undefined;
  if (value.profile !== undefined) profile = readString(value.profile, `${label}.profile`);
  const vehicleId = readString(value.vehicleId, `${label}.vehicleId`);
  const ts = readFiniteNumber(value.ts, `${label}.ts`);
  const softwareVersion = value.softwareVersion === null
    ? null
    : readString(value.softwareVersion, `${label}.softwareVersion`);
  return {
    ...(profile !== undefined ? { profile } : {}),
    vehicleId,
    ts,
    lat: readNullableNumber(value.lat, `${label}.lat`),
    lng: readNullableNumber(value.lng, `${label}.lng`),
    soc: readNullableNumber(value.soc, `${label}.soc`),
    rangeKm: readNullableNumber(value.rangeKm, `${label}.rangeKm`),
    actualRangeKm: readNullableNumber(value.actualRangeKm, `${label}.actualRangeKm`),
    mileage: readNullableNumber(value.mileage, `${label}.mileage`),
    vehicleState: readNullableNumber(value.vehicleState, `${label}.vehicleState`),
    chargeState: readNullableNumber(value.chargeState, `${label}.chargeState`),
    chargingPowerW: readNullableNumber(value.chargingPowerW, `${label}.chargingPowerW`),
    insideTemp: readNullableNumber(value.insideTemp, `${label}.insideTemp`),
    outsideTemp: readNullableNumber(value.outsideTemp, `${label}.outsideTemp`),
    softwareVersion,
  };
}

function parseSteps(value: unknown): ShadowStep[] {
  if (!Array.isArray(value)) fail("steps 必须是数组");
  return value.map((raw, index): ShadowStep => {
    const label = `steps[${index}]`;
    if (!isRecord(raw)) fail(`${label} 必须是对象`);
    const op = raw.op;
    if (typeof op !== "string" || !(SHADOW_STEP_OPS as readonly string[]).includes(op)) {
      fail(`${label}.op 不受支持: ${String(op)}`);
    }
    const step: ShadowStep = { op: op as ShadowStepOp };
    if (raw.scope !== undefined) step.scope = parseScope(raw.scope, `${label}.scope`);

    switch (step.op) {
      case "recordVehicleLog": {
        if (!Array.isArray(raw.positions)) fail(`${label}.positions 必须是数组`);
        step.positions = raw.positions.map((pos, j) => parsePosition(pos, `${label}.positions[${j}]`));
        break;
      }
      case "recordOrdersToDb": {
        if (!Array.isArray(raw.orders)) fail(`${label}.orders 必须是数组`);
        step.orders = raw.orders.map((order, j) => {
          if (!isRecord(order)) fail(`${label}.orders[${j}] 必须是对象`);
          return order as unknown as ServiceOrder;
        });
        break;
      }
      case "createGeofence": {
        if (!isRecord(raw.input)) fail(`${label}.input 必须是对象`);
        step.input = raw.input as unknown as GeofenceInput;
        break;
      }
      case "syncEnergyFromPositions": {
        if (raw.from !== undefined) step.from = readFiniteNumber(raw.from, `${label}.from`);
        break;
      }
      case "syncSwapOrdersFromDb":
      case "ensureEnergyBackfilled":
        break;
      case "overrideEnergyCost": {
        step.id = readString(raw.id, `${label}.id`);
        if (!Object.hasOwn(raw, "cost")) fail(`${label}.cost 必须显式给出（可为 null）`);
        step.cost = raw.cost === null ? null : readFiniteNumber(raw.cost, `${label}.cost`);
        if (Object.hasOwn(raw, "notes")) {
          if (raw.notes !== null && typeof raw.notes !== "string") {
            fail(`${label}.notes 必须是字符串或 null`);
          }
          step.notes = raw.notes;
        }
        break;
      }
    }
    return step;
  });
}

function parseQuery(raw: Record<string, unknown>, label: string): ShadowQuery {
  const name = readString(raw.name, `${label}.name`);
  const type = raw.type;
  if (typeof type !== "string" || !(SHADOW_QUERY_TYPES as readonly string[]).includes(type)) {
    fail(`${label}.type 不受支持: ${String(type)}`);
  }
  const query: ShadowQuery = { name, type: type as ShadowQueryType };
  if (raw.scope !== undefined) query.scope = parseScope(raw.scope, `${label}.scope`);

  switch (query.type) {
    case "listDrives":
    case "listVehicleStates":
    case "listSoftwareUpdates": {
      if (raw.limit !== undefined) query.limit = readInteger(raw.limit, `${label}.limit`);
      break;
    }
    case "listEnergySessions": {
      if (raw.query !== undefined) {
        if (!isRecord(raw.query)) fail(`${label}.query 必须是对象`);
        const q: ShadowListQuery = {};
        if (raw.query.kind !== undefined) {
          if (raw.query.kind !== "charge" && raw.query.kind !== "swap") fail(`${label}.query.kind 只能是 charge 或 swap`);
          q.kind = raw.query.kind;
        }
        if (raw.query.from !== undefined) q.from = readFiniteNumber(raw.query.from, `${label}.query.from`);
        if (raw.query.to !== undefined) q.to = readFiniteNumber(raw.query.to, `${label}.query.to`);
        if (raw.query.limit !== undefined) q.limit = readInteger(raw.query.limit, `${label}.query.limit`);
        if (raw.query.offset !== undefined) q.offset = readInteger(raw.query.offset, `${label}.query.offset`);
        query.query = q;
      }
      break;
    }
    case "summarizeEnergy": {
      if (raw.query !== undefined) {
        if (!isRecord(raw.query)) fail(`${label}.query 必须是对象`);
        const q: ShadowSummaryQuery = {};
        if (raw.query.kind !== undefined) {
          if (raw.query.kind !== "charge" && raw.query.kind !== "swap") fail(`${label}.query.kind 只能是 charge 或 swap`);
          q.kind = raw.query.kind;
        }
        if (raw.query.from !== undefined) q.from = readFiniteNumber(raw.query.from, `${label}.query.from`);
        if (raw.query.to !== undefined) q.to = readFiniteNumber(raw.query.to, `${label}.query.to`);
        query.query = q;
      }
      break;
    }
    case "getEnergySession":
    case "getDriveDetail": {
      query.id = readString(raw.id, `${label}.id`);
      break;
    }
    case "listGeofences":
    case "energyBackfillState":
      break;
  }
  return query;
}

function parseQueries(value: unknown): ShadowQuery[] {
  if (!Array.isArray(value)) fail("queries 必须是数组");
  const seen = new Set<string>();
  return value.map((raw, index) => {
    const label = `queries[${index}]`;
    if (!isRecord(raw)) fail(`${label} 必须是对象`);
    const query = parseQuery(raw, label);
    if (seen.has(query.name)) fail(`queries 中存在重复 name: ${query.name}`);
    seen.add(query.name);
    return query;
  });
}

export function parseManifest(raw: unknown): ShadowManifest {
  if (!isRecord(raw)) fail("根必须是 JSON 对象");
  const scenario = readString(raw.scenario, "scenario");
  const tz = readString(raw.tz, "tz");
  if (tz !== SUPPORTED_TZ) fail(`tz 仅支持 ${SUPPORTED_TZ}，收到 ${tz}`);
  const now = readInteger(raw.now, "now");
  if (now <= 0) fail("now 必须是正整数毫秒时间戳");
  if (raw.description !== undefined && typeof raw.description !== "string") {
    fail("description 必须是字符串");
  }
  const scope = parseScope(raw.scope, "scope");
  const manifest: ShadowManifest = {
    scenario,
    tz,
    now,
    ...(typeof raw.description === "string" ? { description: raw.description } : {}),
    scope,
    steps: parseSteps(raw.steps),
    queries: parseQueries(raw.queries),
  };
  return manifest;
}

export function loadManifest(filePath: string): ShadowManifest {
  let raw: unknown;
  try {
    raw = JSON.parse(fs.readFileSync(filePath, "utf8"));
  } catch (err) {
    throw new Error(`shadow-run: 无法读取 manifest ${filePath}: ${err instanceof Error ? err.message : String(err)}`);
  }
  return parseManifest(raw);
}

function assertShadowClock(manifest: ShadowManifest): void {
  if (process.env.NIO_SHADOW_PRELOAD !== "1") {
    throw new Error(
      "shadow-run: 未加载 scripts/shadow-preload.ts；请通过 shadow-compare 或 "
      + "`node --import tsx --import ./scripts/shadow-preload.ts scripts/shadow-run.ts` 启动",
    );
  }
  if (process.env.NIO_SHADOW_NOW?.trim() !== String(manifest.now)) {
    throw new Error(`shadow-run: NIO_SHADOW_NOW=${String(process.env.NIO_SHADOW_NOW)} 与 manifest.now=${manifest.now} 不一致`);
  }
  if (Date.now() !== manifest.now) {
    throw new Error(`shadow-run: Date.now()=${Date.now()} 未被预加载固定为 manifest.now=${manifest.now}`);
  }
}

function replayStep(step: ShadowStep, defaultScope: EnergyScope): void {
  const scope = step.scope ?? defaultScope;
  switch (step.op) {
    case "recordVehicleLog": {
      for (const pos of step.positions ?? []) recordVehicleLog(pos);
      break;
    }
    case "recordOrdersToDb": {
      recordOrdersToDb(step.orders ?? [], scope.profile);
      break;
    }
    case "createGeofence": {
      if (!step.input) fail("createGeofence 缺少 input");
      createGeofence(scope, step.input);
      break;
    }
    case "syncEnergyFromPositions": {
      syncEnergyFromPositions(scope, step.from !== undefined ? { from: step.from } : undefined);
      break;
    }
    case "syncSwapOrdersFromDb": {
      syncSwapOrdersFromDb(scope);
      break;
    }
    case "ensureEnergyBackfilled": {
      ensureEnergyBackfilled(scope);
      break;
    }
    case "overrideEnergyCost": {
      if (step.id === undefined) fail("overrideEnergyCost 缺少 id");
      const input: { cost: number | null; notes?: string | null } = { cost: step.cost ?? null };
      if (Object.hasOwn(step, "notes")) input.notes = step.notes ?? null;
      overrideEnergyCost(scope, step.id, input);
      break;
    }
  }
}

function pickDrive(drive: DriveRecord): DriveRecord {
  return {
    id: drive.id,
    profile: drive.profile,
    vehicleId: drive.vehicleId,
    startAt: drive.startAt,
    endAt: drive.endAt,
    startLat: drive.startLat,
    startLng: drive.startLng,
    endLat: drive.endLat,
    endLng: drive.endLng,
    distanceKm: drive.distanceKm,
    durationMin: drive.durationMin,
    startSoc: drive.startSoc,
    endSoc: drive.endSoc,
    startRangeKm: drive.startRangeKm,
    endRangeKm: drive.endRangeKm,
    startMileage: drive.startMileage,
    endMileage: drive.endMileage,
    avgSpeedKmh: drive.avgSpeedKmh,
    maxSpeedKmh: drive.maxSpeedKmh,
    energyKwh: drive.energyKwh,
    outsideTempAvg: drive.outsideTempAvg,
    insideTempAvg: drive.insideTempAvg,
  };
}

function pickState(state: VehicleStateRecord): VehicleStateRecord {
  return {
    id: state.id,
    profile: state.profile,
    vehicleId: state.vehicleId,
    state: state.state,
    startAt: state.startAt,
    endAt: state.endAt,
  };
}

function pickUpdate(update: SoftwareUpdateRecord): SoftwareUpdateRecord {
  return {
    id: update.id,
    profile: update.profile,
    vehicleId: update.vehicleId,
    version: update.version,
    startAt: update.startAt,
    endAt: update.endAt,
  };
}

function pickSession(session: EnergySessionRecord): EnergySessionRecord {
  return {
    id: session.id,
    profile: session.profile,
    vehicleId: session.vehicleId,
    kind: session.kind,
    source: session.source,
    startAt: session.startAt,
    endAt: session.endAt,
    durationMin: session.durationMin,
    startSoc: session.startSoc,
    endSoc: session.endSoc,
    startRangeKm: session.startRangeKm,
    endRangeKm: session.endRangeKm,
    startMileage: session.startMileage,
    endMileage: session.endMileage,
    energyKwh: session.energyKwh,
    energySource: session.energySource,
    maxPowerW: session.maxPowerW,
    stationName: session.stationName,
    address: session.address,
    lat: session.lat,
    lng: session.lng,
    geofenceId: session.geofenceId,
    geofenceName: session.geofenceName,
    orderNo: session.orderNo,
    orderCost: session.orderCost,
    geofenceCost: session.geofenceCost,
    manualCost: session.manualCost,
    cost: session.cost,
    costSource: session.costSource,
    currency: session.currency,
    notes: session.notes,
    confidence: session.confidence,
    createdAt: session.createdAt,
    updatedAt: session.updatedAt,
  };
}

function pickSample(sample: EnergySampleRecord): EnergySampleRecord {
  return {
    sampledAt: sample.sampledAt,
    powerW: sample.powerW,
    soc: sample.soc,
    rangeKm: sample.rangeKm,
    insideTemp: sample.insideTemp,
    outsideTemp: sample.outsideTemp,
  };
}

function pickGeofence(fence: GeofenceRecord): GeofenceRecord {
  return {
    id: fence.id,
    profile: fence.profile,
    vehicleId: fence.vehicleId,
    name: fence.name,
    lat: fence.lat,
    lng: fence.lng,
    radiusM: fence.radiusM,
    costPerKwh: fence.costPerKwh,
    costPerMinute: fence.costPerMinute,
    sessionFee: fence.sessionFee,
    notes: fence.notes,
    createdAt: fence.createdAt,
    updatedAt: fence.updatedAt,
  };
}

function pickDrivePosition(pos: DrivePositionSample): DrivePositionSample {
  return {
    sampledAt: pos.sampledAt,
    lat: pos.lat,
    lng: pos.lng,
    soc: pos.soc,
    rangeKm: pos.rangeKm,
    mileage: pos.mileage,
    vehicleState: pos.vehicleState,
    chargeState: pos.chargeState,
  };
}

function pickBucket(bucket: EnergySummaryBucket): EnergySummaryBucket {
  return {
    sessionCount: bucket.sessionCount,
    chargeCount: bucket.chargeCount,
    swapCount: bucket.swapCount,
    energyKwh: bucket.energyKwh,
    chargeEnergyKwh: bucket.chargeEnergyKwh,
    swapEnergyKwh: bucket.swapEnergyKwh,
    cost: bucket.cost,
    chargeCost: bucket.chargeCost,
    swapCost: bucket.swapCost,
    durationMin: bucket.durationMin,
    chargeDurationMin: bucket.chargeDurationMin,
    swapDurationMin: bucket.swapDurationMin,
  };
}

function pickSummary(summary: EnergySummary): EnergySummary {
  return {
    ...pickBucket(summary),
    from: summary.from,
    to: summary.to,
    currency: summary.currency,
    avgCostPerKwh: summary.avgCostPerKwh,
    monthly: summary.monthly.map((bucket) => ({ ...pickBucket(bucket), month: bucket.month })),
  };
}

function readBackfillState(scope: EnergyScope): ShadowBackfillState | null {
  return queryAnalyticsDb((db) => {
    const row = db.prepare(`SELECT positions_count, positions_max_at, orders_count, orders_max_updated, checked_at
      FROM energy_backfill_state WHERE profile = ? AND vehicle_id = ?`).get(scope.profile, scope.vehicleId);
    if (!row) return null;
    const numOrNull = (value: unknown): number | null =>
      value === null || value === undefined ? null : Number(value);
    return {
      profile: scope.profile,
      vehicleId: scope.vehicleId,
      positionsCount: Number(row.positions_count ?? 0),
      positionsMaxAt: numOrNull(row.positions_max_at),
      ordersCount: Number(row.orders_count ?? 0),
      ordersMaxUpdated: numOrNull(row.orders_max_updated),
      checkedAt: Number(row.checked_at),
    };
  }, null, "shadow-backfill-state");
}

function buildListQuery(q: ShadowListQuery | undefined): EnergyListQuery | undefined {
  if (!q) return undefined;
  const query: EnergyListQuery = {};
  if (q.kind !== undefined) query.kind = q.kind;
  if (q.from !== undefined) query.from = q.from;
  if (q.to !== undefined) query.to = q.to;
  if (q.limit !== undefined) query.limit = q.limit;
  if (q.offset !== undefined) query.offset = q.offset;
  return query;
}

function buildSummaryQuery(q: ShadowSummaryQuery | undefined): { kind?: EnergyKind; from?: number; to?: number } | undefined {
  if (!q) return undefined;
  const query: { kind?: EnergyKind; from?: number; to?: number } = {};
  if (q.kind !== undefined) query.kind = q.kind;
  if (q.from !== undefined) query.from = q.from;
  if (q.to !== undefined) query.to = q.to;
  return query;
}

function runQuery(q: ShadowQuery, defaultScope: EnergyScope): unknown {
  const scope = q.scope ?? defaultScope;
  switch (q.type) {
    case "listDrives":
      return q.limit === undefined
        ? listDrives(scope.profile, scope.vehicleId).map(pickDrive)
        : listDrives(scope.profile, scope.vehicleId, q.limit).map(pickDrive);
    case "listVehicleStates":
      return q.limit === undefined
        ? listVehicleStates(scope.profile, scope.vehicleId).map(pickState)
        : listVehicleStates(scope.profile, scope.vehicleId, q.limit).map(pickState);
    case "listSoftwareUpdates":
      return q.limit === undefined
        ? listSoftwareUpdates(scope.profile, scope.vehicleId).map(pickUpdate)
        : listSoftwareUpdates(scope.profile, scope.vehicleId, q.limit).map(pickUpdate);
    case "listEnergySessions": {
      const result = listEnergySessions(scope, buildListQuery(q.query as ShadowListQuery | undefined));
      return { sessions: result.sessions.map(pickSession), total: result.total };
    }
    case "getEnergySession": {
      if (q.id === undefined) fail("getEnergySession 缺少 id");
      const detail = getEnergySession(scope, q.id);
      return detail ? { session: pickSession(detail.session), samples: detail.samples.map(pickSample) } : null;
    }
    case "summarizeEnergy":
      return pickSummary(summarizeEnergy(scope, buildSummaryQuery(q.query as ShadowSummaryQuery | undefined)));
    case "listGeofences":
      return listGeofences(scope).map(pickGeofence);
    case "getDriveDetail": {
      if (q.id === undefined) fail("getDriveDetail 缺少 id");
      const detail = getDriveDetail(scope, q.id);
      return detail
        ? { drive: pickDrive(detail.drive), positions: detail.positions.map(pickDrivePosition) }
        : null;
    }
    case "energyBackfillState":
      return readBackfillState(scope);
  }
}

export function replayManifest(manifest: ShadowManifest): ShadowSnapshot {
  for (const step of manifest.steps) replayStep(step, manifest.scope);

  const outputs: Record<string, unknown> = {};
  const orderedQueries = [...manifest.queries].sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
  for (const query of orderedQueries) outputs[query.name] = runQuery(query, manifest.scope);

  return {
    scenario: manifest.scenario,
    tz: manifest.tz,
    now: manifest.now,
    outputs,
  };
}

function prepareDataDir(): string | null {
  const provided = process.env.NIO_DATA_DIR?.trim();
  if (provided) {
    fs.mkdirSync(provided, { recursive: true });
    return null;
  }
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-shadow-run-"));
  process.env.NIO_DATA_DIR = dir;
  return dir;
}

export function runShadow(manifestPath: string, outputPath: string): ShadowSnapshot {
  const manifest = loadManifest(manifestPath);
  assertShadowClock(manifest);
  const ownedTempDir = prepareDataDir();
  try {
    const snapshot = replayManifest(manifest);
    const resolved = path.resolve(outputPath);
    fs.mkdirSync(path.dirname(resolved), { recursive: true });
    fs.writeFileSync(resolved, `${JSON.stringify(snapshot, null, 2)}\n`, "utf8");
    return snapshot;
  } finally {
    if (ownedTempDir) {
      try {
        fs.rmSync(ownedTempDir, { recursive: true, force: true });
      } catch {
        /* 临时目录清理失败不影响快照 */
      }
    }
  }
}

if (isDirectCliInvocation("shadow-run.ts")) {
  const [manifestPath, outputPath] = process.argv.slice(2);
  if (!manifestPath || !outputPath) {
    console.error("用法: node --import tsx --import ./scripts/shadow-preload.ts scripts/shadow-run.ts <manifest.json> <out.json>");
    process.exit(2);
  }
  try {
    runShadow(manifestPath, outputPath);
  } catch (err) {
    console.error(err instanceof Error ? err.message : String(err));
    process.exit(1);
  }
}
