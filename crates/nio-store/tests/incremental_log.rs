use nio_core::VehicleLogPosition;
use nio_store::Store;

/// Each sample only touches the end of the log. The result must be the same as deriving
/// everything again, also for late samples, charging stops, long gaps and updates.
#[test]
fn samples_added_one_by_one_give_the_same_log_as_a_full_rebuild() {
    let dir = std::env::temp_dir().join(format!("nio-incremental-{}", std::process::id()));
    let store = Store::open_data_dir(&dir).unwrap();
    let log = |store: &Store| {
        (
            store.list_drives("p", "v", None).unwrap(),
            store.list_vehicle_states("p", "v", None).unwrap(),
            store.list_software_updates("p", "v", None).unwrap(),
        )
    };
    let mut seed = 7u64;
    let mut random = |below: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695);
        (seed >> 33) % below
    };
    let (mut clock, mut state, mut version) = (1_700_000_000_000_i64, 2.0, 1);
    for step in 0..400 {
        clock += [60_000, 300_000, 3 * 3_600_000][[0, 0, 0, 1, 1, 2][random(6) as usize]];
        if random(4) == 0 {
            state = random(5) as f64;
        }
        if random(40) == 0 {
            version += 1;
        }
        // Sometimes a sample arrives after newer ones, or twice.
        let late = [0, 0, 0, 0, 0, 0, 60_000, 700_000][random(8) as usize];
        let position = VehicleLogPosition {
            profile: Some("p".into()),
            vehicle_id: "v".into(),
            ts: clock - late,
            lat: Some(31.0 + random(1000) as f64 / 1000.0),
            lng: Some(121.5),
            soc: Some(random(100) as f64),
            range_km: Some(300.0),
            actual_range_km: Some(280.0),
            mileage: Some(1000.0 + step as f64),
            vehicle_state: (random(30) != 0).then_some(state),
            charge_state: Some((random(5) == 0) as u8 as f64),
            charging_power_w: None,
            inside_temp: None,
            outside_temp: None,
            software_version: (random(10) != 0).then(|| format!("1.{version}")),
        };
        store.record_vehicle_log(&position).unwrap();
        let added = log(&store);
        store.rebuild_all_derived().unwrap();
        assert_eq!(added, log(&store), "after sample {step}");
    }
    let (drives, states, updates) = log(&store);
    let counts = (drives.len(), states.len(), updates.len());
    assert!(counts.0 > 10 && counts.1 > 50 && counts.2 > 3, "{counts:?}");
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}
