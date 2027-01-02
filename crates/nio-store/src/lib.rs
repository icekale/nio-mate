//! SQLite storage for NIO Mate (schema v1): frozen connection pragmas, idempotent
//! migration, legacy `nio-dash.db` copy and the vehicle-log repository.
//!
//! Mirrors `open()` in `scripts/analytics-store.ts` and the SQLite half of
//! `scripts/vehicle-log.ts` under `docs/contracts/sqlite.md`.

use std::fs;
use std::path::{Path, PathBuf};

use nio_core::scope::canonical_profile;
use nio_core::{
    build_drives, build_software_updates, build_states, is_valid_gps, merge_drives, DriveRecord,
    SoftwareUpdateRecord, VehicleLogPosition, VehicleStateRecord,
};
pub use rusqlite::Connection;
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};
use serde::Serialize;

/// Persisted in `PRAGMA user_version` (frozen schema v1).
pub const SCHEMA_VERSION: i64 = 1;
/// Frozen schema v1 DDL (`docs/contracts/sqlite.ddl.sql`), used verbatim as the single source.
pub const DDL: &str = include_str!("../../../docs/contracts/sqlite.ddl.sql");

#[derive(Debug)]
pub enum StoreError {
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
    Invalid(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Io(err) => write!(f, "io error: {err}"),
            StoreError::Sqlite(err) => write!(f, "sqlite error: {err}"),
            StoreError::Invalid(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            StoreError::Io(err) => Some(err),
            StoreError::Sqlite(err) => Some(err),
            StoreError::Invalid(_) => None,
        }
    }
}

impl From<std::io::Error> for StoreError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Sqlite(err)
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;

mod activity;
pub mod assisted_driving;
mod backup;
mod battery;
pub mod battery_rent;
pub mod camping;
mod charge_orders;
pub mod companions;
pub mod dispatch;
pub mod documents;
mod drive_joins;
pub mod drive_labels;
pub mod earlier_accounts;
mod earlier_charges;
mod energy;
pub mod export;
pub mod fixed_costs;
pub mod fuel_prices;
pub mod joined_trips;
mod keepers;
pub mod maintenance;
pub mod monthly_report;
pub mod nop_energy;
mod orders;
pub mod parking;
pub mod place_names;
mod places;
pub mod reconcile;
pub mod releases;
mod retention;
pub mod scope_migration;
mod settings;
pub mod snapshot;
mod states;
pub mod statistics;
pub mod swap_archive;
pub mod swap_payments;
pub mod swap_perk;
pub mod swap_readings;
pub mod temperature;
mod tracks;
pub mod trip_answers;
pub mod trip_energy;
pub mod trip_routes;
pub mod tyre;
pub use activity::{AnalyticsSummary, CheckinHistoryRecord};
pub use energy::{
    BackfillState, EnergyListQuery, EnergyMonthlyBucket, EnergySessionDetail, EnergySessionList,
    EnergySummary, EnergySummaryBucket, EnergySummaryQuery, EnergySyncResult, GeofenceInput,
    SwapSyncResult,
};
pub use nio_core::EnergyKind;
pub use retention::{PruneSnapshotsResult, RawSnapshot};
pub use settings::{
    CapacityChange, CarSettings, CarSettingsPatch, GlobalSettings, GlobalSettingsPatch,
};
pub use states::StateDetail;

/// One GPS-valid position inside a drive window (`getDriveDetail().positions`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DrivePositionSample {
    pub sampled_at: i64,
    pub lat: f64,
    pub lng: f64,
    pub soc: Option<f64>,
    pub range_km: Option<f64>,
    pub mileage: Option<f64>,
    pub vehicle_state: Option<f64>,
    pub charge_state: Option<f64>,
    /// These three only on the way as NIO has it: km/h, kW (below 0 while energy comes back) and
    /// metres above the sea.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// NIO's `np_status`, see `trip_routes::Pace`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assist: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveDetail {
    pub drive: DriveRecord,
    pub positions: Vec<DrivePositionSample>,
}

const DRIVE_COLUMNS: &str = "id, profile, vehicle_id, start_at, end_at, start_lat, start_lng, \
     end_lat, end_lng, distance_km, duration_min, start_soc, end_soc, start_range_km, \
     end_range_km, start_mileage, end_mileage, avg_speed_kmh, max_speed_kmh, \
     energy_kwh, outside_temp_avg, inside_temp_avg";

fn row_to_drive(row: &rusqlite::Row<'_>) -> rusqlite::Result<DriveRecord> {
    Ok(DriveRecord {
        id: row.get(0)?,
        profile: row.get(1)?,
        vehicle_id: row.get(2)?,
        start_at: row.get(3)?,
        end_at: row.get(4)?,
        start_lat: row.get(5)?,
        start_lng: row.get(6)?,
        end_lat: row.get(7)?,
        end_lng: row.get(8)?,
        distance_km: row.get(9)?,
        duration_min: row.get(10)?,
        start_soc: row.get(11)?,
        end_soc: row.get(12)?,
        start_range_km: row.get(13)?,
        end_range_km: row.get(14)?,
        start_mileage: row.get(15)?,
        end_mileage: row.get(16)?,
        avg_speed_kmh: row.get(17)?,
        max_speed_kmh: row.get(18)?,
        energy_kwh: row.get(19)?,
        outside_temp_avg: row.get(20)?,
        inside_temp_avg: row.get(21)?,
    })
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// Copy `nio-dash.db` (plus `-wal` / `-shm`) to `nio-mate.db` when the target is missing.
/// Copy errors are ignored, matching `dbPath()` in `scripts/analytics-store.ts`.
fn copy_legacy_if_needed(target: &Path) {
    let legacy = target.with_file_name("nio-dash.db");
    if target.exists() || !legacy.exists() {
        return;
    }
    if fs::copy(&legacy, target).is_err() {
        return;
    }
    for suffix in ["-wal", "-shm"] {
        let source = sidecar(&legacy, suffix);
        if source.exists() {
            let _ = fs::copy(source, sidecar(target, suffix));
        }
    }
}

fn configure(conn: &Connection) -> Result<()> {
    // `PRAGMA journal_mode` returns a row, so it cannot go through execute_batch blindly.
    conn.query_row("PRAGMA journal_mode = WAL", [], |row| {
        row.get::<_, String>(0)
    })?;
    conn.execute_batch(
        "PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;",
    )?;
    Ok(())
}

/// A transaction that writes. It waits for its turn right away: one that reads first cannot wait
/// later, SQLite refuses its first write at once when somebody else wrote meanwhile.
fn write_tx(conn: &Connection) -> Result<Transaction<'_>> {
    Ok(Transaction::new_unchecked(
        conn,
        TransactionBehavior::Immediate,
    )?)
}

fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(DDL)?;
    // Added after the tables were first released.
    for (table, column, kind) in [
        ("geofence_rules", "notify", "INTEGER NOT NULL DEFAULT 0"),
        ("geofence_rules", "free", "INTEGER NOT NULL DEFAULT 0"),
        ("positions", "details", "TEXT"),
        ("trip_energy", "route", "TEXT"),
        ("trip_energy", "outside_temp", "REAL"),
    ] {
        let known = "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = ?2";
        let missing =
            || conn.query_row(known, [table, column], |row| Ok(row.get::<_, i64>(0)? == 0));
        if missing()? {
            let tx = write_tx(conn)?;
            // Another process may have been faster.
            if missing()? {
                tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))?;
                if column == "free" {
                    energy::forget_unpriced_costs(&tx)?;
                }
            }
            tx.commit()?;
        }
    }
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version == 0 {
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    } else if version > SCHEMA_VERSION {
        eprintln!(
            "[nio-store] schema-version: 数据库 schema 版本 {version} 高于当前支持的 {SCHEMA_VERSION}，保留新版本且不降级"
        );
    }
    Ok(())
}

fn is_locked(err: &StoreError) -> bool {
    matches!(
        err,
        StoreError::Sqlite(sqlite) if matches!(
            sqlite.sqlite_error_code(),
            Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
        )
    )
}

/// The database holds every place the car has been, so other users of the machine must not read
/// it. SQLite gives its `-wal` and `-shm` files the same mode as the database.
#[cfg(unix)]
fn keep_private(file: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut options = fs::OpenOptions::new();
    options.append(true).create(true).mode(0o600);
    options.open(file)?;
    for path in [
        file.to_path_buf(),
        sidecar(file, "-wal"),
        sidecar(file, "-shm"),
    ] {
        if let Ok(meta) = fs::metadata(&path) {
            if meta.permissions().mode() & 0o077 != 0 {
                // Fails on a share without Unix modes, which is no reason to stop.
                let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
            }
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn keep_private(_file: &Path) -> std::io::Result<()> {
    Ok(())
}

pub struct Store {
    conn: Connection,
}

impl Store {
    /// Open `<base_dir>/nio-mate.db`, creating the directory and copying a legacy
    /// `nio-dash.db` first when needed (the `$NIO_DATA_DIR/nio-mate.db` layout).
    pub fn open_data_dir(base_dir: &Path) -> Result<Self> {
        fs::create_dir_all(base_dir)?;
        let file = base_dir.join("nio-mate.db");
        copy_legacy_if_needed(&file);
        Self::open_file(&file)
    }

    pub fn open_file(file: &Path) -> Result<Self> {
        if let Some(parent) = file.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        keep_private(file)?;
        // Concurrent first opens race on the WAL switch, where SQLite reports BUSY without
        // consulting the busy handler. Retry briefly; a genuinely held lock still fails.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            let conn = Connection::open(file)?;
            match configure(&conn).and_then(|()| migrate(&conn)) {
                Ok(()) => return Ok(Self { conn }),
                Err(err) if is_locked(&err) && std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(err) => return Err(err),
            }
        }
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    /// `recordVehicleLog`: upsert one position and rebuild its (profile, vehicle) derived rows.
    pub fn record_vehicle_log(&self, pos: &VehicleLogPosition) -> Result<()> {
        let profile = canonical_profile(pos.profile.as_deref()).to_string();
        self.conn.execute(
            "INSERT OR REPLACE INTO positions
             (profile, vehicle_id, sampled_at, lat, lng, soc, range_km, actual_range_km, mileage,
              vehicle_state, charge_state, charging_power_w, inside_temp, outside_temp, software_version)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                profile,
                pos.vehicle_id,
                pos.ts,
                pos.lat,
                pos.lng,
                pos.soc,
                pos.range_km,
                pos.actual_range_km,
                pos.mileage,
                pos.vehicle_state,
                pos.charge_state,
                pos.charging_power_w,
                pos.inside_temp,
                pos.outside_temp,
                pos.software_version,
            ],
        )?;
        let since = self.last_rest_before(&profile, &pos.vehicle_id, pos.ts)?;
        self.rebuild_derived_since(&profile, &pos.vehicle_id, since)
    }

    /// Start of the last state before `ts` in which the car was not driving. No trip reaches
    /// across it, so a sample at `ts` changes nothing before it.
    fn last_rest_before(&self, profile: &str, vehicle_id: &str, ts: i64) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT s.start_at FROM vehicle_states s JOIN positions p
                    ON p.profile = s.profile AND p.vehicle_id = s.vehicle_id
                       AND p.sampled_at = s.start_at
                 WHERE s.profile = ?1 AND s.vehicle_id = ?2 AND s.start_at < ?3
                       AND p.vehicle_state IS NOT 1
                 ORDER BY s.start_at DESC LIMIT 1",
                params![profile, vehicle_id, ts],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Trips, states and software versions of every car, as this version of the app derives them.
    pub fn rebuild_all_derived(&self) -> Result<()> {
        let vehicles = {
            let mut stmt = self
                .conn
                .prepare("SELECT DISTINCT profile, vehicle_id FROM positions")?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<rusqlite::Result<Vec<(String, String)>>>()?
        };
        for (profile, vehicle_id) in vehicles {
            self.rebuild_derived(&profile, &vehicle_id)?;
        }
        Ok(())
    }

    /// Sample times per `(profile, vehicle_id)`, from `since` on.
    pub fn sample_times_by_vehicle(
        &self,
        since: i64,
    ) -> Result<std::collections::BTreeMap<(String, String), std::collections::HashSet<i64>>> {
        let mut stmt = self.conn.prepare(
            "SELECT profile, vehicle_id, sampled_at FROM positions WHERE sampled_at >= ?1",
        )?;
        let mut rows = stmt.query(params![since])?;
        let mut out = std::collections::BTreeMap::<_, std::collections::HashSet<i64>>::new();
        while let Some(row) = rows.next()? {
            out.entry((row.get(0)?, row.get(1)?))
                .or_default()
                .insert(row.get(2)?);
        }
        Ok(out)
    }

    fn rebuild_derived(&self, profile: &str, vehicle_id: &str) -> Result<()> {
        self.rebuild_derived_since(profile, vehicle_id, None)
    }

    fn rebuild_derived_since(
        &self,
        profile: &str,
        vehicle_id: &str,
        since: Option<i64>,
    ) -> Result<()> {
        let joins = self.drive_joins(profile, vehicle_id)?;
        // A drive joined to an earlier one cannot be derived without that one.
        let since = since.filter(|since| joins.iter().all(|join| join < since));
        let since = since.unwrap_or(i64::MIN);
        let positions = self.read_positions_since(profile, vehicle_id, since)?;
        let drives = build_drives(&positions, self.read_capacity(profile, vehicle_id)?);
        let drives = merge_drives(drives, &joins);
        let states = build_states(&positions);
        let mut updates = build_software_updates(&positions);

        let tx = write_tx(&self.conn)?;
        tx.execute(
            "DELETE FROM drives WHERE profile = ?1 AND vehicle_id = ?2 AND start_at >= ?3",
            params![profile, vehicle_id, since],
        )?;
        tx.execute(
            "DELETE FROM vehicle_states WHERE profile = ?1 AND vehicle_id = ?2 AND start_at >= ?3",
            params![profile, vehicle_id, since],
        )?;
        tx.execute(
            "DELETE FROM software_updates WHERE profile = ?1 AND vehicle_id = ?2 AND start_at >= ?3",
            params![profile, vehicle_id, since],
        )?;
        // The version running at `since` was installed earlier: carry its entry on.
        let running: Option<(String, String)> = tx
            .query_row(
                "SELECT id, version FROM software_updates WHERE profile = ?1 AND vehicle_id = ?2
                 ORDER BY start_at DESC LIMIT 1",
                params![profile, vehicle_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((id, version)) = running {
            if updates
                .first()
                .is_some_and(|first| first.version == version)
            {
                updates.remove(0);
            }
            tx.execute(
                "UPDATE software_updates SET end_at = ?2 WHERE id = ?1",
                params![id, updates.first().map(|next| next.start_at)],
            )?;
        }
        {
            let mut insert = tx.prepare(
                "INSERT OR REPLACE INTO drives
                 (id, profile, vehicle_id, start_at, end_at, start_lat, start_lng, end_lat, end_lng,
                  distance_km, duration_min, start_soc, end_soc, start_range_km, end_range_km,
                  start_mileage, end_mileage, avg_speed_kmh, max_speed_kmh, energy_kwh,
                  outside_temp_avg, inside_temp_avg)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                         ?16, ?17, ?18, ?19, ?20, ?21, ?22)",
            )?;
            for d in &drives {
                insert.execute(params![
                    d.id,
                    d.profile,
                    d.vehicle_id,
                    d.start_at,
                    d.end_at,
                    d.start_lat,
                    d.start_lng,
                    d.end_lat,
                    d.end_lng,
                    d.distance_km,
                    d.duration_min,
                    d.start_soc,
                    d.end_soc,
                    d.start_range_km,
                    d.end_range_km,
                    d.start_mileage,
                    d.end_mileage,
                    d.avg_speed_kmh,
                    d.max_speed_kmh,
                    d.energy_kwh,
                    d.outside_temp_avg,
                    d.inside_temp_avg,
                ])?;
            }
        }
        {
            let mut insert = tx.prepare(
                "INSERT OR REPLACE INTO vehicle_states
                 (id, profile, vehicle_id, state, start_at, end_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for s in &states {
                insert.execute(params![
                    s.id,
                    s.profile,
                    s.vehicle_id,
                    s.state,
                    s.start_at,
                    s.end_at
                ])?;
            }
        }
        {
            let mut insert = tx.prepare(
                "INSERT OR REPLACE INTO software_updates
                 (id, profile, vehicle_id, version, start_at, end_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for u in &updates {
                insert.execute(params![
                    u.id,
                    u.profile,
                    u.vehicle_id,
                    u.version,
                    u.start_at,
                    u.end_at
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn read_positions(&self, profile: &str, vehicle_id: &str) -> Result<Vec<VehicleLogPosition>> {
        self.read_positions_since(profile, vehicle_id, i64::MIN)
    }

    fn read_positions_since(
        &self,
        profile: &str,
        vehicle_id: &str,
        since: i64,
    ) -> Result<Vec<VehicleLogPosition>> {
        let mut stmt = self.conn.prepare(
            "SELECT sampled_at, lat, lng, soc, range_km, actual_range_km, mileage,
                    vehicle_state, charge_state, charging_power_w, inside_temp, outside_temp,
                    software_version
             FROM positions WHERE profile = ?1 AND vehicle_id = ?2 AND sampled_at >= ?3
             ORDER BY sampled_at ASC",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id, since], |row| {
            Ok(VehicleLogPosition {
                profile: Some(profile.to_string()),
                vehicle_id: vehicle_id.to_string(),
                ts: row.get(0)?,
                lat: row.get(1)?,
                lng: row.get(2)?,
                soc: row.get(3)?,
                range_km: row.get(4)?,
                actual_range_km: row.get(5)?,
                mileage: row.get(6)?,
                vehicle_state: row.get(7)?,
                charge_state: row.get(8)?,
                charging_power_w: row.get(9)?,
                inside_temp: row.get(10)?,
                outside_temp: row.get(11)?,
                software_version: row.get(12)?,
            })
        })?;
        // A list that grows step by step leaves pieces of every size behind, which adds up to many
        // megabytes after a while.
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM positions
             WHERE profile = ?1 AND vehicle_id = ?2 AND sampled_at >= ?3",
            params![profile, vehicle_id, since],
            |row| row.get(0),
        )?;
        let mut positions = Vec::with_capacity(count as usize);
        for row in rows {
            positions.push(row?);
        }
        Ok(positions)
    }

    /// Mirrors `listDrives(profile, vehicleId, limit = 200)`: `start_at DESC`.
    pub fn list_drives(
        &self,
        profile: &str,
        vehicle_id: &str,
        limit: Option<u32>,
    ) -> Result<Vec<DriveRecord>> {
        let limit = i64::from(limit.unwrap_or(200));
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {DRIVE_COLUMNS} FROM drives WHERE profile = ?1 AND vehicle_id = ?2
             ORDER BY start_at DESC LIMIT ?3"
        ))?;
        let rows = stmt.query_map(params![profile, vehicle_id, limit], row_to_drive)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Mirrors `getDriveDetail(scope, id)` in `scripts/energy-log.ts`: drive row plus
    /// in-window positions that pass the shared GPS validity check, ascending.
    pub fn get_drive_detail(
        &self,
        profile: &str,
        vehicle_id: &str,
        id: &str,
    ) -> Result<Option<DriveDetail>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {DRIVE_COLUMNS} FROM drives WHERE id = ?1 AND profile = ?2 AND vehicle_id = ?3"
        ))?;
        let mut rows = stmt.query(params![id, profile, vehicle_id])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let drive = row_to_drive(row)?;
        drop(rows);
        drop(stmt);

        let mut stmt = self.conn.prepare(
            "SELECT sampled_at, lat, lng, soc, range_km, mileage, vehicle_state, charge_state
             FROM positions WHERE profile = ?1 AND vehicle_id = ?2
               AND sampled_at >= ?3 AND sampled_at <= ?4
             ORDER BY sampled_at ASC",
        )?;
        let rows = stmt.query_map(
            params![profile, vehicle_id, drive.start_at, drive.end_at],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<f64>>(1)?,
                    row.get::<_, Option<f64>>(2)?,
                    row.get::<_, Option<f64>>(3)?,
                    row.get::<_, Option<f64>>(4)?,
                    row.get::<_, Option<f64>>(5)?,
                    row.get::<_, Option<f64>>(6)?,
                    row.get::<_, Option<f64>>(7)?,
                ))
            },
        )?;
        let mut positions = Vec::new();
        for row in rows {
            let (sampled_at, lat, lng, soc, range_km, mileage, vehicle_state, charge_state) = row?;
            if !is_valid_gps(lat, lng) {
                continue;
            }
            positions.push(DrivePositionSample {
                sampled_at,
                lat: lat.unwrap_or_default(),
                lng: lng.unwrap_or_default(),
                soc,
                range_km,
                mileage,
                vehicle_state,
                charge_state,
                ..Default::default()
            });
        }
        Ok(Some(DriveDetail { drive, positions }))
    }

    /// Mirrors `listVehicleStates(profile, vehicleId, limit = 500)`: newest N, returned ascending.
    pub fn list_vehicle_states(
        &self,
        profile: &str,
        vehicle_id: &str,
        limit: Option<u32>,
    ) -> Result<Vec<VehicleStateRecord>> {
        let limit = i64::from(limit.unwrap_or(500));
        let mut stmt = self.conn.prepare(
            "SELECT id, profile, vehicle_id, state, start_at, end_at
             FROM vehicle_states WHERE profile = ?1 AND vehicle_id = ?2
             ORDER BY start_at DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id, limit], |row| {
            Ok(VehicleStateRecord {
                id: row.get(0)?,
                profile: row.get(1)?,
                vehicle_id: row.get(2)?,
                state: row.get(3)?,
                start_at: row.get(4)?,
                end_at: row.get(5)?,
            })
        })?;
        let mut states = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        states.reverse();
        Ok(states)
    }

    /// Mirrors `listSoftwareUpdates(profile, vehicleId, limit = 100)`: `start_at DESC`.
    pub fn list_software_updates(
        &self,
        profile: &str,
        vehicle_id: &str,
        limit: Option<u32>,
    ) -> Result<Vec<SoftwareUpdateRecord>> {
        let limit = i64::from(limit.unwrap_or(100));
        let mut stmt = self.conn.prepare(
            "SELECT id, profile, vehicle_id, version, start_at, end_at
             FROM software_updates WHERE profile = ?1 AND vehicle_id = ?2
             ORDER BY start_at DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id, limit], |row| {
            Ok(SoftwareUpdateRecord {
                id: row.get(0)?,
                profile: row.get(1)?,
                vehicle_id: row.get(2)?,
                version: row.get(3)?,
                start_at: row.get(4)?,
                end_at: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list that had to grow has room left over.
    #[test]
    fn a_long_list_of_readings_asks_for_its_memory_once() {
        let dir = std::env::temp_dir().join(format!("nio-readings-{}", std::process::id()));
        let store = Store::open_data_dir(&dir).unwrap();
        let add = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
                   INSERT INTO positions (profile, vehicle_id, sampled_at, soc)
                   SELECT 'p', 'v', i, 50 FROM n";
        store.conn.execute(add, []).unwrap();
        for (since, count) in [(i64::MIN, 1000), (301, 700)] {
            let readings = store.read_positions_since("p", "v", since).unwrap();
            assert_eq!((readings.len(), readings.capacity()), (count, count));
            assert_eq!(readings[0].ts, since.max(1));
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
