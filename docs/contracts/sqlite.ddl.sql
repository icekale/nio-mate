-- SQLite 契约 DDL — schema version 1
-- 来源：scripts/analytics-store.ts 中 open() 的 CREATE TABLE / CREATE INDEX 模板（列顺序与原 DDL 完全一致）。
-- 契约说明：docs/contracts/sqlite.md
--
-- 版本与迁移契约：
-- - 本 DDL 对应 PRAGMA user_version = 1。open() 先执行以下全部 CREATE TABLE/INDEX IF NOT EXISTS，
--   然后读取 PRAGMA user_version：若为 0 则执行 PRAGMA user_version = 1；若为 1 则保持不动；
--   若大于 1（更新版本的库）则绝不降级，保留新版本并仅告警一次。
-- - 同一套 v0 -> v1 建表/校验 + 版本戳流程适用于三个起点：空库、已存在的 v0 nio-mate.db、
--   以及由旧 nio-dash.db 复制得到的 nio-mate.db 副本（复制时连同 -wal / -shm 侧车文件）。
-- - 流程必须幂等：重复打开安全，不删除、不重写已有行；v0 已有表由 IF NOT EXISTS 保留，
--   缺失的表和索引被补齐。
-- - 连接 pragma 冻结为：journal_mode = WAL、synchronous = NORMAL、foreign_keys = ON、busy_timeout = 5000。
-- - 任何 schema 变更（表、列、索引、约束或存储语义）都必须先有 ADR、递增 user_version、
--   补充迁移步骤，并更新影子测试与 docs/contracts/sqlite.md / sqlite.ddl.sql；
--   禁止直接改写 v1 DDL。
--
-- 注意：以下语句必须与 scripts/analytics-store.ts 中 open() 的 DDL 保持逐行一致
--（scripts/sqlite-contract.test.ts 会校验两者一致）。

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
        inside_temp REAL, outside_temp REAL, software_version TEXT, details TEXT,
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

      CREATE TABLE IF NOT EXISTS geofence_rules (
        geofence_id TEXT PRIMARY KEY,
        profile TEXT NOT NULL,
        vehicle_id TEXT NOT NULL,
        tariffs TEXT NOT NULL DEFAULT '[]',
        parking TEXT,
        updated_at INTEGER NOT NULL,
        notify INTEGER NOT NULL DEFAULT 0,
        free INTEGER NOT NULL DEFAULT 0
      );

      CREATE TABLE IF NOT EXISTS drive_labels (
        drive_id TEXT PRIMARY KEY,
        profile TEXT NOT NULL,
        vehicle_id TEXT NOT NULL,
        category TEXT,
        note TEXT,
        updated_at INTEGER NOT NULL
      );

      CREATE TABLE IF NOT EXISTS trip_energy (
        profile TEXT NOT NULL,
        vehicle_id TEXT NOT NULL,
        trip_id TEXT NOT NULL,
        start_at INTEGER NOT NULL,
        end_at INTEGER NOT NULL,
        distance_km REAL NOT NULL,
        reading TEXT,
        read_at INTEGER,
        route TEXT,
        outside_temp REAL,
        PRIMARY KEY (profile, vehicle_id, trip_id)
      );

      CREATE TABLE IF NOT EXISTS drive_rules (
        profile TEXT NOT NULL,
        vehicle_id TEXT NOT NULL,
        rules TEXT NOT NULL DEFAULT '[]',
        updated_at INTEGER NOT NULL,
        PRIMARY KEY (profile, vehicle_id)
      );

      CREATE TABLE IF NOT EXISTS vehicle_documents (
        profile TEXT NOT NULL,
        vehicle_id TEXT NOT NULL,
        name TEXT NOT NULL,
        json TEXT NOT NULL,
        updated_at INTEGER NOT NULL,
        PRIMARY KEY (profile, vehicle_id, name)
      );

      CREATE TABLE IF NOT EXISTS record_keepers (
        vehicle_id TEXT PRIMARY KEY, profile TEXT NOT NULL, account TEXT NOT NULL,
        updated_at INTEGER NOT NULL
      );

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
