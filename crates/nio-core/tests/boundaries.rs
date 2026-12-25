use nio_core::energy::{CHARGE_MAX_GAP_MS, SWAP_MAX_GAP_MS};
use nio_core::{
    build_drives, build_energy_segments, build_software_updates, build_states, is_valid_gps,
    local_day_key, EnergyKind, EnergySource, VehicleLogPosition, SHANGHAI_OFFSET_MS,
};

fn pos(ts: i64, vehicle_state: Option<f64>, charge_state: Option<f64>) -> VehicleLogPosition {
    VehicleLogPosition {
        profile: Some("p".into()),
        vehicle_id: "v1".into(),
        ts,
        lat: Some(31.2),
        lng: Some(121.4),
        soc: Some(50.0),
        range_km: Some(300.0),
        actual_range_km: Some(280.0),
        mileage: Some(1_000.0),
        vehicle_state,
        charge_state,
        charging_power_w: Some(7_000.0),
        inside_temp: Some(22.0),
        outside_temp: Some(16.0),
        software_version: Some("2.1.0".into()),
    }
}

fn charging(ts: i64) -> VehicleLogPosition {
    pos(ts, Some(3.0), Some(1.0))
}

fn swapping(ts: i64) -> VehicleLogPosition {
    pos(ts, Some(4.0), Some(0.0))
}

fn driving(ts: i64, lat: f64) -> VehicleLogPosition {
    let mut position = pos(ts, Some(1.0), Some(0.0));
    position.lat = Some(lat);
    position
}

#[test]
fn empty_and_single_sample_inputs_produce_minimal_outputs() {
    assert!(build_drives(&[], 75.0).is_empty());
    assert!(build_states(&[]).is_empty());
    assert!(build_software_updates(&[]).is_empty());
    assert!(build_energy_segments(&[], 75.0).is_empty());

    let single = pos(1_000, Some(0.0), Some(0.0));
    assert!(build_drives(std::slice::from_ref(&single), 75.0).is_empty());
    assert_eq!(build_states(std::slice::from_ref(&single)).len(), 1);
    assert_eq!(build_states(std::slice::from_ref(&single))[0].end_at, None);
    assert!(build_energy_segments(std::slice::from_ref(&single), 75.0).is_empty());

    let single_swap = swapping(1_000);
    let segments = build_energy_segments(std::slice::from_ref(&single_swap), 75.0);
    assert_eq!(segments.len(), 1);
    assert_eq!(segments[0].kind, EnergyKind::Swap);
    assert_eq!(segments[0].samples.len(), 1);
}

#[test]
fn threshold_gaps_keep_one_segment_and_one_ms_over_splits() {
    let base = 1_780_000_000_000_i64;

    let exact_charge =
        build_energy_segments(&[charging(base), charging(base + CHARGE_MAX_GAP_MS)], 75.0);
    assert_eq!(exact_charge.len(), 1);
    let split_charge = build_energy_segments(
        &[charging(base), charging(base + CHARGE_MAX_GAP_MS + 1)],
        75.0,
    );
    assert_eq!(split_charge.len(), 2);

    let exact_swap =
        build_energy_segments(&[swapping(base), swapping(base + SWAP_MAX_GAP_MS)], 75.0);
    assert_eq!(exact_swap.len(), 1);
    let split_swap = build_energy_segments(
        &[swapping(base), swapping(base + SWAP_MAX_GAP_MS + 1)],
        75.0,
    );
    assert_eq!(split_swap.len(), 2);
}

#[test]
fn drive_edge_gap_boundary_splits_drives_only_when_exceeded() {
    let base = 1_780_000_000_000_i64;
    let gap = 2 * 60 * 60 * 1000;
    let exact = vec![
        driving(base, 31.2),
        driving(base + 60_000, 31.2001),
        driving(base + 60_000 + gap, 31.2002),
        driving(base + 120_000 + gap, 31.2003),
    ];
    assert_eq!(build_drives(&exact, 75.0).len(), 1);

    let over = vec![
        driving(base, 31.2),
        driving(base + 60_000, 31.2001),
        driving(base + 60_000 + gap + 1, 31.2002),
        driving(base + 120_000 + gap + 1, 31.2003),
    ];
    assert_eq!(build_drives(&over, 75.0).len(), 2);
}

#[test]
fn invalid_gps_and_missing_fields_are_tolerated() {
    assert!(is_valid_gps(Some(0.01), Some(0.0)));
    assert!(is_valid_gps(Some(0.0), Some(-0.01)));
    assert!(!is_valid_gps(Some(0.009999), Some(0.0)));
    assert!(!is_valid_gps(Some(0.0), Some(0.0)));
    assert!(!is_valid_gps(None, Some(121.4)));

    let mut invalid = charging(1_000);
    invalid.lat = Some(0.0);
    invalid.lng = Some(0.0);
    let segments = build_energy_segments(&[invalid], 75.0);
    assert_eq!(segments[0].lat, None);
    assert_eq!(segments[0].lng, None);

    let bare = VehicleLogPosition {
        profile: None,
        vehicle_id: "v1".into(),
        ts: 1_000,
        lat: None,
        lng: None,
        soc: None,
        range_km: None,
        actual_range_km: None,
        mileage: None,
        vehicle_state: None,
        charge_state: None,
        charging_power_w: None,
        inside_temp: None,
        outside_temp: None,
        software_version: None,
    };
    assert_eq!(build_states(std::slice::from_ref(&bare)).len(), 1);
    assert!(build_software_updates(std::slice::from_ref(&bare)).is_empty());
    let mut bare_charging = bare;
    bare_charging.charge_state = Some(1.0);
    let segments = build_energy_segments(&[bare_charging], 75.0);
    assert_eq!(segments.len(), 1);
    assert_eq!(segments[0].energy_kwh, None);
    assert_eq!(segments[0].energy_source, EnergySource::None);
}

#[test]
fn local_day_key_crosses_midnight_at_the_shanghai_boundary() {
    let june_first = 1_780_243_200_000_i64;
    assert_eq!(
        local_day_key(june_first - 1, SHANGHAI_OFFSET_MS),
        "2026-05-31"
    );
    assert_eq!(local_day_key(june_first, SHANGHAI_OFFSET_MS), "2026-06-01");
}
