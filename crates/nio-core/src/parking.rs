//! Stays between two drives, and what they cost where a geofence has a parking rule.

use serde::{Deserialize, Serialize};

use crate::vehicle_log::{haversine_meters, is_valid_gps, state_of_position, VehicleLogPosition};

const DAY_MINUTES: i64 = 1440;
/// A parked car that turns up further away than this was driven without being seen.
const MOVED_METERS: f64 = 200.0;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ParkingRule {
    pub free_minutes: i64,
    /// Every started step costs `step_price`.
    pub step_minutes: i64,
    pub step_price: f64,
    /// Charged once per stay that exceeds the free time.
    pub entry_fee: f64,
    /// Limit for the steps of every 24 hours since the free time ended; 0 means no limit.
    pub daily_cap: f64,
    /// A monthly rent replaces the fees above; it is due once for each month with a stay.
    pub monthly_fee: f64,
}

impl ParkingRule {
    pub fn is_valid(&self) -> bool {
        let price = |value: f64| value.is_finite() && (0.0..=100_000.0).contains(&value);
        (0..=DAY_MINUTES).contains(&self.free_minutes)
            && (0..=DAY_MINUTES).contains(&self.step_minutes)
            && (self.step_price == 0.0 || self.step_minutes > 0)
            && [
                self.step_price,
                self.entry_fee,
                self.daily_cap,
                self.monthly_fee,
            ]
            .into_iter()
            .all(price)
    }

    pub fn fee(&self, minutes: i64) -> f64 {
        let billable = minutes - self.free_minutes;
        if self.monthly_fee > 0.0 || billable <= 0 {
            return 0.0;
        }
        let steps = |minutes: i64| {
            let fee = if self.step_minutes > 0 {
                ((minutes + self.step_minutes - 1) / self.step_minutes) as f64 * self.step_price
            } else {
                0.0
            };
            if self.daily_cap > 0.0 {
                fee.min(self.daily_cap)
            } else {
                fee
            }
        };
        let days = billable / DAY_MINUTES;
        self.entry_fee + days as f64 * steps(DAY_MINUTES) + steps(billable % DAY_MINUTES)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stay {
    pub start_at: i64,
    /// `None` while the car is still there.
    pub end_at: Option<i64>,
    pub lat: f64,
    pub lng: f64,
    /// The drive before or after was not seen, so the real stay may have been longer.
    pub approximate: bool,
}

/// `positions` must be sorted by time.
pub fn build_stays(positions: &[VehicleLogPosition]) -> Vec<Stay> {
    let mut stays: Vec<Stay> = Vec::new();
    let mut last_seen = 0;
    let mut open = false;
    for pos in positions {
        if state_of_position(pos) == "driving" {
            if open {
                stays.last_mut().expect("open stay").end_at = Some(pos.ts);
            }
            open = false;
            continue;
        }
        let place = is_valid_gps(pos.lat, pos.lng).then(|| (pos.lat.unwrap(), pos.lng.unwrap()));
        if let (true, Some((lat, lng))) = (open, place) {
            let stay = stays.last_mut().expect("open stay");
            if haversine_meters(stay.lat, stay.lng, lat, lng) > MOVED_METERS {
                stay.end_at = Some(last_seen);
                stay.approximate = true;
                open = false;
            }
        }
        if let (false, Some((lat, lng))) = (open, place) {
            let unseen = stays
                .last()
                .is_some_and(|stay| stay.end_at == Some(last_seen) && stay.approximate);
            stays.push(Stay {
                start_at: pos.ts,
                end_at: None,
                lat,
                lng,
                approximate: unseen,
            });
            open = true;
        }
        last_seen = pos.ts;
    }
    stays
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    fn pos(minute: i64, state: f64, lat: f64) -> VehicleLogPosition {
        serde_json::from_value(serde_json::json!({
            "vehicleId": "v", "ts": minute * MIN, "lat": lat, "lng": 121.5, "vehicleState": state,
            "chargeState": if state == 3.0 { 1.0 } else { 0.0 },
        }))
        .unwrap()
    }

    #[test]
    fn stays_run_from_drive_to_drive_and_split_on_unseen_moves() {
        let stays = build_stays(&[
            pos(0, 1.0, 31.0),
            pos(10, 2.0, 31.1),
            pos(20, 3.0, 31.1), // charging belongs to the stay
            pos(70, 1.0, 31.1),
            pos(80, 2.0, 31.2),
            pos(200, 2.0, 31.2),
            pos(300, 2.0, 31.3), // moved without a driving sample
        ]);
        let spans: Vec<_> = stays
            .iter()
            .map(|s| (s.start_at / MIN, s.end_at.map(|t| t / MIN), s.approximate))
            .collect();
        assert_eq!(
            spans,
            [
                (10, Some(70), false),
                (80, Some(200), true),
                (300, None, true)
            ]
        );
    }

    #[test]
    fn fees_follow_free_time_steps_and_the_daily_cap() {
        let rule = ParkingRule {
            free_minutes: 30,
            step_minutes: 60,
            step_price: 5.0,
            entry_fee: 2.0,
            daily_cap: 40.0,
            monthly_fee: 0.0,
        };
        assert_eq!(rule.fee(30), 0.0);
        assert_eq!(rule.fee(31), 7.0);
        assert_eq!(rule.fee(30 + 61), 12.0);
        assert_eq!(rule.fee(30 + 20 * 60), 42.0);
        assert_eq!(rule.fee(30 + DAY_MINUTES + 60), 47.0);
        let rented = ParkingRule {
            monthly_fee: 300.0,
            ..rule
        };
        assert_eq!(rented.fee(500), 0.0);
        let no_step = ParkingRule {
            step_price: 5.0,
            ..Default::default()
        };
        assert!(!no_step.is_valid());
    }
}
