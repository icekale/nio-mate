//! Reads what 95 petrol costs in every province, from the public table of Eastmoney
//! (<https://data.eastmoney.com/cjsj/oil_default.html>). It is always the whole table: the request
//! says nothing about the car or where it is.

use nio_fetch::{HttpRequest, Transport};
use nio_store::fuel_prices::ProvincePrice;
use nio_store::Store;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use url::Url;

/// Newest first. A page has the last 16 changes of all 31 provinces, about eight months.
const PRICES_URL: &str = "https://datacenter-web.eastmoney.com/api/data/v1/get?reportName=RPTA_WEB_YJ_JH&columns=CITYNAME,DIM_DATE,V95&pageSize=500&sortColumns=DIM_DATE,CITYNAME&sortTypes=-1,1&source=WEB";
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 1000 });
/// The table goes back to 2000 and had 15 pages at the end of 2026.
const MAX_PAGES: usize = 20;

/// Once a day; an hour later when it fails. The prices read before stay in use meanwhile.
pub(crate) async fn read_fuel_prices(
    transport: &impl Transport,
    store: &Store,
    cancel: &AtomicBool,
    now: i64,
) {
    let Ok(Some(since)) = store.fuel_prices_wanted(now) else {
        return;
    };
    let mut prices: Vec<ProvincePrice> = Vec::new();
    for page in 1..=MAX_PAGES {
        if page > 1 {
            tokio::time::sleep(PAUSE).await;
        }
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let Ok(rows) = read_page(transport, page).await else {
            // Half a table would look complete the next time.
            prices.clear();
            break;
        };
        let last = rows.is_empty();
        prices.extend(rows);
        // A page can end in the middle of a day: that day is complete once an older one follows.
        let mut days: Vec<&String> = prices.iter().map(|row| &row.from).collect();
        days.dedup();
        if last || days.iter().filter(|day| ***day <= since).count() > 1 {
            break;
        }
    }
    let _ = store.save_fuel_prices(&prices, now);
}

async fn read_page(transport: &impl Transport, page: usize) -> Result<Vec<ProvincePrice>, String> {
    let mut url = Url::parse(PRICES_URL).map_err(|err| err.to_string())?;
    url.query_pairs_mut()
        .append_pair("pageNumber", &page.to_string());
    let headers = [
        ("Accept", "application/json"),
        (
            "User-Agent",
            "NIO-Mate (+https://github.com/icekale/nio-mate)",
        ),
    ];
    let response = transport
        .send(HttpRequest {
            url,
            method: "GET".to_string(),
            headers: BTreeMap::from(headers.map(|(key, value)| (key.into(), value.into()))),
            body: None,
        })
        .await?;
    let body = response.json().ok_or("not JSON")?;
    // Past the last page it answers with this code and no result.
    if body["code"] == 9201 && page > 1 {
        return Ok(Vec::new());
    }
    let rows = body["result"]["data"].as_array().ok_or("no prices")?;
    let prices: Vec<ProvincePrice> = rows.iter().filter_map(price_of).collect();
    if prices.is_empty() {
        return Err("no prices".to_string());
    }
    Ok(prices)
}

fn price_of(row: &Value) -> Option<ProvincePrice> {
    let from = row["DIM_DATE"].as_str()?.get(..10)?;
    nio_core::day_bounds_from_key(from, 0)?;
    let province = row["CITYNAME"].as_str().filter(|name| !name.is_empty())?;
    let price = row["V95"]
        .as_f64()
        .filter(|price| (1.0..=50.0).contains(price))?;
    Some(ProvincePrice {
        province: province.to_string(),
        from: from.to_string(),
        price,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nio_fetch::HttpResponse;
    use nio_store::fuel_prices::PriceFrom;
    use serde_json::json;
    use std::sync::atomic::AtomicUsize;

    /// 2026-06-20 10:00 in Shanghai.
    const NOW: i64 = 1_781_920_800_000;
    const HOUR: i64 = 60 * 60 * 1000;

    /// The second page starts in the middle of 1 June.
    struct Table(AtomicUsize, AtomicBool);

    impl Transport for Table {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            self.0.fetch_add(1, Ordering::Relaxed);
            if self.1.load(Ordering::Relaxed) {
                return Err("offline".to_string());
            }
            let row = |name: &str, day: &str, price: f64| json!({"CITYNAME": name, "DIM_DATE": format!("{day} 00:00:00"), "V95": price});
            let rows = if request.url.as_str().ends_with("pageNumber=1") {
                vec![
                    row("江苏", "2026-06-15", 8.0),
                    row("浙江", "2026-06-15", 8.1),
                    row("江苏", "2026-06-01", 7.5),
                ]
            } else {
                vec![
                    row("浙江", "2026-06-01", 7.6),
                    row("江苏", "2026-05-18", 7.0),
                ]
            };
            Ok(HttpResponse {
                status: 200,
                body: json!({"result": {"data": rows}, "code": 0})
                    .to_string()
                    .into_bytes(),
            })
        }
    }

    #[tokio::test]
    async fn a_car_gets_the_prices_of_the_province_it_drives_in() {
        let dir = std::env::temp_dir().join(format!("nio-fuel-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        // 10 June. Twice to one province, once to the other.
        for (id, lat) in [(1, 30.0), (2, 30.0), (3, 32.0)] {
            let at = NOW - 10 * 24 * HOUR;
            let drive = format!(
                "INSERT INTO drives (id, profile, vehicle_id, start_at, end_at, end_lat, end_lng, distance_km, duration_min)
                 VALUES ('{id}', 'p', 'a', {at} + {id}, {at}, {lat}, 120.0, 10, 10)"
            );
            store.connection().execute(&drive, []).unwrap();
        }
        for (lat, name) in [(30.0, "浙江省示例市"), (32.0, "江苏省示例市")] {
            let (lng, name) = (120.0, name.to_string());
            let place = nio_store::place_names::PlaceName { lat, lng, name };
            store.save_place_name("p", "a", place, NOW).unwrap();
        }
        let table = Table(AtomicUsize::new(0), AtomicBool::new(false));
        let cancel = AtomicBool::new(false);
        read_fuel_prices(&table, &store, &cancel, NOW).await;
        let found = || {
            let found = store.vehicle_statistics("p", "a", NOW).unwrap().fuel_price;
            (found.province.unwrap(), found.prices)
        };
        let price = |from: &str, price: f64| PriceFrom {
            from: from.to_string(),
            price,
        };
        let prices = vec![price("2026-06-01", 7.6), price("2026-06-15", 8.1)];
        assert_eq!(found(), ("浙江".to_string(), prices.clone()));

        // Not again on the same day, and nothing is lost when the table cannot be reached.
        read_fuel_prices(&table, &store, &cancel, NOW + HOUR).await;
        assert_eq!(table.0.load(Ordering::Relaxed), 2);
        table.1.store(true, Ordering::Relaxed);
        read_fuel_prices(&table, &store, &cancel, NOW + 25 * HOUR).await;
        assert_eq!(table.0.load(Ordering::Relaxed), 3);
        assert_eq!(found().1, prices);

        let chosen = json!({"costs": [], "fuel": {"province": "江苏"}});
        let chosen = serde_json::from_value(chosen).unwrap();
        store.save_fixed_costs("p", "a", chosen, NOW).unwrap();
        assert_eq!(found().0, "江苏");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
