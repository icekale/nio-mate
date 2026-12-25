//! NIO Mate domain core: pure calculations with no filesystem, network or database IO.
//!
//! Ports the TypeScript oracle (`scripts/vehicle-log.ts`) so both implementations can be
//! compared in shadow mode. JSON field names are camelCase to match the shadow snapshot
//! contract (`docs/contracts/shadow.md`).

pub mod scope;
pub mod vehicle_log;

pub use scope::{canonical_profile, canonical_vehicle_id, DEFAULT_VEHICLE, LOCAL_PROFILE};
pub use vehicle_log::{
    build_drives, build_software_updates, build_states, haversine_meters, is_valid_gps,
    state_of_position, DriveRecord, SoftwareUpdateRecord, VehicleLogPosition, VehicleStateRecord,
    DEFAULT_USABLE_KWH,
};
