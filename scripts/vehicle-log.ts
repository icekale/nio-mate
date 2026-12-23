import { queryAnalyticsDb, withAnalyticsDb } from "./analytics-store.js";

export interface VehicleLogPosition {
  profile?: string;
  vehicleId: string;
  ts: number;
  lat: number | null;
  lng: number | null;
  soc: number | null;
  rangeKm: number | null;
  actualRangeKm: number | null;
  mileage: number | null;
  vehicleState: number | null;
  chargeState: number | null;
  chargingPowerW: number | null;
  insideTemp: number | null;
  outsideTemp: number | null;
  softwareVersion: string | null;
}

export interface DriveRecord {
  id: string;
  profile: string;
  vehicleId: string;
  startAt: number;
  endAt: number;
  startLat: number | null;
  startLng: number | null;
  endLat: number | null;
  endLng: number | null;
  distanceKm: number;
  durationMin: number;
  startSoc: number | null;
  endSoc: number | null;
  startRangeKm: number | null;
  endRangeKm: number | null;
  startMileage: number | null;
  endMileage: number | null;
  avgSpeedKmh: number | null;
  maxSpeedKmh: number | null;
  energyKwh: number | null;
  outsideTempAvg: number | null;
  insideTempAvg: number | null;
}

export interface VehicleStateRecord {
  id: string;
  profile: string;
  vehicleId: string;
  state: string;
  startAt: number;
  endAt: number | null;
}

export interface SoftwareUpdateRecord {
  id: string;
  profile: string;
  vehicleId: string;
  version: string;
  startAt: number;
  endAt: number | null;
}

export interface CarSettings {
  usableKwh: number | null;
  lfpBattery: boolean;
  preferredRange: "rated" | "ideal";
  updatedAt: number | null;
}

export interface GlobalSettings {
  unitOfLength: "km" | "mi";
  unitOfTemperature: "C" | "F";
  preferredRange: "rated" | "ideal";
  themeMode: "light" | "system" | "dark";
  language: string;
}

export const DEFAULT_USABLE_KWH = 75;
const MIN_MOVE_METERS = 80;
const EDGE_GAP_MS = 2 * 60 * 60 * 1000;

function isValidGps(lat: number | null, lng: number | null): boolean {
  return lat !== null && lng !== null && Number.isFinite(lat) && Number.isFinite(lng)
    && (Math.abs(lat) >= 0.01 || Math.abs(lng) >= 0.01);
}

export function haversineMeters(lat1: number, lng1: number, lat2: number, lng2: number): number {
  const R = 6371000;
  const toRad = (deg: number) => (deg * Math.PI) / 180;
  const dLat = toRad(lat2 - lat1);
  const dLng = toRad(lng2 - lng1);
  const a = Math.sin(dLat / 2) ** 2 + Math.cos(toRad(lat1)) * Math.cos(toRad(lat2)) * Math.sin(dLng / 2) ** 2;
  return 2 * R * Math.asin(Math.sqrt(a));
}

/** 把 NIO 车辆状态映射为日志状态（停放 / 行驶 / 充电 / 换电） */
export function stateOfPosition(pos: Pick<VehicleLogPosition, "vehicleState" | "chargeState">): string {
  if (pos.vehicleState === 4) return "swap";
  if (pos.chargeState === 1 || pos.vehicleState === 3) return "charging";
  if (pos.vehicleState === 1) return "driving";
  return "parked";
}

function round(value: number | null, digits = 2): number | null {
  if (value === null || !Number.isFinite(value)) return null;
  const factor = 10 ** digits;
  return Math.round(value * factor) / factor;
}

function avg(values: Array<number | null>): number | null {
  const nums = values.filter((v): v is number => typeof v === "number" && Number.isFinite(v));
  if (nums.length === 0) return null;
  return nums.reduce((sum, n) => sum + n, 0) / nums.length;
}

export function buildDrives(positions: VehicleLogPosition[], usableKwh = DEFAULT_USABLE_KWH): DriveRecord[] {
  const sorted = [...positions].sort((a, b) => a.ts - b.ts);
  const drives: DriveRecord[] = [];
  let current: VehicleLogPosition[] = [];

  const flush = () => {
    if (current.length >= 2) {
      const first = current[0];
      const last = current[current.length - 1];
      const points = current.filter((p) => isValidGps(p.lat, p.lng));
      let meters = 0;
      let maxSpeed = 0;
      for (let i = 1; i < points.length; i++) {
        const a = points[i - 1];
        const b = points[i];
        const dist = haversineMeters(a.lat!, a.lng!, b.lat!, b.lng!);
        const dt = b.ts - a.ts;
        if (dt > 0) maxSpeed = Math.max(maxSpeed, (dist / dt) * 3600);
        if (meters === 0 || dist >= MIN_MOVE_METERS) meters += dist;
      }
      const distanceKm = meters / 1000;
      const durationMs = last.ts - first.ts;
      if (distanceKm >= 0.08 || durationMs > 0) {
        const durationMin = Math.max(1, Math.round(durationMs / 60000));
        const energyKwh =
          first.soc !== null && last.soc !== null && first.soc > last.soc
            ? ((first.soc - last.soc) / 100) * usableKwh
            : null;
        const profile = first.profile || "local";
        drives.push({
          id: `drive:${profile}:${first.vehicleId}:${first.ts}`,
          profile,
          vehicleId: first.vehicleId,
          startAt: first.ts,
          endAt: last.ts,
          startLat: first.lat,
          startLng: first.lng,
          endLat: last.lat,
          endLng: last.lng,
          distanceKm: round(distanceKm) ?? 0,
          durationMin,
          startSoc: first.soc,
          endSoc: last.soc,
          startRangeKm: first.rangeKm,
          endRangeKm: last.rangeKm,
          startMileage: first.mileage,
          endMileage: last.mileage,
          avgSpeedKmh: durationMs > 0 ? round((distanceKm / (durationMs / 3600000))) : null,
          maxSpeedKmh: maxSpeed > 0 ? round(maxSpeed, 1) : null,
          energyKwh: round(energyKwh),
          outsideTempAvg: round(avg(current.map((p) => p.outsideTemp)), 1),
          insideTempAvg: round(avg(current.map((p) => p.insideTemp)), 1),
        });
      }
    }
    current = [];
  };

  for (const pos of sorted) {
    const driving = pos.vehicleState === 1;
    if (driving) {
      if (current.length > 0) {
        const prev = current[current.length - 1];
        if (pos.ts - prev.ts > EDGE_GAP_MS) flush();
      }
      current.push(pos);
    } else if (current.length > 0) {
      flush();
    }
  }
  flush();
  return drives;
}

export function buildStates(positions: VehicleLogPosition[]): VehicleStateRecord[] {
  const sorted = [...positions].sort((a, b) => a.ts - b.ts);
  const out: VehicleStateRecord[] = [];
  let current: VehicleStateRecord | null = null;
  for (const pos of sorted) {
    const state = stateOfPosition(pos);
    const profile = pos.profile || "local";
    if (current && current.state === state) {
      current.endAt = pos.ts;
      continue;
    }
    if (current) current.endAt = pos.ts;
    current = {
      id: `state:${profile}:${pos.vehicleId}:${pos.ts}`,
      profile,
      vehicleId: pos.vehicleId,
      state,
      startAt: pos.ts,
      endAt: null,
    };
    out.push(current);
  }
  return out;
}

export function buildSoftwareUpdates(positions: VehicleLogPosition[]): SoftwareUpdateRecord[] {
  const sorted = [...positions].sort((a, b) => a.ts - b.ts);
  const out: SoftwareUpdateRecord[] = [];
  let lastVersion: string | null = null;
  let current: SoftwareUpdateRecord | null = null;
  for (const pos of sorted) {
    const version = pos.softwareVersion?.trim() || null;
    if (!version || version === lastVersion) continue;
    if (current) current.endAt = pos.ts;
    const profile = pos.profile || "local";
    current = {
      id: `update:${profile}:${pos.vehicleId}:${version}:${pos.ts}`,
      profile,
      vehicleId: pos.vehicleId,
      version,
      startAt: pos.ts,
      endAt: null,
    };
    out.push(current);
    lastVersion = version;
  }
  return out;
}

function rebuildDerived(db: Parameters<Parameters<typeof withAnalyticsDb>[0]>[0], profile: string, vehicleId: string): void {
  const rows = db.prepare(`SELECT sampled_at, lat, lng, soc, range_km, actual_range_km, mileage,
      vehicle_state, charge_state, charging_power_w, inside_temp, outside_temp, software_version
    FROM positions WHERE profile = ? AND vehicle_id = ? ORDER BY sampled_at ASC`).all(profile, vehicleId);
  const positions: VehicleLogPosition[] = rows.map((row) => ({
    profile,
    vehicleId,
    ts: Number(row.sampled_at),
    lat: row.lat === null ? null : Number(row.lat),
    lng: row.lng === null ? null : Number(row.lng),
    soc: row.soc === null ? null : Number(row.soc),
    rangeKm: row.range_km === null ? null : Number(row.range_km),
    actualRangeKm: row.actual_range_km === null ? null : Number(row.actual_range_km),
    mileage: row.mileage === null ? null : Number(row.mileage),
    vehicleState: row.vehicle_state === null ? null : Number(row.vehicle_state),
    chargeState: row.charge_state === null ? null : Number(row.charge_state),
    chargingPowerW: row.charging_power_w === null ? null : Number(row.charging_power_w),
    insideTemp: row.inside_temp === null ? null : Number(row.inside_temp),
    outsideTemp: row.outside_temp === null ? null : Number(row.outside_temp),
    softwareVersion: row.software_version ? String(row.software_version) : null,
  }));
  const settings = readCarSettingsFromDb(db, profile, vehicleId);
  const drives = buildDrives(positions, settings.usableKwh ?? DEFAULT_USABLE_KWH);
  const states = buildStates(positions);
  const updates = buildSoftwareUpdates(positions);

  db.prepare(`DELETE FROM drives WHERE profile = ? AND vehicle_id = ?`).run(profile, vehicleId);
  db.prepare(`DELETE FROM vehicle_states WHERE profile = ? AND vehicle_id = ?`).run(profile, vehicleId);
  db.prepare(`DELETE FROM software_updates WHERE profile = ? AND vehicle_id = ?`).run(profile, vehicleId);
  const insDrive = db.prepare(`INSERT OR REPLACE INTO drives
    (id, profile, vehicle_id, start_at, end_at, start_lat, start_lng, end_lat, end_lng,
     distance_km, duration_min, start_soc, end_soc, start_range_km, end_range_km,
     start_mileage, end_mileage, avg_speed_kmh, max_speed_kmh, energy_kwh,
     outside_temp_avg, inside_temp_avg)
    VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`);
  for (const d of drives) {
    insDrive.run(d.id, d.profile, d.vehicleId, d.startAt, d.endAt, d.startLat, d.startLng, d.endLat, d.endLng,
      d.distanceKm, d.durationMin, d.startSoc, d.endSoc, d.startRangeKm, d.endRangeKm,
      d.startMileage, d.endMileage, d.avgSpeedKmh, d.maxSpeedKmh, d.energyKwh, d.outsideTempAvg, d.insideTempAvg);
  }
  const insState = db.prepare(`INSERT OR REPLACE INTO vehicle_states (id, profile, vehicle_id, state, start_at, end_at)
    VALUES (?, ?, ?, ?, ?, ?)`);
  for (const s of states) insState.run(s.id, s.profile, s.vehicleId, s.state, s.startAt, s.endAt);
  const insUpdate = db.prepare(`INSERT OR REPLACE INTO software_updates (id, profile, vehicle_id, version, start_at, end_at)
    VALUES (?, ?, ?, ?, ?, ?)`);
  for (const u of updates) insUpdate.run(u.id, u.profile, u.vehicleId, u.version, u.startAt, u.endAt);
}

export function recordVehicleLog(pos: VehicleLogPosition): void {
  const profile = pos.profile || "local";
  withAnalyticsDb((db) => {
    db.prepare(`INSERT OR REPLACE INTO positions
      (profile, vehicle_id, sampled_at, lat, lng, soc, range_km, actual_range_km, mileage,
       vehicle_state, charge_state, charging_power_w, inside_temp, outside_temp, software_version)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`)
      .run(profile, pos.vehicleId, pos.ts, pos.lat, pos.lng, pos.soc, pos.rangeKm, pos.actualRangeKm,
        pos.mileage, pos.vehicleState, pos.chargeState, pos.chargingPowerW, pos.insideTemp,
        pos.outsideTemp, pos.softwareVersion);
    rebuildDerived(db, profile, pos.vehicleId);
  }, "vehicle-log");
}

export function listDrives(profile: string, vehicleId: string, limit = 200): DriveRecord[] {
  return queryAnalyticsDb((db) => {
    const rows = db.prepare(`SELECT * FROM drives WHERE profile = ? AND vehicle_id = ?
      ORDER BY start_at DESC LIMIT ?`).all(profile, vehicleId, limit);
    return rows.map((row) => ({
      id: String(row.id), profile: String(row.profile), vehicleId: String(row.vehicle_id),
      startAt: Number(row.start_at), endAt: Number(row.end_at),
      startLat: row.start_lat === null ? null : Number(row.start_lat),
      startLng: row.start_lng === null ? null : Number(row.start_lng),
      endLat: row.end_lat === null ? null : Number(row.end_lat),
      endLng: row.end_lng === null ? null : Number(row.end_lng),
      distanceKm: Number(row.distance_km), durationMin: Number(row.duration_min),
      startSoc: row.start_soc === null ? null : Number(row.start_soc),
      endSoc: row.end_soc === null ? null : Number(row.end_soc),
      startRangeKm: row.start_range_km === null ? null : Number(row.start_range_km),
      endRangeKm: row.end_range_km === null ? null : Number(row.end_range_km),
      startMileage: row.start_mileage === null ? null : Number(row.start_mileage),
      endMileage: row.end_mileage === null ? null : Number(row.end_mileage),
      avgSpeedKmh: row.avg_speed_kmh === null ? null : Number(row.avg_speed_kmh),
      maxSpeedKmh: row.max_speed_kmh === null ? null : Number(row.max_speed_kmh),
      energyKwh: row.energy_kwh === null ? null : Number(row.energy_kwh),
      outsideTempAvg: row.outside_temp_avg === null ? null : Number(row.outside_temp_avg),
      insideTempAvg: row.inside_temp_avg === null ? null : Number(row.inside_temp_avg),
    }));
  }, [], "list-drives");
}

export function listVehicleStates(profile: string, vehicleId: string, limit = 500): VehicleStateRecord[] {
  return queryAnalyticsDb((db) => {
    const rows = db.prepare(`SELECT * FROM vehicle_states WHERE profile = ? AND vehicle_id = ?
      ORDER BY start_at DESC LIMIT ?`).all(profile, vehicleId, limit);
    return rows.reverse().map((row) => ({
      id: String(row.id), profile: String(row.profile), vehicleId: String(row.vehicle_id),
      state: String(row.state), startAt: Number(row.start_at),
      endAt: row.end_at === null ? null : Number(row.end_at),
    }));
  }, [], "list-states");
}

export function listSoftwareUpdates(profile: string, vehicleId: string, limit = 100): SoftwareUpdateRecord[] {
  return queryAnalyticsDb((db) => {
    const rows = db.prepare(`SELECT * FROM software_updates WHERE profile = ? AND vehicle_id = ?
      ORDER BY start_at DESC LIMIT ?`).all(profile, vehicleId, limit);
    return rows.map((row) => ({
      id: String(row.id), profile: String(row.profile), vehicleId: String(row.vehicle_id),
      version: String(row.version), startAt: Number(row.start_at),
      endAt: row.end_at === null ? null : Number(row.end_at),
    }));
  }, [], "list-updates");
}

function readCarSettingsFromDb(
  db: Parameters<Parameters<typeof withAnalyticsDb>[0]>[0],
  profile: string,
  vehicleId: string,
): CarSettings {
  const row = db.prepare(`SELECT settings, updated_at FROM car_settings WHERE profile = ? AND vehicle_id = ?`)
    .get(profile, vehicleId);
  const fallback: CarSettings = { usableKwh: null, lfpBattery: false, preferredRange: "rated", updatedAt: null };
  if (!row) return fallback;
  try {
    const parsed = JSON.parse(String(row.settings ?? "{}")) as Partial<CarSettings>;
    return {
      usableKwh: typeof parsed.usableKwh === "number" ? parsed.usableKwh : null,
      lfpBattery: Boolean(parsed.lfpBattery),
      preferredRange: parsed.preferredRange === "ideal" ? "ideal" : "rated",
      updatedAt: row.updated_at === null ? null : Number(row.updated_at),
    };
  } catch {
    return fallback;
  }
}

export function readCarSettings(profile: string, vehicleId: string): CarSettings {
  return queryAnalyticsDb((db) => readCarSettingsFromDb(db, profile, vehicleId),
    { usableKwh: null, lfpBattery: false, preferredRange: "rated", updatedAt: null }, "read-car-settings");
}

export function saveCarSettings(
  profile: string,
  vehicleId: string,
  patch: Partial<Pick<CarSettings, "usableKwh" | "lfpBattery" | "preferredRange">>,
): CarSettings {
  const next: CarSettings = { ...readCarSettings(profile, vehicleId), ...patch, updatedAt: Date.now() };
  withAnalyticsDb((db) => {
    db.prepare(`INSERT INTO car_settings (profile, vehicle_id, settings, updated_at)
      VALUES (?, ?, ?, ?)
      ON CONFLICT(profile, vehicle_id) DO UPDATE SET settings=excluded.settings, updated_at=excluded.updated_at`)
      .run(profile, vehicleId, JSON.stringify(next), next.updatedAt);
  }, "save-car-settings");
  return next;
}

const GLOBAL_DEFAULTS: GlobalSettings = {
  unitOfLength: "km",
  unitOfTemperature: "C",
  preferredRange: "rated",
  themeMode: "system",
  language: "zh",
};

export function readGlobalSettings(): GlobalSettings {
  return queryAnalyticsDb((db) => {
    const out = { ...GLOBAL_DEFAULTS };
    const rows = db.prepare(`SELECT key, value FROM global_settings`).all();
    for (const row of rows) {
      const key = String(row.key);
      if (key in out) {
        const value = JSON.parse(String(row.value));
        (out as unknown as Record<string, unknown>)[key] = value;
      }
    }
    return out;
  }, { ...GLOBAL_DEFAULTS }, "read-global-settings");
}

export function saveGlobalSettings(patch: Partial<GlobalSettings>): GlobalSettings {
  const next = { ...readGlobalSettings(), ...patch };
  const now = Date.now();
  withAnalyticsDb((db) => {
    const stmt = db.prepare(`INSERT INTO global_settings (key, value, updated_at)
      VALUES (?, ?, ?) ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at`);
    for (const key of Object.keys(GLOBAL_DEFAULTS)) {
      const value = (next as unknown as Record<string, unknown>)[key];
      if (value !== undefined) stmt.run(key, JSON.stringify(value), now);
    }
  }, "save-global-settings");
  return next;
}
