//! The summary of one month that is sent to the owner. It leaves the house through a chat app, so
//! it names the cars but no places.

use nio_core::{day_bounds_from_key, local_day_key, shift_month, DAY_MS, SHANGHAI_OFFSET_MS};

use crate::statistics::{MonthStatistics, VehicleStatistics};
use crate::{Result, Store};

#[derive(Debug, Clone, PartialEq)]
pub struct MonthlyReport {
    pub title: String,
    pub body: String,
}

/// First and last day of a month.
fn month_days(month: &str) -> Option<(String, String)> {
    let first = format!("{month}-01");
    let next = format!("{}-01", shift_month(month, 1)?);
    let (next, _) = day_bounds_from_key(&next, SHANGHAI_OFFSET_MS)?;
    Some((first, local_day_key(next - DAY_MS, SHANGHAI_OFFSET_MS)))
}

/// Whole numbers with separators: 12,345.
fn whole(value: f64) -> String {
    let digits = format!("{:.0}", value.abs().round());
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn day_text(day: &str) -> String {
    let number = |range| {
        day.get(range)
            .and_then(|text: &str| text.parse::<u32>().ok())
    };
    let (month, day) = (number(5..7).unwrap_or(0), number(8..10).unwrap_or(0));
    format!("{month} 月 {day} 日")
}

/// One car in one month. The amounts are the ones of the statistics page.
#[derive(Default)]
struct Month {
    row: MonthStatistics,
    service: f64,
    visits: usize,
    fixed: f64,
    /// Charges, swaps and visits without a price.
    unpriced: usize,
    priced: usize,
}

/// The first days for which the distance and the charges of a car are known.
struct Since {
    driven: Option<String>,
    charged: Option<String>,
}

impl Month {
    fn of(stats: &VehicleStatistics, month: &str, today: &str) -> Self {
        let Some((first, end)) = month_days(month) else {
            return Self::default();
        };
        let last = end.as_str().min(today);
        let within = |day: &str| day.starts_with(month);
        let bills = stats.bills.iter().filter(|bill| within(&bill.day));
        let visits = stats.maintenance.iter().filter(|visit| within(&visit.day));
        let visits: Vec<_> = visits.map(|visit| visit.cost).collect();
        let costs: Vec<_> = bills.map(|bill| bill.cost).chain(visits.clone()).collect();
        let row = stats.months.iter().find(|row| row.month == month);
        let fixed = &stats.fixed_costs.costs;
        Self {
            row: row.cloned().unwrap_or_default(),
            service: visits.iter().flatten().sum(),
            visits: visits.len(),
            fixed: fixed.iter().map(|cost| cost.between(&first, last)).sum(),
            unpriced: costs.iter().filter(|cost| cost.is_none()).count(),
            priced: costs.iter().flatten().count(),
        }
    }

    fn active(&self) -> bool {
        let row = &self.row;
        row.drive_distance_km > 0.0 || row.swap_count + row.charge_count > 0 || self.visits > 0
    }

    fn has_costs(&self) -> bool {
        self.priced > 0 || self.fixed > 0.0 || self.row.parking_cost > 0.0
    }

    fn cost(&self) -> f64 {
        let row = &self.row;
        row.swap_cost + row.charge_cost + row.parking_cost + self.service + self.fixed
    }

    fn details(&self, with_distance: bool) -> String {
        let row = &self.row;
        let price = |cost: f64| match cost > 0.0 {
            true => format!(" ¥{}", whole(cost)),
            false => String::new(),
        };
        let mut parts = Vec::new();
        if with_distance && row.drive_distance_km > 0.0 {
            parts.push(format!("{} km", whole(row.drive_distance_km)));
        }
        if row.swap_count > 0 {
            parts.push(format!(
                "换电 {} 次{}",
                row.swap_count,
                price(row.swap_cost)
            ));
        }
        if row.charge_count > 0 {
            let cost = price(row.charge_cost);
            // How often it was plugged in is only known of the recorded ones.
            parts.push(match row.charge_estimated_count {
                0 => format!("充电 {} 次{cost}", row.charge_count),
                _ => format!("充电约 {} kWh{cost}", whole(row.charge_energy_kwh)),
            });
        }
        if row.parking_cost > 0.0 {
            parts.push(format!("停车{}", price(row.parking_cost)));
        }
        if self.visits > 0 {
            parts.push(format!("维保 {} 次{}", self.visits, price(self.service)));
        }
        parts.join("，")
    }
}

/// "比上月多开 120 km，少花 ¥85"
fn change(distance: Option<f64>, cost: Option<f64>) -> Option<String> {
    let word = |value: f64| if value > 0.0 { "多" } else { "少" };
    let mut parts = Vec::new();
    if let Some(distance) = distance.filter(|distance| distance.abs() >= 0.5) {
        parts.push(format!("{}开 {} km", word(distance), whole(distance)));
    }
    if let Some(cost) = cost.filter(|cost| cost.abs() >= 0.5) {
        parts.push(format!("{}花 ¥{}", word(cost), whole(cost)));
    }
    (!parts.is_empty()).then(|| format!("比上月{}", parts.join("，")))
}

impl Store {
    /// What `cars` (id and name) did and cost in `month`; `None` when nothing is known about it.
    pub fn monthly_report(
        &self,
        profile: &str,
        cars: &[(String, String)],
        month: &str,
        now: i64,
    ) -> Result<Option<MonthlyReport>> {
        let today = local_day_key(now, SHANGHAI_OFFSET_MS);
        let days = shift_month(month, -1).and_then(|before| Some((month_days(month)?, before)));
        let Some(((first, last), before)) = days else {
            return Ok(None);
        };
        let mut known = Vec::new();
        for (id, name) in cars {
            known.push((self.keeper(profile, id)?, id.clone(), name.clone()));
        }
        for (keeper, id) in self.cars_of(profile)? {
            // Records from before a car was chosen are no car of their own.
            let nobody = id == nio_core::DEFAULT_VEHICLE && !known.is_empty();
            let kept = self.kept_car(&keeper, &id)?;
            let left_out = nobody || kept.is_some_and(|car| car.left_out);
            if !left_out && !cars.iter().any(|(car, _)| *car == id) {
                let (name, _) = self.name_of_car(&keeper, &id)?;
                let name = name.unwrap_or_else(|| crate::companions::NAMELESS.to_string());
                known.push((keeper, id, name));
            }
        }
        let mut rows = Vec::new();
        for (i, (keeper, id, name)) in known.iter().enumerate() {
            let stats = self.vehicle_statistics(keeper, id, now)?;
            let current = Month::of(&stats, month, &today);
            // A car that left the account only counts while it was still used.
            if current.active() || (i < cars.len() && current.fixed > 0.0) {
                let previous = Month::of(&stats, &before, &today);
                let mut driven = stats.days.iter().filter(|day| day.drive_distance_km > 0.0);
                let driven = driven.next().map(|day| day.day.clone());
                let recorded = stats.recorded_since;
                let charged = stats.charges_since;
                // A car that was watched and did not move has a known distance too.
                let since = Since {
                    driven: driven.into_iter().chain(recorded).min(),
                    charged,
                };
                rows.push((name, current, previous, since));
            }
        }
        if rows.is_empty() {
            return Ok(None);
        }

        let sum = |pick: fn(&Month) -> f64| rows.iter().map(|row| pick(&row.1)).sum::<f64>();
        let sum_before = |pick: fn(&Month) -> f64| rows.iter().map(|row| pick(&row.2)).sum::<f64>();
        let distance = |month: &Month| month.row.drive_distance_km;
        let mut lines = Vec::new();
        let total = [
            (sum(distance) > 0.0).then(|| format!("{} km", whole(sum(distance)))),
            rows.iter()
                .any(|row| row.1.has_costs())
                .then(|| format!("花费 ¥{}", whole(sum(Month::cost)))),
        ];
        let total: Vec<_> = total.into_iter().flatten().collect();
        if !total.is_empty() {
            let cars = match rows.len() {
                1 => String::new(),
                2 => "两辆车共 ".to_string(),
                count => format!("{count} 辆车共 "),
            };
            lines.push(format!("{cars}{}", total.join("，")));
        }

        // Compared only with a month that was recorded from its start, like on the page.
        let start = format!("{before}-02");
        let covered = |since: &Option<String>| since.as_ref().is_some_and(|day| *day <= start);
        if today > last {
            let driven = rows.iter().all(|row| covered(&row.3.driven));
            let priced = rows.iter().all(|(_, current, previous, since)| {
                covered(&since.charged) && current.unpriced + previous.unpriced == 0
            });
            let distance = driven.then(|| sum(distance) - sum_before(distance));
            let cost = priced.then(|| sum(Month::cost) - sum_before(Month::cost));
            lines.extend(change(distance, cost));
        }
        for (name, current, ..) in &rows {
            let several = rows.len() > 1;
            let details = current.details(several);
            if !details.is_empty() {
                lines.push(match several {
                    true => format!("{name}：{details}"),
                    false => details,
                });
            }
        }
        let fixed = sum(|month| month.fixed);
        if fixed >= 0.5 {
            lines.push(format!("固定支出 ¥{}", whole(fixed)));
        }

        // The page counts a month as complete when the first record is from its first two days.
        let late = |since: &Option<String>| {
            let start = format!("{month}-02");
            since.as_ref().is_none_or(|day| *day > start)
        };
        let mut starts: Vec<((&String, bool), Vec<&str>)> = Vec::new();
        for (name, _, _, since) in &rows {
            let Some(day) = since.charged.as_ref().filter(|_| late(&since.charged)) else {
                continue;
            };
            let start = (day, late(&since.driven));
            match starts.iter_mut().find(|(known, _)| *known == start) {
                Some((_, names)) => names.push(name),
                None => starts.push((start, vec![name])),
            }
        }
        for ((day, distance), names) in starts {
            let who = match names.len() == rows.len() {
                true => String::new(),
                false => format!("{} 的", names.join("、")),
            };
            let what = if distance {
                "里程和充电"
            } else {
                "充电"
            };
            lines.push(format!("{who}{what}从 {}开始记录", day_text(day)));
        }
        let unpriced: usize = rows.iter().map(|row| row.1.unpriced).sum();
        if unpriced > 0 {
            let estimated = rows.iter().any(|row| row.1.row.charge_estimated_count > 0);
            lines.push(match estimated {
                true => "有些补能没有费用记录，未计入花费".to_string(),
                false => format!("{unpriced} 次没有费用记录，未计入花费"),
            });
        }
        let so_far = if today > last { "" } else { "（至今）" };
        let number = first.get(5..7).and_then(|text| text.parse::<u32>().ok());
        Ok(Some(MonthlyReport {
            title: format!("{} 月用车月报{so_far}", number.unwrap_or(0)),
            body: lines.join("\n"),
        }))
    }
}
