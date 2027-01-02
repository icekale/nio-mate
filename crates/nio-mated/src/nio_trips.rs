//! Reads the trips NIO recorded. Each has the energy left at its start and end, so the trips before
//! and after a swap show both batteries; the speed and power along the way show what speed costs,
//! and the land under it how much the trip climbed.
//! The addresses are those of the trip pages in NIO's app, read with the login. Where the car went is
//! kept in the database, like the positions this app records itself, and is sent nowhere.

use nio_auth::{SavedLogin, SessionMachine};
use nio_core::{local_day_key, DAY_MS, SHANGHAI_OFFSET_MS};
use nio_fetch::{SessionClient, Transport};
use nio_store::swap_readings::{swap_arrival_offset, Charge, DayUse, MonthCounts, SwapReading};
pub(crate) use nio_store::trip_answers::time_ms;
use nio_store::trip_answers::{address_of, TripAnswers, WantedTrips};
use nio_store::trip_energy::{Assisted, Climb, ListedTrip, SpeedUse, TripReading, WantedTrip};
use nio_store::trip_routes::{Pace, TripRoute};
use nio_store::Store;
use serde_json::Value;
use std::collections::{hash_map::Entry, BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use url::Url;

use crate::fetch::NoRenewer;
use crate::terrain::Terrain;

const BASE_URL: &str = "https://gateway-front-external.nio.com/moat/1100461/api/1/vehicle/";
/// ONVO's own trip page: the gateway proxies this prefix to `icar.onvo.cn` and signs it itself.
const ONVO_BASE_URL: &str =
    "https://gateway-front-external.nio.com/onvo/moat/2000563/api/1/vehicle/";
/// The same for Firefly (offline package 18890), passed on to `icar.firefly.com.cn`.
const FIREFLY_BASE_URL: &str = "https://gateway-front-external.nio.com/moat/2001390/api/1/vehicle/";
const USER_AGENT: &str = "NIO-Mate (+https://github.com/icekale/nio-mate)";
const JSON: &str = "application/json";
const FORM: &str = "application/x-www-form-urlencoded";
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 300 });
/// After NIO turned a question down, which can mean that they came too fast.
const SLOW_PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 1000 });
/// So many questions are asked slowly then.
const SLOW_FOR: usize = 300;
/// Raise this when `energy_of` or `route_of` take more from an answer: the answers that are kept are
/// gone through again then, and NIO is not asked.
const VERSION: i64 = 1;
/// So many answers that only have to be kept are asked for in a round, and the next one waits: years
/// of trips take some hours, and nothing on the pages is missing meanwhile.
const KEEP_PER_ROUND: usize = 30;
/// A round takes about half a minute, then new orders get their turn; years of trips take many rounds.
const MAX_PER_ROUND: usize = 60;
const MINUTE_MS: i64 = 60_000;

pub(crate) enum Stop {
    /// No connection, or enough for this round: the rest follows the next time.
    Later,
    /// NIO does not show the trips of this car, for example to someone who only drives it.
    Refused,
}

/// When the next round should begin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Next {
    /// There is more to read.
    Now,
    /// The connection broke off on the way, or the questions came too fast.
    Soon,
    /// All that the pages show has been read, but not all answers are kept yet.
    Slowly,
    /// Everything has been read, or nothing could be.
    Later,
}

/// This many trips in a row that NIO does not open are no coincidence.
const MAX_REFUSED: usize = 3;

/// Swap order details and the few rent and workshop bills first, then lists of trips, swaps and months of every car, and at
/// last the trips themselves; the newest first. A car that fails is left for the next time. `terrain`
/// is where the squares of land are kept, `None` when they are not wanted. `slow` counts the questions
/// that still have to be asked slowly, from one round to the next.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn read_trips(
    transport: &impl Transport,
    store: &Store,
    login: SavedLogin,
    cars: &[String],
    terrain: Option<PathBuf>,
    slow: &AtomicUsize,
    cancel: &AtomicBool,
    now: i64,
) -> Next {
    let profile = login.profile.clone();
    let brand = login.brand;
    let nio = brand == nio_auth::Brand::Nio;
    let mut machine = SessionMachine::new();
    machine.restore(Some(login.clone()), now);
    // The pages of ONVO and Firefly are the same as NIO's, but those of swaps, workshop visits and
    // bills have not been tried with such an account yet, nor has any of Firefly's.
    let more_swaps =
        crate::swap_payments::read_swap_details(transport, store, &login, cancel, now).await;
    let kept = TripAnswers::beside(store);
    let kept = kept.map_err(|err| eprintln!("[nio-mated] 行程原始记录打不开，这次不保存: {err}"));
    let mut reader = Reader {
        client: SessionClient {
            machine: &mut machine,
            transport,
            now_ms: now,
        },
        store,
        kept: kept.ok(),
        profile: &profile,
        now,
        user: login.user_id,
        brand,
        slow,
        cancel,
        left: MAX_PER_ROUND,
        answers: 0,
        broke: false,
        too_fast: false,
        trips: HashMap::new(),
    };
    // The bill pages of ONVO (offline package 10666) and Firefly (10645) read the same gateway.
    crate::rent_bills::read_rent(&mut reader, store, &profile, brand.as_str(), now).await;
    // From here on about single cars, whose records may be with another account.
    let mut keepers = Vec::new();
    for car in cars {
        match store.keeper(&profile, car) {
            Ok(keeper) => keepers.push((keeper, car.as_str())),
            Err(_) => return Next::Later,
        }
    }
    for (keeper, car) in &keepers {
        crate::repair_bills::read_bills(&mut reader, store, keeper, &profile, car, now).await;
    }
    if nio {
        for (keeper, car) in &keepers {
            crate::free_swaps::read_perks(&mut reader, store, keeper, car, now).await;
        }
    }
    let mut shown = Vec::new();
    for (keeper, car) in &keepers {
        match read_lists(&mut reader, store, keeper, car, now).await {
            Ok(true) => shown.push((keeper.as_str(), *car)),
            Ok(false) | Err(Stop::Later) => {}
            Err(Stop::Refused) => {
                let _ = store.save_swaps_refused(keeper, car, now);
            }
        }
    }
    if nio {
        for (keeper, car) in &shown {
            crate::assisted_driving::read_use(&mut reader, store, keeper, car, now).await;
        }
    }
    let unkept = match open_trips(&mut reader, store, &shown, now).await {
        Some(unkept) => keep_answers(&mut reader, unkept).await,
        None => false,
    };
    let mut more = false;
    if let Some(dir) = terrain {
        let terrain = Terrain::new(transport, dir);
        more = climb_trips(terrain, store, &keepers, cancel, now).await;
    }
    for (keeper, car) in &keepers {
        if let Err(err) = store.refresh_measured_capacity(keeper, car, now) {
            eprintln!("[nio-mated] 电池容量更新失败: {err}");
        }
    }
    match reader {
        _ if cancel.load(Ordering::Relaxed) => Next::Later,
        Reader { too_fast: true, .. } => Next::Soon,
        Reader { left: 0, .. } => Next::Now,
        Reader { broke: true, .. } if reader.answers > 0 => Next::Soon,
        _ if more || more_swaps => Next::Now,
        _ if unkept => Next::Slowly,
        _ => Next::Later,
    }
}

/// `false` when NIO does not show the trips of this car. One month or trip that it does not show says
/// nothing about the others: these are read all the same.
async fn read_lists<T: Transport>(
    reader: &mut Reader<'_, T>,
    store: &Store,
    profile: &str,
    car: &str,
    now: i64,
) -> Result<bool, Stop> {
    let later = |_| Stop::Later;
    if store.trips_refused(profile, car, now).unwrap_or(true) {
        return Ok(false);
    }
    // Each answer can show that there is more further back, or that there is nothing more to ask.
    loop {
        let months = store.unlisted_trip_months(profile, car, now);
        let months = months.map_err(later)?;
        if months.is_empty() {
            break;
        }
        for month in months {
            match reader.month_trips(car, &month).await {
                Ok(_) => {}
                Err(Stop::Refused) => break,
                Err(Stop::Later) => return Err(Stop::Later),
            }
        }
    }
    let hidden = store.trips_hidden(profile, car, now).map_err(later)?;
    if !hidden {
        for start_at in store.unread_swaps(profile, car, now).map_err(later)? {
            // The trips that are opened later fill in what is missing here.
            let reading = match reader.swap(car, start_at).await {
                Err(Stop::Refused) => None,
                found => found?,
            };
            let saved = store.save_swap_reading(profile, car, start_at, reading, now);
            saved.map_err(later)?;
        }
    }
    loop {
        let months = store.unread_months(profile, car, now).map_err(later)?;
        if months.is_empty() {
            break;
        }
        for month in months {
            let (days, counted) = match reader.month_use(car, &month).await {
                Ok(found) => found,
                Err(Stop::Refused) => {
                    let saved = store.save_report_refused(profile, car, &month, now);
                    saved.map_err(later)?;
                    break;
                }
                Err(Stop::Later) => return Err(Stop::Later),
            };
            let saved = store.save_month_use(profile, car, &month, days, counted, now);
            saved.map_err(later)?;
        }
    }
    if hidden {
        return Err(Stop::Refused);
    }
    Ok(true)
}

/// Gives back the trips whose answer only has to be kept, `None` when NIO is not to be asked now.
async fn open_trips<T: Transport>(
    reader: &mut Reader<'_, T>,
    store: &Store,
    cars: &[(&str, &str)],
    now: i64,
) -> Option<Vec<(String, WantedTrip)>> {
    let (mut wanted, mut unkept) = (Vec::new(), Vec::new());
    for (_, car) in cars {
        let trips = reader.wanted(car).ok()?;
        wanted.extend(trips.now.into_iter().map(|trip| (*car, trip)));
        unkept.extend(trips.later.into_iter().map(|trip| (car.to_string(), trip)));
    }
    wanted.sort_by_key(|(_, trip)| (!trip.first, std::cmp::Reverse(trip.start_at)));
    let (mut opened, mut refused) = (false, Vec::new());
    for (car, trip) in &wanted {
        let mut found = reader.open(car, &trip.id).await.map(drop);
        if matches!(found, Err(Stop::Refused)) {
            found = reader.open(car, &trip.id).await.map(drop);
        }
        match found {
            Ok(()) => {}
            Err(Stop::Later) => return None,
            Err(Stop::Refused) => {
                refused.push((*car, trip));
                if refused.len() == MAX_REFUSED {
                    break;
                }
                continue;
            }
        }
        opened = true;
        // The others open, so it was up to these trips.
        for (car, trip) in refused.drain(..) {
            reader.save_refused(car, &trip.id);
        }
    }
    let failing = refused.len() == MAX_REFUSED;
    for (car, trip) in refused {
        if opened {
            reader.save_refused(car, &trip.id);
        }
        if failing || !opened {
            let _ = store.save_swaps_refused(&reader.keeper(car), car, now);
        }
    }
    if !failing {
        for (keeper, car) in cars {
            let _ = store.save_imported(keeper, car, now);
        }
    }
    (!failing).then_some(unkept)
}

/// Asks for a few answers only to keep them, the oldest first. A trip that NIO does not open is no
/// reason to leave the car alone: nothing on the pages waits for it. `true` when there are more.
async fn keep_answers<T: Transport>(
    reader: &mut Reader<'_, T>,
    mut unkept: Vec<(String, WantedTrip)>,
) -> bool {
    unkept.sort_by_key(|(_, trip)| trip.start_at);
    let mut refused = 0;
    for (car, trip) in unkept.iter().take(KEEP_PER_ROUND) {
        let found = reader.open(car, &trip.id).await.map(drop);
        let Some(kept) = &reader.kept else {
            return false;
        };
        match found {
            Ok(()) => refused = 0,
            Err(Stop::Later) => return false,
            Err(Stop::Refused) => {
                let _ = kept.save_refused(&reader.keeper(car), car, &trip.id, reader.now);
                refused += 1;
            }
        }
        if refused == MAX_REFUSED {
            return false;
        }
    }
    unkept.len() > KEEP_PER_ROUND
}

/// A stretch this long evens out one push of the pedal and the braking after it.
const STRETCH_KM: f64 = 1.0;
const MAX_POINT_GAP_MS: i64 = 2 * MINUTE_MS;

/// The track has a point about every ten seconds with the speed in km/h and the power in kW,
/// negative while energy comes back.
fn energy_of(trip: &Value) -> TripReading {
    let points: Vec<_> = trip["track"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|point| {
            let at = time_ms(&point["timestamp"])?;
            let speed = point["speed"].as_f64().unwrap_or(0.0);
            Some((
                at,
                speed,
                point["power_consumption"].as_f64().unwrap_or(0.0),
            ))
        })
        .collect();
    let mut speeds: BTreeMap<u16, SpeedUse> = BTreeMap::new();
    let (mut km, mut kwh, mut hours) = (0.0, 0.0, 0.0);
    for pair in points.windows(2) {
        let gap = pair[1].0 - pair[0].0;
        if !(0..=MAX_POINT_GAP_MS).contains(&gap) {
            (km, kwh, hours) = (0.0, 0.0, 0.0);
            continue;
        }
        let part = gap as f64 / 3_600_000.0;
        km += pair[0].1 * part;
        kwh += pair[0].2 * part;
        hours += part;
        if km >= STRETCH_KM {
            let band = ((km / hours / 20.0) as u16 * 20).min(120);
            let entry = speeds.entry(band).or_default();
            entry.km += km;
            entry.kwh += kwh;
            (km, kwh, hours) = (0.0, 0.0, 0.0);
        }
    }
    for entry in speeds.values_mut() {
        entry.km = (entry.km * 100.0).round() / 100.0;
        entry.kwh = (entry.kwh * 1000.0).round() / 1000.0;
    }
    TripReading {
        kwh: trip["trip_eng"].as_f64().unwrap_or(0.0),
        driving: trip["dri_eng_pct"].as_f64(),
        recovered: trip["reg_eng_pct"].as_f64(),
        accelerations: trip["rapid_acceleration"].as_i64(),
        brakings: trip["rapid_deceleration"].as_i64(),
        turns: trip["rapid_swerve"].as_i64(),
        speeds,
        start: charge_of(trip, "start").filter(Charge::measured),
        end: charge_of(trip, "end").filter(Charge::measured),
        climb: None,
        max_speed: points.iter().map(|(_, speed, _)| *speed).reduce(f64::max),
        odometer: trip["start_odo"].as_f64().filter(|km| *km > 0.0),
        assisted: assisted_of(trip),
    }
}

/// `None` when NIO says nothing about it, as with cars that cannot.
fn assisted_of(trip: &Value) -> Option<Assisted> {
    let number = |field: &str| trip[field].as_f64();
    let assisted = Assisted {
        assisted_km: number("np_odometer"),
        assisted_seconds: number("np_duration"),
        nop_km: number("nop_odometer"),
        nop_highway_km: number("nop_freeway_odometer"),
        nop_city_km: number("nop_urban_odometer"),
        nop_seconds: number("nop_duration"),
        zero_touch: trip["zero_touch"].as_bool(),
        zero_hard_brake: trip["zero_hard_brake"].as_bool(),
    };
    (assisted != Assisted::default()).then_some(assisted)
}

/// NIO uses the coordinates of Chinese maps. A place without a signal comes as 0, 0.
fn place_of(point: &Value) -> Option<(f64, f64)> {
    let (lat, lng) = (point["latitude"].as_f64()?, point["longitude"].as_f64()?);
    (lat.abs() >= 0.01 || lng.abs() >= 0.01).then(|| nio_fetch::map_coords_from_gcj02(lat, lng))
}

fn route_of(trip: &Value) -> Option<TripRoute> {
    let points = trip["track"].as_array().into_iter().flatten();
    let points = points.filter_map(|point| {
        let (lat, lng) = place_of(point)?;
        let number = |field: &str| point[field].as_f64().unwrap_or(0.0);
        let pace = Pace {
            speed: number("speed"),
            power: number("power_consumption"),
            assist: point["np_status"].as_i64(),
        };
        Some(((time_ms(&point["timestamp"])?, lat, lng), pace))
    });
    let (points, pace): (Vec<_>, Vec<_>) = points.unzip();
    let name = |side: &str| address_of(&trip[side]);
    let route = TripRoute::new(&points, name("start_location"), name("end_location"))?;
    Some(route.with_pace(&pace))
}

/// What the battery held at the `start` or the `end` of the trip.
fn charge_of(trip: &Value, side: &str) -> Option<Charge> {
    Some(Charge {
        soc: trip[format!("{side}_soc")].as_f64()?,
        kwh: trip[format!("{side}_dump_energy")].as_f64()?,
    })
}

/// A place on the way: how far along in km, the height in metres and the speed in km/h.
struct Step {
    km: f64,
    height: f64,
    speed: f64,
}

/// A valley narrower than twice this is crossed on a bridge.
const BRIDGE_KM: f64 = 0.35;
/// Where the land lies this much above the steepest road there can be, the road is in a tunnel.
const TUNNEL_M: f64 = 10.0;
/// The speed this far around tells what kind of road it is.
const ROAD_KM: f64 = 1.0;
/// Smaller ups and downs are as likely buildings, trees and flyovers.
const MIN_CLIMB_M: f64 = 10.0;

/// How long the land is looked up before NIO gets its turn again.
const CLIMB_FOR: Duration = Duration::from_secs(20);

/// Works out how high the road was from the routes that are saved here; NIO is not asked. `true`
/// when there is more to do.
async fn climb_trips(
    mut terrain: Terrain<'_, impl Transport>,
    store: &Store,
    cars: &[(String, &str)],
    cancel: &AtomicBool,
    now: i64,
) -> bool {
    let begun = std::time::Instant::now();
    for (profile, car) in cars {
        let Ok(trips) = store.trips_without_climb(profile, car, now) else {
            continue;
        };
        for trip in trips {
            if cancel.load(Ordering::Relaxed) || begun.elapsed() > CLIMB_FOR {
                return true;
            }
            match climb_of(&trip.route, trip.distance_km, &mut terrain).await {
                Ok(climb) => {
                    let climb = climb
                        .as_ref()
                        .map(|(climb, road)| (*climb, road.as_slice()));
                    let _ = store.save_trip_climb(profile, car, &trip.id, climb);
                }
                Err(message) => {
                    eprintln!("[nio-mated] 地形数据读取失败: {message}");
                    for (profile, car) in cars {
                        let _ = store.save_terrain_failed(profile, car, now);
                    }
                    return false;
                }
            }
        }
    }
    false
}

/// With the height of the road at each point. `None` when the route does not say well enough where
/// the trip went.
async fn climb_of(
    route: &TripRoute,
    whole: f64,
    terrain: &mut Terrain<'_, impl Transport>,
) -> Result<Option<(Climb, Vec<f64>)>, String> {
    let mut steps: Vec<Step> = Vec::new();
    let mut last = None;
    let pace = route.pace();
    for (index, (_, lat, lng)) in route.points().into_iter().enumerate() {
        let gone = last.map_or(0.0, |(from_lat, from_lng)| {
            nio_core::haversine_meters(from_lat, from_lng, lat, lng) / 1000.0
        });
        last = Some((lat, lng));
        steps.push(Step {
            km: steps.last().map_or(0.0, |step| step.km) + gone,
            height: terrain.height(lat, lng).await?,
            speed: pace.get(index).map_or(0.0, |pace| pace.speed),
        });
    }
    let seen = steps.last().map_or(0.0, |step| step.km);
    if seen == 0.0 || seen < whole * 0.8 {
        return Ok(None);
    }
    let road = road_heights(&steps);
    let (mut up, mut down, mut turn) = (0.0, 0.0, road[0]);
    for height in &road {
        let change = height - turn;
        if change.abs() >= MIN_CLIMB_M {
            up += change.max(0.0);
            down -= change.min(0.0);
            turn = *height;
        }
    }
    let end = |pick: fn(f64, f64) -> f64| road.iter().copied().reduce(pick).unwrap_or(0.0);
    let climb = Climb {
        up: up.round() as i64,
        down: down.round() as i64,
        lowest: end(f64::min).round() as i64,
        highest: end(f64::max).round() as i64,
    };
    Ok(Some((climb, road)))
}

/// The land is known, not the road: bridges and tunnels are taken out. The limits were chosen on
/// mountain motorways, where the energy the car used shows how much it really climbed.
fn road_heights(steps: &[Step]) -> Vec<f64> {
    // The most, or the least, of what lies within `reach` km of each step.
    let around = |values: &[f64], reach: f64, pick: fn(f64, f64) -> f64| -> Vec<f64> {
        let (mut from, mut to) = (0, 0);
        let near = steps.iter().map(|step| {
            while to < steps.len() && steps[to].km <= step.km + reach {
                to += 1;
            }
            while steps[from].km < step.km - reach {
                from += 1;
            }
            values[from..to].iter().copied().reduce(pick).unwrap_or(0.0)
        });
        near.collect()
    };
    let land: Vec<f64> = steps.iter().map(|step| step.height).collect();
    let filled = around(&land, BRIDGE_KM, f64::max);
    let filled = around(&filled, BRIDGE_KM, f64::min);
    let mut road = filled.clone();
    // The faster the road, the flatter it is: a mountain steeper than that has a tunnel.
    let speeds: Vec<f64> = steps.iter().map(|step| step.speed).collect();
    let top = around(&speeds, ROAD_KM, f64::max);
    let rise = |a: usize, b: usize| {
        let percent = match top[a].max(top[b]) {
            80.0.. => 3.0,
            60.0.. => 4.0,
            40.0.. => 6.0,
            _ => 8.0,
        };
        percent * 10.0 * (steps[b].km - steps[a].km)
    };
    for next in 1..road.len() {
        road[next] = road[next].min(road[next - 1] + rise(next - 1, next));
    }
    for next in (1..road.len()).rev() {
        road[next - 1] = road[next - 1].min(road[next] + rise(next - 1, next));
    }
    // A tunnel goes straight from one end to the other.
    let inside: Vec<bool> = (0..road.len())
        .map(|at| filled[at] - road[at] > TUNNEL_M)
        .collect();
    let mut open: Option<usize> = None;
    for end in (0..road.len()).filter(|at| !inside[*at]) {
        if let Some(start) = open.filter(|start| start + 1 < end) {
            let (from, to): (f64, f64) = (road[start], road[end]);
            let length = steps[end].km - steps[start].km;
            for at in start + 1..end {
                road[at] = from + (to - from) * (steps[at].km - steps[start].km) / length;
            }
        }
        open = Some(end);
    }
    road
}

pub(crate) struct Reader<'a, T: Transport> {
    client: SessionClient<'a, T>,
    store: &'a Store,
    /// `None` when that database cannot be used: the trips are read all the same.
    kept: Option<TripAnswers>,
    /// Of the account that asks.
    profile: &'a str,
    now: i64,
    pub(crate) user: String,
    pub(crate) brand: nio_auth::Brand,
    slow: &'a AtomicUsize,
    cancel: &'a AtomicBool,
    left: usize,
    answers: usize,
    /// NIO could not be reached, or did not take the login.
    broke: bool,
    too_fast: bool,
    /// By car and month; `None` when NIO does not show that month.
    trips: HashMap<(String, String), Option<Vec<ListedTrip>>>,
}

impl<T: Transport> Reader<'_, T> {
    /// The profile that has the records of this car.
    fn keeper(&self, car: &str) -> String {
        let keeper = self.store.keeper(self.profile, car);
        keeper.unwrap_or_else(|_| self.profile.to_string())
    }

    /// The answer as it came, for any address read with this login.
    pub(crate) async fn ask(&mut self, address: &str, month: Option<&str>) -> Result<Value, Stop> {
        self.send(address, month, None).await
    }

    /// For the few addresses that want the question in the body.
    pub(crate) async fn ask_with(&mut self, address: &str, body: &Value) -> Result<Value, Stop> {
        let body = (JSON, body.to_string());
        self.send(address, None, Some(body)).await
    }

    /// For the older services, which want it as the field of a form.
    pub(crate) async fn ask_form(
        &mut self,
        address: &str,
        field: &str,
        value: &Value,
    ) -> Result<Value, Stop> {
        let form = url::form_urlencoded::Serializer::new(String::new())
            .append_pair(field, &value.to_string())
            .finish();
        self.send(address, None, Some((FORM, form))).await
    }

    async fn send(
        &mut self,
        address: &str,
        month: Option<&str>,
        body: Option<(&str, String)>,
    ) -> Result<Value, Stop> {
        if self.left == 0 || self.too_fast || self.cancel.load(Ordering::Relaxed) {
            return Err(Stop::Later);
        }
        let slow = self.slow.load(Ordering::Relaxed);
        self.slow.store(slow.saturating_sub(1), Ordering::Relaxed);
        tokio::time::sleep(if slow > 0 { SLOW_PAUSE } else { PAUSE }).await;
        self.left -= 1;
        let mut url = Url::parse(address).map_err(|_| Stop::Later)?;
        {
            let mut query = url.query_pairs_mut();
            let app_id = nio_fetch::login_app_id(self.brand);
            query
                .append_pair("origin_app_id", app_id)
                .append_pair("token_app_id", app_id)
                .append_pair("account_id", &self.user)
                .append_pair("lang", "zh-CN")
                .append_pair("region", "cn")
                .append_pair("hash_type", "sha256");
            if let Some(month) = month {
                query.append_pair("month", month);
            }
        }
        let headers = [("Accept", "application/json"), ("User-Agent", USER_AGENT)];
        let mut headers = BTreeMap::from(headers.map(|(key, value)| (key.into(), value.into())));
        // Every page of Firefly's app says so; the bills come from a gateway the brands share.
        if self.brand == nio_auth::Brand::Firefly {
            headers.insert("X-Request-Brand".into(), "fy".into());
        }
        let mut method = "GET";
        if let Some((kind, _)) = &body {
            method = "POST";
            headers.insert("Content-Type".into(), kind.to_string());
        }
        let answer = self
            .client
            .fetch(
                url.as_str(),
                method,
                &headers,
                body.as_ref().map(|(_, text)| text.as_str()),
                &mut NoRenewer,
            )
            .await;
        let mut body = answer.ok().and_then(|(_, body)| body).unwrap_or_default();
        // The older services spell it differently. Their refusals are answers too: taken for a broken
        // connection, they would keep everything after them from being read.
        if let Some(code) = body["resultCode"].as_str().filter(|code| !code.is_empty()) {
            let code = if code == "0000" { "success" } else { code };
            body["result_code"] = code.into();
        }
        // Turned down in a hurry says nothing about the trip or the car: the round ends here, and the
        // next one asks again, slowly.
        if slow == 0 && !is_answer(&body) {
            self.slow.store(SLOW_FOR, Ordering::Relaxed);
            self.too_fast = true;
            return Err(Stop::Later);
        }
        match body["result_code"].as_str() {
            // The login has expired; it is checked elsewhere.
            Some("auth_failed") | None => {
                self.broke = true;
                Err(Stop::Later)
            }
            _ => {
                self.answers += 1;
                Ok(body)
            }
        }
    }

    /// `None` when NIO has nothing at that address, such as a month too long ago.
    async fn get(&mut self, path: &str, month: Option<&str>) -> Result<Option<Value>, Stop> {
        let base = match self.brand {
            nio_auth::Brand::Nio => BASE_URL,
            nio_auth::Brand::Onvo => ONVO_BASE_URL,
            nio_auth::Brand::Firefly => FIREFLY_BASE_URL,
        };
        let mut body = self.ask(&format!("{base}{path}"), month).await?;
        match body["result_code"].as_str() {
            Some("success") => Ok(Some(body["data"].take())),
            _ if is_answer(&body) => Ok(None),
            code => {
                if let Some(month) = month {
                    let (what, code) = (path.rsplit('/').next().unwrap_or(""), code.unwrap_or(""));
                    eprintln!("[nio-mated] {what} {month} 被拒绝: {code}");
                }
                Err(Stop::Refused)
            }
        }
    }

    /// Keeps the list as well, or that NIO does not show it.
    pub(crate) async fn month_trips(
        &mut self,
        car: &str,
        month: &str,
    ) -> Result<Vec<ListedTrip>, Stop> {
        let key = (car.to_string(), month.to_string());
        if let Some(trips) = self.trips.get(&key) {
            return trips.clone().ok_or(Stop::Refused);
        }
        let path = format!("{car}/journey_merge/month_journeys");
        let (store, now) = (self.store, self.now);
        let data = self.get(&path, Some(month)).await;
        if matches!(data, Err(Stop::Refused)) {
            let saved = store.save_list_refused(&self.keeper(car), car, month, now);
            saved.map_err(|_| Stop::Later)?;
            self.trips.insert(key, None);
            return Err(Stop::Refused);
        }
        let data = data?.unwrap_or_default();
        let trips: Vec<ListedTrip> = data["detail"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|trip| {
                Some(ListedTrip {
                    id: text(&trip["journey_id"])?,
                    start_at: time_ms(&trip["start_time"])?,
                    end_at: time_ms(&trip["end_time"])?,
                    distance_km: trip["trip_odometer"].as_f64().unwrap_or(0.0),
                })
            })
            .collect();
        let saved = store.save_trip_list(&self.keeper(car), car, month, &trips, now);
        saved.map_err(|_| Stop::Later)?;
        self.trips.insert(key, Some(trips.clone()));
        Ok(trips)
    }

    fn wanted(&self, car: &str) -> nio_store::Result<WantedTrips> {
        let (store, profile, now) = (self.store, &self.keeper(car), self.now);
        match &self.kept {
            Some(kept) => kept.wanted(store, profile, car, VERSION, now),
            None => Ok(WantedTrips {
                now: store.unread_trips(profile, car, now)?,
                later: Vec::new(),
            }),
        }
    }

    /// One trip, from what is kept or from NIO; what was measured on it is saved.
    pub(crate) async fn open(&mut self, car: &str, id: &str) -> Result<Option<Value>, Stop> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Stop::Later);
        }
        let later = |_| Stop::Later;
        let (store, profile, now) = (self.store, &self.keeper(car), self.now);
        let known = store.trip_end(profile, car, id).map_err(later)?;
        let (end_at, mapped) = known.unwrap_or_default();
        let kept = self.kept.as_ref();
        let kept = kept.and_then(|kept| kept.answer(profile, car, id, end_at, now).ok().flatten());
        let asked = kept.is_none();
        let found = match kept {
            None => {
                let path = format!("{car}/journey_merge/{id}");
                self.get(&path, None).await?
            }
            kept => kept,
        };
        let route = found.as_ref().and_then(route_of);
        // NIO leaves out the track now and then: that is no reason to forget it.
        if found.is_none() || route.is_some() || !mapped {
            let reading = found.as_ref().map(energy_of);
            let saved = store.save_trip_reading(profile, car, id, reading.as_ref(), now);
            saved.map_err(later)?;
            let saved = store.save_trip_route(profile, car, id, route.as_ref());
            saved.map_err(later)?;
            let split = store.split_trip(profile, car, id, found.as_ref());
            split.map_err(later)?;
        }
        if let Some(kept) = &self.kept {
            let (answer, track) = (found.as_ref(), route.is_some());
            let saved = match asked {
                true => kept.save(profile, car, id, end_at, answer, track, VERSION, now),
                false => kept.save_version(profile, car, id, VERSION),
            };
            if let Err(err) = saved {
                eprintln!("[nio-mated] 行程原始记录保存失败: {err}");
                self.kept = None;
            }
        }
        Ok(found)
    }

    /// NIO opens other trips, but not this one.
    fn save_refused(&self, car: &str, id: &str) {
        let (store, profile, now) = (self.store, &self.keeper(car), self.now);
        let _ = store.save_trip_reading(profile, car, id, None, now);
        if let Some(kept) = &self.kept {
            let _ = kept.save_refused(profile, car, id, now);
        }
    }

    async fn swap(&mut self, car: &str, start_at: i64) -> Result<Option<SwapReading>, Stop> {
        let month = |at: i64| local_day_key(at, SHANGHAI_OFFSET_MS)[..7].to_string();
        let mut trips = self.month_trips(car, &month(start_at)).await?;
        for near in [start_at - DAY_MS, start_at + DAY_MS] {
            if month(near) != month(start_at) {
                trips.extend(self.month_trips(car, &month(near)).await?);
            }
        }
        trips.sort_by_key(|trip| trip.start_at);
        let mut candidates: Vec<_> = trips
            .array_windows::<2>()
            .filter_map(|[before, after]| {
                let offset = swap_arrival_offset(start_at, before.end_at, after.start_at)?;
                Some((offset, before.id.as_str(), after.id.as_str()))
            })
            .collect();
        candidates.sort_by_key(|(offset, _, _)| *offset);

        // A move in the queue ends one stay and begins the next. Open that trip only once.
        let mut opened = HashMap::new();
        for (_, before, after) in candidates {
            for id in [before, after] {
                if let Entry::Vacant(entry) = opened.entry(id) {
                    entry.insert(self.open(car, id).await?.unwrap_or_default());
                }
            }
            if let Some(reading) = swap_reading(&opened[before], &opened[after]) {
                return Ok(Some(reading));
            }
        }
        Ok(None)
    }

    async fn month_use(
        &mut self,
        car: &str,
        month: &str,
    ) -> Result<(BTreeMap<String, DayUse>, MonthCounts), Stop> {
        let path = format!("{car}/month_detail");
        let data = self.get(&path, Some(month)).await?.unwrap_or_default();
        let times = |key: &str| data[key].as_f64().map(|times| times.round() as i64);
        let counted = MonthCounts {
            swaps: times("swap_count"),
            charges: times("charge_count"),
            charge_kwh: data["charge_energy"].as_f64(),
        };
        let days = data["daily"].as_array().into_iter().flatten();
        let days = days
            .filter_map(|day| {
                let used = DayUse {
                    km: day["mileage"].as_f64()?,
                    kwh: day["energy"].as_f64()?,
                };
                let name = day["date"].as_str()?;
                (name.starts_with(month) && used != DayUse::default())
                    .then(|| (name.to_string(), used))
            })
            .collect();
        Ok((days, counted))
    }
}

/// What changed while the car stood between two trips.
fn swap_reading(before: &Value, after: &Value) -> Option<SwapReading> {
    let reading = SwapReading {
        before: charge_of(before, "end")?,
        after: charge_of(after, "start")?,
        odometer_km: after["start_odo"].as_f64()?,
        arrival: DayUse {
            km: before["trip_odometer"].as_f64().unwrap_or(0.0),
            kwh: before["trip_eng"].as_f64().unwrap_or(0.0),
        },
    };
    reading.plausible().then_some(reading)
}

fn text(value: &Value) -> Option<String> {
    let text = value
        .as_str()
        .map(str::to_string)
        .or_else(|| value.as_i64().map(|id| id.to_string()))?;
    (!text.is_empty()).then_some(text)
}

/// What was asked for, or that NIO does not have it.
fn is_answer(body: &Value) -> bool {
    match body["result_code"].as_str() {
        // A refusal such as `api_not_accessible` is none: taken for an empty month, the month would
        // never be asked for again.
        Some("success" | "resource_not_found") => true,
        // The same code also means that the login does not fit, which says nothing about the swap.
        Some("invalid_param") => body["debug_msg"] == "invalid month",
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nio_fetch::{HttpRequest, HttpResponse};
    use serde_json::json;

    const DAY_S: i64 = 86_400;
    /// 2026-10-31 23:00 in Shanghai: the car leaves the station in the next month.
    const SWAP_S: i64 = 1_793_458_800;

    /// 2026-12-02 10:00 in Shanghai.
    const LONG_S: i64 = 1_796_176_800;

    struct Nio(std::sync::Mutex<Vec<String>>);

    impl Transport for Nio {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            if request.method == "POST" || request.url.path().contains("/equity/") {
                return no_bills();
            }
            let query: HashMap<_, _> = request.url.query_pairs().into_owned().collect();
            let what = request.url.path().rsplit('/').next().unwrap().to_string();
            let month = query.get("month").map_or("", String::as_str);
            if request.url.path().contains("/borrowed/") {
                let question = format!("borrowed {what} {month}");
                self.0.lock().unwrap().push(question);
                return refused("no_permission");
            }
            self.0.lock().unwrap().push(format!("{what} {month}"));
            let trip = |id: &str, from: i64, to: i64| json!({"journey_id": id, "start_time": SWAP_S + from * 60, "end_time": SWAP_S + to * 60});
            let data = match (what.as_str(), month) {
                ("month_journeys", "2026-10") => json!({"detail": [
                    trip("move", 8, 9), trip("arrive", -40, 2), trip("earlier", -90, -45),
                ]}),
                ("month_journeys", "2026-11") => json!({"detail": [trip("leave", 70, 90)]}),
                ("month_journeys", "2026-12") => json!({"detail": [
                    {"journey_id": "long", "start_time": LONG_S, "end_time": LONG_S + 1200, "trip_odometer": 12.0},
                    {"journey_id": "short", "start_time": LONG_S + 7200, "end_time": LONG_S + 7300, "trip_odometer": 1.0},
                ]}),
                ("long", _) => {
                    // 5 minutes at 60 km/h and 12 kW, then 5 minutes at 36 km/h, half of it braking.
                    let point = |i: i64| {
                        let (speed, power) = match i {
                            0..30 => (60.0, 12.0),
                            _ if i % 2 == 0 => (36.0, 20.0),
                            _ => (36.0, -8.0),
                        };
                        json!({"timestamp": LONG_S + i * 10, "speed": speed, "power_consumption": power, "np_status": 3, "latitude": 31.2, "longitude": 121.5})
                    };
                    json!({
                        "trip_eng": 1.6, "dri_eng_pct": 80, "reg_eng_pct": 30, "rapid_acceleration": 2,
                        "rapid_deceleration": 1, "rapid_swerve": 0, "start_odo": 8000.0,
                        "np_odometer": 8.0, "nop_odometer": 6.5, "nop_duration": 390, "zero_touch": true,
                        "end_location": {"province": "上海市", "city": "上海市", "district": "某区", "poi": "某停车场"},
                        "track": (0..=60).map(point).collect::<Vec<_>>(),
                    })
                }
                // Opened, but without anything to say about the battery.
                ("short" | "earlier", _) => json!({"trip_eng": 0.2}),
                ("month_journeys", _) => return refused("invalid_param"),
                ("arrive", _) => json!({
                    "end_soc": 12, "end_dump_energy": 11.0, "end_odo": 8000.0,
                    "trip_odometer": 200.0, "trip_eng": 50.0,
                }),
                // The nearest stop was in the queue. The battery gained only 0.1 kWh there.
                ("move", _) => json!({
                    "start_soc": 12, "start_dump_energy": 11.1, "start_odo": 8000.0,
                    "end_soc": 11, "end_dump_energy": 10.8, "end_odo": 8000.2,
                    "trip_odometer": 0.2, "trip_eng": 0.3,
                }),
                ("leave", _) => json!({
                    "start_soc": 90, "start_dump_energy": 81.0, "start_odo": 8000.2,
                    "start_location": {"address": "somewhere"},
                }),
                ("month_detail", month) if month < "2026-08" => json!({"daily": []}),
                ("month_detail", month) => json!({
                    "swap_count": 1, "charge_count": 2, "charge_energy": 61.5,
                    "daily": [
                        {"date": format!("{month}-01"), "mileage": 40, "energy": 8.0},
                        {"date": format!("{month}-02"), "mileage": 0, "energy": 0},
                    ],
                }),
                _ => return refused("internal_error"),
            };
            let body = json!({"result_code": "success", "data": data});
            Ok(HttpResponse {
                status: 200,
                body: body.to_string().into_bytes(),
            })
        }
    }

    /// The rent bills of an account without any, see `rent_bills.rs`.
    fn no_bills() -> Result<HttpResponse, String> {
        Ok(HttpResponse {
            status: 200,
            body: json!({"result_code": "success", "data": {}})
                .to_string()
                .into_bytes(),
        })
    }

    fn refused(code: &str) -> Result<HttpResponse, String> {
        Ok(HttpResponse {
            status: 200,
            body: json!({"result_code": code, "debug_msg": "invalid month"})
                .to_string()
                .into_bytes(),
        })
    }

    #[tokio::test]
    async fn the_trips_around_a_swap_show_both_batteries() {
        let dir = std::env::temp_dir().join(format!("nio-swap-trips-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let order = |number: &str, car: &str, at: i64| {
            json!({
                "orderType": "pe_shaman_change", "orderNo": number, "vehicleId": car,
                "priceCash": "105", "createTime": at, "orderStatus": "100",
                "orderStatusName": "已完成", "resourceAddress": "城北体育中心",
            })
        };
        // NIO no longer has the trips around the older one.
        let orders = [
            order("1", "a", SWAP_S - 70 * DAY_S),
            order("2", "a", SWAP_S),
            order("3", "borrowed", SWAP_S),
        ];
        store.record_orders_to_db("p", &orders, 1).unwrap();
        let cars = ["borrowed".to_string(), "a".to_string()];
        for car in &cars {
            store.sync_swap_orders_from_db("p", car, 1).unwrap();
        }

        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
        }))
        .unwrap();
        let nio = Nio(Default::default());
        let (slow, cancel) = (AtomicUsize::new(usize::MAX), AtomicBool::new(false));
        let now = (SWAP_S + 5 * DAY_S) * 1000;
        for now in [now, now + 1] {
            read_trips(
                &nio,
                &store,
                login.clone(),
                &cars,
                None,
                &slow,
                &cancel,
                now,
            )
            .await;
        }

        let archive = store.swap_archive("p", "a").unwrap();
        assert_eq!(archive.swaps[0].reading, None);
        let reading = archive.swaps[1].reading.unwrap();
        let saved = store.swap_readings("p", "a").unwrap();
        assert_eq!(saved.swaps[&(SWAP_S * 1000)].reading, Some(reading));
        assert_eq!((reading.before.soc, reading.before.kwh), (11.0, 10.8));
        assert_eq!((reading.after.soc, reading.after.kwh), (90.0, 81.0));
        assert_eq!(reading.odometer_km, 8000.2);
        assert_eq!(reading.arrival, DayUse { km: 0.2, kwh: 0.3 });
        assert_eq!(archive.days.len(), 4, "one day of August to November");
        assert_eq!(archive.days["2026-11-01"].km, 40.0);
        let counted = MonthCounts {
            swaps: Some(1),
            charges: Some(2),
            charge_kwh: Some(61.5),
        };
        assert_eq!(saved.months["2026-11"].counted, Some(counted));
        let asked = nio.0.lock().unwrap();
        // A car whose trips NIO does not show neither stops the others nor is asked again at once.
        // Three lists and three reports turned down are enough to know.
        assert_eq!(
            asked
                .iter()
                .filter(|what| what.starts_with("borrowed"))
                .count(),
            6
        );
        let mut once = asked.clone();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), asked.len(), "each address once: {asked:?}");
        let saved = store.read_document("p", "a", "swap_readings").unwrap();
        assert!(!saved.unwrap().to_string().contains("somewhere"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_trip_shows_what_each_speed_takes_and_is_opened_once() {
        let dir = std::env::temp_dir().join(format!("nio-trips-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
        }))
        .unwrap();
        let nio = Nio(Default::default());
        let (slow, cancel) = (AtomicUsize::new(usize::MAX), AtomicBool::new(false));
        let now = (LONG_S + 3 * DAY_S) * 1000;
        for now in [now, now + 1] {
            let cars = ["a".to_string()];
            read_trips(
                &nio,
                &store,
                login.clone(),
                &cars,
                None,
                &slow,
                &cancel,
                now,
            )
            .await;
        }
        let trips = store.trip_energies("p", "a", now).unwrap().trips;
        assert_eq!(trips.len(), 1, "a short trip only counts in the totals");
        let reading = &trips[0].reading;
        assert_eq!((reading.kwh, reading.brakings), (1.6, Some(1)));
        assert_eq!(reading.driving, Some(80.0));
        let per_100 = |band: u16| {
            let used = reading.speeds[&band];
            (used.kwh / used.km * 100.0).round()
        };
        // 12 kW at 60 km/h; 6 kW on average at 36 km/h.
        assert_eq!((per_100(60), per_100(20)), (20.0, 17.0));
        assert_eq!(reading.speeds.len(), 2);
        let assisted = Assisted {
            assisted_km: Some(8.0),
            nop_km: Some(6.5),
            nop_seconds: Some(390.0),
            zero_touch: Some(true),
            ..Default::default()
        };
        assert_eq!(
            reading.assisted,
            Some(assisted),
            "what NIO leaves out stays unknown"
        );

        let near = |start: i64, end: i64| {
            let found =
                store.trip_of_drive("p", "a", (LONG_S + start) * 1000, (LONG_S + end) * 1000);
            found.unwrap().is_some()
        };
        assert!(near(60, 1260));
        assert!(!near(60, 3000), "ended much later");
        let asked = nio.0.lock().unwrap();
        let times = |id: &str| asked.iter().filter(|what| what.starts_with(id)).count();
        assert_eq!((times("long"), times("short")), (1, 1));
        let long = &store.earlier_drives("p", "a").unwrap()[1];
        assert_eq!(long.end_address.as_deref(), Some("上海市某区某停车场"));
        assert_eq!(long.start_mileage, Some(8000.0));
        // Kept as WGS-84 like the recorded positions, some hundred metres from NIO's coordinates.
        let off =
            nio_core::haversine_meters(long.end_lat.unwrap(), long.end_lng.unwrap(), 31.2, 121.5);
        assert!((300.0..800.0).contains(&off), "{off}");
        let route = store.earlier_positions("p", "a", "nio-long").unwrap();
        assert_eq!(route.unwrap().len(), 61);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 200 short trips in December; `down` is how many answers are left before the connection breaks.
    struct Years {
        opened: std::sync::Mutex<Vec<String>>,
        down: AtomicUsize,
        /// Answers left before NIO turns everything down.
        limit: AtomicUsize,
    }

    impl Transport for Years {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            if request.method == "POST" || request.url.path().contains("/equity/") {
                return no_bills();
            }
            let left = self.down.load(Ordering::Relaxed);
            if left == 0 {
                return Err("offline".to_string());
            }
            self.down.store(left - 1, Ordering::Relaxed);
            let left = self.limit.load(Ordering::Relaxed);
            if left == 0 {
                return refused("too_many_requests");
            }
            self.limit.store(left - 1, Ordering::Relaxed);
            let what = request.url.path().rsplit('/').next().unwrap().to_string();
            let december = request.url.query().unwrap().contains("month=2026-12");
            let data = match what.as_str() {
                "month_journeys" if december => {
                    let trip = |i: i64| json!({"journey_id": format!("t{i}"), "start_time": LONG_S + i * 600, "end_time": LONG_S + i * 600 + 60, "trip_odometer": 1.0});
                    json!({"detail": (0..200).map(trip).collect::<Vec<_>>()})
                }
                "month_journeys" | "month_detail" => return refused("invalid_param"),
                "achievement" | "detail" | "query_statistic" | "query_last_range" => json!({}),
                // One that NIO cannot show does not hold up the others.
                "t150" => return refused("internal_error"),
                _ => {
                    self.opened.lock().unwrap().push(what);
                    json!({"trip_eng": 0.2, "start_soc": 50, "start_dump_energy": 40, "end_soc": 49, "end_dump_energy": 39})
                }
            };
            let body = json!({"result_code": "success", "data": data});
            Ok(HttpResponse {
                status: 200,
                body: body.to_string().into_bytes(),
            })
        }
    }

    #[tokio::test]
    async fn everything_is_read_round_after_round_and_goes_on_after_a_break() {
        let dir = std::env::temp_dir().join(format!("nio-import-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
        }))
        .unwrap();
        let cars = ["a".to_string()];
        let now = (LONG_S + 3 * DAY_S) * 1000;
        let progress = || store.import_progress("p", &cars, now).unwrap();
        assert_eq!(
            progress().unwrap().seconds_left,
            None,
            "nothing is listed yet"
        );
        let nio = Years {
            opened: Default::default(),
            down: 90.into(),
            limit: 1000.into(),
        };
        let (slow, cancel) = (AtomicUsize::new(usize::MAX), AtomicBool::new(false));
        let round = || {
            read_trips(
                &nio,
                &store,
                login.clone(),
                &cars,
                None,
                &slow,
                &cancel,
                now,
            )
        };
        assert!(round().await == Next::Now && round().await == Next::Soon);
        let halfway = progress().unwrap();
        assert_eq!((halfway.trips, halfway.lists), (200, 0));
        assert!((1..200).contains(&halfway.trips_read), "{halfway:?}");
        assert!(halfway.seconds_left.unwrap() > 0);

        nio.down.store(1000, Ordering::Relaxed);
        let mut rounds = 0;
        while round().await == Next::Now {
            rounds += 1;
            assert!(rounds < 10, "never ends");
        }
        assert_eq!(progress(), None);
        let mut opened = nio.opened.lock().unwrap().clone();
        assert_eq!(opened.len(), 199, "each once");
        opened.sort();
        opened.dedup();
        assert_eq!(opened.len(), 199);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn no_trip_is_given_up_because_nio_wants_fewer_questions() {
        let dir = std::env::temp_dir().join(format!("nio-limit-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
        }))
        .unwrap();
        let cars = ["a".to_string()];
        let now = (LONG_S + 3 * DAY_S) * 1000;
        let nio = Years {
            opened: Default::default(),
            down: 1000.into(),
            limit: 40.into(),
        };
        let (slow, cancel) = (AtomicUsize::new(0), AtomicBool::new(false));
        let round = || {
            read_trips(
                &nio,
                &store,
                login.clone(),
                &cars,
                None,
                &slow,
                &cancel,
                now,
            )
        };
        assert!(round().await == Next::Soon, "a break, not a day");
        nio.limit.store(1000, Ordering::Relaxed);
        let mut rounds = 0;
        while round().await != Next::Later {
            rounds += 1;
            assert!(rounds < 10, "never ends");
        }
        assert_eq!(store.import_progress("p", &cars, now).unwrap(), None);
        assert_eq!(
            nio.opened.lock().unwrap().len(),
            199,
            "all but the broken one"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A road north from 36.1° N, 117.5° E, at 90 km/h with a point every ten seconds.
    struct Hills(std::sync::Mutex<Vec<String>>);

    /// The land after so many km: up 200 m, a gorge, a mountain, then down 100 m.
    fn land(km: f64) -> f32 {
        (match km {
            10.0..10.4 => 50.0,
            15.0..17.0 => 800.0,
            _ => 100.0 + (km * 20.0).clamp(0.0, 200.0) - ((km - 20.0) * 20.0).clamp(0.0, 100.0),
        }) as f32
    }

    /// A square of land as Copernicus writes it, only with a single small picture.
    fn square() -> Vec<u8> {
        use std::io::Write;
        let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        for row in 0..600 {
            let lat = 37.0 - (f64::from(row) + 0.25) / 600.0;
            let height = land((lat - 36.1) * 111.195).to_be_bytes();
            let mut line: Vec<u8> = height.iter().flat_map(|byte| [*byte; 600]).collect();
            for index in (1..line.len()).rev() {
                line[index] = line[index].wrapping_sub(line[index - 1]);
            }
            packed.write_all(&line).unwrap();
        }
        let packed = packed.finish().unwrap();
        let tags = [
            (256, 600),
            (257, 600),
            (258, 32),
            (259, 8),
            (317, 3),
            (322, 600),
            (323, 600),
            (324, 200),
            (325, packed.len() as u32),
        ];
        let mut file = b"II*\0\x08\0\0\0\0\0\x0e\0\0\0".to_vec();
        file.extend((tags.len() as u16).to_le_bytes());
        for (tag, value) in tags {
            file.extend((tag as u16).to_le_bytes());
            file.extend([4, 0, 1, 0, 0, 0]);
            file.extend(value.to_le_bytes());
        }
        file.resize(200, 0);
        file.extend(packed);
        file
    }

    impl Transport for Hills {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            let what = request.url.path().rsplit('/').next().unwrap().to_string();
            self.0.lock().unwrap().push(what.clone());
            if request.url.host_str() == Some("copernicus-dem-90m.s3.amazonaws.com") {
                assert_eq!(request.url.query(), None);
                assert!(!request.headers.contains_key("Authorization"));
                return Ok(HttpResponse {
                    status: 206,
                    body: square(),
                });
            }
            let data = match what.as_str() {
                "month_journeys" if request.url.query().unwrap().contains("month=2026-12") => {
                    let trip = |id: &str, from: i64| json!({"journey_id": id, "start_time": from, "end_time": from + 1200, "trip_odometer": 30.0});
                    json!({"detail": [trip("recorded", LONG_S), trip("before_us", LONG_S - DAY_S)]})
                }
                "month_journeys" => return refused("invalid_param"),
                _ => {
                    let point = |i: i64| {
                        let (lat, lng) =
                            nio_fetch::map_coords_to_gcj02(36.1 + i as f64 * 0.25 / 111.195, 117.5);
                        json!({"timestamp": LONG_S + i * 10, "speed": 90.0, "power_consumption": 15, "latitude": lat, "longitude": lng})
                    };
                    json!({
                        "trip_eng": 6.0, "trip_odometer": 30.0,
                        "track": (0..=120).map(point).collect::<Vec<_>>(),
                    })
                }
            };
            let body = json!({"result_code": "success", "data": data});
            Ok(HttpResponse {
                status: 200,
                body: body.to_string().into_bytes(),
            })
        }
    }

    #[tokio::test]
    async fn a_recorded_drive_shows_its_climb_without_bridges_and_tunnels() {
        let dir = std::env::temp_dir().join(format!("nio-climb-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let (from, to) = (LONG_S * 1000, (LONG_S + 1200) * 1000);
        store
            .connection()
            .execute(
                "INSERT INTO drives (id, profile, vehicle_id, start_at, end_at, distance_km, duration_min)
                 VALUES ('d', 'p', 'a', ?1, ?2, 30, 20)",
                [from, to],
            )
            .unwrap();
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
        }))
        .unwrap();
        let (nio, cars) = (Hills(Default::default()), ["a".to_string()]);
        let (slow, cancel) = (AtomicUsize::new(usize::MAX), AtomicBool::new(false));
        let now = (LONG_S + 3 * DAY_S) * 1000;
        let climb = || {
            let trip = store.trip_of_drive("p", "a", from, to).unwrap().unwrap();
            trip.reading.climb
        };
        // Switched off at first: the trips read meanwhile get it later.
        read_trips(
            &nio,
            &store,
            login.clone(),
            &cars,
            None,
            &slow,
            &cancel,
            now,
        )
        .await;
        assert_eq!(climb(), None);
        for now in [now + 1, now + 2] {
            let land = Some(dir.join("terrain"));
            read_trips(
                &nio,
                &store,
                login.clone(),
                &cars,
                land,
                &slow,
                &cancel,
                now,
            )
            .await;
        }

        let climb = climb().unwrap();
        let near = |value: i64, wanted: i64| (value - wanted).abs() <= 15;
        assert!(near(climb.up, 200) && near(climb.down, 100), "{climb:?}");
        assert!(
            near(climb.lowest, 100) && near(climb.highest, 300),
            "{climb:?}"
        );
        let asked = nio.0.lock().unwrap();
        let times = |what: &str| asked.iter().filter(|name| name.contains(what)).count();
        assert_eq!((times("recorded"), times("before_us")), (1, 1));
        assert_eq!(times("N36_00_E117_00"), 1, "each square once");
        // The trip from before this app has it too, and the drive the same points as NIO.
        let way = store.earlier_positions("p", "a", "nio-before_us").unwrap();
        let way = way.unwrap();
        assert_eq!((way[60].speed, way[60].power), (Some(90.0), Some(15.0)));
        assert!(way.iter().all(|point| point.height.is_some()));
        let drive = store.list_drives("p", "a", None).unwrap().remove(0);
        assert_eq!(store.track_of_drive("p", "a", &drive).unwrap(), way);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Two trips of a day. Those in `.0` come without a track, `.1` counts how many were opened.
    struct Forgetful(std::sync::Mutex<Vec<&'static str>>, AtomicUsize);

    impl Transport for Forgetful {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            let what = request.url.path().rsplit('/').next().unwrap().to_string();
            let data = match what.as_str() {
                "month_journeys" if request.url.query().unwrap().contains("month=2026-12") => {
                    let trip = |id: &str, from: i64| json!({"journey_id": id, "start_time": from, "end_time": from + 600, "trip_odometer": 9.0});
                    json!({"detail": [trip("one", LONG_S), trip("two", LONG_S + 3600)]})
                }
                "one" | "two" => {
                    let bare = self.0.lock().unwrap().contains(&what.as_str());
                    self.1.fetch_add(1, Ordering::Relaxed);
                    let point = |i: i64| json!({"timestamp": LONG_S + i * 10, "speed": 54.0, "power_consumption": 9, "latitude": 31.2 + i as f64 * 0.001, "longitude": 121.5});
                    let points = if bare { 0 } else { 60 };
                    json!({"trip_eng": 1.5, "a_new_field": 7, "track": (0..points).map(point).collect::<Vec<_>>()})
                }
                _ => return refused("invalid_param"),
            };
            let body = json!({"result_code": "success", "data": data});
            Ok(HttpResponse {
                status: 200,
                body: body.to_string().into_bytes(),
            })
        }
    }

    #[tokio::test]
    async fn an_answer_is_kept_whole_and_nio_is_not_asked_again() {
        let dir = std::env::temp_dir().join(format!("nio-answers-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
        }))
        .unwrap();
        let nio = Forgetful(vec!["two"].into(), 0.into());
        let (slow, cancel) = (AtomicUsize::new(usize::MAX), AtomicBool::new(false));
        let cars = ["a".to_string()];
        let read = async |at: i64| {
            let before = nio.1.load(Ordering::Relaxed);
            let login = login.clone();
            read_trips(&nio, &store, login, &cars, None, &slow, &cancel, at).await;
            nio.1.load(Ordering::Relaxed) - before
        };
        let points = |id: &str| {
            let way = store.earlier_positions("p", "a", id).unwrap().unwrap();
            way.iter().filter(|point| point.speed.is_some()).count()
        };
        let now = (LONG_S + 3 * DAY_S) * 1000;
        assert_eq!(read(now).await, 2);
        assert_eq!((points("nio-one"), points("nio-two")), (60, 0));
        let kept = TripAnswers::beside(&store).unwrap();
        let end = (LONG_S + 600) * 1000;
        let answer = kept.answer("p", "a", "one", end, now).unwrap().unwrap();
        assert_eq!(
            (&answer["a_new_field"], &answer["track"][59]["speed"]),
            (&json!(7), &json!(54.0))
        );

        // The app was updated and wants more of each trip than is in the tables.
        let forget = "UPDATE trip_energy SET route = json_remove(route, '$.pace')";
        store.connection().execute(forget, []).unwrap();
        assert_eq!(read(now + MINUTE_MS).await, 0, "from what is kept");
        assert_eq!(points("nio-one"), 60);

        // NIO forgot the track of the second trip, and has it a day later. It loses that of the
        // first one, which changes nothing here.
        *nio.0.lock().unwrap() = vec!["one"];
        assert_eq!(read(now + DAY_MS).await, 1);
        assert_eq!((points("nio-one"), points("nio-two")), (60, 60));
        assert_eq!(read(now + 2 * DAY_MS).await, 0);

        // From before answers were kept: asked for once more, and what is shown stays.
        drop(kept);
        for file in [
            "trip-answers.db",
            "trip-answers.db-wal",
            "trip-answers.db-shm",
        ] {
            let _ = std::fs::remove_file(dir.join(file));
        }
        for (day, asked) in [(3, 2), (4, 1), (5, 1), (6, 0)] {
            assert_eq!(read(now + day * DAY_MS).await, asked, "day {day}");
            assert_eq!((points("nio-one"), points("nio-two")), (60, 60));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Four trips the owner joined: two before midnight, and after short stops two in the morning.
    /// In seconds after `LONG_S`, minutes and km.
    const JOINED: [(i64, i64, f64); 4] = [
        (32_040, 200, 350.0),
        (47_940, 180, 360.0),
        (60_000, 180, 300.0),
        (72_000, 200, 330.0),
    ];

    struct Joined;

    impl Transport for Joined {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            let what = request.url.path().rsplit('/').next().unwrap().to_string();
            let query: HashMap<_, _> = request.url.query_pairs().into_owned().collect();
            let month = query.get("month").cloned().unwrap_or_default();
            let whole = json!({
                "journey_id": "whole", "start_time": LONG_S + JOINED[0].0,
                "end_time": LONG_S + 84_000, "trip_odometer": 1340.0,
            });
            let data = match (what.as_str(), month.as_str()) {
                ("month_journeys", "2026-12") => json!({"detail": [whole]}),
                ("month_journeys", _) => json!({"detail": []}),
                ("whole", _) => {
                    let (mut track, mut lat) = (Vec::new(), 27.0);
                    for (from, minutes, km) in JOINED {
                        for minute in 0..=minutes {
                            let gone = km / 111.0 * minute as f64 / minutes as f64;
                            track.push(json!({
                                "timestamp": LONG_S + from + minute * 60, "speed": 110.0,
                                "power_consumption": 20.0, "latitude": lat + gone, "longitude": 104.0,
                            }));
                        }
                        lat += km / 111.0;
                    }
                    let trips = JOINED.iter().map(|(from, minutes, km)| {
                        json!({
                            "journey_id": format!("part-{from}"), "start_time": LONG_S + from,
                            "journey_duration_by_minutes": minutes, "trip_odometer": km,
                            "end_location": {"province": "示例省", "city": "示例市", "poi": from.to_string()},
                        })
                    });
                    json!({
                        "is_comb": true, "atom_trips_size": 4, "atom_trips": trips.collect::<Vec<_>>(),
                        "trip_odometer": 1340.0, "trip_eng": 300.0, "track": track,
                    })
                }
                _ => json!({"daily": []}),
            };
            let body = json!({"result_code": "success", "data": data});
            Ok(HttpResponse {
                status: 200,
                body: body.to_string().into_bytes(),
            })
        }
    }

    /// Issue #233: the car stopped for less than half an hour, so the night and the next morning
    /// counted for the day before.
    #[tokio::test]
    async fn a_joined_trip_counts_like_the_trips_it_was_made_of() {
        let dir = std::env::temp_dir().join(format!("nio-joined-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
        }))
        .unwrap();
        let (slow, cancel) = (AtomicUsize::new(usize::MAX), AtomicBool::new(false));
        let now = (LONG_S + 3 * DAY_S) * 1000;
        let cars = ["a".to_string()];
        read_trips(&Joined, &store, login, &cars, None, &slow, &cancel, now).await;
        let days = store.vehicle_statistics("p", "a", now).unwrap().days;
        let days: Vec<_> = days
            .iter()
            .map(|day| (day.day.as_str(), day.drive_distance_km, day.drive_count))
            .collect();
        let expected = [("2026-12-02", 710.0, 2), ("2026-12-03", 630.0, 2)];
        assert_eq!(days, expected);
        let drives = store.labelled_earlier_drives("p", "a").unwrap();
        assert_eq!(drives.len(), 1, "still one trip in the list");
        let first = drives[0].legs[0].end_address.as_deref();
        assert_eq!(first, Some("示例省示例市32040"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Answers like the trip gateways of ONVO and Firefly, and records the app id and path it was
    /// asked with.
    struct Gateway(std::sync::Mutex<Vec<String>>);

    impl Transport for Gateway {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            let query: HashMap<_, _> = request.url.query_pairs().into_owned().collect();
            let origin = query
                .get("origin_app_id")
                .map_or("", String::as_str)
                .to_string();
            self.0
                .lock()
                .unwrap()
                .push(format!("{origin} {}", request.url.path()));
            let what = request.url.path().rsplit('/').next().unwrap().to_string();
            let month = query.get("month").map_or("", String::as_str);
            let trip = |id: &str, from: i64, to: i64| json!({"journey_id": id, "start_time": SWAP_S + from * 60, "end_time": SWAP_S + to * 60});
            let data = match (what.as_str(), month) {
                ("month_journeys", "2026-11") => json!({"detail": [trip("leave", 70, 90)]}),
                ("month_journeys", "2026-10") => json!({"detail": [trip("arrive", -40, 2)]}),
                ("month_journeys", "2026-12") => json!({"detail": []}),
                ("leave", _) => {
                    json!({"start_soc": 90, "start_dump_energy": 81.0, "start_odo": 8000.0})
                }
                ("arrive", _) => {
                    json!({"end_soc": 12, "end_dump_energy": 11.0, "end_odo": 8000.0, "trip_odometer": 200.0})
                }
                ("month_detail", _) => json!({"daily": []}),
                ("month_journeys", _) => {
                    let body =
                        json!({"result_code": "invalid_param", "debug_msg": "invalid month"});
                    return Ok(HttpResponse {
                        status: 200,
                        body: body.to_string().into_bytes(),
                    });
                }
                _ => json!({}),
            };
            let body = json!({"result_code": "success", "data": data});
            Ok(HttpResponse {
                status: 200,
                body: body.to_string().into_bytes(),
            })
        }
    }

    #[tokio::test]
    async fn onvo_trips_are_read_through_onvo_gateway_with_its_own_app_id() {
        reads_trips_at("onvo", "1100173 /onvo/moat/2000563/api/1/vehicle/").await;
    }

    #[tokio::test]
    async fn firefly_trips_are_read_through_firefly_gateway_with_its_own_app_id() {
        reads_trips_at("firefly", "1100512 /moat/2001390/api/1/vehicle/").await;
    }

    async fn reads_trips_at(brand: &str, address: &str) {
        let dir =
            std::env::temp_dir().join(format!("nio-{brand}-trips-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
            "brand": brand,
        }))
        .unwrap();
        let order = json!({
            "orderType": "pe_shaman_change", "orderNo": "1", "vehicleId": "a", "priceCash": "105",
            "createTime": SWAP_S, "orderStatus": "100", "orderStatusName": "已完成",
            "resourceAddress": "城北体育中心",
        });
        store.record_orders_to_db("p", &[order], 1).unwrap();
        store.sync_swap_orders_from_db("p", "a", 1).unwrap();
        let gateway = Gateway(Default::default());
        let (slow, cancel) = (AtomicUsize::new(usize::MAX), AtomicBool::new(false));
        let now = (SWAP_S + 5 * DAY_S) * 1000;
        read_trips(
            &gateway,
            &store,
            login,
            &["a".to_string()],
            None,
            &slow,
            &cancel,
            now,
        )
        .await;
        let asked = gateway.0.lock().unwrap();
        // The rent bills are asked on the shared bill gateway; the trips on the brand's own.
        let bills = asked.iter().any(|line| line.ends_with("/v1/app/bill/list"));
        assert!(bills, "{asked:?}");
        let trips: Vec<&String> = asked
            .iter()
            .filter(|line| line.contains("/api/1/vehicle/"))
            .collect();
        assert!(!trips.is_empty());
        assert!(
            trips.iter().all(|line| line.starts_with(address)),
            "{asked:?}"
        );
        let reading = store.swap_archive("p", "a").unwrap().swaps[0]
            .reading
            .unwrap();
        assert_eq!((reading.before.soc, reading.after.soc), (12.0, 90.0));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Turns every question about a car down until it is let in.
    struct Gate(AtomicBool);

    impl Transport for Gate {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            if request.method == "POST" || request.url.path().contains("/equity/") {
                return no_bills();
            }
            if !self.0.load(Ordering::SeqCst) {
                return refused("api_not_accessible");
            }
            let query: HashMap<_, _> = request.url.query_pairs().into_owned().collect();
            let what = request.url.path().rsplit('/').next().unwrap();
            let trip = |id: &str, from: i64| json!({"journey_id": id, "start_time": from, "end_time": from + 1200, "trip_odometer": 20.0});
            let data = match (what, query.get("month").map_or("", String::as_str)) {
                ("month_journeys", "2026-10") => json!({"detail": [trip("october", SWAP_S)]}),
                ("month_journeys", "2026-11") => {
                    json!({"detail": [trip("november", SWAP_S + DAY_S)]})
                }
                ("month_journeys", _) => json!({"detail": []}),
                ("month_detail", _) => json!({"daily": []}),
                _ => json!({"trip_eng": 5.0, "trip_odometer": 20.0}),
            };
            Ok(HttpResponse {
                status: 200,
                body: json!({"result_code": "success", "data": data})
                    .to_string()
                    .into_bytes(),
            })
        }
    }

    #[tokio::test]
    async fn trips_are_all_read_after_nio_refused_for_a_while() {
        let dir = std::env::temp_dir().join(format!("nio-gate-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
        }))
        .unwrap();
        let gate = Gate(AtomicBool::new(false));
        let (slow, cancel) = (AtomicUsize::new(0), AtomicBool::new(false));
        let cars = ["a".to_string()];
        let start = (SWAP_S + 5 * DAY_S) * 1000;
        for minute in 0..4 {
            let now = start + minute * MINUTE_MS;
            read_trips(
                &gate,
                &store,
                login.clone(),
                &cars,
                None,
                &slow,
                &cancel,
                now,
            )
            .await;
        }
        gate.0.store(true, Ordering::SeqCst);
        for minute in 0..3 {
            let now = start + 2 * DAY_MS + minute * MINUTE_MS;
            read_trips(
                &gate,
                &store,
                login.clone(),
                &cars,
                None,
                &slow,
                &cancel,
                now,
            )
            .await;
        }
        for trip in ["october", "november"] {
            assert!(
                store.trip_end("p", "a", trip).unwrap().is_some(),
                "{trip} is missing"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A car driven since August, asked about on 2027-01-02. `refused` are questions that are always
    /// turned down, by how they begin.
    struct Picky {
        refused: &'static [&'static str],
        asked: std::sync::Mutex<Vec<String>>,
    }

    impl Transport for Picky {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            if request.method == "POST" || request.url.path().contains("/equity/") {
                return no_bills();
            }
            let query: HashMap<_, _> = request.url.query_pairs().into_owned().collect();
            let what = request.url.path().rsplit('/').next().unwrap();
            let month = query.get("month").map_or("", String::as_str);
            let question = format!("{what} {month}");
            self.asked.lock().unwrap().push(question.clone());
            if self.refused.iter().any(|begin| question.starts_with(begin)) {
                return refused("permission_denied");
            }
            let trip = |id: String, from: i64| json!({"journey_id": id, "start_time": from, "end_time": from + 1200, "trip_odometer": 20.0});
            let data = match what {
                "month_journeys" => match MIDDLES.iter().find(|(name, _)| *name == month) {
                    // Into the station, and on after the swap.
                    Some((_, day)) => json!({"detail": [
                        trip(format!("to-{month}"), SWAP_S + day * DAY_S - 1080),
                        trip(format!("from-{month}"), SWAP_S + day * DAY_S + 600),
                    ]}),
                    None => json!({"detail": []}),
                },
                "month_detail" => json!({"daily": []}),
                _ => json!({"trip_eng": 5.0, "trip_odometer": 20.0}),
            };
            Ok(HttpResponse {
                status: 200,
                body: json!({"result_code": "success", "data": data})
                    .to_string()
                    .into_bytes(),
            })
        }
    }

    /// The 15th of each month, in days from `SWAP_S`.
    const MIDDLES: [(&str, i64); 5] = [
        ("2026-08", -77),
        ("2026-09", -46),
        ("2026-10", -16),
        ("2026-11", 15),
        ("2026-12", 45),
    ];

    /// The months with a distance after some rounds on two days, with a swap in each of `swaps`.
    async fn months_read(nio: &Picky, swaps: &[&str]) -> Vec<String> {
        let dir = std::env::temp_dir().join(format!("nio-picky-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
            "brand": "onvo",
        }))
        .unwrap();
        let orders = MIDDLES.iter().filter(|(month, _)| swaps.contains(month));
        let orders = orders.map(|(month, day)| json!({
            "orderType": "pe_shaman_change", "orderNo": month, "vehicleId": "a", "priceCash": "80",
            "createTime": SWAP_S + day * DAY_S, "orderStatus": "100", "orderStatusName": "已完成",
            "resourceAddress": "城北体育中心",
        }));
        let orders: Vec<_> = orders.collect();
        store.record_orders_to_db("p", &orders, 1).unwrap();
        store.sync_swap_orders_from_db("p", "a", 1).unwrap();
        let (slow, cancel) = (AtomicUsize::new(0), AtomicBool::new(false));
        let cars = ["a".to_string()];
        let start = (SWAP_S + 63 * DAY_S) * 1000;
        for day in 0..2 {
            for minute in 0..4 {
                let now = start + day * (DAY_MS + MINUTE_MS * 10) + minute * MINUTE_MS;
                let login = login.clone();
                read_trips(nio, &store, login, &cars, None, &slow, &cancel, now).await;
            }
        }
        let stats = store.vehicle_statistics("p", "a", start).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        let driven = stats
            .months
            .into_iter()
            .filter(|row| row.drive_distance_km > 0.0);
        driven.map(|row| row.month).collect()
    }

    #[tokio::test]
    async fn one_refusal_does_not_hide_the_older_months() {
        let all = MIDDLES.map(|(month, _)| month);
        let mut found = Vec::new();
        for (refused, swaps, wanted) in [
            // Nothing is turned down.
            (&[][..], &all[..], &all[..]),
            // The monthly reports, which the pages of ONVO never ask for.
            (&["month_detail"], &["2026-10", "2026-11", "2026-12"], &all),
            (&["month_detail"], &[], &all),
            // One trip next to a swap.
            (&["to-2026-10"], &["2026-10", "2026-12"], &all),
            // A month in the middle, with and without swaps.
            (
                &["month_journeys 2026-09"],
                &[],
                &["2026-08", "2026-10", "2026-11", "2026-12"],
            ),
            (
                &["month_journeys 2026-09"],
                &all,
                &["2026-08", "2026-10", "2026-11", "2026-12"],
            ),
        ] {
            let nio = Picky {
                refused,
                asked: Default::default(),
            };
            let months = months_read(&nio, swaps).await;
            let asked = nio.asked.lock().unwrap().len();
            found.push((months == wanted, asked, months));
        }
        let right = |(same, asked, _): &(bool, usize, Vec<String>)| *same && *asked < 60;
        assert!(found.iter().all(right), "{found:#?}");
    }
}
