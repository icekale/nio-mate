use nio_store::swap_readings::Charge;
use nio_store::trip_energy::{ListedTrip, TripReading};
use nio_store::Store;

const NOON: i64 = 1_772_337_600_000; // 2026-03-01 12:00 in Shanghai
const HOUR: i64 = 3_600_000;

#[test]
fn battery_history_scales_the_range_and_skips_silent_periods() {
    let dir = std::env::temp_dir().join(format!("nio-battery-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    for (hour, soc, range, mileage) in [
        (0, 80.0, 400.0, 1000.0),
        (1, 60.0, 306.0, 0.0),
        (2, 20.0, 50.0, 1100.0), // too empty to scale up
        (30, 100.0, 500.0, 1200.0),
        (31, 95.0, 475.0, 1201.0),
    ] {
        let position = serde_json::json!({
            "profile": "p", "vehicleId": "v", "ts": NOON + hour * HOUR, "lat": 31.0, "lng": 121.5,
            "soc": soc, "rangeKm": range, "mileage": mileage, "vehicleState": 2.0,
        });
        store
            .record_vehicle_log(&serde_json::from_value(position).unwrap())
            .unwrap();
    }
    let history = store.battery_history("p", "v").unwrap();
    let days: Vec<_> = history
        .days
        .iter()
        .map(|day| (day.day.as_str(), day.full_range_km, day.mileage))
        .collect();
    assert_eq!(
        days,
        [
            ("2026-03-01", Some(505.0), Some(1100.0)),
            ("2026-03-02", Some(500.0), Some(1201.0)),
        ]
    );
    // One hour each at 80 %, 60 % and 100 %; the 28 silent hours at 20 % do not count.
    assert_eq!(history.dwell_minutes, [0, 0, 0, 0, 0, 0, 60, 0, 60, 60]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn capacity_follows_the_battery_in_the_car_and_standing_loss_leaves_out_refills() {
    let dir = std::env::temp_dir().join(format!("nio-capacity-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let swap = serde_json::json!({
        "orderType": "pe_shaman_change", "orderNo": "1", "vehicleId": "v", "priceCash": "90",
        "createTime": (NOON + (6 * 48 + 25) * HOUR - 120_000) / 1000, "orderStatus": "100",
        "orderStatusName": "已完成", "resourceAddress": "城北体育中心",
    });
    store.record_orders_to_db("p", &[swap], 1).unwrap();
    store.sync_swap_orders_from_db("p", "v", 1).unwrap();
    // An hour of driving every other day, from 80 to 70 %, and one point lost until the next trip.
    // The first seven trips use a battery of 60 kWh; the seventh ends at the swap station.
    let mut trips = Vec::new();
    for index in 0..40_i64 {
        let end_at = NOON + (index * 48 + 25) * HOUR;
        let full = if index < 7 {
            60.0
        } else {
            80.0 - index as f64 / 10.0
        };
        // Charged back up after every fifth trip.
        let start = 80.0 - (index % 5) as f64 * 11.0;
        trips.push((format!("t{index}"), end_at, start, full));
    }
    for month in ["2026-03", "2026-04", "2026-05"] {
        let listed: Vec<_> = trips
            .iter()
            .filter(|(_, at, ..)| {
                nio_core::local_day_key(*at, nio_core::SHANGHAI_OFFSET_MS).starts_with(month)
            })
            .map(|(id, at, ..)| ListedTrip {
                id: id.clone(),
                start_at: at - HOUR,
                end_at: *at,
                distance_km: 50.0,
            })
            .collect();
        store.save_trip_list("p", "v", month, &listed, 1).unwrap();
    }
    for (id, _, start, full) in &trips {
        let charge = |soc: f64| {
            let kwh = soc / 100.0 * full;
            Some(Charge { soc, kwh })
        };
        let reading = TripReading {
            start: charge(*start),
            end: charge(start - 10.0),
            ..Default::default()
        };
        store
            .save_trip_reading("p", "v", id, Some(&reading), 1)
            .unwrap();
    }
    let history = store.battery_history("p", "v").unwrap();
    assert!(history.swapped_at.is_some());
    let months: Vec<_> = history
        .capacity
        .iter()
        .map(|row| (row.month.as_str(), row.km))
        .collect();
    // March has too few readings of the new battery, but its trips still count.
    assert_eq!(months, [("2026-04", 1150.0), ("2026-05", 1650.0)]);
    let kwh: Vec<_> = history.capacity.iter().map(|row| row.kwh).collect();
    assert!(kwh[0] < 79.0 && kwh[0] > kwh[1], "{kwh:?}");
    // Each stay of 47 hours lost one point; those with the swap or a charge are not among them.
    for month in &history.standing {
        assert_eq!(month.lost_soc, month.stays as f64, "{month:?}");
        assert_eq!(month.hours, month.stays as f64 * 47.0);
    }
    // 39 stays, 7 of them with a charge and one with the swap.
    let stays: i64 = history.standing.iter().map(|month| month.stays).sum();
    assert_eq!(stays, 31);
    std::fs::remove_dir_all(dir).unwrap();
}
