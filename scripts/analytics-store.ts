import fs from "node:fs";
import path from "node:path";
import { localDayKey } from "../src/lib/date-utils.js";

/**
 * 把签到、订单、车辆快照镜像进 SQLite（Node 22+ 内置 node:sqlite，无第三方依赖）。
 * JSON 文件仍是最新快照的读取来源；数据库作为历史与统计存储。
 * 所有写入都吞掉异常，数据库不可用时不影响同步主流程。
 */
function dbPath(): string {
  const base = process.env.NIO_DATA_DIR ?? path.join(process.env.NIO_PROJECT_ROOT ?? process.cwd(), "data");
  const next = path.join(base, "nio-mate.db");
  const legacy = path.join(base, "nio-dash.db");
  try {
    if (!fs.existsSync(next) && fs.existsSync(legacy)) {
      fs.copyFileSync(legacy, next);
      for (const suffix of ["-wal", "-shm"]) {
        if (fs.existsSync(legacy + suffix)) fs.copyFileSync(legacy + suffix, next + suffix);
      }
    }
  } catch {
    /* 迁移失败时继续使用新文件 */
  }
  return next;
}

type Statement = { run: (...params: unknown[]) => unknown; all: (...params: unknown[]) => Record<string, unknown>[]; get: (...params: unknown[]) => Record<string, unknown> | undefined };
type Database = { exec: (sql: string) => void; prepare: (sql: string) => Statement; close: () => void };

let cached: { file: string; db: Database } | null = null;
const warned = new Set<string>();
/** 当前 DDL 对应的 SQLite schema 版本，通过 PRAGMA user_version 持久化 */
const SCHEMA_VERSION = 1;

function builtinSqlite(): { DatabaseSync: new (file: string) => Database } | undefined {
  const proc = process as unknown as { getBuiltinModule?: (id: string) => unknown };
  if (typeof proc.getBuiltinModule !== "function") return undefined;
  return proc.getBuiltinModule("node:sqlite") as { DatabaseSync: new (file: string) => Database } | undefined;
}

function open(): Database | null {
  const file = dbPath();
  if (cached?.file === file) return cached.db;
  cached?.db.close();
  cached = null;
  try {
    const sqlite = builtinSqlite();
    if (!sqlite) return null;
    fs.mkdirSync(path.dirname(file), { recursive: true });
    const db = new sqlite.DatabaseSync(file);
    db.exec("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;");
    db.exec(`
      CREATE TABLE IF NOT EXISTS checkin_records (
        profile TEXT NOT NULL, day TEXT NOT NULL, checked_in INTEGER NOT NULL,
        continuous_days INTEGER, source TEXT, at INTEGER,
        PRIMARY KEY (profile, day)
      );
      CREATE TABLE IF NOT EXISTS orders (
        profile TEXT NOT NULL, order_no TEXT NOT NULL, created_at INTEGER,
        json TEXT NOT NULL, updated_at INTEGER,
        PRIMARY KEY (profile, order_no)
      );
      CREATE TABLE IF NOT EXISTS vehicle_snapshots (
        profile TEXT NOT NULL, vehicle_id TEXT NOT NULL, sampled_at INTEGER NOT NULL,
        soc REAL, range_km REAL, mileage REAL, json TEXT,
        PRIMARY KEY (profile, vehicle_id, sampled_at)
      );
      CREATE TABLE IF NOT EXISTS vehicle_daily (
        profile TEXT NOT NULL, vehicle_id TEXT NOT NULL, day TEXT NOT NULL,
        samples INTEGER NOT NULL,
        soc_min REAL, soc_max REAL, soc_avg REAL,
        range_min REAL, range_max REAL, mileage_max REAL,
        PRIMARY KEY (profile, vehicle_id, day)
      );
      CREATE TABLE IF NOT EXISTS notifications (
        id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER, tag TEXT, title TEXT, body TEXT
      );
      CREATE TABLE IF NOT EXISTS positions (
        profile TEXT NOT NULL, vehicle_id TEXT NOT NULL, sampled_at INTEGER NOT NULL,
        lat REAL, lng REAL, soc REAL, range_km REAL, actual_range_km REAL, mileage REAL,
        vehicle_state INTEGER, charge_state INTEGER, charging_power_w REAL,
        inside_temp REAL, outside_temp REAL, software_version TEXT,
        PRIMARY KEY (profile, vehicle_id, sampled_at)
      );
      CREATE TABLE IF NOT EXISTS drives (
        id TEXT PRIMARY KEY, profile TEXT NOT NULL, vehicle_id TEXT NOT NULL,
        start_at INTEGER NOT NULL, end_at INTEGER NOT NULL,
        start_lat REAL, start_lng REAL, end_lat REAL, end_lng REAL,
        distance_km REAL NOT NULL, duration_min INTEGER NOT NULL,
        start_soc REAL, end_soc REAL, start_range_km REAL, end_range_km REAL,
        start_mileage REAL, end_mileage REAL, avg_speed_kmh REAL, max_speed_kmh REAL,
        energy_kwh REAL, outside_temp_avg REAL, inside_temp_avg REAL,
        UNIQUE (profile, vehicle_id, start_at)
      );
      CREATE INDEX IF NOT EXISTS drives_scope_time ON drives (profile, vehicle_id, start_at);
      CREATE TABLE IF NOT EXISTS vehicle_states (
        id TEXT PRIMARY KEY, profile TEXT NOT NULL, vehicle_id TEXT NOT NULL,
        state TEXT NOT NULL, start_at INTEGER NOT NULL, end_at INTEGER
      );
      CREATE INDEX IF NOT EXISTS vehicle_states_scope_time ON vehicle_states (profile, vehicle_id, start_at);
      CREATE TABLE IF NOT EXISTS software_updates (
        id TEXT PRIMARY KEY, profile TEXT NOT NULL, vehicle_id TEXT NOT NULL,
        version TEXT NOT NULL, start_at INTEGER NOT NULL, end_at INTEGER
      );
      CREATE INDEX IF NOT EXISTS software_updates_scope_time ON software_updates (profile, vehicle_id, start_at);
      CREATE TABLE IF NOT EXISTS car_settings (
        profile TEXT NOT NULL, vehicle_id TEXT NOT NULL, settings TEXT NOT NULL,
        updated_at INTEGER, PRIMARY KEY (profile, vehicle_id)
      );
      CREATE TABLE IF NOT EXISTS global_settings (
        key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER
      );
      CREATE TABLE IF NOT EXISTS energy_sessions (
        id TEXT PRIMARY KEY,
        profile TEXT NOT NULL,
        vehicle_id TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('charge','swap')),
        source TEXT NOT NULL CHECK (source IN ('positions','swap_order','merged')),
        start_at INTEGER NOT NULL,
        end_at INTEGER,
        duration_min INTEGER,
        start_soc REAL,
        end_soc REAL,
        start_range_km REAL,
        end_range_km REAL,
        start_mileage REAL,
        end_mileage REAL,
        energy_kwh REAL,
        energy_source TEXT CHECK (energy_source IN ('soc_delta','power_service','none')),
        max_power_w REAL,
        station_name TEXT,
        address TEXT,
        lat REAL,
        lng REAL,
        geofence_id TEXT,
        geofence_name TEXT,
        order_no TEXT,
        order_cost REAL,
        geofence_cost REAL,
        manual_cost REAL,
        cost REAL,
        cost_source TEXT NOT NULL DEFAULT 'none' CHECK (cost_source IN ('none','order','geofence','manual')),
        currency TEXT NOT NULL DEFAULT 'CNY',
        notes TEXT,
        confidence TEXT NOT NULL DEFAULT 'high' CHECK (confidence IN ('high','medium','low')),
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
      );
      CREATE INDEX IF NOT EXISTS energy_sessions_scope_time
        ON energy_sessions (profile, vehicle_id, start_at);
      CREATE INDEX IF NOT EXISTS energy_sessions_scope_kind_time
        ON energy_sessions (profile, vehicle_id, kind, start_at);
      CREATE UNIQUE INDEX IF NOT EXISTS energy_sessions_order_no
        ON energy_sessions (profile, vehicle_id, order_no) WHERE order_no IS NOT NULL;

      CREATE TABLE IF NOT EXISTS energy_samples (
        session_id TEXT NOT NULL,
        profile TEXT NOT NULL,
        vehicle_id TEXT NOT NULL,
        sampled_at INTEGER NOT NULL,
        charging_power_w REAL,
        soc REAL,
        range_km REAL,
        inside_temp REAL,
        outside_temp REAL,
        PRIMARY KEY (session_id, sampled_at)
      );
      CREATE INDEX IF NOT EXISTS energy_samples_scope_time
        ON energy_samples (profile, vehicle_id, sampled_at);

      CREATE TABLE IF NOT EXISTS geofences (
        id TEXT PRIMARY KEY,
        profile TEXT NOT NULL,
        vehicle_id TEXT NOT NULL,
        name TEXT NOT NULL,
        lat REAL NOT NULL,
        lng REAL NOT NULL,
        radius_m REAL NOT NULL,
        cost_per_kwh REAL NOT NULL DEFAULT 0,
        cost_per_minute REAL NOT NULL DEFAULT 0,
        session_fee REAL NOT NULL DEFAULT 0,
        notes TEXT,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
      );
      CREATE INDEX IF NOT EXISTS geofences_scope_name
        ON geofences (profile, vehicle_id, name);

      CREATE TABLE IF NOT EXISTS energy_backfill_state (
        profile TEXT NOT NULL,
        vehicle_id TEXT NOT NULL,
        positions_count INTEGER NOT NULL DEFAULT 0,
        positions_max_at INTEGER,
        orders_count INTEGER NOT NULL DEFAULT 0,
        orders_max_updated INTEGER,
        checked_at INTEGER NOT NULL,
        PRIMARY KEY (profile, vehicle_id)
      );
    `);
    // 幂等的 schema 版本戳：v0 -> v1 由上面的 CREATE IF NOT EXISTS 完成建表 / 校验，
    // 版本 = 0 时标记为 1；已经是 1 时保持；高于 1（新版本库）时绝不降级。
    const versionRow = db.prepare("PRAGMA user_version").get();
    const version = Number(versionRow?.user_version ?? 0);
    if (version === 0) {
      db.exec(`PRAGMA user_version = ${SCHEMA_VERSION}`);
    } else if (version > SCHEMA_VERSION) {
      warnOnce("schema-version", new Error(
        `数据库 schema 版本 ${version} 高于当前支持的 ${SCHEMA_VERSION}，保留新版本且不降级`,
      ));
    }
    cached = { file, db };
    return db;
  } catch {
    return null;
  }
}

function warnOnce(key: string, err: unknown) {
  if (warned.has(key)) return;
  warned.add(key);
  console.warn(`[analytics-store] ${key}: ${err instanceof Error ? err.message : String(err)}`);
}

function withDb(action: (db: Database) => void, key: string): void {
  try {
    const db = open();
    if (!db) return;
    action(db);
  } catch (err) {
    warnOnce(key, err);
  }
}

export function recordCheckinHistory(record: {
  profile?: string;
  day: string;
  checkedIn: boolean;
  continuousDays: number;
  source: string;
  at: number;
}): void {
  withDb((db) => {
    db.prepare(`INSERT INTO checkin_records (profile, day, checked_in, continuous_days, source, at)
      VALUES (?, ?, ?, ?, ?, ?)
      ON CONFLICT(profile, day) DO UPDATE SET checked_in=excluded.checked_in,
        continuous_days=excluded.continuous_days, source=excluded.source, at=excluded.at`)
      .run(record.profile || "local", record.day, record.checkedIn ? 1 : 0,
        record.continuousDays, record.source, record.at);
  }, "checkin");
}

export function recordOrdersToDb(orders: Array<{ orderNo?: string; createTime?: number }>, profileName?: string): void {
  withDb((db) => {
    const stmt = db.prepare(`INSERT INTO orders (profile, order_no, created_at, json, updated_at)
      VALUES (?, ?, ?, ?, ?)
      ON CONFLICT(profile, order_no) DO UPDATE SET created_at=excluded.created_at,
        json=excluded.json, updated_at=excluded.updated_at`);
    const who = profileName || "local";
    const now = Date.now();
    for (const order of orders) {
      if (!order.orderNo) continue;
      stmt.run(who, order.orderNo, order.createTime ?? null, JSON.stringify(order), now);
    }
  }, "orders");
}

export function recordVehicleSnapshot(snapshot: {
  profile?: string;
  vehicleId: string;
  ts: number;
  soc: number;
  range: number;
  mileage: number;
  raw?: unknown;
}): void {
  withDb((db) => {
    db.prepare(`INSERT OR REPLACE INTO vehicle_snapshots
      (profile, vehicle_id, sampled_at, soc, range_km, mileage, json)
      VALUES (?, ?, ?, ?, ?, ?, ?)`)
      .run(snapshot.profile || "local", snapshot.vehicleId || "default", snapshot.ts, snapshot.soc ?? null,
        snapshot.range ?? null, snapshot.mileage ?? null, snapshot.raw ? JSON.stringify(snapshot.raw) : null);
  }, "snapshots");
}

const DAY_MS = 24 * 60 * 60 * 1000;

export interface PruneSnapshotsResult {
  /** 超过 90 天聚合出的自然日数量 */
  aggregatedDays: number;
  /** 7–90 天按自然日去重删除的原始行数 */
  dedupedRows: number;
  /** 超过 90 天聚合后删除的原始行数 */
  removedOldRows: number;
}

/**
 * 车辆快照保留策略：
 * - 最近 7 天保留完整采样
 * - 7–90 天每个自然日只保留最新一条
 * - 超过 90 天先聚合进 vehicle_daily（每日电量/续航/里程），再删除原始行
 */
export function pruneVehicleSnapshots(now = Date.now()): PruneSnapshotsResult {
  const result: PruneSnapshotsResult = { aggregatedDays: 0, dedupedRows: 0, removedOldRows: 0 };
  const oldCutoff = now - 90 * DAY_MS;
  const recentCutoff = now - 7 * DAY_MS;

  withDb((db) => {
    db.exec("BEGIN");
    try {
      const oldRows = db.prepare(`SELECT profile, vehicle_id, sampled_at, soc, range_km, mileage
        FROM vehicle_snapshots WHERE sampled_at < ? ORDER BY sampled_at ASC`).all(oldCutoff);

      interface DailyAgg {
        profile: string;
        vehicleId: string;
        day: string;
        samples: number;
        socMin: number | null;
        socMax: number | null;
        socSum: number;
        socCount: number;
        rangeMin: number | null;
        rangeMax: number | null;
        mileageMax: number | null;
      }
      const groups = new Map<string, DailyAgg>();
      for (const row of oldRows) {
        const profile = String(row.profile);
        const vehicleId = String(row.vehicle_id);
        const day = localDayKey(Number(row.sampled_at));
        const key = `${profile}\u0000${vehicleId}\u0000${day}`;
        let agg = groups.get(key);
        if (!agg) {
          agg = {
            profile, vehicleId, day, samples: 0,
            socMin: null, socMax: null, socSum: 0, socCount: 0,
            rangeMin: null, rangeMax: null, mileageMax: null,
          };
          groups.set(key, agg);
        }
        agg.samples += 1;
        if (typeof row.soc === "number" && Number.isFinite(row.soc)) {
          agg.socMin = agg.socMin === null ? row.soc : Math.min(agg.socMin, row.soc);
          agg.socMax = agg.socMax === null ? row.soc : Math.max(agg.socMax, row.soc);
          agg.socSum += row.soc;
          agg.socCount += 1;
        }
        if (typeof row.range_km === "number" && Number.isFinite(row.range_km)) {
          agg.rangeMin = agg.rangeMin === null ? row.range_km : Math.min(agg.rangeMin, row.range_km);
          agg.rangeMax = agg.rangeMax === null ? row.range_km : Math.max(agg.rangeMax, row.range_km);
        }
        if (typeof row.mileage === "number" && Number.isFinite(row.mileage)) {
          agg.mileageMax = agg.mileageMax === null ? row.mileage : Math.max(agg.mileageMax, row.mileage);
        }
      }

      const upsertDaily = db.prepare(`INSERT OR REPLACE INTO vehicle_daily
        (profile, vehicle_id, day, samples, soc_min, soc_max, soc_avg, range_min, range_max, mileage_max)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`);
      for (const agg of groups.values()) {
        upsertDaily.run(
          agg.profile, agg.vehicleId, agg.day, agg.samples,
          agg.socMin, agg.socMax, agg.socCount > 0 ? agg.socSum / agg.socCount : null,
          agg.rangeMin, agg.rangeMax, agg.mileageMax,
        );
      }
      result.aggregatedDays = groups.size;

      if (oldRows.length > 0) {
        db.prepare(`DELETE FROM vehicle_snapshots WHERE sampled_at < ?`).run(oldCutoff);
        result.removedOldRows = oldRows.length;
      }

      // 7–90 天：每个 (profile, vehicle_id, 自然日) 只保留最新一条
      const midRows = db.prepare(`SELECT profile, vehicle_id, sampled_at FROM vehicle_snapshots
        WHERE sampled_at >= ? AND sampled_at < ? ORDER BY sampled_at ASC`).all(oldCutoff, recentCutoff);
      const latestByDay = new Map<string, number>();
      const toDelete: Array<[string, string, number]> = [];
      for (const row of midRows) {
        const profile = String(row.profile);
        const vehicleId = String(row.vehicle_id);
        const ts = Number(row.sampled_at);
        const key = `${profile}\u0000${vehicleId}\u0000${localDayKey(ts)}`;
        const previous = latestByDay.get(key);
        if (previous !== undefined) toDelete.push([profile, vehicleId, previous]);
        latestByDay.set(key, ts);
      }
      const deleteRow = db.prepare(`DELETE FROM vehicle_snapshots WHERE profile = ? AND vehicle_id = ? AND sampled_at = ?`);
      for (const [profile, vehicleId, ts] of toDelete) deleteRow.run(profile, vehicleId, ts);
      result.dedupedRows = toDelete.length;

      db.exec("COMMIT");
    } catch (err) {
      try { db.exec("ROLLBACK"); } catch { /* ignore */ }
      throw err;
    }
  }, "prune-snapshots");

  return result;
}

export function recordNotificationToDb(tag: string, title: string, body: string): void {
  withDb((db) => {
    db.prepare(`INSERT INTO notifications (at, tag, title, body) VALUES (?, ?, ?, ?)`)
      .run(Date.now(), tag, title, body);
  }, "notifications");
}

export interface CheckinHistoryRecord {
  day: string;
  checkedIn: boolean;
  continuousDays: number;
  source: string;
  at: number;
}

function query<T>(action: (db: Database) => T, fallback: T, key: string): T {
  try {
    const db = open();
    return db ? action(db) : fallback;
  } catch (err) {
    warnOnce(key, err);
    return fallback;
  }
}

export function readCheckinHistory(profileName = "local", limit = 400): CheckinHistoryRecord[] {
  return query((db) => {
    const rows = db.prepare(`SELECT day, checked_in, continuous_days, source, at
      FROM checkin_records WHERE profile = ? ORDER BY day DESC LIMIT ?`).all(profileName, limit);
    return rows.reverse().map((row) => ({
      day: String(row.day), checkedIn: Number(row.checked_in) === 1,
      continuousDays: Number(row.continuous_days ?? 0), source: String(row.source ?? ""),
      at: Number(row.at ?? 0),
    }));
  }, [], "read-checkin");
}

export function readRecentOrders(profileName = "local", limit = 500): Array<Record<string, unknown>> {
  return query((db) => {
    const rows = db.prepare(`SELECT json FROM orders WHERE profile = ? ORDER BY created_at DESC LIMIT ?`)
      .all(profileName, limit);
    return rows.flatMap((row) => {
      try { return [JSON.parse(String(row.json)) as Record<string, unknown>]; } catch { return []; }
    });
  }, [], "read-orders");
}

export interface AnalyticsSummary {
  profile: string;
  checkinDays: number;
  checkedInDays: number;
  lastCheckinDay: string | null;
  orders: number;
  snapshots: number;
  notifications: number;
  latestSnapshotAt: number | null;
}

export function analyticsSummary(profileName = "local"): AnalyticsSummary {
  return query((db) => {
    const checkin = db.prepare(`SELECT COUNT(*) AS total,
        SUM(CASE WHEN checked_in = 1 THEN 1 ELSE 0 END) AS done,
        MAX(day) AS last_day FROM checkin_records WHERE profile = ?`).get(profileName);
    const count = (table: string) => Number(db.prepare(`SELECT COUNT(*) AS n FROM ${table} WHERE profile = ?`)
      .get(profileName)?.n ?? 0);
    const latest = db.prepare(`SELECT MAX(sampled_at) AS at FROM vehicle_snapshots WHERE profile = ?`)
      .get(profileName);
    const notifications = Number(db.prepare(`SELECT COUNT(*) AS n FROM notifications`).get()?.n ?? 0);
    return {
      profile: profileName,
      checkinDays: Number(checkin?.total ?? 0),
      checkedInDays: Number(checkin?.done ?? 0),
      lastCheckinDay: checkin?.last_day ? String(checkin.last_day) : null,
      orders: count("orders"),
      snapshots: count("vehicle_snapshots"),
      notifications,
      latestSnapshotAt: latest?.at ? Number(latest.at) : null,
    };
  }, {
    profile: profileName, checkinDays: 0, checkedInDays: 0, lastCheckinDay: null,
    orders: 0, snapshots: 0, notifications: 0, latestSnapshotAt: null,
  }, "summary");
}

export type { Database };

/** 供领域日志模块复用同一个连接与表初始化 */
export function withAnalyticsDb(action: (db: Database) => void, key: string): void {
  withDb(action, key);
}

/** 供领域日志模块执行只读查询；失败时返回兜底值 */
export function queryAnalyticsDb<T>(action: (db: Database) => T, fallback: T, key: string): T {
  return query(action, fallback, key);
}
