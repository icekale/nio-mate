//! Canonical scope keys, mirroring `scripts/scope.ts` and `docs/contracts/scope.md`.
//! Empty strings and missing values fall back the same way the TS oracle's `||` does.

pub const LOCAL_PROFILE: &str = "local";
pub const DEFAULT_VEHICLE: &str = "default";
/// Legacy directory name; only valid as a read fallback for `profiles/<profile>/account`.
pub const LEGACY_VEHICLE_DIR: &str = "account";

pub fn canonical_profile(profile: Option<&str>) -> &str {
    match profile {
        Some(value) if !value.is_empty() => value,
        _ => LOCAL_PROFILE,
    }
}

pub fn canonical_vehicle_id(vehicle_id: Option<&str>) -> &str {
    match vehicle_id {
        Some(value) if !value.is_empty() => value,
        _ => DEFAULT_VEHICLE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_missing_values_fall_back_to_canonical_keys() {
        assert_eq!(canonical_profile(None), "local");
        assert_eq!(canonical_profile(Some("")), "local");
        assert_eq!(canonical_profile(Some("shadow")), "shadow");
        assert_eq!(canonical_vehicle_id(None), "default");
        assert_eq!(canonical_vehicle_id(Some("")), "default");
        assert_eq!(canonical_vehicle_id(Some("v1")), "v1");
    }
}
