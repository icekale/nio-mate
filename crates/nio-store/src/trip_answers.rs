//! What NIO answered about each trip, whole and compressed, see ADR 0037. The tables only have what
//! is shown today; whatever a later version shows as well is worked out from here, without asking
//! again. In a database of its own beside the others: it is large, hardly changes once it is
//! filled, and can be read again, so it need not be in every backup.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::Path;

use nio_core::DAY_MS;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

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
    conn: Connection,
}

fn pack(answer: &Value) -> Result<Vec<u8>> {
    let text = serde_json::to_vec(answer).map_err(|err| StoreError::Invalid(err.to_string()))?;
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    gzip.write_all(&text).map_err(StoreError::Io)?;
    gzip.finish().map_err(StoreError::Io)
}

/// `None` when it is damaged; then it is asked for again.
fn unpack(packed: &[u8]) -> Option<Value> {
    let mut text = Vec::new();
    let mut gzip = flate2::read::GzDecoder::new(packed);
    gzip.read_to_end(&mut text).ok()?;
    serde_json::from_slice(&text).ok()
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
