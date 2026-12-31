//! How warm it was on the trips this app did not record, from the public weather archive of
//! Open-Meteo. A question names a spot rounded to about 10 km and a whole month, and nothing about
//! the car or the trip.

use nio_core::{day_bounds_from_key, local_day_key, shift_month, DAY_MS};
use nio_fetch::{HttpRequest, Transport};
use nio_store::Store;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use url::Url;

use crate::nio_trips::Next;

const ARCHIVE_URL: &str = "https://archive-api.open-meteo.com/v1/archive";
const USER_AGENT: &str = "NIO-Mate (+https://github.com/icekale/nio-mate)";
/// Up to 600 questions a minute are allowed; three years of trips take a few hundred.
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 300 });
const HOUR_MS: i64 = 60 * 60 * 1000;

/// Tenths of a degree north and east, and the month in GMT.
type Spot = (i64, i64, String);

struct Weather<'a, T: Transport> {
    transport: &'a T,
    now: i64,
    /// The temperature of every hour of the month.
    months: HashMap<Spot, Vec<Option<f64>>>,
}

impl<T: Transport> Weather<'_, T> {
    /// In °C, `None` when the archive does not have it.
    async fn at(&mut self, (lat, lng): (f64, f64), at: i64) -> Result<Option<f64>, String> {
        let tenths = |degrees: f64| (degrees * 10.0).round() as i64;
        let month = local_day_key(at, 0)[..7].to_string();
        let (first, _) = day_bounds_from_key(&format!("{month}-01"), 0).ok_or("no such month")?;
        let spot = (tenths(lat), tenths(lng), month);
        if !self.months.contains_key(&spot) {
            let hours = self.load(&spot, first).await?;
            self.months.insert(spot.clone(), hours);
        }
        let hours = &self.months[&spot];
        let hour = ((at - first + HOUR_MS / 2) / HOUR_MS) as usize;
        Ok(hours.get(hour).or(hours.last()).copied().flatten())
    }

    async fn load(
        &self,
        (north, east, month): &Spot,
        first: i64,
    ) -> Result<Vec<Option<f64>>, String> {
        tokio::time::sleep(PAUSE).await;
        let next = shift_month(month, 1).ok_or("no such month")?;
        let (next, _) = day_bounds_from_key(&format!("{next}-01"), 0).ok_or("no such month")?;
        // It refuses days to come.
        let last = (next - DAY_MS).min(self.now);
        let mut url = Url::parse(ARCHIVE_URL).map_err(|err| err.to_string())?;
        url.query_pairs_mut()
            .append_pair("latitude", &(*north as f64 / 10.0).to_string())
            .append_pair("longitude", &(*east as f64 / 10.0).to_string())
            .append_pair("start_date", &local_day_key(first, 0))
            .append_pair("end_date", &local_day_key(last, 0))
            .append_pair("hourly", "temperature_2m")
            .append_pair("timezone", "GMT");
        let response = self
            .transport
            .send(HttpRequest {
                url,
                method: "GET".to_string(),
                headers: BTreeMap::from([("User-Agent".to_string(), USER_AGENT.to_string())]),
                body: None,
            })
            .await?;
        match response.status {
            200 => {}
            // It does not know this spot or time; the other trips can still be asked for.
            400 => return Ok(Vec::new()),
            status => return Err(format!("HTTP {status}")),
        }
        let body = response.json().ok_or("not JSON")?;
        let hours = body["hourly"]["temperature_2m"].as_array();
        let hours = hours.ok_or("no temperatures")?;
        Ok(hours.iter().map(|value| value.as_f64()).collect())
    }
}

/// The cars of which it is known where all their trips went, so that a month is asked for once and
/// not again for every trip that turns up. Speed and power, which take longer, are not needed.
pub(crate) fn cars_to_ask_for(
    store: &Store,
    profile: &str,
    cars: &[String],
    next: Next,
) -> Vec<String> {
    let ready = |car: &&String| match next {
        Next::Later | Next::Slowly => true,
        // The connection is not good enough.
        Next::Soon => false,
        Next::Now => store
            .keeper(profile, car)
            .and_then(|keeper| store.unmapped_trips(&keeper, car))
            .is_ok_and(|left| left == 0),
    };
    cars.iter().filter(ready).cloned().collect()
}

/// The newest trips first. When something is missing, it is asked for again later.
pub(crate) async fn read_weather(
    transport: &impl Transport,
    store: &Store,
    profile: &str,
    cars: &[String],
    cancel: &AtomicBool,
    now: i64,
) {
    let mut weather = Weather {
        transport,
        now,
        months: HashMap::new(),
    };
    for car in cars {
        let Ok(keeper) = store.keeper(profile, car) else {
            continue;
        };
        let Ok(trips) = store.trips_without_weather(&keeper, car, now) else {
            continue;
        };
        let mut unknown = false;
        for trip in trips {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let ends = async {
                let start = weather.at(trip.start, trip.start_at).await?;
                Ok::<_, String>([start, weather.at(trip.end, trip.end_at).await?])
            };
            let known: Vec<f64> = match ends.await {
                Ok(ends) => ends.into_iter().flatten().collect(),
                Err(message) => {
                    eprintln!("[nio-mated] 历史天气读取失败: {message}");
                    for car in cars {
                        if let Ok(keeper) = store.keeper(profile, car) {
                            let _ = store.save_weather_again(&keeper, car, now + HOUR_MS, now);
                        }
                    }
                    return;
                }
            };
            if known.is_empty() {
                unknown = true;
                continue;
            }
            let mean = known.iter().sum::<f64>() / known.len() as f64;
            let _ = store.save_trip_weather(&keeper, car, &trip.id, mean);
        }
        if unknown {
            let _ = store.save_weather_again(&keeper, car, now + DAY_MS, now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nio_fetch::HttpResponse;
    use nio_store::trip_energy::ListedTrip;
    use nio_store::trip_routes::TripRoute;
    use serde_json::json;

    /// 2026-11-30 23:40 GMT: the trip ends in the next month.
    const LATE: i64 = 1_796_082_000_000;
    const MINUTE: i64 = 60_000;

    /// As warm as the hour of the month; out of order while `.1` is set.
    struct Archive(std::sync::Mutex<Vec<String>>, AtomicBool);

    impl Transport for Archive {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            assert_eq!(request.url.host_str(), Some("archive-api.open-meteo.com"));
            assert_eq!(request.headers.keys().collect::<Vec<_>>(), ["User-Agent"]);
            self.0
                .lock()
                .unwrap()
                .push(request.url.query().unwrap_or_default().to_string());
            let hours: Vec<_> = (0..30 * 24).collect();
            Ok(HttpResponse {
                status: if self.1.load(Ordering::Relaxed) {
                    503
                } else {
                    200
                },
                body: json!({"hourly": {"temperature_2m": hours}})
                    .to_string()
                    .into_bytes(),
            })
        }
    }

    #[tokio::test]
    async fn an_earlier_trip_gets_the_weather_without_telling_where_it_went() {
        let dir = std::env::temp_dir().join(format!("nio-weather-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let trip = |id: &str, start_at: i64| ListedTrip {
            id: id.to_string(),
            start_at,
            end_at: start_at + 40 * MINUTE,
            distance_km: 30.0,
        };
        let listed = [trip("late", LATE), trip("noon", LATE - 11 * HOUR_MS)];
        store
            .save_trip_list("p", "a", "2026-11", &listed, LATE)
            .unwrap();
        for trip in &listed {
            let points = [
                (trip.start_at, 31.23456, 121.45678),
                (trip.end_at, 31.19999, 121.54321),
            ];
            let route = TripRoute::new(&points, None, None);
            store
                .save_trip_route("p", "a", &trip.id, route.as_ref())
                .unwrap();
        }
        let archive = Archive(Default::default(), AtomicBool::new(true));
        let cars = ["a".to_string()];
        // Their speed is still to be read, which the weather does not need to wait for.
        assert_eq!(store.unread_trips("p", "a", LATE).unwrap().len(), 2);
        assert_eq!(cars_to_ask_for(&store, "p", &cars, Next::Now), cars);
        let go = AtomicBool::new(false);
        let read = async |at: i64| {
            read_weather(&archive, &store, "p", &cars, &go, at).await;
            let drives = store.earlier_drives("p", "a").unwrap();
            let asked = std::mem::take(&mut *archive.0.lock().unwrap());
            let shown: Vec<_> = drives.iter().map(|drive| drive.outside_temp_avg).collect();
            (shown, asked)
        };
        let now = LATE + 2 * DAY_MS;
        assert_eq!(read(now).await.0, [None, None]);
        archive.1.store(false, Ordering::Relaxed);
        assert_eq!(read(now + MINUTE).await.1.len(), 0, "not at once again");

        let (shown, asked) = read(now + HOUR_MS).await;
        // The first between the last hour of November and the first of December.
        assert_eq!(shown, [Some(359.5), Some(709.0)]);
        let spot = "latitude=31.2&longitude=121.5";
        assert_eq!(
            asked,
            [
                format!("{spot}&start_date=2026-11-01&end_date=2026-11-30&hourly=temperature_2m&timezone=GMT"),
                format!("{spot}&start_date=2026-12-01&end_date=2026-12-03&hourly=temperature_2m&timezone=GMT"),
            ]
        );
        assert_eq!(read(now + DAY_MS).await.1.len(), 0, "each trip once");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
