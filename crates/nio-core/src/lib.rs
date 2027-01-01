//! NIO Mate domain core: pure calculations with no filesystem, network or database IO.
//!
//! Ports the TypeScript oracle (`scripts/vehicle-log.ts`) so both implementations can be
//! compared in shadow mode. JSON field names are camelCase to match the shadow snapshot
//! contract (`docs/contracts/shadow.md`).

pub mod date;
pub mod energy;
pub mod parking;
pub mod scope;
pub mod tariff;
pub mod vehicle_log;
pub mod words;

pub use date::{
    day_bounds_from_key, local_day_key, shift_month, start_of_local_day, DAY_MS, SHANGHAI_OFFSET_MS,
};
pub use energy::{
    build_energy_segments, build_segments_around_swaps, calculate_geofence_cost, duration_min_of,
    effective_cost, match_geofence, round2, same_charge, session_geofence_cost, BuiltEnergySegment,
    Confidence, CostSource, EnergyKind, EnergySample, EnergySessionRecord, EnergySource,
    GeofenceRecord, SessionSource, SWAP_DEFAULT_WINDOW_MS, SWAP_MATCH_GAP_MS, SWAP_SOC_BRACKET_MS,
};
pub use scope::{canonical_profile, canonical_vehicle_id, DEFAULT_VEHICLE, LOCAL_PROFILE};
pub use vehicle_log::{
    build_drives, build_software_updates, build_states, haversine_meters, is_valid_gps,
    merge_drives, running_version, state_of_position, Capacity, DriveRecord, SoftwareUpdateRecord,
    VehicleLogPosition, VehicleStateRecord, DEFAULT_USABLE_KWH, UPDATE_STEPS,
};
