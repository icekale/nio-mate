//! What NIO answered about each trip, whole and compressed, see ADR 0037. The tables only have what
//! is shown today; whatever a later version shows as well is worked out from here, without asking
//! again. In a database of its own beside the others: it is large and hardly changes once it is
//! filled. The backup of a car has it, because NIO shows nothing about a car that was sold.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::Path;

use base64::{engine::general_purpose::STANDARD, Engine};
use nio_core::DAY_MS;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::trip_energy::WantedTrip;
use crate::{Result, Store, StoreError};

pub const FILE: &str = "trip-answers.db";
/// NIO leaves out the track now and then. It is asked this often, a day apart.
const MAX_TRIES: i64 = 3;

const DDL: &str = "CREATE TABLE IF NOT EXISTS answers (
    profile TEXT NOT NULL,
    vehicle_id TEXT NOT NULL,
    trip_id TEXT NOT NULL,
    end_at INTEGER NOT NULL,
    read_at INTEGER NOT NULL,
    tries INTEGER NOT NULL,
    version INTEGER NOT NULL,
    track INTEGER NOT NULL,
    answer BLOB,
    PRIMARY KEY (profile, vehicle_id, trip_id)
)";

/// All about an answer but the answer itself.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Kept {
    /// When the trip ended, as far as was known then.
    end_at: i64,
    read_at: i64,
    /// How often in a row there was no track.
    tries: i64,
    /// Of the program that took from it what is in the tables.
    version: i64,
    track: bool,
    /// NIO had the trip.
    any: bool,
}

impl Kept {
    fn may_ask(&self, now: i64) -> bool {
        self.tries == 0 || (self.tries < MAX_TRIES && now - self.read_at >= DAY_MS)
    }
}

/// The trips of a car that still need something.
#[derive(Debug, Default)]
pub struct WantedTrips {
    /// Something is missing on the pages.
    pub now: Vec<WantedTrip>,
    /// Shown already, but the answer is not kept or lacks the track. The oldest first: NIO forgets
    /// those first.
    pub later: Vec<WantedTrip>,
}

pub struct TripAnswers {
    pub(crate) conn: Connection,
}

/// Of a row in a backup; the answer is compressed and in Base64.
const COLUMNS: [&str; 7] = [
    "trip_id", "end_at", "read_at", "tries", "version", "track", "answer",
];

fn pack(answer: &Value) -> Result<Vec<u8>> {
    let text = serde_json::to_vec(answer).map_err(|err| StoreError::Invalid(err.to_string()))?;
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    gzip.write_all(&text).map_err(StoreError::Io)?;
    gzip.finish().map_err(StoreError::Io)
}

/// `None` when it is damaged; then it is asked for again.
fn unpack<T: serde::de::DeserializeOwned>(packed: &[u8]) -> Option<T> {
    let mut text = Vec::new();
    let mut gzip = flate2::read::GzDecoder::new(packed);
    gzip.read_to_end(&mut text).ok()?;
    serde_json::from_slice(&text).ok()
}

/// NIO writes seconds in some places and milliseconds in others.
pub fn time_ms(value: &Value) -> Option<i64> {
    let at = value.as_i64()?;
    Some(if at < 100_000_000_000 { at * 1000 } else { at })
}

/// From the province down to the building or shop next to it, as the other addresses are written.
pub fn address_of(location: &Value) -> Option<String> {
    let text = |field: &str| location[field].as_str().map_or("", str::trim);
    let mut address = String::new();
    // Shanghai is both a province and a city.
    for part in ["province", "city", "district"].map(text) {
        if !address.ends_with(part) {
            address.push_str(part);
        }
    }
    let spot = ["poi", "address", "road_name"].map(text);
    address.push_str(spot.into_iter().find(|name| !name.is_empty()).unwrap_or(""));
    (!address.is_empty()).then_some(address)
}

/// The trips a joined one was made of, without the long track of the whole.
#[derive(Default, Deserialize)]
struct Joined {
    atom_trips: Option<Vec<Value>>,
}

impl TripAnswers {
    pub fn beside(store: &Store) -> Result<Self> {
        let database = Path::new(store.conn.path().unwrap_or_default());
        let file = database.with_file_name(FILE);
        crate::keep_private(&file)?;
        let conn = Connection::open(&file)?;
        crate::configure(&conn)?;
        conn.execute_batch(DDL)?;
        Ok(Self { conn })
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// `None` when nothing is kept here; that does not begin to keep anything.
    pub(crate) fn if_any(store: &Store) -> Result<Option<Self>> {
        let database = Path::new(store.conn.path().unwrap_or_default());
        let any = database.with_file_name(FILE).exists();
        any.then(|| Self::beside(store)).transpose()
    }

    /// The `atom_trips` of a trip, as NIO wrote them. None when it was not joined or is not kept.
    pub(crate) fn originals(
        &self,
        profile: &str,
        vehicle_id: &str,
        trip_id: &str,
    ) -> Result<Vec<Value>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT answer FROM answers WHERE profile = ?1 AND vehicle_id = ?2 AND trip_id = ?3",
        )?;
        let packed: Option<Option<Vec<u8>>> = stmt
            .query_row(params![profile, vehicle_id, trip_id], |row| row.get(0))
            .optional()?;
        let joined: Option<Joined> = packed.flatten().and_then(|packed| unpack(&packed));
        Ok(joined
            .and_then(|joined| joined.atom_trips)
            .unwrap_or_default())
    }

    /// Everything about one car for its backup, `None` when nothing is kept here.
    pub(crate) fn export(store: &Store, profile: &str, vehicle_id: &str) -> Result<Option<Value>> {
        let Some(kept) = Self::if_any(store)? else {
            return Ok(None);
        };
        let mut stmt = kept.conn.prepare(&format!(
            "SELECT {} FROM answers WHERE profile = ?1 AND vehicle_id = ?2",
            COLUMNS.join(", ")
        ))?;
        let rows = stmt.query_map(params![profile, vehicle_id], |row| {
            let number = |index| row.get::<_, i64>(index);
            let answer: Option<Vec<u8>> = row.get(6)?;
            Ok(json!([
                row.get::<_, String>(0)?,
                number(1)?,
                number(2)?,
                number(3)?,
                number(4)?,
                number(5)?,
                answer.map(|packed| STANDARD.encode(packed)),
            ]))
        })?;
        let rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((!rows.is_empty()).then(|| json!({"columns": COLUMNS, "rows": rows})))
    }

    /// Adds what a backup has. Of two answers about a trip the one with the track stays, then the
    /// one read last. `None` when the backup is damaged.
    pub(crate) fn import(
        &self,
        profile: &str,
        vehicle_id: &str,
        saved: &Value,
    ) -> Result<Option<()>> {
        if saved["columns"] != json!(COLUMNS) {
            return Ok(None);
        }
        // What the pages show comes from the backup now, so it may lack what a later version of the
        // program had taken from the answer that stays.
        let mut older = self.conn.prepare(
            "UPDATE answers SET version = MIN(version, ?4)
             WHERE profile = ?1 AND vehicle_id = ?2 AND trip_id = ?3",
        )?;
        let mut insert = self.conn.prepare(
            "INSERT INTO answers VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT DO UPDATE SET end_at = ?4, read_at = ?5, tries = ?6, version = ?7,
               track = ?8, answer = ?9
             WHERE (?8, ?5) > (answers.track, answers.read_at)",
        )?;
        for row in saved["rows"].as_array().into_iter().flatten() {
            let numbers: Option<Vec<i64>> = (1..6).map(|index| row[index].as_i64()).collect();
            let packed = match &row[6] {
                Value::Null => Some(None),
                Value::String(text) => STANDARD.decode(text).ok().map(Some),
                _ => None,
            };
            let (Some(trip), Some(numbers), Some(packed)) = (row[0].as_str(), numbers, packed)
            else {
                return Ok(None);
            };
            let [end_at, read_at, tries, version, track] = numbers[..] else {
                return Ok(None);
            };
            older.execute(params![profile, vehicle_id, trip, version])?;
            insert.execute(params![
                profile, vehicle_id, trip, end_at, read_at, tries, version, track, packed
            ])?;
        }
        Ok(Some(()))
    }

    fn kept(&self, profile: &str, vehicle_id: &str) -> Result<HashMap<String, Kept>> {
        let mut stmt = self.conn.prepare(
            "SELECT trip_id, end_at, read_at, tries, version, track, answer IS NOT NULL FROM answers
             WHERE profile = ?1 AND vehicle_id = ?2",
        )?;
        let rows = stmt.query_map(params![profile, vehicle_id], |row| {
            let kept = Kept {
                end_at: row.get(1)?,
                read_at: row.get(2)?,
                tries: row.get(3)?,
                version: row.get(4)?,
                track: row.get(5)?,
                any: row.get(6)?,
            };
            Ok((row.get(0)?, kept))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// `version` is that of the running program: what an older one read is gone through again.
    pub fn wanted(
        &self,
        store: &Store,
        profile: &str,
        vehicle_id: &str,
        version: i64,
        now: i64,
    ) -> Result<WantedTrips> {
        let kept = self.kept(profile, vehicle_id)?;
        let mut wanted = WantedTrips {
            now: store.unread_trips(profile, vehicle_id, now)?,
            later: Vec::new(),
        };
        let known: HashSet<String> = wanted.now.iter().map(|trip| trip.id.clone()).collect();
        for (trip, end_at) in store.opened_trips(profile, vehicle_id)? {
            if known.contains(&trip.id) {
                continue;
            }
            match kept.get(&trip.id) {
                None => wanted.later.push(trip),
                // Came without a track, or was not opened.
                Some(kept) if !kept.track && kept.may_ask(now) => wanted.later.push(trip),
                // Went on after it was read.
                Some(kept) if kept.track && kept.end_at != end_at && kept.may_ask(now) => {
                    wanted.now.push(trip)
                }
                Some(kept) if kept.any && kept.version < version => wanted.now.push(trip),
                Some(_) => {}
            }
        }
        Ok(wanted)
    }

    /// The answer about a trip that ended at `end_at`, unless NIO is to be asked for a better one.
    pub fn answer(
        &self,
        profile: &str,
        vehicle_id: &str,
        trip_id: &str,
        end_at: i64,
        now: i64,
    ) -> Result<Option<Value>> {
        let packed: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT answer FROM answers
                 WHERE profile = ?1 AND vehicle_id = ?2 AND trip_id = ?3
                   AND ((track AND end_at = ?4) OR (tries > 0 AND (tries >= ?5 OR read_at > ?6)))",
                params![
                    profile,
                    vehicle_id,
                    trip_id,
                    end_at,
                    MAX_TRIES,
                    now - DAY_MS
                ],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        Ok(packed.and_then(|packed| unpack(&packed)))
    }

    /// `answer` is `None` when NIO has no such trip any more. One with a track is not replaced by
    /// one without.
    #[allow(clippy::too_many_arguments)]
    pub fn save(
        &self,
        profile: &str,
        vehicle_id: &str,
        trip_id: &str,
        end_at: i64,
        answer: Option<&Value>,
        track: bool,
        version: i64,
        now: i64,
    ) -> Result<()> {
        let packed = answer.map(pack).transpose()?;
        self.conn.execute(
            "INSERT INTO answers VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT DO UPDATE SET read_at = ?5, version = ?7,
               tries = CASE WHEN ?8 OR ?9 IS NULL THEN ?6 ELSE tries + 1 END,
               end_at = CASE WHEN track AND NOT ?8 THEN end_at ELSE ?4 END,
               answer = CASE WHEN track AND NOT ?8 THEN answer ELSE ?9 END,
               track = track OR ?8",
            params![
                profile,
                vehicle_id,
                trip_id,
                end_at,
                now,
                match (&packed, track) {
                    (None, _) => MAX_TRIES,
                    (_, true) => 0,
                    _ => 1,
                },
                version,
                track,
                packed,
            ],
        )?;
        Ok(())
    }

    /// What was kept has been gone through by this version of the program.
    pub fn save_version(
        &self,
        profile: &str,
        vehicle_id: &str,
        trip_id: &str,
        version: i64,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE answers SET version = ?4
             WHERE profile = ?1 AND vehicle_id = ?2 AND trip_id = ?3",
            params![profile, vehicle_id, trip_id, version],
        )?;
        Ok(())
    }

    /// NIO did not open the trip, for whatever reason.
    pub fn save_refused(
        &self,
        profile: &str,
        vehicle_id: &str,
        trip_id: &str,
        now: i64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO answers VALUES (?1, ?2, ?3, 0, ?4, 1, 0, 0, NULL)
             ON CONFLICT DO UPDATE SET read_at = ?4, tries = tries + 1",
            params![profile, vehicle_id, trip_id, now],
        )?;
        Ok(())
    }
}
