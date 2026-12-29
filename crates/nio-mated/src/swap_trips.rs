//! Reads what each swap put into the car. NIO records every trip with the energy left at its start
//! and end; the trips before and after a swap show both batteries. The addresses are those of the
//! trip pages in NIO's app, read with the login. Nothing about where the car went is kept.

use nio_auth::{SavedLogin, SessionMachine};
use nio_core::{local_day_key, DAY_MS, SHANGHAI_OFFSET_MS};
use nio_fetch::{SessionClient, Transport};
use nio_store::swap_readings::{Charge, DayUse, SwapReading};
use nio_store::Store;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use url::Url;

use crate::fetch::NoRenewer;

const BASE_URL: &str = "https://gateway-front-external.nio.com/moat/1100461/api/1/vehicle/";
/// The number under which this login was made, see `login.rs`.
const APP_ID: &str = "1100518";
const USER_AGENT: &str = "NIO-Mate (+https://github.com/icekale/nio-mate)";
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 1000 });
/// A round comes every ten minutes; a few years of swaps take some rounds.
const MAX_PER_ROUND: usize = 60;
const MINUTE_MS: i64 = 60_000;
/// The order is made while driving in: the trip ends about two minutes later.
const ARRIVAL_MS: i64 = 2 * MINUTE_MS;
const NEAR_MS: i64 = 45 * MINUTE_MS;

enum Stop {
    /// No connection, or enough for this round: the rest follows the next time.
    Later,
    /// NIO does not show the trips of this car, for example to someone who only drives it.
    Refused,
}

/// Newest first. A car that fails is left for the next time.
pub(crate) async fn read_swaps(
    transport: &impl Transport,
    store: &Store,
    login: SavedLogin,
    cars: &[String],
    cancel: &AtomicBool,
    now: i64,
) {
    let profile = login.profile.clone();
    let mut machine = SessionMachine::new();
    machine.restore(Some(login.clone()), now);
    let mut reader = Reader {
        client: SessionClient {
            machine: &mut machine,
            transport,
            now_ms: now,
        },
        user: login.user_id,
        cancel,
        left: MAX_PER_ROUND,
        trips: HashMap::new(),
    };
    for car in cars {
        if let Err(Stop::Refused) = read_car(&mut reader, store, &profile, car, now).await {
            let _ = store.save_swaps_refused(&profile, car, now);
        }
    }
}

async fn read_car<T: Transport>(
    reader: &mut Reader<'_, T>,
    store: &Store,
    profile: &str,
    car: &str,
    now: i64,
) -> Result<(), Stop> {
    for start_at in store.unread_swaps(profile, car, now).unwrap_or_default() {
        let reading = reader.swap(car, start_at).await?;
        let _ = store.save_swap_reading(profile, car, start_at, reading, now);
    }
    for month in store.unread_months(profile, car, now).unwrap_or_default() {
        let days = reader.month_use(car, &month).await?;
        let _ = store.save_month_use(profile, car, &month, days, now);
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct Trip {
    id: String,
    start: i64,
    end: i64,
}

struct Reader<'a, T: Transport> {
    client: SessionClient<'a, T>,
    user: String,
    cancel: &'a AtomicBool,
    left: usize,
    trips: HashMap<(String, String), Vec<Trip>>,
}

impl<T: Transport> Reader<'_, T> {
    /// `None` when NIO has nothing at that address, such as a month too long ago.
    async fn get(&mut self, path: &str, month: Option<&str>) -> Result<Option<Value>, Stop> {
        if self.left == 0 || self.cancel.load(Ordering::Relaxed) {
            return Err(Stop::Later);
        }
        if self.left < MAX_PER_ROUND {
            tokio::time::sleep(PAUSE).await;
        }
        self.left -= 1;
        let mut url = Url::parse(&format!("{BASE_URL}{path}")).map_err(|_| Stop::Later)?;
        {
            let mut query = url.query_pairs_mut();
            query
                .append_pair("origin_app_id", APP_ID)
                .append_pair("token_app_id", APP_ID)
                .append_pair("account_id", &self.user)
                .append_pair("lang", "zh-CN")
                .append_pair("region", "cn")
                .append_pair("hash_type", "sha256");
            if let Some(month) = month {
                query.append_pair("month", month);
            }
        }
        let headers = [("Accept", "application/json"), ("User-Agent", USER_AGENT)];
        let headers = BTreeMap::from(headers.map(|(key, value)| (key.into(), value.into())));
        let (_, body) = self
            .client
            .fetch(url.as_str(), "GET", &headers, None, &mut NoRenewer)
            .await
            .map_err(|_| Stop::Later)?;
        let mut body = body.ok_or(Stop::Later)?;
        match body["result_code"].as_str() {
            Some("success") => Ok(Some(body["data"].take())),
            Some("resource_not_found") => Ok(None),
            // The same code also means that the login does not fit, which says nothing about the swap.
            Some("invalid_param") if body["debug_msg"] == "invalid month" => Ok(None),
            // The login has expired; it is checked elsewhere.
            Some("auth_failed") | None => Err(Stop::Later),
            _ => Err(Stop::Refused),
        }
    }

    async fn month_trips(&mut self, car: &str, month: &str) -> Result<Vec<Trip>, Stop> {
        let key = (car.to_string(), month.to_string());
        if let Some(trips) = self.trips.get(&key) {
            return Ok(trips.clone());
        }
        let path = format!("{car}/journey_merge/month_journeys");
        let data = self.get(&path, Some(month)).await?.unwrap_or_default();
        let trips: Vec<Trip> = data["detail"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|trip| {
                Some(Trip {
                    id: text(&trip["journey_id"])?,
                    start: time_ms(&trip["start_time"])?,
                    end: time_ms(&trip["end_time"])?,
                })
            })
            .collect();
        self.trips.insert(key, trips.clone());
        Ok(trips)
    }

    async fn swap(&mut self, car: &str, start_at: i64) -> Result<Option<SwapReading>, Stop> {
        let month = |at: i64| local_day_key(at, SHANGHAI_OFFSET_MS)[..7].to_string();
        let mut trips = self.month_trips(car, &month(start_at)).await?;
        for near in [start_at - DAY_MS, start_at + DAY_MS] {
            if month(near) != month(start_at) {
                trips.extend(self.month_trips(car, &month(near)).await?);
            }
        }
        let Some((before, after)) = around(trips, start_at) else {
            return Ok(None);
        };
        let before = self
            .get(&format!("{car}/journey_merge/{before}"), None)
            .await?;
        let after = self
            .get(&format!("{car}/journey_merge/{after}"), None)
            .await?;
        let (Some(before), Some(after)) = (before, after) else {
            return Ok(None);
        };
        let charge = |trip: &Value, side: &str| {
            Some(Charge {
                soc: trip[format!("{side}_soc")].as_f64()?,
                kwh: trip[format!("{side}_dump_energy")].as_f64()?,
            })
        };
        let arrival = DayUse {
            km: before["trip_odometer"].as_f64().unwrap_or(0.0),
            kwh: before["trip_eng"].as_f64().unwrap_or(0.0),
        };
        Ok(charge(&before, "end")
            .zip(charge(&after, "start"))
            .zip(after["start_odo"].as_f64())
            .map(|((before, after), odometer_km)| SwapReading {
                before,
                after,
                odometer_km,
                arrival,
            }))
    }

    async fn month_use(
        &mut self,
        car: &str,
        month: &str,
    ) -> Result<BTreeMap<String, DayUse>, Stop> {
        let path = format!("{car}/month_detail");
        let data = self.get(&path, Some(month)).await?.unwrap_or_default();
        let days = data["daily"].as_array().into_iter().flatten();
        Ok(days
            .filter_map(|day| {
                let used = DayUse {
                    km: day["mileage"].as_f64()?,
                    kwh: day["energy"].as_f64()?,
                };
                let name = day["date"].as_str()?;
                (name.starts_with(month) && used != DayUse::default())
                    .then(|| (name.to_string(), used))
            })
            .collect())
    }
}

/// The trip that ends at the station and the one that leaves it.
fn around(mut trips: Vec<Trip>, start_at: i64) -> Option<(String, String)> {
    trips.sort_by_key(|trip| trip.start);
    let off = |trip: &Trip| (trip.end - start_at - ARRIVAL_MS).abs();
    let index = (0..trips.len()).min_by_key(|index| off(&trips[*index]))?;
    let (before, after) = (&trips[index], trips.get(index + 1)?);
    (off(before) <= NEAR_MS && after.start - before.end <= DAY_MS)
        .then(|| (before.id.clone(), after.id.clone()))
}

fn text(value: &Value) -> Option<String> {
    let text = value
        .as_str()
        .map(str::to_string)
        .or_else(|| value.as_i64().map(|id| id.to_string()))?;
    (!text.is_empty()).then_some(text)
}

fn time_ms(value: &Value) -> Option<i64> {
    let at = value.as_i64()?;
    Some(if at < 100_000_000_000 { at * 1000 } else { at })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nio_fetch::{HttpRequest, HttpResponse};
    use serde_json::json;

    const DAY_S: i64 = 86_400;
    /// 2026-10-31 23:00 in Shanghai: the car leaves the station in the next month.
    const SWAP_S: i64 = 1_793_458_800;

    struct Nio(std::sync::Mutex<Vec<String>>);

    impl Transport for Nio {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            assert_eq!(request.method, "GET");
            if request.url.path().contains("/borrowed/") {
                self.0.lock().unwrap().push("borrowed".to_string());
                return refused("no_permission");
            }
            let query: HashMap<_, _> = request.url.query_pairs().into_owned().collect();
            let what = request.url.path().rsplit('/').next().unwrap().to_string();
            let month = query.get("month").map_or("", String::as_str);
            self.0.lock().unwrap().push(format!("{what} {month}"));
            let trip = |id: &str, from: i64, to: i64| json!({"journey_id": id, "start_time": SWAP_S + from * 60, "end_time": SWAP_S + to * 60});
            let data = match (what.as_str(), month) {
                ("month_journeys", "2026-10") => json!({"detail": [
                    trip("arrive", -40, 2), trip("earlier", -90, -45),
                ]}),
                ("month_journeys", "2026-11") => json!({"detail": [trip("leave", 70, 90)]}),
                ("month_journeys", _) => return refused("invalid_param"),
                ("arrive", _) => json!({
                    "end_soc": 12, "end_dump_energy": 11.0, "end_odo": 8000.0,
                    "trip_odometer": 200.0, "trip_eng": 50.0,
                }),
                ("leave", _) => json!({
                    "start_soc": 90, "start_dump_energy": 81.0, "start_odo": 8000.0,
                    "start_location": {"address": "somewhere"},
                }),
                ("month_detail", month) => json!({"daily": [
                    {"date": format!("{month}-01"), "mileage": 40, "energy": 8.0},
                    {"date": format!("{month}-02"), "mileage": 0, "energy": 0},
                ]}),
                _ => return refused("internal_error"),
            };
            let body = json!({"result_code": "success", "data": data});
            Ok(HttpResponse {
                status: 200,
                body: body.to_string().into_bytes(),
            })
        }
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
        let cancel = AtomicBool::new(false);
        let now = (SWAP_S + 5 * DAY_S) * 1000;
        for now in [now, now + 1] {
            read_swaps(&nio, &store, login.clone(), &cars, &cancel, now).await;
        }

        let archive = store.swap_archive("p", "a").unwrap();
        assert_eq!(archive.swaps[0].reading, None);
        let reading = archive.swaps[1].reading.unwrap();
        assert_eq!((reading.before.soc, reading.before.kwh), (12.0, 11.0));
        assert_eq!((reading.after.soc, reading.after.kwh), (90.0, 81.0));
        assert_eq!((reading.odometer_km, reading.arrival.km), (8000.0, 200.0));
        assert_eq!(archive.days.len(), 4, "one day of August to November");
        assert_eq!(archive.days["2026-11-01"].km, 40.0);
        let asked = nio.0.lock().unwrap();
        // A car whose trips NIO does not show neither stops the others nor is asked again at once.
        assert_eq!(asked.iter().filter(|what| *what == "borrowed").count(), 1);
        assert_eq!(asked.len(), 1 + 9, "each address once: {asked:?}");
        let saved = store.read_document("p", "a", "swap_readings").unwrap();
        assert!(!saved.unwrap().to_string().contains("somewhere"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
