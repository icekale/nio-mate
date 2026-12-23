import { randomUUID } from "node:crypto";
import { queryAnalyticsDb, withAnalyticsDb } from "./analytics-store.js";
import type { Database } from "./analytics-store.js";
import {
  DEFAULT_USABLE_KWH,
  haversineMeters,
  readCarSettings,
  stateOfPosition,
  type DriveRecord,
  type VehicleLogPosition,
} from "./vehicle-log.js";
import { orderLocation, shortStationName, type ServiceOrder } from "../src/lib/change.js";

export type EnergyKind = "charge" | "swap";
export type EnergySource = "positions" | "swap_order" | "merged";
export type CostSource = "none" | "order" | "geofence" | "manual";

export interface EnergyScope {
  profile: string;
  vehicleId: string;
}

export interface EnergySessionRecord {
  id: string;
  profile: string;
  vehicleId: string;
  kind: EnergyKind;
  source: EnergySource;
  startAt: number;
  endAt: number | null;
  durationMin: number | null;
  startSoc: number | null;
  endSoc: number | null;
  startRangeKm: number | null;
  endRangeKm: number | null;
  startMileage: number | null;
  endMileage: number | null;
  energyKwh: number | null;
  energySource: "soc_delta" | "none";
  maxPowerW: number | null;
  stationName: string | null;
  address: string | null;
  lat: number | null;
  lng: number | null;
  geofenceId: string | null;
  geofenceName: string | null;
  orderNo: string | null;
  orderCost: number | null;
  geofenceCost: number | null;
  manualCost: number | null;
  cost: number | null;
  costSource: CostSource;
  currency: "CNY";
  notes: string | null;
  confidence: "high" | "medium" | "low";
  createdAt: number;
  updatedAt: number;
}

export interface EnergySampleRecord {
  sampledAt: number;
  powerW: number | null;
  soc: number | null;
  rangeKm: number | null;
  insideTemp: number | null;
  outsideTemp: number | null;
}

export interface GeofenceRecord {
  id: string;
  profile: string;
  vehicleId: string;
  name: string;
  lat: number;
  lng: number;
  radiusM: number;
  costPerKwh: number;
  costPerMinute: number;
  sessionFee: number;
  notes: string | null;
  createdAt: number;
  updatedAt: number;
}

export interface GeofenceInput {
  name: string;
  lat: number;
  lng: number;
  radiusM: number;
  costPerKwh?: number;
  costPerMinute?: number;
  sessionFee?: number;
  notes?: string | null;
}

export interface EnergyListQuery {
  kind?: EnergyKind;
  from?: number;
  to?: number;
  limit?: number;
  offset?: number;
}

export interface EnergySummaryBucket {
  sessionCount: number;
  chargeCount: number;
  swapCount: number;
  energyKwh: number;
  chargeEnergyKwh: number;
  swapEnergyKwh: number;
  cost: number;
  chargeCost: number;
  swapCost: number;
  durationMin: number;
  chargeDurationMin: number;
  swapDurationMin: number;
}

export interface EnergySummary extends EnergySummaryBucket {
  from: number | null;
  to: number | null;
  currency: "CNY";
  avgCostPerKwh: number | null;
  monthly: Array<EnergySummaryBucket & { month: string }>;
}

export interface BuiltEnergySegment {
  kind: EnergyKind;
  startAt: number;
  endAt: number;
  startSoc: number | null;
  endSoc: number | null;
  startRangeKm: number | null;
  endRangeKm: number | null;
  startMileage: number | null;
  endMileage: number | null;
  energyKwh: number | null;
  energySource: "soc_delta" | "none";
  maxPowerW: number | null;
  lat: number | null;
  lng: number | null;
  confidence: "high" | "medium" | "low";
  samples: EnergySampleRecord[];
}

export interface DrivePositionSample {
  sampledAt: number;
  lat: number;
  lng: number;
  soc: number | null;
  rangeKm: number | null;
  mileage: number | null;
  vehicleState: number | null;
  chargeState: number | null;
}

const CHARGE_MAX_GAP_MS = 2 * 60 * 60 * 1000;
const SWAP_MAX_GAP_MS = 30 * 60 * 1000;
const SWAP_MATCH_GAP_MS = 10 * 60 * 1000;
const SWAP_SOC_BRACKET_MS = 60 * 60 * 1000;
const SWAP_DEFAULT_WINDOW_MS = 10 * 60 * 1000;
const SHANGHAI_OFFSET_MS = 8 * 3600 * 1000;

const GEOFENCE_ERROR = "地理围栏参数无效";

function round2(value: number): number {
  return Math.round(value * 100) / 100;
}

function num(value: unknown): number | null {
  if (value === null || value === undefined) return null;
  const n = Number(value);
  return Number.isFinite(n) ? n : null;
}

function finiteOrNull(value: number | null | undefined): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function strOrNull(value: unknown): string | null {
  return value === null || value === undefined ? null : String(value);
}

function validGpsPair(lat: number | null, lng: number | null): boolean {
  return lat !== null && lng !== null && Number.isFinite(lat) && Number.isFinite(lng)
    && (Math.abs(lat) >= 0.01 || Math.abs(lng) >= 0.01);
}

function durationMinOf(startAt: number, endAt: number | null): number | null {
  if (endAt === null || !(endAt > startAt)) return null;
  return Math.max(1, Math.ceil((endAt - startAt) / 60000));
}

function firstFinite(values: Array<number | null>): number | null {
  for (const value of values) {
    if (typeof value === "number" && Number.isFinite(value)) return value;
  }
  return null;
}

function lastFinite(values: Array<number | null>): number | null {
  for (let i = values.length - 1; i >= 0; i--) {
    const value = values[i];
    if (typeof value === "number" && Number.isFinite(value)) return value;
  }
  return null;
}

function sampleFromPosition(pos: VehicleLogPosition): EnergySampleRecord {
  return {
    sampledAt: pos.ts,
    powerW: finiteOrNull(pos.chargingPowerW),
    soc: finiteOrNull(pos.soc),
    rangeKm: finiteOrNull(pos.rangeKm),
    insideTemp: finiteOrNull(pos.insideTemp),
    outsideTemp: finiteOrNull(pos.outsideTemp),
  };
}

// ---------------------------------------------------------------------------
// 纯函数：从位置序列切分充电 / 换电分段
// ---------------------------------------------------------------------------

function buildSegment(run: VehicleLogPosition[], kind: EnergyKind, usableKwh: number): BuiltEnergySegment {
  const first = run[0];
  const last = run[run.length - 1];
  const startAt = first.ts;
  const endAt = last.ts;
  const socs = run.map((p) => finiteOrNull(p.soc));
  const startSoc = firstFinite(socs);
  const endSoc = lastFinite(socs);
  const ranges = run.map((p) => finiteOrNull(p.rangeKm));
  const mileages = run.map((p) => finiteOrNull(p.mileage));

  let energyKwh: number | null = null;
  let energySource: "soc_delta" | "none" = "none";
  if (startSoc !== null && endSoc !== null && endSoc > startSoc) {
    energyKwh = round2(((endSoc - startSoc) / 100) * usableKwh);
    energySource = "soc_delta";
  }

  let maxPowerW: number | null = null;
  if (kind === "charge") {
    for (const pos of run) {
      const power = finiteOrNull(pos.chargingPowerW);
      if (power !== null && power > 0 && (maxPowerW === null || power > maxPowerW)) maxPowerW = power;
    }
  }

  let lat: number | null = null;
  let lng: number | null = null;
  for (const pos of run) {
    if (validGpsPair(finiteOrNull(pos.lat), finiteOrNull(pos.lng))) {
      lat = pos.lat;
      lng = pos.lng;
      break;
    }
  }

  let confidence: "high" | "medium" | "low";
  const hasSocIncrease = startSoc !== null && endSoc !== null && endSoc > startSoc;
  if (kind === "charge") {
    if (run.length <= 1) confidence = "low";
    else if (run.length === 2) confidence = hasSocIncrease ? "medium" : "low";
    else confidence = hasSocIncrease ? "high" : "medium";
  } else {
    confidence = run.length >= 2 ? "medium" : "low";
  }

  return {
    kind,
    startAt,
    endAt,
    startSoc,
    endSoc,
    startRangeKm: firstFinite(ranges),
    endRangeKm: lastFinite(ranges),
    startMileage: firstFinite(mileages),
    endMileage: lastFinite(mileages),
    energyKwh,
    energySource,
    maxPowerW,
    lat,
    lng,
    confidence,
    samples: run.map(sampleFromPosition),
  };
}

export function buildEnergySegments(
  positions: VehicleLogPosition[],
  usableKwh = DEFAULT_USABLE_KWH,
): BuiltEnergySegment[] {
  const sorted = positions
    .map((pos, index) => ({ pos, index }))
    .filter(({ pos }) => typeof pos.ts === "number" && Number.isFinite(pos.ts))
    .sort((a, b) => a.pos.ts - b.pos.ts || a.index - b.index)
    .map(({ pos }) => pos);

  const segments: BuiltEnergySegment[] = [];
  let run: VehicleLogPosition[] = [];
  let runState: "charging" | "swap" | null = null;

  const flush = () => {
    if (runState && run.length > 0) {
      segments.push(buildSegment(run, runState === "charging" ? "charge" : "swap", usableKwh));
    }
    run = [];
    runState = null;
  };

  for (const pos of sorted) {
    const state = stateOfPosition(pos);
    const energyState: "charging" | "swap" | null = state === "swap" ? "swap" : state === "charging" ? "charging" : null;
    if (!energyState) {
      flush();
      continue;
    }
    if (runState === energyState && run.length > 0) {
      const prev = run[run.length - 1];
      const maxGap = energyState === "swap" ? SWAP_MAX_GAP_MS : CHARGE_MAX_GAP_MS;
      if (pos.ts - prev.ts > maxGap) flush();
    } else {
      flush();
    }
    if (runState === null) runState = energyState;
    run.push(pos);
  }
  flush();
  return segments;
}

// ---------------------------------------------------------------------------
// 行映射
// ---------------------------------------------------------------------------

function rowToSession(row: Record<string, unknown>): EnergySessionRecord {
  const rawSource = String(row.source ?? "positions");
  const source: EnergySource = rawSource === "swap_order" || rawSource === "merged" ? rawSource : "positions";
  const rawCostSource = String(row.cost_source ?? "none");
  const costSource: CostSource =
    rawCostSource === "order" || rawCostSource === "geofence" || rawCostSource === "manual" ? rawCostSource : "none";
  const rawConfidence = String(row.confidence ?? "high");
  const confidence: EnergySessionRecord["confidence"] =
    rawConfidence === "medium" || rawConfidence === "low" ? rawConfidence : "high";
  return {
    id: String(row.id),
    profile: String(row.profile),
    vehicleId: String(row.vehicle_id),
    kind: String(row.kind) === "swap" ? "swap" : "charge",
    source,
    startAt: Number(row.start_at),
    endAt: num(row.end_at),
    durationMin: num(row.duration_min),
    startSoc: num(row.start_soc),
    endSoc: num(row.end_soc),
    startRangeKm: num(row.start_range_km),
    endRangeKm: num(row.end_range_km),
    startMileage: num(row.start_mileage),
    endMileage: num(row.end_mileage),
    energyKwh: num(row.energy_kwh),
    energySource: row.energy_source === "soc_delta" ? "soc_delta" : "none",
    maxPowerW: num(row.max_power_w),
    stationName: strOrNull(row.station_name),
    address: strOrNull(row.address),
    lat: num(row.lat),
    lng: num(row.lng),
    geofenceId: strOrNull(row.geofence_id),
    geofenceName: strOrNull(row.geofence_name),
    orderNo: strOrNull(row.order_no),
    orderCost: num(row.order_cost),
    geofenceCost: num(row.geofence_cost),
    manualCost: num(row.manual_cost),
    cost: num(row.cost),
    costSource,
    currency: "CNY",
    notes: strOrNull(row.notes),
    confidence,
    createdAt: Number(row.created_at),
    updatedAt: Number(row.updated_at),
  };
}

function rowToGeofence(row: Record<string, unknown>): GeofenceRecord {
  return {
    id: String(row.id),
    profile: String(row.profile),
    vehicleId: String(row.vehicle_id),
    name: String(row.name),
    lat: Number(row.lat),
    lng: Number(row.lng),
    radiusM: Number(row.radius_m),
    costPerKwh: num(row.cost_per_kwh) ?? 0,
    costPerMinute: num(row.cost_per_minute) ?? 0,
    sessionFee: num(row.session_fee) ?? 0,
    notes: strOrNull(row.notes),
    createdAt: Number(row.created_at),
    updatedAt: Number(row.updated_at),
  };
}

function rowToSample(row: Record<string, unknown>): EnergySampleRecord {
  return {
    sampledAt: Number(row.sampled_at),
    powerW: num(row.charging_power_w),
    soc: num(row.soc),
    rangeKm: num(row.range_km),
    insideTemp: num(row.inside_temp),
    outsideTemp: num(row.outside_temp),
  };
}

function rowToPosition(row: Record<string, unknown>, scope: EnergyScope): VehicleLogPosition {
  return {
    profile: scope.profile,
    vehicleId: scope.vehicleId,
    ts: Number(row.sampled_at),
    lat: num(row.lat),
    lng: num(row.lng),
    soc: num(row.soc),
    rangeKm: num(row.range_km),
    actualRangeKm: num(row.actual_range_km),
    mileage: num(row.mileage),
    vehicleState: num(row.vehicle_state),
    chargeState: num(row.charge_state),
    chargingPowerW: num(row.charging_power_w),
    insideTemp: num(row.inside_temp),
    outsideTemp: num(row.outside_temp),
    softwareVersion: row.software_version ? String(row.software_version) : null,
  };
}

function rowToDrive(row: Record<string, unknown>): DriveRecord {
  return {
    id: String(row.id),
    profile: String(row.profile),
    vehicleId: String(row.vehicle_id),
    startAt: Number(row.start_at),
    endAt: Number(row.end_at),
    startLat: num(row.start_lat),
    startLng: num(row.start_lng),
    endLat: num(row.end_lat),
    endLng: num(row.end_lng),
    distanceKm: Number(row.distance_km),
    durationMin: Number(row.duration_min),
    startSoc: num(row.start_soc),
    endSoc: num(row.end_soc),
    startRangeKm: num(row.start_range_km),
    endRangeKm: num(row.end_range_km),
    startMileage: num(row.start_mileage),
    endMileage: num(row.end_mileage),
    avgSpeedKmh: num(row.avg_speed_kmh),
    maxSpeedKmh: num(row.max_speed_kmh),
    energyKwh: num(row.energy_kwh),
    outsideTempAvg: num(row.outside_temp_avg),
    insideTempAvg: num(row.inside_temp_avg),
  };
}

const POSITION_COLUMNS = `sampled_at, lat, lng, soc, range_km, actual_range_km, mileage,
  vehicle_state, charge_state, charging_power_w, inside_temp, outside_temp, software_version`;

function loadAllPositions(db: Database, scope: EnergyScope): VehicleLogPosition[] {
  const rows = db.prepare(`SELECT ${POSITION_COLUMNS} FROM positions
    WHERE profile = ? AND vehicle_id = ? ORDER BY sampled_at ASC`).all(scope.profile, scope.vehicleId);
  return rows.map((row) => rowToPosition(row, scope));
}

/**
 * 读取采样位置：从 from 起，连同 from 之前的一条前驱；若前驱属于充电/换电连续段，
 * 继续向前回溯同一状态且间隔未超限的采样，避免跨越 from 的会话被截断。
 */
function loadPositionsFrom(db: Database, scope: EnergyScope, from: number): VehicleLogPosition[] {
  const rows = db.prepare(`SELECT ${POSITION_COLUMNS} FROM positions
    WHERE profile = ? AND vehicle_id = ? AND sampled_at >= ? ORDER BY sampled_at ASC`)
    .all(scope.profile, scope.vehicleId, from);
  const prevStmt = db.prepare(`SELECT ${POSITION_COLUMNS} FROM positions
    WHERE profile = ? AND vehicle_id = ? AND sampled_at < ? ORDER BY sampled_at DESC LIMIT 1`);
  const predRow = prevStmt.get(scope.profile, scope.vehicleId, from);
  if (!predRow) return rows.map((row) => rowToPosition(row, scope));

  const included: Record<string, unknown>[] = [predRow, ...rows];
  let earliest = rowToPosition(predRow, scope);
  const predState = stateOfPosition(earliest);
  if (predState === "charging" || predState === "swap") {
    const maxGap = predState === "swap" ? SWAP_MAX_GAP_MS : CHARGE_MAX_GAP_MS;
    let prevRow = prevStmt.get(scope.profile, scope.vehicleId, earliest.ts);
    while (prevRow) {
      const pos = rowToPosition(prevRow, scope);
      if (stateOfPosition(pos) !== predState) break;
      if (earliest.ts - pos.ts > maxGap) break;
      if (earliest.ts - pos.ts < 0) break;
      included.unshift(prevRow);
      earliest = pos;
      prevRow = prevStmt.get(scope.profile, scope.vehicleId, earliest.ts);
    }
  }
  return included.map((row) => rowToPosition(row, scope));
}

function loadGeofences(db: Database, scope: EnergyScope): GeofenceRecord[] {
  const rows = db.prepare(`SELECT * FROM geofences WHERE profile = ? AND vehicle_id = ?
    ORDER BY created_at ASC, name ASC`).all(scope.profile, scope.vehicleId);
  return rows.map(rowToGeofence);
}

function loadSamples(db: Database, scope: EnergyScope, sessionId: string): EnergySampleRecord[] {
  const rows = db.prepare(`SELECT * FROM energy_samples
    WHERE session_id = ? AND profile = ? AND vehicle_id = ? ORDER BY sampled_at ASC`)
    .all(sessionId, scope.profile, scope.vehicleId);
  return rows.map(rowToSample);
}

function replaceSamples(db: Database, scope: EnergyScope, sessionId: string, samples: EnergySampleRecord[]): void {
  db.prepare(`DELETE FROM energy_samples WHERE session_id = ? AND profile = ? AND vehicle_id = ?`)
    .run(sessionId, scope.profile, scope.vehicleId);
  if (samples.length === 0) return;
  const insert = db.prepare(`INSERT OR REPLACE INTO energy_samples
    (session_id, profile, vehicle_id, sampled_at, charging_power_w, soc, range_km, inside_temp, outside_temp)
    VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)`);
  for (const sample of samples) {
    insert.run(sessionId, scope.profile, scope.vehicleId, sample.sampledAt, sample.powerW, sample.soc,
      sample.rangeKm, sample.insideTemp, sample.outsideTemp);
  }
}

// ---------------------------------------------------------------------------
// 地理围栏与费用纯函数
// ---------------------------------------------------------------------------

export function matchGeofence(
  fences: readonly GeofenceRecord[],
  lat: number | null,
  lng: number | null,
): GeofenceRecord | null {
  if (lat === null || lng === null || !Number.isFinite(lat) || !Number.isFinite(lng)) return null;
  if (lat < -90 || lat > 90 || lng < -180 || lng > 180) return null;
  let best: GeofenceRecord | null = null;
  let bestDist = Infinity;
  for (const fence of fences) {
    if (!Number.isFinite(fence.lat) || !Number.isFinite(fence.lng) || !Number.isFinite(fence.radiusM)) continue;
    const dist = haversineMeters(lat, lng, fence.lat, fence.lng);
    if (dist > fence.radiusM) continue;
    if (
      best === null
      || dist < bestDist
      || (dist === bestDist && fence.radiusM < best.radiusM)
      || (dist === bestDist && fence.radiusM === best.radiusM && fence.id < best.id)
    ) {
      best = fence;
      bestDist = dist;
    }
  }
  return best;
}

export function calculateGeofenceCost(
  energyKwh: number | null,
  durationMin: number | null,
  fence: Pick<GeofenceRecord, "costPerKwh" | "costPerMinute" | "sessionFee">,
): number {
  const energy = energyKwh !== null && Number.isFinite(energyKwh) ? Math.max(0, energyKwh) : 0;
  const minutes = durationMin !== null && Number.isFinite(durationMin) ? Math.max(0, durationMin) : 0;
  const kwhRate = Number.isFinite(fence.costPerKwh) ? fence.costPerKwh : 0;
  const minuteRate = Number.isFinite(fence.costPerMinute) ? fence.costPerMinute : 0;
  const fee = Number.isFinite(fence.sessionFee) ? fence.sessionFee : 0;
  return round2(energy * kwhRate + minutes * minuteRate + fee);
}

function effectiveCost(
  manualCost: number | null,
  orderCost: number | null,
  geofenceCost: number | null,
): { cost: number | null; costSource: CostSource } {
  if (manualCost !== null) return { cost: manualCost, costSource: "manual" };
  if (orderCost !== null) return { cost: orderCost, costSource: "order" };
  if (geofenceCost !== null) return { cost: geofenceCost, costSource: "geofence" };
  return { cost: null, costSource: "none" };
}

interface NormalizedGeofence {
  name: string;
  lat: number;
  lng: number;
  radiusM: number;
  costPerKwh: number;
  costPerMinute: number;
  sessionFee: number;
  notes: string | null;
}

function normalizeGeofenceInput(input: GeofenceInput): NormalizedGeofence {
  if (!input || typeof input !== "object") throw new Error(GEOFENCE_ERROR);
  if (typeof input.name !== "string") throw new Error(GEOFENCE_ERROR);
  const name = input.name.trim();
  if (!name || name.length > 80) throw new Error(GEOFENCE_ERROR);
  if (typeof input.lat !== "number" || !Number.isFinite(input.lat) || input.lat < -90 || input.lat > 90) {
    throw new Error(GEOFENCE_ERROR);
  }
  if (typeof input.lng !== "number" || !Number.isFinite(input.lng) || input.lng < -180 || input.lng > 180) {
    throw new Error(GEOFENCE_ERROR);
  }
  if (typeof input.radiusM !== "number" || !Number.isFinite(input.radiusM) || input.radiusM <= 0 || input.radiusM > 100000) {
    throw new Error(GEOFENCE_ERROR);
  }
  const rate = (value: number | undefined): number => {
    if (value === undefined) return 0;
    if (typeof value !== "number" || !Number.isFinite(value) || value < 0 || value > 100000) {
      throw new Error(GEOFENCE_ERROR);
    }
    return value;
  };
  let notes: string | null = null;
  if (input.notes !== undefined && input.notes !== null) {
    if (typeof input.notes !== "string") throw new Error(GEOFENCE_ERROR);
    const trimmed = input.notes.trim();
    if (trimmed.length > 500) throw new Error(GEOFENCE_ERROR);
    notes = trimmed || null;
  }
  return {
    name,
    lat: input.lat,
    lng: input.lng,
    radiusM: input.radiusM,
    costPerKwh: rate(input.costPerKwh),
    costPerMinute: rate(input.costPerMinute),
    sessionFee: rate(input.sessionFee),
    notes,
  };
}

// ---------------------------------------------------------------------------
// 费用重算
// ---------------------------------------------------------------------------

export function recomputeEnergyCosts(scope: EnergyScope): void {
  withAnalyticsDb((db) => {
    const fences = loadGeofences(db, scope);
    const rows = db.prepare(`SELECT id, lat, lng, manual_cost, order_cost, energy_kwh, duration_min
      FROM energy_sessions WHERE profile = ? AND vehicle_id = ?`).all(scope.profile, scope.vehicleId);
    const update = db.prepare(`UPDATE energy_sessions
      SET geofence_id = ?, geofence_name = ?, geofence_cost = ?, cost = ?, cost_source = ?, updated_at = ?
      WHERE id = ? AND profile = ? AND vehicle_id = ?`);
    const now = Date.now();
    db.exec("BEGIN");
    try {
      for (const row of rows) {
        const fence = matchGeofence(fences, num(row.lat), num(row.lng));
        const geofenceCost = fence ? calculateGeofenceCost(num(row.energy_kwh), num(row.duration_min), fence) : null;
        const eff = effectiveCost(num(row.manual_cost), num(row.order_cost), geofenceCost);
        update.run(fence?.id ?? null, fence?.name ?? null, geofenceCost, eff.cost, eff.costSource, now,
          String(row.id), scope.profile, scope.vehicleId);
      }
      db.exec("COMMIT");
    } catch (err) {
      try { db.exec("ROLLBACK"); } catch { /* ignore */ }
      throw err;
    }
  }, "energy-recompute");
}

// ---------------------------------------------------------------------------
// 位置同步 -> 充电 / 临时换电会话
// ---------------------------------------------------------------------------

function readUsableKwh(scope: EnergyScope): number {
  const settings = readCarSettings(scope.profile, scope.vehicleId);
  return typeof settings.usableKwh === "number" && Number.isFinite(settings.usableKwh) && settings.usableKwh > 0
    ? settings.usableKwh
    : DEFAULT_USABLE_KWH;
}

function intervalGap(aStart: number, aEnd: number, bStart: number, bEnd: number): number {
  return Math.max(0, Math.max(aStart, bStart) - Math.min(aEnd, bEnd));
}

function intervalOverlap(aStart: number, aEnd: number, bStart: number, bEnd: number): number {
  return Math.min(aEnd, bEnd) - Math.max(aStart, bStart);
}

function loadOrderBackedSwaps(db: Database, scope: EnergyScope): EnergySessionRecord[] {
  const rows = db.prepare(`SELECT * FROM energy_sessions
    WHERE profile = ? AND vehicle_id = ? AND kind = 'swap' AND order_no IS NOT NULL`)
    .all(scope.profile, scope.vehicleId);
  return rows.map(rowToSession);
}

function findOverlappingOrderSwap(
  rows: readonly EnergySessionRecord[],
  segStart: number,
  segEnd: number,
): EnergySessionRecord | null {
  let best: EnergySessionRecord | null = null;
  let bestGap = Infinity;
  for (const row of rows) {
    const orderEnd = row.endAt ?? row.startAt + SWAP_DEFAULT_WINDOW_MS;
    const gap = intervalGap(row.startAt, orderEnd, segStart, segEnd);
    if (gap > SWAP_MATCH_GAP_MS) continue;
    if (
      best === null
      || gap < bestGap
      || (gap === bestGap && row.startAt < best.startAt)
      || (gap === bestGap && row.startAt === best.startAt && row.id < best.id)
    ) {
      best = row;
      bestGap = gap;
    }
  }
  return best;
}

function hasSocRise(startSoc: number | null, endSoc: number | null): boolean {
  return startSoc !== null && endSoc !== null
    && Number.isFinite(startSoc) && Number.isFinite(endSoc) && endSoc > startSoc;
}

/**
 * 只有 SOC 上升且带有能量估算时，SOC / 能量这一组字段才算自洽，
 * 可以整体保留或作为置信度依据；否则必须整组替换，避免跨来源拼接。
 */
function isCoherentSwapEnergy(
  fields: { startSoc: number | null; endSoc: number | null; energyKwh: number | null },
): boolean {
  return fields.energyKwh !== null && hasSocRise(fields.startSoc, fields.endSoc);
}

function swapConfidence(hasFinish: boolean, hasSocBracket: boolean): EnergySessionRecord["confidence"] {
  if (hasFinish && hasSocBracket) return "high";
  if (hasFinish || hasSocBracket) return "medium";
  return "low";
}

/**
 * 订单换电行的 confidence 在订单同步时由 (finishAt, SOC bracket) 推导；
 * 位置同步补全时需要还原“是否存在下单结束时间”，避免把仅来自遥测的估算时长当成 finishAt。
 */
function orderRowHasFinish(row: EnergySessionRecord): boolean {
  if (row.endAt === null) return false;
  if (row.confidence === "high") return true;
  if (row.confidence === "low") return false;
  // medium：有 finishAt 无 bracket，或仅有 bracket 无 finishAt
  return !isCoherentSwapEnergy(row);
}

function sameEnergySample(a: EnergySampleRecord, b: EnergySampleRecord): boolean {
  return a.sampledAt === b.sampledAt && a.powerW === b.powerW && a.soc === b.soc
    && a.rangeKm === b.rangeKm && a.insideTemp === b.insideTemp && a.outsideTemp === b.outsideTemp;
}

/** 按 sampledAt 合并采样点；同一时刻以传入的新采样为准。 */
function mergeEnergySamples(
  existing: readonly EnergySampleRecord[],
  incoming: readonly EnergySampleRecord[],
): EnergySampleRecord[] {
  const byTime = new Map<number, EnergySampleRecord>();
  for (const sample of existing) byTime.set(sample.sampledAt, sample);
  for (const sample of incoming) byTime.set(sample.sampledAt, sample);
  return [...byTime.values()].sort((a, b) => a.sampledAt - b.sampledAt);
}

function energySamplesChanged(before: readonly EnergySampleRecord[], after: readonly EnergySampleRecord[]): boolean {
  if (before.length !== after.length) return true;
  return after.some((sample, index) => !sameEnergySample(before[index], sample));
}

function mergeOrderSwapFromSegment(row: EnergySessionRecord, seg: BuiltEnergySegment) {
  const hasFinish = orderRowHasFinish(row);
  let startSoc = row.startSoc;
  let endSoc = row.endSoc;
  let energyKwh = row.energyKwh;
  let energySource = row.energySource;
  // 订单行还没有自洽的能量估算时，整组采用遥测段的 SOC/能量，而不是逐字段拼接。
  if (!isCoherentSwapEnergy(row)) {
    const segHasEvidence = seg.startSoc !== null || seg.endSoc !== null || seg.energyKwh !== null;
    if (segHasEvidence) {
      startSoc = seg.startSoc;
      endSoc = seg.endSoc;
      energyKwh = seg.energyKwh;
      energySource = energyKwh === null ? "none" : seg.energySource;
    }
  }
  const hasSocBracket = isCoherentSwapEnergy({ startSoc, endSoc, energyKwh });
  const confidence = swapConfidence(hasFinish, hasSocBracket);
  const next = {
    lat: row.lat ?? seg.lat,
    lng: row.lng ?? seg.lng,
    startSoc,
    endSoc,
    startRangeKm: row.startRangeKm ?? seg.startRangeKm,
    endRangeKm: row.endRangeKm ?? seg.endRangeKm,
    startMileage: row.startMileage ?? seg.startMileage,
    endMileage: row.endMileage ?? seg.endMileage,
    energyKwh,
    energySource,
    confidence,
  };
  const changed = next.lat !== row.lat || next.lng !== row.lng
    || next.startSoc !== row.startSoc || next.endSoc !== row.endSoc
    || next.startRangeKm !== row.startRangeKm || next.endRangeKm !== row.endRangeKm
    || next.startMileage !== row.startMileage || next.endMileage !== row.endMileage
    || next.energyKwh !== row.energyKwh || next.energySource !== row.energySource
    || next.confidence !== row.confidence;
  return { changed, next };
}

interface PositionSyncResult {
  charge: number;
  swap: number;
  samples: number;
  touched: boolean;
}

function syncEnergyFromPositionsTx(
  db: Database,
  scope: EnergyScope,
  opts?: { from?: number },
): PositionSyncResult {
  const usableKwh = readUsableKwh(scope);
  const from = opts?.from;
  const positions = from !== undefined ? loadPositionsFrom(db, scope, from) : loadAllPositions(db, scope);
  const segments = buildEnergySegments(positions, usableKwh);
  const emit = from !== undefined ? segments.filter((seg) => seg.endAt >= from) : segments;
  const fences = loadGeofences(db, scope);
  const orderBacked = loadOrderBackedSwaps(db, scope);
  const now = Date.now();
  const prevRowStmt = db.prepare(`SELECT manual_cost, notes, created_at FROM energy_sessions
    WHERE id = ? AND profile = ? AND vehicle_id = ?`);
  const upsertStmt = db.prepare(`INSERT INTO energy_sessions (
      id, profile, vehicle_id, kind, source, start_at, end_at, duration_min,
      start_soc, end_soc, start_range_km, end_range_km, start_mileage, end_mileage,
      energy_kwh, energy_source, max_power_w, station_name, address, lat, lng,
      geofence_id, geofence_name, order_no, order_cost, geofence_cost, manual_cost,
      cost, cost_source, currency, notes, confidence, created_at, updated_at
    ) VALUES (?,?,?,?,?, ?,?,?,?,?, ?,?,?,?,?, ?,?,?,?,?,?, ?,?,?,?,?,?, ?,?,?,?,?, ?,?)
    ON CONFLICT(id) DO UPDATE SET
      source = excluded.source,
      start_at = excluded.start_at,
      end_at = excluded.end_at,
      duration_min = excluded.duration_min,
      start_soc = excluded.start_soc,
      end_soc = excluded.end_soc,
      start_range_km = excluded.start_range_km,
      end_range_km = excluded.end_range_km,
      start_mileage = excluded.start_mileage,
      end_mileage = excluded.end_mileage,
      energy_kwh = excluded.energy_kwh,
      energy_source = excluded.energy_source,
      max_power_w = excluded.max_power_w,
      lat = excluded.lat,
      lng = excluded.lng,
      geofence_id = excluded.geofence_id,
      geofence_name = excluded.geofence_name,
      order_cost = excluded.order_cost,
      geofence_cost = excluded.geofence_cost,
      cost = excluded.cost,
      cost_source = excluded.cost_source,
      confidence = excluded.confidence,
      updated_at = excluded.updated_at`);
  const fillOrderStmt = db.prepare(`UPDATE energy_sessions SET
      lat = ?, lng = ?, start_soc = ?, end_soc = ?, start_range_km = ?, end_range_km = ?,
      start_mileage = ?, end_mileage = ?, energy_kwh = ?, energy_source = ?, confidence = ?, updated_at = ?
    WHERE id = ? AND profile = ? AND vehicle_id = ?`);
  let charge = 0;
  let swap = 0;
  let samplesWritten = 0;
  let wrote = false;
  db.exec("BEGIN");
  try {
    for (const seg of emit) {
      if (seg.kind === "swap") {
        const orderRow = findOverlappingOrderSwap(orderBacked, seg.startAt, seg.endAt);
        if (orderRow) {
          const merged = mergeOrderSwapFromSegment(orderRow, seg);
          if (merged.changed) {
            fillOrderStmt.run(
              merged.next.lat, merged.next.lng, merged.next.startSoc, merged.next.endSoc,
              merged.next.startRangeKm, merged.next.endRangeKm, merged.next.startMileage, merged.next.endMileage,
              merged.next.energyKwh, merged.next.energySource, merged.next.confidence, now,
              orderRow.id, scope.profile, scope.vehicleId,
            );
            Object.assign(orderRow, merged.next);
            wrote = true;
          }
          if (seg.samples.length > 0) {
            const existingSamples = loadSamples(db, scope, orderRow.id);
            const mergedSamples = mergeEnergySamples(existingSamples, seg.samples);
            if (energySamplesChanged(existingSamples, mergedSamples)) {
              replaceSamples(db, scope, orderRow.id, mergedSamples);
              samplesWritten += mergedSamples.length;
              wrote = true;
            }
          }
          continue;
        }
      }
      const sessionId = seg.kind === "charge"
        ? `charge:${scope.profile}:${scope.vehicleId}:${seg.startAt}`
        : `swap:${scope.profile}:${scope.vehicleId}:pos:${seg.startAt}`;
      const durationMin = durationMinOf(seg.startAt, seg.endAt);
      const prev = prevRowStmt.get(sessionId, scope.profile, scope.vehicleId);
      const existingManual = prev ? num(prev.manual_cost) : null;
      const existingNotes = prev ? strOrNull(prev.notes) : null;
      const fence = matchGeofence(fences, seg.lat, seg.lng);
      const geofenceCost = fence ? calculateGeofenceCost(seg.energyKwh, durationMin, fence) : null;
      const eff = effectiveCost(existingManual, null, geofenceCost);
      upsertStmt.run(
        sessionId, scope.profile, scope.vehicleId, seg.kind, "positions",
        seg.startAt, seg.endAt, durationMin,
        seg.startSoc, seg.endSoc, seg.startRangeKm, seg.endRangeKm, seg.startMileage, seg.endMileage,
        seg.energyKwh, seg.energySource, seg.maxPowerW, null, null, seg.lat, seg.lng,
        fence?.id ?? null, fence?.name ?? null, null, null, geofenceCost, existingManual,
        eff.cost, eff.costSource, "CNY", existingNotes, seg.confidence,
        prev ? Number(prev.created_at) : now, now,
      );
      replaceSamples(db, scope, sessionId, seg.samples);
      samplesWritten += seg.samples.length;
      if (seg.kind === "charge") charge++;
      else swap++;
      wrote = true;
    }
    db.exec("COMMIT");
  } catch (err) {
    try { db.exec("ROLLBACK"); } catch { /* ignore */ }
    throw err;
  }
  return { charge, swap, samples: samplesWritten, touched: wrote };
}

export function syncEnergyFromPositions(
  scope: EnergyScope,
  opts?: { from?: number },
): { charge: number; swap: number; samples: number } {
  const result = { charge: 0, swap: 0, samples: 0 };
  let touched = false;
  withAnalyticsDb((db) => {
    const outcome = syncEnergyFromPositionsTx(db, scope, opts);
    result.charge = outcome.charge;
    result.swap = outcome.swap;
    result.samples = outcome.samples;
    touched = outcome.touched;
  }, "energy-sync-positions");
  if (touched) recomputeEnergyCosts(scope);
  return result;
}

// ---------------------------------------------------------------------------
// 换电订单同步
// ---------------------------------------------------------------------------

function epochMs(value: unknown): number | null {
  let n: number;
  if (typeof value === "number") n = value;
  else if (typeof value === "string" && value.trim() !== "") n = Number(value);
  else return null;
  if (!Number.isFinite(n) || n <= 0) return null;
  return n < 1e11 ? n * 1000 : n;
}

function orderFinishRaw(order: ServiceOrder): unknown {
  const ext = order.extendInfo;
  if (!ext || typeof ext !== "object") return undefined;
  const finish = (ext as Record<string, unknown>).order_finish_info;
  if (!finish || typeof finish !== "object") return undefined;
  return (finish as Record<string, unknown>).finish_time;
}

function isEligibleSwapOrder(order: ServiceOrder): boolean {
  if (order.orderType !== "pe_shaman_change") return false;
  const status = String(order.orderStatus ?? "").trim();
  const name = String(order.orderStatusName ?? "");
  const cancelled = status === "255" || status === "900" || name.includes("取消") || name.includes("终止");
  if (cancelled) return false;
  return status === "100" || status === "1000" || name.includes("完成") || name.includes("已支付");
}

function parseOrderCost(order: ServiceOrder): number | null {
  const rawCash = (order as { priceCash?: unknown }).priceCash;
  if (typeof rawCash === "string") {
    const trimmed = rawCash.trim();
    if (trimmed !== "") {
      const n = Number(trimmed);
      if (Number.isFinite(n) && n >= 0) return n;
    }
  } else if (typeof rawCash === "number" && Number.isFinite(rawCash) && rawCash >= 0) {
    return rawCash;
  }
  const ext = order.extendInfo;
  const payment = ext && typeof ext === "object" ? (ext as Record<string, unknown>).paymentInfo : undefined;
  if (Array.isArray(payment)) {
    const amounts: number[] = [];
    for (const item of payment) {
      if (!item || typeof item !== "object" || Array.isArray(item)) continue;
      const amount = (item as Record<string, unknown>).amount;
      if (typeof amount !== "number" || !Number.isFinite(amount)) continue;
      amounts.push(amount);
    }
    if (amounts.length > 0) return round2(amounts.reduce((sum, n) => sum + n, 0));
  }
  return null;
}

function pickProvisionalSwap(
  provisionals: readonly EnergySessionRecord[],
  orderStart: number,
  orderEnd: number,
): EnergySessionRecord | null {
  let best: EnergySessionRecord | null = null;
  let bestOverlap = -Infinity;
  let bestGap = Infinity;
  for (const row of provisionals) {
    const pStart = row.startAt;
    const pEnd = row.endAt ?? row.startAt;
    const gap = intervalGap(pStart, pEnd, orderStart, orderEnd);
    if (gap > SWAP_MATCH_GAP_MS) continue;
    const overlap = intervalOverlap(pStart, pEnd, orderStart, orderEnd);
    if (
      best === null
      || overlap > bestOverlap
      || (overlap === bestOverlap && gap < bestGap)
      || (overlap === bestOverlap && gap === bestGap && pStart < best.startAt)
      || (overlap === bestOverlap && gap === bestGap && pStart === best.startAt && row.id < best.id)
    ) {
      best = row;
      bestOverlap = overlap;
      bestGap = gap;
    }
  }
  return best;
}

function pickSwapLocation(
  rows: readonly VehicleLogPosition[],
  windowStart: number,
  windowEnd: number,
): { lat: number; lng: number } | null {
  let best: VehicleLogPosition | null = null;
  let bestScore = Infinity;
  for (const pos of rows) {
    if (!validGpsPair(finiteOrNull(pos.lat), finiteOrNull(pos.lng))) continue;
    const inWindow = pos.ts >= windowStart && pos.ts <= windowEnd;
    const preferred = inWindow || pos.vehicleState === 4;
    const distance = inWindow ? 0 : pos.ts < windowStart ? windowStart - pos.ts : pos.ts - windowEnd;
    const score = (preferred ? 0 : 1e12) + distance;
    if (score < bestScore) {
      bestScore = score;
      best = pos;
    }
  }
  return best ? { lat: best.lat as number, lng: best.lng as number } : null;
}

function locationText(value: unknown): string {
  if (typeof value === "string") return value;
  if (typeof value === "number" && Number.isFinite(value)) return String(value);
  return "";
}

/**
 * 历史/损坏订单的位置字段可能不是字符串；先收窄为字符串再交给 orderLocation，
 * 避免 `.replace` / `.trim` 抛错中断整批订单。
 */
function safeOrderLocation(order: ServiceOrder): string {
  const ext = order.extendInfo;
  let sanitizedExt: Record<string, unknown> | undefined;
  if (ext && typeof ext === "object" && !Array.isArray(ext)) {
    sanitizedExt = { ...ext };
    const dealer = sanitizedExt.dealer_info;
    if (dealer && typeof dealer === "object" && !Array.isArray(dealer)) {
      const dealerRecord = dealer as Record<string, unknown>;
      sanitizedExt.dealer_info = { ...dealerRecord, dealer_name: locationText(dealerRecord.dealer_name) };
    }
    const expected = sanitizedExt.expected_service_location;
    if (expected && typeof expected === "object" && !Array.isArray(expected)) {
      const expectedRecord = expected as Record<string, unknown>;
      sanitizedExt.expected_service_location = {
        ...expectedRecord,
        poi_name: locationText(expectedRecord.poi_name),
        poi_address: locationText(expectedRecord.poi_address),
      };
    }
  }
  const sanitized: ServiceOrder = {
    ...order,
    resourceAddress: locationText(order.resourceAddress),
    pickUpName: locationText(order.pickUpName),
    returnName: locationText(order.returnName),
    address: locationText(order.address),
    ...(sanitizedExt ? { extendInfo: sanitizedExt } : {}),
  };
  try {
    return locationText(orderLocation(sanitized));
  } catch {
    return "";
  }
}

interface SwapSyncResult {
  upserted: number;
  merged: number;
  ignored: number;
}

function syncSwapOrdersTx(
  db: Database,
  scope: EnergyScope,
  orders: readonly ServiceOrder[],
): SwapSyncResult {
  const result: SwapSyncResult = { upserted: 0, merged: 0, ignored: 0 };
  if (!orders || orders.length === 0) return result;
  const usableKwh = readUsableKwh(scope);
  const fences = loadGeofences(db, scope);
  const provisionalRows = db.prepare(`SELECT * FROM energy_sessions
    WHERE profile = ? AND vehicle_id = ? AND kind = 'swap' AND source = 'positions' AND order_no IS NULL`)
    .all(scope.profile, scope.vehicleId).map(rowToSession);
  const deletedProvisional = new Set<string>();
  const getTarget = db.prepare(`SELECT * FROM energy_sessions WHERE id = ? AND profile = ? AND vehicle_id = ?`);
  const orderUpsert = db.prepare(`INSERT INTO energy_sessions (
      id, profile, vehicle_id, kind, source, start_at, end_at, duration_min,
      start_soc, end_soc, start_range_km, end_range_km, start_mileage, end_mileage,
      energy_kwh, energy_source, max_power_w, station_name, address, lat, lng,
      geofence_id, geofence_name, order_no, order_cost, geofence_cost, manual_cost,
      cost, cost_source, currency, notes, confidence, created_at, updated_at
    ) VALUES (?,?,?,?,?, ?,?,?,?,?, ?,?,?,?,?, ?,?,?,?,?,?, ?,?,?,?,?,?, ?,?,?,?,?, ?,?)
    ON CONFLICT(id) DO UPDATE SET
      source = excluded.source,
      start_at = excluded.start_at,
      end_at = excluded.end_at,
      duration_min = excluded.duration_min,
      start_soc = excluded.start_soc,
      end_soc = excluded.end_soc,
      start_range_km = excluded.start_range_km,
      end_range_km = excluded.end_range_km,
      start_mileage = excluded.start_mileage,
      end_mileage = excluded.end_mileage,
      energy_kwh = excluded.energy_kwh,
      energy_source = excluded.energy_source,
      max_power_w = excluded.max_power_w,
      station_name = excluded.station_name,
      address = excluded.address,
      lat = excluded.lat,
      lng = excluded.lng,
      geofence_id = excluded.geofence_id,
      geofence_name = excluded.geofence_name,
      order_no = excluded.order_no,
      order_cost = excluded.order_cost,
      geofence_cost = excluded.geofence_cost,
      manual_cost = excluded.manual_cost,
      cost = excluded.cost,
      cost_source = excluded.cost_source,
      notes = excluded.notes,
      confidence = excluded.confidence,
      updated_at = excluded.updated_at`);
  const positionStmt = db.prepare(`SELECT ${POSITION_COLUMNS} FROM positions
    WHERE profile = ? AND vehicle_id = ? AND sampled_at >= ? AND sampled_at <= ? ORDER BY sampled_at ASC`);
  const deleteSamples = db.prepare(`DELETE FROM energy_samples WHERE session_id = ? AND profile = ? AND vehicle_id = ?`);
  const deleteSession = db.prepare(`DELETE FROM energy_sessions WHERE id = ? AND profile = ? AND vehicle_id = ?`);
  const now = Date.now();
  let upserted = 0;
  let merged = 0;
  let ignored = 0;
  db.exec("BEGIN");
  try {
    for (const raw of orders) {
      if (!raw || typeof raw !== "object") { ignored++; continue; }
      let savepointOpen = false;
      try {
        const order = raw;
        const orderNo = String(order.orderNo ?? "").trim();
        if (!orderNo || order.orderType !== "pe_shaman_change") { ignored++; continue; }
        if (!isEligibleSwapOrder(order)) { ignored++; continue; }
        const createAt = epochMs(order.createTime);
        if (createAt === null) { ignored++; continue; }
        const finishRaw = epochMs(orderFinishRaw(order));
        const finishAt = finishRaw !== null && finishRaw < createAt ? null : finishRaw;

        const rawAddress = safeOrderLocation(order);
        const address = rawAddress && rawAddress !== "—" ? rawAddress.trim() || null : null;
        const stationName = address ? shortStationName(address) || null : null;
        const orderCost = parseOrderCost(order);
        const id = `swap:${scope.profile}:${scope.vehicleId}:${orderNo}`;
        const targetRaw = getTarget.get(id, scope.profile, scope.vehicleId);
        const existing = targetRaw ? rowToSession(targetRaw) : null;

        const orderEnd = finishAt ?? createAt + SWAP_DEFAULT_WINDOW_MS;
        const provisional = pickProvisionalSwap(
          provisionalRows.filter((row) => !deletedProvisional.has(row.id)),
          createAt,
          orderEnd,
        );

        let endAt: number | null;
        let startSoc: number | null;
        let endSoc: number | null;
        let startRangeKm: number | null;
        let endRangeKm: number | null;
        let startMileage: number | null;
        let endMileage: number | null;
        let energyKwh: number | null;
        let energySource: "soc_delta" | "none";
        let maxPowerW: number | null;
        let lat: number | null;
        let lng: number | null;
        let manualCost: number | null;
        let notes: string | null;
        let hasSocBracket: boolean;
        let samplesToWrite: EnergySampleRecord[] | null;

        const existingSamples = existing ? loadSamples(db, scope, id) : [];

        if (provisional) {
          endAt = finishAt ?? provisional.endAt ?? existing?.endAt ?? null;
          startRangeKm = existing?.startRangeKm ?? provisional.startRangeKm;
          endRangeKm = existing?.endRangeKm ?? provisional.endRangeKm;
          startMileage = existing?.startMileage ?? provisional.startMileage;
          endMileage = existing?.endMileage ?? provisional.endMileage;
          maxPowerW = existing?.maxPowerW ?? provisional.maxPowerW;
          lat = existing?.lat ?? provisional.lat;
          lng = existing?.lng ?? provisional.lng;
          manualCost = existing?.manualCost ?? provisional.manualCost;
          notes = existing?.notes ?? provisional.notes;

          const provisionalSamples = loadSamples(db, scope, provisional.id);
          const provisionalCoherent = provisionalSamples.length >= 2 && isCoherentSwapEnergy(provisional);
          // 已有行的 SOC/能量必须自洽（有能量估算且 SOC 上升）才整组保留；
          // 否则采用临时候选的完整组合，避免旧 SOC 配新能量。
          if (existing && isCoherentSwapEnergy(existing)) {
            ({ startSoc, endSoc, energyKwh, energySource } = existing);
            hasSocBracket = true;
          } else if (provisionalCoherent) {
            ({ startSoc, endSoc, energyKwh, energySource } = provisional);
            hasSocBracket = true;
          } else {
            const useProvisionalSoc = provisional.startSoc !== null || provisional.endSoc !== null || !existing;
            startSoc = useProvisionalSoc ? provisional.startSoc : existing.startSoc;
            endSoc = useProvisionalSoc ? provisional.endSoc : existing.endSoc;
            energyKwh = null;
            energySource = "none";
            hasSocBracket = false;
          }
          const mergedSamples = mergeEnergySamples(existingSamples, provisionalSamples);
          samplesToWrite = energySamplesChanged(existingSamples, mergedSamples) ? mergedSamples : null;
        } else {
          endAt = finishAt ?? existing?.endAt ?? null;
          const lower = createAt - SWAP_SOC_BRACKET_MS;
          const upper = (endAt ?? createAt + SWAP_DEFAULT_WINDOW_MS) + SWAP_SOC_BRACKET_MS;
          const bracket = positionStmt.all(scope.profile, scope.vehicleId, lower, upper)
            .map((row) => rowToPosition(row, scope));
          let before: VehicleLogPosition | null = null;
          for (const pos of bracket) {
            if (pos.ts <= createAt) before = pos;
            else break;
          }
          const afterStart = endAt ?? createAt;
          const after = bracket.find((pos) => pos.ts >= afterStart) ?? null;
          const beforeSoc = before ? finiteOrNull(before.soc) : null;
          const afterSoc = after ? finiteOrNull(after.soc) : null;
          let bracketStartSoc: number | null = null;
          let bracketEndSoc: number | null = null;
          let bracketEnergy: number | null = null;
          if (beforeSoc !== null && afterSoc !== null && afterSoc > beforeSoc) {
            bracketEnergy = round2(((afterSoc - beforeSoc) / 100) * usableKwh);
            bracketStartSoc = beforeSoc;
            bracketEndSoc = afterSoc;
          }
          const windowStart = createAt;
          const windowEnd = endAt ?? createAt + SWAP_DEFAULT_WINDOW_MS;
          const picked = pickSwapLocation(bracket, windowStart, windowEnd);
          startRangeKm = existing?.startRangeKm ?? null;
          endRangeKm = existing?.endRangeKm ?? null;
          startMileage = existing?.startMileage ?? null;
          endMileage = existing?.endMileage ?? null;
          maxPowerW = existing?.maxPowerW ?? null;
          lat = picked?.lat ?? existing?.lat ?? null;
          lng = picked?.lng ?? existing?.lng ?? null;
          manualCost = existing?.manualCost ?? null;
          notes = existing?.notes ?? null;
          // SOC 与能量必须整组来自同一来源
          if (bracketEnergy !== null) {
            startSoc = bracketStartSoc;
            endSoc = bracketEndSoc;
            energyKwh = bracketEnergy;
            energySource = "soc_delta";
            hasSocBracket = true;
          } else if (existing && isCoherentSwapEnergy(existing)) {
            ({ startSoc, endSoc, energyKwh, energySource } = existing);
            hasSocBracket = true;
          } else if (beforeSoc !== null && afterSoc !== null) {
            startSoc = beforeSoc;
            endSoc = afterSoc;
            energyKwh = null;
            energySource = "none";
            hasSocBracket = false;
          } else {
            startSoc = existing?.startSoc ?? null;
            endSoc = existing?.endSoc ?? null;
            energyKwh = null;
            energySource = "none";
            hasSocBracket = false;
          }

          const sampleStart = createAt - 5 * 60_000;
          const sampleEnd = (endAt ?? createAt + 20 * 60_000) + 5 * 60_000;
          const nearbySamples = bracket
            .filter((pos) => pos.ts >= sampleStart && pos.ts <= sampleEnd)
            .map(sampleFromPosition);
          samplesToWrite = existing && existingSamples.length > 0 && nearbySamples.length === 0
            ? null
            : nearbySamples;
        }

        const durationMin = durationMinOf(createAt, endAt);
        const confidence = swapConfidence(finishAt !== null, hasSocBracket);
        const fence = matchGeofence(fences, lat, lng);
        const geofenceCost = fence ? calculateGeofenceCost(energyKwh, durationMin, fence) : null;
        const eff = effectiveCost(manualCost, orderCost, geofenceCost);

        // 单条订单一个 SAVEPOINT：写入失败时只回滚该订单，不拖累整批
        db.exec("SAVEPOINT energy_swap_order");
        savepointOpen = true;
        orderUpsert.run(
          id, scope.profile, scope.vehicleId, "swap", "swap_order",
          createAt, endAt, durationMin,
          startSoc, endSoc, startRangeKm, endRangeKm, startMileage, endMileage,
          energyKwh, energySource, maxPowerW, stationName, address, lat, lng,
          fence?.id ?? null, fence?.name ?? null, orderNo, orderCost, geofenceCost, manualCost,
          eff.cost, eff.costSource, "CNY", notes, confidence,
          existing ? existing.createdAt : now, now,
        );
        if (samplesToWrite !== null) replaceSamples(db, scope, id, samplesToWrite);
        if (provisional) {
          deleteSamples.run(provisional.id, scope.profile, scope.vehicleId);
          deleteSession.run(provisional.id, scope.profile, scope.vehicleId);
        }
        db.exec("RELEASE SAVEPOINT energy_swap_order");
        savepointOpen = false;
        upserted++;
        if (provisional) {
          deletedProvisional.add(provisional.id);
          merged++;
        }
      } catch (err) {
        if (savepointOpen) {
          try { db.exec("ROLLBACK TO SAVEPOINT energy_swap_order"); } catch { /* ignore */ }
          try { db.exec("RELEASE SAVEPOINT energy_swap_order"); } catch { /* ignore */ }
        }
        ignored++;
        console.warn(`[energy-log] 跳过异常换电订单: ${err instanceof Error ? err.message : String(err)}`);
      }
    }
    db.exec("COMMIT");
    result.upserted = upserted;
    result.merged = merged;
    result.ignored = ignored;
  } catch (err) {
    try { db.exec("ROLLBACK"); } catch { /* ignore */ }
    throw err;
  }
  return result;
}

export function syncSwapOrders(
  orders: readonly ServiceOrder[],
  scope: EnergyScope,
): { upserted: number; merged: number; ignored: number } {
  const result = { upserted: 0, merged: 0, ignored: 0 };
  if (!orders || orders.length === 0) return result;
  withAnalyticsDb((db) => {
    const outcome = syncSwapOrdersTx(db, scope, orders);
    result.upserted = outcome.upserted;
    result.merged = outcome.merged;
    result.ignored = outcome.ignored;
  }, "energy-sync-swaps");
  if (result.upserted > 0) recomputeEnergyCosts(scope);
  return result;
}

function loadProfileSwapOrders(db: Database, profile: string): ServiceOrder[] {
  const rows = db.prepare(`SELECT json FROM orders WHERE profile = ? ORDER BY created_at DESC`).all(profile);
  const orders: ServiceOrder[] = [];
  for (const row of rows) {
    try {
      const parsed = JSON.parse(String(row.json)) as ServiceOrder;
      if (parsed && typeof parsed === "object" && parsed.orderType === "pe_shaman_change") orders.push(parsed);
    } catch { /* 跳过损坏的行 */ }
  }
  return orders;
}

export function syncSwapOrdersFromDb(scope: EnergyScope): number {
  let upserted = 0;
  withAnalyticsDb((db) => {
    const orders = loadProfileSwapOrders(db, scope.profile);
    if (orders.length === 0) return;
    upserted = syncSwapOrdersTx(db, scope, orders).upserted;
  }, "energy-swap-orders-from-db");
  if (upserted > 0) recomputeEnergyCosts(scope);
  return upserted;
}

interface BackfillFingerprint {
  positionsCount: number;
  positionsMaxAt: number | null;
  ordersCount: number;
  ordersMaxUpdated: number | null;
}

interface BackfillSnapshot extends BackfillFingerprint {
  marker: BackfillFingerprint | null;
}

function readBackfillSnapshot(db: Database, scope: EnergyScope): BackfillSnapshot {
  const posRow = db.prepare(`SELECT COUNT(*) AS n, MAX(sampled_at) AS max_at FROM positions
    WHERE profile = ? AND vehicle_id = ?`).get(scope.profile, scope.vehicleId);
  const orderRow = db.prepare(`SELECT COUNT(*) AS n, MAX(updated_at) AS max_updated FROM orders
    WHERE profile = ?`).get(scope.profile);
  const markerRow = db.prepare(`SELECT positions_count, positions_max_at, orders_count, orders_max_updated
    FROM energy_backfill_state WHERE profile = ? AND vehicle_id = ?`).get(scope.profile, scope.vehicleId);
  return {
    positionsCount: Number(posRow?.n ?? 0),
    positionsMaxAt: num(posRow?.max_at),
    ordersCount: Number(orderRow?.n ?? 0),
    ordersMaxUpdated: num(orderRow?.max_updated),
    marker: markerRow
      ? {
          positionsCount: Number(markerRow.positions_count ?? 0),
          positionsMaxAt: num(markerRow.positions_max_at),
          ordersCount: Number(markerRow.orders_count ?? 0),
          ordersMaxUpdated: num(markerRow.orders_max_updated),
        }
      : null,
  };
}

function sameBackfillFingerprint(a: BackfillFingerprint, b: BackfillFingerprint): boolean {
  return a.positionsCount === b.positionsCount
    && a.positionsMaxAt === b.positionsMaxAt
    && a.ordersCount === b.ordersCount
    && a.ordersMaxUpdated === b.ordersMaxUpdated;
}

/**
 * 仅在会话数为 0 时回填。用 positions/orders 的轻量指纹记录已扫描的零会话 scope，
 * 无新数据时直接短路，避免每次请求都全量重扫；标记只在同步成功后写入。
 */
export function ensureEnergyBackfilled(scope: EnergyScope): void {
  const sessionCount = queryAnalyticsDb((db) => {
    const row = db.prepare(`SELECT COUNT(*) AS n FROM energy_sessions WHERE profile = ? AND vehicle_id = ?`)
      .get(scope.profile, scope.vehicleId);
    return Number(row?.n ?? 0);
  }, 0, "energy-backfill-count");
  if (sessionCount > 0) return;

  const snapshot = queryAnalyticsDb((db) => readBackfillSnapshot(db, scope), null, "energy-backfill-state");
  if (!snapshot) return;
  if (snapshot.marker && sameBackfillFingerprint(snapshot.marker, snapshot)) return;

  const fingerprint: BackfillFingerprint = {
    positionsCount: snapshot.positionsCount,
    positionsMaxAt: snapshot.positionsMaxAt,
    ordersCount: snapshot.ordersCount,
    ordersMaxUpdated: snapshot.ordersMaxUpdated,
  };
  let touched = false;
  let upserted = 0;
  let marked = false;
  withAnalyticsDb((db) => {
    if (fingerprint.positionsCount > 0) {
      touched = syncEnergyFromPositionsTx(db, scope).touched;
    }
    if (fingerprint.ordersCount > 0) {
      const orders = loadProfileSwapOrders(db, scope.profile);
      if (orders.length > 0) upserted = syncSwapOrdersTx(db, scope, orders).upserted;
    }
    db.prepare(`INSERT INTO energy_backfill_state
        (profile, vehicle_id, positions_count, positions_max_at, orders_count, orders_max_updated, checked_at)
      VALUES (?, ?, ?, ?, ?, ?, ?)
      ON CONFLICT(profile, vehicle_id) DO UPDATE SET
        positions_count = excluded.positions_count,
        positions_max_at = excluded.positions_max_at,
        orders_count = excluded.orders_count,
        orders_max_updated = excluded.orders_max_updated,
        checked_at = excluded.checked_at`)
      .run(scope.profile, scope.vehicleId, fingerprint.positionsCount, fingerprint.positionsMaxAt,
        fingerprint.ordersCount, fingerprint.ordersMaxUpdated, Date.now());
    marked = true;
  }, "energy-backfill");
  if (marked || touched || upserted > 0) recomputeEnergyCosts(scope);
}

// ---------------------------------------------------------------------------
// 查询、费用覆盖、汇总
// ---------------------------------------------------------------------------

export function listEnergySessions(
  scope: EnergyScope,
  query?: EnergyListQuery,
): { sessions: EnergySessionRecord[]; total: number } {
  const limit = typeof query?.limit === "number" && Number.isFinite(query.limit)
    ? Math.min(Math.max(1, Math.trunc(query.limit)), 500)
    : 100;
  const offset = typeof query?.offset === "number" && Number.isFinite(query.offset)
    ? Math.max(0, Math.trunc(query.offset))
    : 0;
  return queryAnalyticsDb((db) => {
    const where: string[] = ["profile = ?", "vehicle_id = ?"];
    const params: unknown[] = [scope.profile, scope.vehicleId];
    if (query?.kind) { where.push("kind = ?"); params.push(query.kind); }
    if (query?.from !== undefined) { where.push("start_at >= ?"); params.push(query.from); }
    if (query?.to !== undefined) { where.push("start_at < ?"); params.push(query.to); }
    const whereSql = where.join(" AND ");
    const total = Number(db.prepare(`SELECT COUNT(*) AS n FROM energy_sessions WHERE ${whereSql}`)
      .get(...params)?.n ?? 0);
    const rows = db.prepare(`SELECT * FROM energy_sessions WHERE ${whereSql}
      ORDER BY start_at DESC, id ASC LIMIT ? OFFSET ?`).all(...params, limit, offset);
    return { sessions: rows.map(rowToSession), total };
  }, { sessions: [] as EnergySessionRecord[], total: 0 }, "energy-list");
}

export function getEnergySession(
  scope: EnergyScope,
  id: string,
): { session: EnergySessionRecord; samples: EnergySampleRecord[] } | null {
  return queryAnalyticsDb((db) => {
    const row = db.prepare(`SELECT * FROM energy_sessions WHERE id = ? AND profile = ? AND vehicle_id = ?`)
      .get(id, scope.profile, scope.vehicleId);
    if (!row) return null;
    const session = rowToSession(row);
    const samples = loadSamples(db, scope, id);
    return { session, samples };
  }, null, "energy-session-detail");
}

export function overrideEnergyCost(
  scope: EnergyScope,
  id: string,
  input: { cost: number | null; notes?: string | null },
): EnergySessionRecord | null {
  if (input.cost !== null && (typeof input.cost !== "number" || !Number.isFinite(input.cost) || input.cost < 0 || input.cost > 1e9)) {
    throw new Error("费用必须是非负数字");
  }
  let hasNotes = false;
  let notesValue: string | null = null;
  if (Object.hasOwn(input, "notes") && input.notes !== undefined) {
    if (input.notes === null) {
      hasNotes = true;
      notesValue = null;
    } else if (typeof input.notes === "string") {
      const trimmed = input.notes.trim();
      if (trimmed.length > 500) throw new Error("备注过长");
      hasNotes = true;
      notesValue = trimmed || null;
    } else {
      throw new Error("备注过长");
    }
  }
  let updated: EnergySessionRecord | null = null;
  withAnalyticsDb((db) => {
    const row = db.prepare(`SELECT * FROM energy_sessions WHERE id = ? AND profile = ? AND vehicle_id = ?`)
      .get(id, scope.profile, scope.vehicleId);
    if (!row) return;
    const existing = rowToSession(row);
    const manualCost = input.cost;
    const notes = hasNotes ? notesValue : existing.notes;
    const fences = loadGeofences(db, scope);
    const fence = matchGeofence(fences, existing.lat, existing.lng);
    const geofenceCost = fence ? calculateGeofenceCost(existing.energyKwh, existing.durationMin, fence) : null;
    const eff = effectiveCost(manualCost, existing.orderCost, geofenceCost);
    const now = Date.now();
    db.prepare(`UPDATE energy_sessions SET manual_cost = ?, notes = ?, geofence_id = ?, geofence_name = ?,
        geofence_cost = ?, cost = ?, cost_source = ?, updated_at = ?
      WHERE id = ? AND profile = ? AND vehicle_id = ?`)
      .run(manualCost, notes, fence?.id ?? null, fence?.name ?? null, geofenceCost, eff.cost, eff.costSource,
        now, id, scope.profile, scope.vehicleId);
    const fresh = db.prepare(`SELECT * FROM energy_sessions WHERE id = ? AND profile = ? AND vehicle_id = ?`)
      .get(id, scope.profile, scope.vehicleId);
    updated = fresh ? rowToSession(fresh) : null;
  }, "energy-cost-override");
  return updated;
}

function emptyBucket(): EnergySummaryBucket {
  return {
    sessionCount: 0, chargeCount: 0, swapCount: 0,
    energyKwh: 0, chargeEnergyKwh: 0, swapEnergyKwh: 0,
    cost: 0, chargeCost: 0, swapCost: 0,
    durationMin: 0, chargeDurationMin: 0, swapDurationMin: 0,
  };
}

function addToBucket(bucket: EnergySummaryBucket, session: EnergySessionRecord): void {
  bucket.sessionCount += 1;
  if (session.kind === "charge") bucket.chargeCount += 1;
  else bucket.swapCount += 1;
  if (session.energyKwh !== null) {
    bucket.energyKwh += session.energyKwh;
    if (session.kind === "charge") bucket.chargeEnergyKwh += session.energyKwh;
    else bucket.swapEnergyKwh += session.energyKwh;
  }
  if (session.cost !== null) {
    bucket.cost += session.cost;
    if (session.kind === "charge") bucket.chargeCost += session.cost;
    else bucket.swapCost += session.cost;
  }
  if (session.durationMin !== null) {
    bucket.durationMin += session.durationMin;
    if (session.kind === "charge") bucket.chargeDurationMin += session.durationMin;
    else bucket.swapDurationMin += session.durationMin;
  }
}

function roundBucket(bucket: EnergySummaryBucket): EnergySummaryBucket {
  return {
    sessionCount: bucket.sessionCount,
    chargeCount: bucket.chargeCount,
    swapCount: bucket.swapCount,
    energyKwh: round2(bucket.energyKwh),
    chargeEnergyKwh: round2(bucket.chargeEnergyKwh),
    swapEnergyKwh: round2(bucket.swapEnergyKwh),
    cost: round2(bucket.cost),
    chargeCost: round2(bucket.chargeCost),
    swapCost: round2(bucket.swapCost),
    durationMin: round2(bucket.durationMin),
    chargeDurationMin: round2(bucket.chargeDurationMin),
    swapDurationMin: round2(bucket.swapDurationMin),
  };
}

export function summarizeEnergy(
  scope: EnergyScope,
  query?: { kind?: EnergyKind; from?: number; to?: number },
): EnergySummary {
  const sessions = queryAnalyticsDb((db) => {
    const where: string[] = ["profile = ?", "vehicle_id = ?"];
    const params: unknown[] = [scope.profile, scope.vehicleId];
    if (query?.kind) { where.push("kind = ?"); params.push(query.kind); }
    if (query?.from !== undefined) { where.push("start_at >= ?"); params.push(query.from); }
    if (query?.to !== undefined) { where.push("start_at < ?"); params.push(query.to); }
    const rows = db.prepare(`SELECT * FROM energy_sessions WHERE ${where.join(" AND ")}`)
      .all(...params);
    return rows.map(rowToSession);
  }, [] as EnergySessionRecord[], "energy-summary");

  const total = emptyBucket();
  const monthly = new Map<string, EnergySummaryBucket & { month: string }>();
  for (const session of sessions) {
    const month = new Date(session.startAt + SHANGHAI_OFFSET_MS).toISOString().slice(0, 7);
    let bucket = monthly.get(month);
    if (!bucket) {
      bucket = { month, ...emptyBucket() };
      monthly.set(month, bucket);
    }
    addToBucket(total, session);
    addToBucket(bucket, session);
  }
  const rounded = roundBucket(total);
  const avgCostPerKwh = rounded.energyKwh > 0 ? round2(rounded.cost / rounded.energyKwh) : null;
  return {
    ...rounded,
    from: query?.from ?? null,
    to: query?.to ?? null,
    currency: "CNY",
    avgCostPerKwh,
    monthly: [...monthly.values()]
      .sort((a, b) => (a.month < b.month ? -1 : a.month > b.month ? 1 : 0))
      .map((bucket) => ({ ...roundBucket(bucket), month: bucket.month })),
  };
}

// ---------------------------------------------------------------------------
// 地理围栏 CRUD
// ---------------------------------------------------------------------------

export function listGeofences(scope: EnergyScope): GeofenceRecord[] {
  return queryAnalyticsDb((db) => loadGeofences(db, scope), [], "energy-geofence-list");
}

export function createGeofence(scope: EnergyScope, input: GeofenceInput): GeofenceRecord {
  const normalized = normalizeGeofenceInput(input);
  const now = Date.now();
  const record: GeofenceRecord = {
    id: `geo-${randomUUID()}`,
    profile: scope.profile,
    vehicleId: scope.vehicleId,
    ...normalized,
    createdAt: now,
    updatedAt: now,
  };
  withAnalyticsDb((db) => {
    db.prepare(`INSERT INTO geofences
      (id, profile, vehicle_id, name, lat, lng, radius_m, cost_per_kwh, cost_per_minute, session_fee, notes, created_at, updated_at)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`)
      .run(record.id, record.profile, record.vehicleId, record.name, record.lat, record.lng, record.radiusM,
        record.costPerKwh, record.costPerMinute, record.sessionFee, record.notes, record.createdAt, record.updatedAt);
  }, "energy-geofence-create");
  recomputeEnergyCosts(scope);
  return record;
}

export function updateGeofence(
  scope: EnergyScope,
  id: string,
  patch: Partial<GeofenceInput>,
): GeofenceRecord | null {
  const existing = queryAnalyticsDb((db) => {
    const row = db.prepare(`SELECT * FROM geofences WHERE id = ? AND profile = ? AND vehicle_id = ?`)
      .get(id, scope.profile, scope.vehicleId);
    return row ? rowToGeofence(row) : null;
  }, null, "energy-geofence-get");
  if (!existing) return null;
  const merged: GeofenceInput = {
    name: patch.name !== undefined ? patch.name : existing.name,
    lat: patch.lat !== undefined ? patch.lat : existing.lat,
    lng: patch.lng !== undefined ? patch.lng : existing.lng,
    radiusM: patch.radiusM !== undefined ? patch.radiusM : existing.radiusM,
    costPerKwh: patch.costPerKwh !== undefined ? patch.costPerKwh : existing.costPerKwh,
    costPerMinute: patch.costPerMinute !== undefined ? patch.costPerMinute : existing.costPerMinute,
    sessionFee: patch.sessionFee !== undefined ? patch.sessionFee : existing.sessionFee,
    notes: patch.notes !== undefined ? patch.notes : existing.notes,
  };
  const normalized = normalizeGeofenceInput(merged);
  const updatedAt = Date.now();
  const next: GeofenceRecord = { ...existing, ...normalized, updatedAt };
  withAnalyticsDb((db) => {
    db.prepare(`UPDATE geofences SET name = ?, lat = ?, lng = ?, radius_m = ?, cost_per_kwh = ?,
        cost_per_minute = ?, session_fee = ?, notes = ?, updated_at = ?
      WHERE id = ? AND profile = ? AND vehicle_id = ?`)
      .run(next.name, next.lat, next.lng, next.radiusM, next.costPerKwh, next.costPerMinute, next.sessionFee,
        next.notes, next.updatedAt, id, scope.profile, scope.vehicleId);
  }, "energy-geofence-update");
  recomputeEnergyCosts(scope);
  return next;
}

export function deleteGeofence(scope: EnergyScope, id: string): boolean {
  let deleted = false;
  withAnalyticsDb((db) => {
    const row = db.prepare(`SELECT id FROM geofences WHERE id = ? AND profile = ? AND vehicle_id = ?`)
      .get(id, scope.profile, scope.vehicleId);
    if (!row) return;
    db.prepare(`DELETE FROM geofences WHERE id = ? AND profile = ? AND vehicle_id = ?`)
      .run(id, scope.profile, scope.vehicleId);
    deleted = true;
  }, "energy-geofence-delete");
  if (deleted) recomputeEnergyCosts(scope);
  return deleted;
}

// ---------------------------------------------------------------------------
// 行程详情
// ---------------------------------------------------------------------------

export function getDriveDetail(
  scope: EnergyScope,
  id: string,
): { drive: DriveRecord; positions: DrivePositionSample[] } | null {
  return queryAnalyticsDb((db) => {
    const row = db.prepare(`SELECT * FROM drives WHERE id = ? AND profile = ? AND vehicle_id = ?`)
      .get(id, scope.profile, scope.vehicleId);
    if (!row) return null;
    const drive = rowToDrive(row);
    const rows = db.prepare(`SELECT sampled_at, lat, lng, soc, range_km, mileage, vehicle_state, charge_state
      FROM positions WHERE profile = ? AND vehicle_id = ? AND sampled_at >= ? AND sampled_at <= ?
      ORDER BY sampled_at ASC`).all(scope.profile, scope.vehicleId, drive.startAt, drive.endAt);
    const positions: DrivePositionSample[] = [];
    for (const pos of rows) {
      const lat = num(pos.lat);
      const lng = num(pos.lng);
      if (!validGpsPair(lat, lng)) continue;
      positions.push({
        sampledAt: Number(pos.sampled_at),
        lat: lat as number,
        lng: lng as number,
        soc: num(pos.soc),
        rangeKm: num(pos.range_km),
        mileage: num(pos.mileage),
        vehicleState: num(pos.vehicle_state),
        chargeState: num(pos.charge_state),
      });
    }
    return { drive, positions };
  }, null, "energy-drive-detail");
}
