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
pub(crate) fn month_days(month: &str) -> Option<(String, String)> {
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

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// "2 charges"
fn count(n: impl Into<i64>, word: &str) -> String {
    let n = n.into();
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

fn day_text(day: &str, english: bool) -> String {
    let number = |range| {
        day.get(range)
            .and_then(|text: &str| text.parse::<u32>().ok())
    };
    let (month, day) = (number(5..7).unwrap_or(0), number(8..10).unwrap_or(0));
    match MONTHS.get(month.wrapping_sub(1) as usize) {
        Some(name) if english => format!("{name} {day}"),
        _ => format!("{month} 月 {day} 日"),
    }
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

    fn details(&self, with_distance: bool, english: bool) -> String {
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
            let cost = price(row.swap_cost);
            parts.push(match english {
                true => format!("{}{cost}", count(row.swap_count, "swap")),
                false => format!("换电 {} 次{cost}", row.swap_count),
            });
        }
        if row.charge_count > 0 {
            let cost = price(row.charge_cost);
            // How often it was plugged in is only known of the recorded ones.
            let energy = whole(row.charge_energy_kwh);
            parts.push(match (row.charge_estimated_count, english) {
                (0, false) => format!("充电 {} 次{cost}", row.charge_count),
                (0, true) => format!("{}{cost}", count(row.charge_count, "charge")),
                (_, false) => format!("充电约 {energy} kWh{cost}"),
                (_, true) => format!("about {energy} kWh charged{cost}"),
            });
        }
        if row.parking_cost > 0.0 {
            let word = if english { "parking" } else { "停车" };
            parts.push(format!("{word}{}", price(row.parking_cost)));
        }
        if self.visits > 0 {
            let cost = price(self.service);
            parts.push(match english {
                true => format!("{}{cost}", count(self.visits as i64, "service visit")),
                false => format!("维保 {} 次{cost}", self.visits),
            });
        }
        parts.join(if english { ", " } else { "，" })
    }
}

/// "比上月多开 120 km，少花 ¥85"
fn change(distance: Option<f64>, cost: Option<f64>, english: bool) -> Option<String> {
    if english {
        let word = |value: f64| if value > 0.0 { "more" } else { "less" };
        let known = |value: &f64| value.abs() >= 0.5;
        let distance = distance.filter(known);
        let cost = cost.filter(known);
        let parts = [
            distance.map(|km| format!("{} km {}", whole(km), word(km))),
            cost.map(|cost| format!("¥{} {}", whole(cost), word(cost))),
        ];
        let parts: Vec<_> = parts.into_iter().flatten().collect();
        let text = format!("{} than the month before", parts.join(" and "));
        return (!parts.is_empty()).then_some(text);
    }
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
        english: bool,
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
        let comma = if english { ", " } else { "，" };
        let total = [
            (sum(distance) > 0.0).then(|| format!("{} km", whole(sum(distance)))),
            rows.iter().any(|row| row.1.has_costs()).then(|| {
                let cost = whole(sum(Month::cost));
                match english {
                    true => format!("¥{cost} spent"),
                    false => format!("花费 ¥{cost}"),
                }
            }),
        ];
        let total: Vec<_> = total.into_iter().flatten().collect();
        if !total.is_empty() {
            let cars = match rows.len() {
                1 => String::new(),
                count if english => format!("{count} cars: "),
                2 => "两辆车共 ".to_string(),
                count => format!("{count} 辆车共 "),
            };
            lines.push(format!("{cars}{}", total.join(comma)));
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
            lines.extend(change(distance, cost, english));
        }
        for (name, current, ..) in &rows {
            let several = rows.len() > 1;
            let details = current.details(several, english);
            if !details.is_empty() {
                lines.push(match several {
                    true if english => format!("{name}: {details}"),
                    true => format!("{name}：{details}"),
                    false => details,
                });
            }
        }
        let fixed = sum(|month| month.fixed);
        if fixed >= 0.5 {
            let word = if english {
                "Fixed costs"
            } else {
                "固定支出"
            };
            lines.push(format!("{word} ¥{}", whole(fixed)));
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
            let from = day_text(day, english);
            if english {
                let what = if distance {
                    "distance and charging"
                } else {
                    "charging"
                };
                let who = match names.len() == rows.len() {
                    true => String::new(),
                    false => format!("{}: ", names.join(", ")),
                };
                lines.push(format!("{who}{what} recorded since {from}"));
                continue;
            }
            let who = match names.len() == rows.len() {
                true => String::new(),
                false => format!("{} 的", names.join("、")),
            };
            let what = if distance {
                "里程和充电"
            } else {
                "充电"
            };
            lines.push(format!("{who}{what}从 {from}开始记录"));
        }
        let unpriced: usize = rows.iter().map(|row| row.1.unpriced).sum();
        if unpriced > 0 {
            let estimated = rows.iter().any(|row| row.1.row.charge_estimated_count > 0);
            lines.push(match (estimated, english) {
                (true, false) => "有些补能没有费用记录，未计入花费".to_string(),
                (false, false) => format!("{unpriced} 次没有费用记录，未计入花费"),
                (true, true) => "Some charges have no cost and are not included".to_string(),
                (false, true) => format!("{unpriced} without a cost, not included"),
            });
        }
        let over = today > last;
        let number = first.get(5..7).and_then(|text| text.parse::<usize>().ok());
        let number = number.unwrap_or(0);
        let name = MONTHS.get(number.wrapping_sub(1)).filter(|_| english);
        let title = match name {
            Some(name) => format!(
                "Driving report for {name}{}",
                if over { "" } else { " (so far)" }
            ),
            None => format!("{number} 月用车月报{}", if over { "" } else { "（至今）" }),
        };
        Ok(Some(MonthlyReport {
            title,
            body: lines.join("\n"),
        }))
    }
}
