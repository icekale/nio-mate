//! Every record of a car as plain tables, each column with what it means. They go into one file that
//! opens without this app, and other programs read the same tables.

use std::collections::{BTreeMap, BTreeSet};

use nio_core::parking::ParkingRule;
use nio_core::tariff::{Tariff, TariffDays};
use nio_core::{
    local_day_key, round2, shift_month, CostSource, EnergyKind, SessionSource, VehicleLogPosition,
    SHANGHAI_OFFSET_MS,
};
use serde_json::Value;

use crate::energy::{epoch_ms, js_string, order_vehicle, parse_order_cost, safe_order_location};
use crate::fixed_costs::{BillKind, CostKind, CostPer};
use crate::monthly_report::month_days;
use crate::orders::order_no_text;
use crate::statistics::EnergyBill;
use crate::{DrivePositionSample, EnergyListQuery, Result, Store};

#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    /// Not known, which is not the same as 0.
    Empty,
    /// What the owner or NIO wrote.
    Text(String),
    /// A word of this app, which has an English version.
    Word(&'static str),
    Number(f64),
    /// Epoch milliseconds.
    Time(i64),
}

/// The Chinese name of a column and what it means, empty when the name says it all.
pub type Column = (&'static str, &'static str);

/// Names and explanations are Chinese, each with an English version in `apps/web/lang/en.js`.
#[derive(Debug, PartialEq)]
pub struct Kind {
    pub name: &'static str,
    pub about: &'static str,
    pub columns: &'static [Column],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub kind: &'static Kind,
    /// Oldest first where the rows have a time.
    pub rows: Vec<Vec<Cell>>,
}

/// One trip on the map.
pub struct Way {
    pub start_at: i64,
    pub from: Option<String>,
    pub to: Option<String>,
    pub points: Vec<DrivePositionSample>,
}

pub const TRIPS: &str = "行程";
pub const ENERGY: &str = "补能";
pub const DAYS: &str = "每天";
pub const MONTHS: &str = "每月";
pub const STAYS: &str = "停车";
pub const PARKING: &str = "停车费";
pub const CAMPING: &str = "露营";
pub const MAINTENANCE: &str = "维保";
pub const FIXED: &str = "固定支出";
pub const ORDERS: &str = "订单";
pub const SOFTWARE: &str = "软件版本";
pub const JOURNEYS: &str = "旅途";
pub const PLACES: &str = "地理围栏";
pub const SAMPLES: &str = "车况采样";
/// Every table there is.
pub static TABLES: [Kind; 14] = [
    kind(
        TRIPS,
        "每次行程一行，本应用记录的和蔚来记录的都在",
        &TRIP_COLUMNS,
    ),
    kind(ENERGY, "每次充电和换电一行", &ENERGY_COLUMNS),
    kind(DAYS, "有行程、补能或停车费的每一天的合计", &DAY_COLUMNS),
    kind(MONTHS, "每个月的合计，和蔚来月报里的数", &MONTH_COLUMNS),
    kind(STAYS, "每次停车一行，中间充过电的也在", &STAY_COLUMNS),
    kind(PARKING, "设了停车规则的围栏里的每次停车", &PARKING_COLUMNS),
    kind(CAMPING, "开着露营模式或对外放电的停车", &CAMPING_COLUMNS),
    kind(MAINTENANCE, "没有取消的维保", &MAINTENANCE_COLUMNS),
    kind(
        FIXED,
        "电池租金、保险等，自己填的和从账单读到的",
        &FIXED_COLUMNS,
    ),
    kind(ORDERS, "蔚来 APP 里这辆车的服务订单", &ORDER_COLUMNS),
    kind(SOFTWARE, "车上装过的软件版本", &SOFTWARE_COLUMNS),
    kind(JOURNEYS, "自己记的旅途", &JOURNEY_COLUMNS),
    kind(PLACES, "自己设的地点和那里的价钱", &PLACE_COLUMNS),
    kind(SAMPLES, "本应用每次读到的车况", &SAMPLE_COLUMNS),
];

/// What a stretch of time adds up to. Not in the file: a spreadsheet adds up by itself.
pub static SUMS: Kind = kind("合计", "行程、电耗、补能和花费", &SUM_COLUMNS);

const fn kind(name: &'static str, about: &'static str, columns: &'static [Column]) -> Kind {
    Kind {
        name,
        about,
        columns,
    }
}

static TRIP_COLUMNS: [Column; 21] = [
    ("开始时间", ""),
    ("结束时间", ""),
    ("起点", "围栏名称；没有围栏时是地址"),
    ("终点", "围栏名称；没有围栏时是地址"),
    ("里程（km）", ""),
    ("时长（分钟）", ""),
    (
        "耗电（kWh）",
        "本应用记录的按电量变化估算，蔚来记录的是蔚来给的数",
    ),
    ("起始电量（%）", ""),
    ("结束电量（%）", ""),
    ("平均时速（km/h）", ""),
    ("最高时速（km/h）", ""),
    (
        "车外温度（°C）",
        "蔚来记录的行程用当地天气，来自 Open-Meteo",
    ),
    ("开始里程表（km）", ""),
    ("结束里程表（km）", ""),
    ("起点纬度", "WGS-84"),
    ("起点经度", "WGS-84"),
    ("终点纬度", "WGS-84"),
    ("终点经度", "WGS-84"),
    ("分类", "自己选的，或按规则自动分的"),
    ("备注", "自己写的"),
    ("来源", "本应用记录的，或蔚来的行程记录"),
];
static ENERGY_COLUMNS: [Column; 17] = [
    ("类型", "充电或换电"),
    (
        "开始时间",
        "来源是“按行程推算”的充电，是前一段行程结束的时间",
    ),
    (
        "结束时间",
        "来源是“按行程推算”的充电，是后一段行程开始的时间",
    ),
    ("地点", ""),
    ("起始电量（%）", ""),
    ("结束电量（%）", ""),
    ("电量（kWh）", "充入或换电增加的度数"),
    ("费用（元）", "实际付的；没有就是不知道，0 是免费"),
    ("原价（元）", "换电用了权益或优惠时才有"),
    ("抵扣方式", "换电用了权益或优惠时才有"),
    ("费用来源", "手动填写、订单，或按围栏电价估算"),
    ("订单号", ""),
    ("最大功率（kW）", ""),
    ("纬度", "WGS-84"),
    ("经度", "WGS-84"),
    ("备注", "自己写的"),
    ("来源", "这条记录从哪来"),
];
static DAY_COLUMNS: [Column; 11] = [
    ("日期", ""),
    ("行程次数", ""),
    ("里程（km）", ""),
    ("行驶时长（分钟）", ""),
    ("行驶耗电（kWh）", "有些以前的行程没有耗电"),
    ("全部耗电（kWh）", "含停车时用掉的"),
    ("换电次数", ""),
    (
        "充电次数",
        "含按行程推算的，中间没开车的几次算一次；空的表示那时的充电没有记录",
    ),
    ("充电度数（kWh）", ""),
    ("补能花费（元）", "不知道价钱的没有算进去"),
    ("停车费（元）", ""),
];
static MONTH_COLUMNS: [Column; 15] = [
    ("月份", ""),
    ("行程次数", ""),
    ("里程（km）", ""),
    ("行驶时长（分钟）", ""),
    ("行驶耗电（kWh）", "有些以前的行程没有耗电"),
    ("全部耗电（kWh）", "含停车时用掉的"),
    ("换电次数", ""),
    ("换电花费（元）", "不知道价钱的没有算进去"),
    (
        "充电次数",
        "含按行程推算的，中间没开车的几次算一次；空的表示那时的充电没有记录",
    ),
    ("充电度数（kWh）", ""),
    ("充电花费（元）", "不知道价钱的没有算进去"),
    ("停车费（元）", ""),
    ("蔚来月报里程（km）", "和左边相同的说明那个月只有月报"),
    ("蔚来月报换电次数", ""),
    ("蔚来月报充电度数（kWh）", ""),
];
static STAY_COLUMNS: [Column; 7] = [
    ("开始时间", ""),
    ("结束时间", "空的表示还停着"),
    ("地点", ""),
    ("起始电量（%）", ""),
    ("结束电量（%）", ""),
    ("纬度", "WGS-84"),
    ("经度", "WGS-84"),
];
static PARKING_COLUMNS: [Column; 5] = [
    ("开始时间", ""),
    ("结束时间", "空的表示还停着"),
    ("地点", ""),
    ("时长（分钟）", ""),
    (
        "费用（元）",
        "按围栏的停车规则估算；按月付的写 0，算在每月里",
    ),
];
static CAMPING_COLUMNS: [Column; 15] = [
    ("开始时间", ""),
    ("结束时间", "空的表示还开着"),
    ("地点", ""),
    ("过夜（晚）", "凌晨 3 点还开着露营模式的天数"),
    ("露营模式（分钟）", "中途关掉的时间不算"),
    ("对外放电（分钟）", "中途关掉的时间不算"),
    ("起始电量（%）", ""),
    ("结束电量（%）", ""),
    ("耗电（kWh）", "充电的那段时间看不出用了多少，没有算"),
    ("对外放出（kWh）", "按功率累计；空的表示车没有上报"),
    ("最大放电功率（kW）", ""),
    ("车外最低温度（°C）", ""),
    ("车外最高温度（°C）", ""),
    ("纬度", "WGS-84"),
    ("经度", "WGS-84"),
];
static MAINTENANCE_COLUMNS: [Column; 7] = [
    ("日期", ""),
    ("项目", ""),
    ("门店", ""),
    ("状态", ""),
    ("费用（元）", "自己填的优先，没填时是账单的实付"),
    ("抵扣（元）", "账单里由权益和卡券抵掉的"),
    ("订单号", ""),
];
static FIXED_COLUMNS: [Column; 7] = [
    ("类型", ""),
    ("名称", ""),
    ("金额（元）", ""),
    ("周期", "每月、每年，或一次"),
    ("从哪天起", ""),
    ("到哪天", "空的表示一直有"),
    (
        "来源",
        "还没有账单的按上一期算；由省钱包扣款的，银行扣的钱可能不同",
    ),
];
static ORDER_COLUMNS: [Column; 6] = [
    ("下单时间", ""),
    ("名称", ""),
    ("状态", ""),
    ("金额（元）", "订单列表里的价钱，不一定是实付"),
    ("地点", ""),
    ("订单号", ""),
];
static SOFTWARE_COLUMNS: [Column; 3] = [
    ("版本", ""),
    ("开始时间", "第一次看到这个版本的时间"),
    ("结束时间", "空的表示还在用"),
];
static JOURNEY_COLUMNS: [Column; 4] = [
    ("名称", ""),
    ("从哪天起", ""),
    ("到哪天", ""),
    ("备注", "自己写的"),
];
static PLACE_COLUMNS: [Column; 9] = [
    ("名称", ""),
    ("纬度", "WGS-84"),
    ("经度", "WGS-84"),
    ("半径（米）", ""),
    ("电价（元/kWh）", "没有分时电价时用它"),
    ("每分钟（元）", ""),
    ("每次（元）", ""),
    ("分时电价", "从哪天起、哪些日子、几点到几点、每度多少元"),
    (
        "停车规则",
        "免费多少分钟、每小时多少元、每天封顶、每月多少元",
    ),
];
static SAMPLE_COLUMNS: [Column; 13] = [
    ("时间", ""),
    ("纬度", "WGS-84"),
    ("经度", "WGS-84"),
    ("电量（%）", ""),
    ("标准续航（km）", ""),
    ("实际续航（km）", ""),
    ("里程表（km）", ""),
    (
        "车辆状态",
        "蔚来的原始数字：1 行驶，2 停车，3 充电，4 换电或升级",
    ),
    ("充电状态", "蔚来的原始数字：1 正在充电"),
    ("充电功率（kW）", ""),
    ("车内温度（°C）", ""),
    ("车外温度（°C）", ""),
    ("软件版本", ""),
];

static SUM_COLUMNS: [Column; 16] = [
    ("时间段", "合成一行时是有记录的第一天和最后一天"),
    ("行程次数", "最早的几个月只有每天的里程，没有次数"),
    ("里程（km）", ""),
    ("行驶时长（分钟）", ""),
    ("行驶电耗（kWh/100 km）", "只按有耗电记录的行程算"),
    ("综合电耗（kWh/100 km）", "含停车时用掉的"),
    ("换电次数", ""),
    (
        "充电次数",
        "含按行程推算的，中间没开车的几次算一次；空的表示那时的充电没有记录",
    ),
    ("充电度数（kWh）", ""),
    ("换电花费（元）", "不知道价钱的没有算进去"),
    ("充电花费（元）", "不知道价钱的没有算进去"),
    ("停车费（元）", "按围栏的停车规则估算；按月付的只算整月"),
    ("维保花费（元）", "不知道价钱的没有算进去"),
    ("固定支出（元）", "电池租金、保险等，摊到每一天"),
    ("花费合计（元）", "前面五项相加"),
    ("不知道价钱的次数", "换电、充电和维保里没有价钱的"),
];

impl From<Option<f64>> for Cell {
    fn from(value: Option<f64>) -> Self {
        value
            .filter(|value| value.is_finite())
            .map_or(Cell::Empty, Cell::Number)
    }
}
impl From<f64> for Cell {
    fn from(value: f64) -> Self {
        Some(value).into()
    }
}
impl From<i64> for Cell {
    fn from(value: i64) -> Self {
        Cell::Number(value as f64)
    }
}
impl From<Option<String>> for Cell {
    fn from(value: Option<String>) -> Self {
        let value = value.filter(|text| !text.trim().is_empty());
        value.map_or(Cell::Empty, Cell::Text)
    }
}
impl From<String> for Cell {
    fn from(value: String) -> Self {
        Some(value).into()
    }
}

fn time(at: Option<i64>) -> Cell {
    at.map_or(Cell::Empty, Cell::Time)
}

/// A sum of 0 may only say that none of its parts is known.
fn known(sum: f64, known: bool) -> Cell {
    Some(sum).filter(|sum| known || *sum != 0.0).into()
}

/// Trips, distance, minutes and energy: days and months have the same fields.
macro_rules! driven {
    ($row:expr) => {{
        let row = &$row;
        let still = row.drive_distance_km == 0.0;
        [
            known(row.drive_count as f64, still),
            row.drive_distance_km.into(),
            known(row.drive_minutes as f64, still || row.drive_count > 0),
            known(row.drive_energy_kwh, still || row.drive_measured_km > 0.0),
            known(row.used_kwh, false),
        ]
    }};
}

/// Whether every charge of this day or month is known, recorded or worked out from trips.
fn charted(since: Option<&str>, key: &str) -> bool {
    since.is_some_and(|since| key >= &since[..key.len()])
}

/// The days or months, by the first `digits` of the date, with a refill whose price is known.
fn priced<'a>(bills: &'a [EnergyBill], kind: &str, digits: usize) -> BTreeSet<&'a str> {
    let bills = bills.iter().filter(|bill| bill.cost.is_some());
    let bills = bills.filter(|bill| bill.kind.starts_with(kind));
    bills.map(|bill| &bill.day[..digits]).collect()
}

/// What swaps, charges or visits cost together.
#[derive(Default)]
struct Paid {
    sum: f64,
    priced: i64,
    unpriced: i64,
}

impl Paid {
    fn add(&mut self, cost: Option<f64>) {
        self.sum += cost.unwrap_or(0.0);
        *match cost {
            Some(_) => &mut self.priced,
            None => &mut self.unpriced,
        } += 1;
    }
}

/// One row of [`SUMS`].
#[derive(Default)]
struct Sum {
    days: Option<(String, String)>,
    trips: i64,
    km: f64,
    minutes: i64,
    /// Energy and the distance it is about: while driving, and with what parking took.
    driven: (f64, f64),
    used: (f64, f64),
    swaps: i64,
    charges: i64,
    charged: f64,
    swap_cost: Paid,
    charge_cost: Paid,
    service: Paid,
    parking: f64,
    fixed: f64,
}

impl Sum {
    /// `charted`: the charges of this time are known, at least those at its end.
    fn row(self, name: String, charted: bool) -> [Cell; 16] {
        let per_100 = |(kwh, km): (f64, f64)| -> Cell {
            let known = kwh > 0.0 && km >= 1.0;
            known.then(|| round2(kwh / km * 100.0)).into()
        };
        let costs = [&self.swap_cost, &self.charge_cost, &self.service];
        let unpriced: i64 = costs.iter().map(|paid| paid.unpriced).sum();
        let priced: i64 = costs.iter().map(|paid| paid.priced).sum();
        let total = costs.iter().map(|paid| paid.sum).sum::<f64>() + self.parking + self.fixed;
        let cost = |paid: &Paid, none: bool| {
            let none = none && paid.unpriced == 0;
            known(round2(paid.sum), none || paid.priced > 0)
        };
        let still = self.km == 0.0;
        [
            name.into(),
            known(self.trips as f64, still),
            round2(self.km).into(),
            known(self.minutes as f64, still || self.trips > 0),
            per_100(self.driven),
            per_100(self.used),
            self.swaps.into(),
            known(self.charges as f64, charted),
            known(round2(self.charged), charted && self.charges == 0),
            cost(&self.swap_cost, true),
            cost(&self.charge_cost, charted),
            round2(self.parking).into(),
            cost(&self.service, true),
            round2(self.fixed).into(),
            known(round2(total), priced > 0),
            unpriced.into(),
        ]
    }
}

/// As many cells in each row as there are columns.
fn table<const N: usize>(
    columns: &'static [Column; N],
    rows: impl IntoIterator<Item = [Cell; N]>,
) -> Table {
    let kind = TABLES
        .iter()
        .find(|kind| std::ptr::eq(kind.columns.as_ptr(), columns.as_ptr()));
    Table {
        kind: kind.expect("every table is listed"),
        rows: rows.into_iter().map(Vec::from).collect(),
    }
}

fn tariff_text(tariffs: &[Tariff]) -> Option<String> {
    let texts = tariffs.iter().map(|tariff| {
        let mut parts: Vec<_> = tariff.from.iter().cloned().collect();
        for period in &tariff.periods {
            let days = match period.days {
                TariffDays::All => "",
                TariffDays::Weekday => "Mon-Fri ",
                TariffDays::Weekend => "Sat-Sun ",
            };
            let (from, to, cost) = (&period.start, &period.end, period.cost_per_kwh);
            parts.push(format!("{days}{from}-{to} {cost}"));
        }
        parts.push(format!("* {}", tariff.cost_per_kwh));
        parts.join(", ")
    });
    (!tariffs.is_empty()).then(|| texts.collect::<Vec<_>>().join("; "))
}

fn parking_text(rule: &ParkingRule) -> Option<String> {
    let rule = serde_json::to_value(rule).ok()?;
    let parts = rule.as_object()?.iter().filter_map(|(key, value)| {
        let value = value.as_f64().filter(|value| *value > 0.0)?;
        Some(format!("{key} {value}"))
    });
    Some(parts.collect::<Vec<_>>().join(", "))
}

impl Store {
    /// A second connection to the same file, for work that would keep the others waiting.
    pub fn another(&self) -> Result<Store> {
        let file = self.conn.path().unwrap_or_default().to_string();
        Store::open_file(std::path::Path::new(&file))
    }

    /// One of the [`TABLES`], up to `now`; `None` when there is none of that name. `until` is the last
    /// record of a car that has left the account.
    pub fn export_table(
        &self,
        profile: &str,
        vehicle: &str,
        name: &str,
        now: i64,
        until: Option<i64>,
    ) -> Result<Option<Table>> {
        let now = until.unwrap_or(now);
        Ok(Some(match name {
            TRIPS => self.trip_table(profile, vehicle)?,
            ENERGY => self.energy_table(profile, vehicle)?,
            DAYS => {
                let stats = self.vehicle_statistics(profile, vehicle, now)?;
                let paid = priced(&stats.bills, "", 10);
                let since = stats.charges_since.as_deref();
                let rows = stats.days.into_iter().map(|day| {
                    let [trips, km, minutes, kwh, used] = driven!(day);
                    let charted = charted(since, &day.day);
                    let paid = match day.swap_count + day.charge_count {
                        0 => charted,
                        _ => paid.contains(day.day.as_str()),
                    };
                    [
                        day.day.into(),
                        trips,
                        km,
                        minutes,
                        kwh,
                        used,
                        day.swap_count.into(),
                        known(day.charge_count as f64, charted),
                        known(day.charge_energy_kwh, charted && day.charge_count == 0),
                        known(day.energy_cost, paid),
                        day.parking_cost.into(),
                    ]
                });
                table(&DAY_COLUMNS, rows)
            }
            MONTHS => self.month_table(profile, vehicle, now)?,
            STAYS => self.stay_table(profile, vehicle)?,
            PARKING => {
                let mut stays = self.parking_summary(profile, vehicle, now)?.records;
                stays.reverse();
                let rows = stays.into_iter().map(|stay| {
                    [
                        Cell::Time(stay.start_at),
                        time(stay.end_at),
                        stay.geofence_name.into(),
                        stay.minutes.into(),
                        stay.cost.into(),
                    ]
                });
                table(&PARKING_COLUMNS, rows)
            }
            CAMPING => {
                let mut times = self.camping_records(profile, vehicle)?;
                times.sort_by_key(|time| time.start_at);
                let rows = times.into_iter().map(|one| {
                    let kilowatts = one.max_discharge_w.map(|watts| round2(watts / 1000.0));
                    [
                        Cell::Time(one.start_at),
                        time(one.end_at),
                        one.place.into(),
                        one.nights.into(),
                        one.camping_minutes.into(),
                        one.discharge_minutes.into(),
                        one.start_soc.into(),
                        one.end_soc.into(),
                        one.used_kwh.into(),
                        one.discharge_kwh.into(),
                        kilowatts.into(),
                        one.outside.map(|(low, _)| low).into(),
                        one.outside.map(|(_, high)| high).into(),
                        one.lat.into(),
                        one.lng.into(),
                    ]
                });
                table(&CAMPING_COLUMNS, rows)
            }
            MAINTENANCE => {
                let mut visits = self.maintenance(profile, vehicle)?;
                visits.reverse();
                let rows = visits.into_iter().map(|visit| {
                    [
                        visit.day.into(),
                        visit.items.join("、").into(),
                        visit.shop.into(),
                        visit.status.into(),
                        visit.cost.into(),
                        visit.bill.map(|bill| bill.deducted).into(),
                        visit.order_no.into(),
                    ]
                });
                table(&MAINTENANCE_COLUMNS, rows)
            }
            FIXED => self.fixed_table(profile, vehicle, until)?,
            ORDERS => self.order_table(profile, vehicle)?,
            SOFTWARE => {
                let mut versions = self.list_software_updates(profile, vehicle, Some(u32::MAX))?;
                versions.sort_by_key(|version| version.start_at);
                let rows = versions.into_iter().map(|version| {
                    let from = Cell::Time(version.start_at);
                    [version.version.into(), from, time(version.end_at)]
                });
                table(&SOFTWARE_COLUMNS, rows)
            }
            JOURNEYS => {
                let mut journeys = self.journeys(profile, vehicle)?;
                journeys.sort_by(|a, b| a.from.cmp(&b.from));
                let rows = journeys
                    .into_iter()
                    .map(|one| [one.name, one.from, one.to, one.note].map(Cell::from));
                table(&JOURNEY_COLUMNS, rows)
            }
            PLACES => {
                let fences = self.list_geofences(profile, vehicle)?;
                let rows = fences.into_iter().map(|fence| {
                    [
                        fence.name.into(),
                        fence.lat.into(),
                        fence.lng.into(),
                        fence.radius_m.into(),
                        fence.cost_per_kwh.into(),
                        fence.cost_per_minute.into(),
                        fence.session_fee.into(),
                        tariff_text(&fence.tariffs).into(),
                        fence.parking.as_ref().and_then(parking_text).into(),
                    ]
                });
                table(&PLACE_COLUMNS, rows)
            }
            SAMPLES => {
                let samples = self.read_positions(profile, vehicle)?;
                let rows = samples.into_iter().map(sample_row);
                table(&SAMPLE_COLUMNS, rows)
            }
            _ => return Ok(None),
        }))
    }

    /// [`SUMS`] from one day to another, both included, by the same rules as the statistics page: a
    /// row for each year (`digits` 4) or month (7), or a single one (0). `until` as above. Also the
    /// day from which every charge is known, when there are records from before it.
    pub fn sums(
        &self,
        profile: &str,
        vehicle: &str,
        (from, to): (Option<&str>, Option<&str>),
        digits: usize,
        now: i64,
        until: Option<i64>,
    ) -> Result<(Table, Option<String>)> {
        let mut stats = self.vehicle_statistics(profile, vehicle, until.unwrap_or(now))?;
        if let Some(until) = until {
            stats.fixed_costs.end_at(until);
        }
        let today = local_day_key(now, SHANGHAI_OFFSET_MS);
        let from = from.unwrap_or("2000-01-01");
        let to = to.filter(|to| *to < today.as_str()).unwrap_or(&today);
        let within = |day: &str| day >= from && day <= to;
        let mut sums: BTreeMap<&str, Sum> = BTreeMap::new();
        for day in stats.days.iter().filter(|day| within(&day.day)) {
            let sum = sums.entry(&day.day[..digits]).or_default();
            let first = sum.days.take().map_or(day.day.clone(), |(first, _)| first);
            sum.days = Some((first, day.day.clone()));
            sum.trips += day.drive_count;
            sum.km += day.drive_distance_km;
            sum.minutes += day.drive_minutes;
            sum.driven.0 += day.drive_energy_kwh;
            sum.driven.1 += day.drive_measured_km;
            sum.used.0 += day.used_kwh;
            sum.used.1 += day.used_km;
            sum.swaps += day.swap_count;
            sum.charges += day.charge_count;
            sum.charged += day.charge_energy_kwh;
        }
        for bill in stats.bills.iter().filter(|bill| within(&bill.day)) {
            let sum = sums.entry(&bill.day[..digits]).or_default();
            match bill.kind.as_str() {
                "swap" => sum.swap_cost.add(bill.cost),
                _ => sum.charge_cost.add(bill.cost),
            }
        }
        for visit in stats.maintenance.iter().filter(|visit| within(&visit.day)) {
            let sum = sums.entry(&visit.day[..digits]).or_default();
            sum.service.add(visit.cost);
        }
        // A parking place by the month belongs to no single day.
        for month in stats.months.iter().filter(|month| month.parking_cost > 0.0) {
            let Some((first, last)) = month_days(&month.month) else {
                continue;
            };
            let days = stats.days.iter().filter(|day| within(&day.day));
            let days = days.filter(|day| day.day.starts_with(&month.month));
            let cost = match within(&first) && (to == today || within(&last)) {
                true => month.parking_cost,
                false => days.map(|day| day.parking_cost).sum(),
            };
            if cost > 0.0 {
                sums.entry(&month.month[..digits]).or_default().parking += cost;
            }
        }
        // Also the months without any trip.
        let costs = &stats.fixed_costs.costs;
        let begin = costs.iter().map(|cost| cost.from.as_str()).min();
        let mut next = begin.map(|begin| begin.max(from)[..7].to_string());
        let mut fixed = Vec::new();
        while let Some(month) = next.filter(|month| month.as_str() <= &to[..7]) {
            let Some((first, last)) = month_days(&month) else {
                break;
            };
            let (first, last) = (first.as_str().max(from), last.as_str().min(to));
            let cost: f64 = costs.iter().map(|cost| cost.between(first, last)).sum();
            next = shift_month(&month, 1);
            if cost > 0.0 {
                fixed.push((month, cost));
            }
        }
        for (month, cost) in &fixed {
            sums.entry(&month[..digits]).or_default().fixed += cost;
        }
        let since = stats.charges_since.as_deref();
        let early = sums.values().filter_map(|sum| sum.days.as_ref());
        let early = early.map(|(first, _)| first).min();
        let early = early.is_some_and(|first| !charted(since, first));
        let rows = sums.into_iter().map(|(key, mut sum)| {
            let days = sum.days.take();
            let days = days.unwrap_or((from.to_string(), to.to_string()));
            let whole = format!("{} – {}", days.0, days.1);
            let name = if key.is_empty() { whole } else { key.into() };
            sum.row(name, charted(since, &days.1))
        });
        let table = Table {
            kind: &SUMS,
            rows: rows.map(Vec::from).collect(),
        };
        Ok((table, stats.charges_since.filter(|_| early)))
    }

    fn trip_table(&self, profile: &str, vehicle: &str) -> Result<Table> {
        let mut trips = Vec::new();
        for LabelledParts {
            drive,
            from,
            to,
            category,
            note,
        } in self.own_trips(profile, vehicle)?
        {
            trips.push((
                drive.start_at,
                [
                    Cell::Time(drive.start_at),
                    Cell::Time(drive.end_at),
                    from.into(),
                    to.into(),
                    drive.distance_km.into(),
                    drive.duration_min.into(),
                    drive.energy_kwh.into(),
                    drive.start_soc.into(),
                    drive.end_soc.into(),
                    drive.avg_speed_kmh.into(),
                    drive.max_speed_kmh.into(),
                    drive.outside_temp_avg.into(),
                    drive.start_mileage.into(),
                    drive.end_mileage.into(),
                    drive.start_lat.into(),
                    drive.start_lng.into(),
                    drive.end_lat.into(),
                    drive.end_lng.into(),
                    category.into(),
                    note.into(),
                    Cell::Word("本应用"),
                ],
            ));
        }
        for drive in self.labelled_earlier_drives(profile, vehicle)? {
            let hours = drive.duration_min as f64 / 60.0;
            let speed = (hours > 0.0).then(|| round2(drive.distance_km / hours));
            trips.push((
                drive.start_at,
                [
                    Cell::Time(drive.start_at),
                    Cell::Time(drive.end_at),
                    drive.start_place.or(drive.start_address).into(),
                    drive.end_place.or(drive.end_address).into(),
                    drive.distance_km.into(),
                    drive.duration_min.into(),
                    drive.energy_kwh.into(),
                    drive.start_soc.into(),
                    drive.end_soc.into(),
                    speed.into(),
                    drive.max_speed_kmh.into(),
                    drive.outside_temp_avg.into(),
                    drive.start_mileage.into(),
                    drive.end_mileage.into(),
                    drive.start_lat.into(),
                    drive.start_lng.into(),
                    drive.end_lat.into(),
                    drive.end_lng.into(),
                    drive.category.into(),
                    Cell::Empty,
                    Cell::Word("蔚来"),
                ],
            ));
        }
        trips.sort_by_key(|(at, _)| *at);
        let rows = trips.into_iter().map(|(_, row)| row);
        Ok(table(&TRIP_COLUMNS, rows))
    }

    fn own_trips(&self, profile: &str, vehicle: &str) -> Result<Vec<LabelledParts>> {
        let drives = self.labelled_drives(profile, vehicle, u32::MAX)?;
        let parts = drives.into_iter().map(|drive| LabelledParts {
            from: drive.start_place.or(drive.start_address),
            to: drive.end_place.or(drive.end_address),
            category: drive.category,
            note: drive.note,
            drive: drive.drive,
        });
        Ok(parts.collect())
    }

    fn energy_table(&self, profile: &str, vehicle: &str) -> Result<Table> {
        let all = EnergyListQuery::default();
        let list = self.list_energy_history(profile, vehicle, &all, usize::MAX, 0)?;
        let mut sessions = self.with_prices(profile, list.sessions)?;
        sessions.reverse();
        let rows = sessions.into_iter().map(|priced| {
            let (row, discount) = (priced.session, priced.discount);
            [
                Cell::Word(match row.kind {
                    EnergyKind::Charge => "充电",
                    EnergyKind::Swap => "换电",
                }),
                Cell::Time(row.start_at),
                time(row.end_at),
                row.station_name
                    .or(row.geofence_name)
                    .or(row.address)
                    .into(),
                row.start_soc.into(),
                row.end_soc.into(),
                row.energy_kwh.into(),
                row.cost.into(),
                discount.as_ref().map(|found| found.price).into(),
                discount.and_then(|found| found.covered_by).into(),
                match row.cost_source {
                    CostSource::None => Cell::Empty,
                    CostSource::Order => Cell::Word("订单"),
                    CostSource::Geofence => Cell::Word("按围栏电价估算"),
                    CostSource::Manual => Cell::Word("手动填写"),
                },
                row.order_no.into(),
                row.max_power_w.map(|watts| round2(watts / 1000.0)).into(),
                row.lat.into(),
                row.lng.into(),
                row.notes.into(),
                Cell::Word(match row.source {
                    SessionSource::Positions => "本应用",
                    SessionSource::SwapOrder | SessionSource::Merged => "换电订单",
                    SessionSource::Trips => "按行程推算",
                    SessionSource::ChargeOrder => "充电订单",
                }),
            ]
        });
        Ok(table(&ENERGY_COLUMNS, rows))
    }

    fn month_table(&self, profile: &str, vehicle: &str, now: i64) -> Result<Table> {
        let reports = self.swap_readings(profile, vehicle)?.months;
        let stats = self.vehicle_statistics(profile, vehicle, now)?;
        let (swaps, charges) = (
            priced(&stats.bills, "swap", 7),
            priced(&stats.bills, "charge", 7),
        );
        let rows = stats.months.into_iter().map(|month| {
            let report = reports
                .get(&month.month)
                .filter(|report| !report.days.is_empty());
            let counted = report.and_then(|report| report.counted).unwrap_or_default();
            let km = report.map(|report| report.days.values().map(|day| day.km).sum::<f64>());
            let [trips, driven, minutes, kwh, used] = driven!(month);
            let charted = charted(stats.charges_since.as_deref(), &month.month);
            let uncharged = charted && month.charge_count == 0;
            let paid = (
                month.swap_count == 0 || swaps.contains(month.month.as_str()),
                uncharged || charges.contains(month.month.as_str()),
            );
            [
                month.month.into(),
                trips,
                driven,
                minutes,
                kwh,
                used,
                month.swap_count.into(),
                known(month.swap_cost, paid.0),
                known(month.charge_count as f64, charted),
                known(month.charge_energy_kwh, uncharged),
                known(month.charge_cost, paid.1),
                month.parking_cost.into(),
                km.into(),
                counted.swaps.map(|times| times as f64).into(),
                counted.charge_kwh.into(),
            ]
        });
        Ok(table(&MONTH_COLUMNS, rows))
    }

    fn stay_table(&self, profile: &str, vehicle: &str) -> Result<Table> {
        let own = self.vehicle_state_details(profile, vehicle)?;
        let until = own.first().map_or(i64::MAX, |first| first.state.start_at);
        let mut stays = self.earlier_parked(profile, vehicle, until)?;
        stays.extend(own.into_iter().filter(|stay| stay.state.state == "parked"));
        let rows = stays.into_iter().map(|stay| {
            [
                Cell::Time(stay.state.start_at),
                time(stay.state.end_at),
                stay.place.into(),
                stay.start_soc.into(),
                stay.end_soc.into(),
                stay.lat.into(),
                stay.lng.into(),
            ]
        });
        Ok(table(&STAY_COLUMNS, rows))
    }

    fn fixed_table(&self, profile: &str, vehicle: &str, until: Option<i64>) -> Result<Table> {
        let mut saved = self.fixed_costs(profile, vehicle)?;
        if let Some(until) = until {
            saved.end_at(until);
        }
        let mut costs = saved.costs;
        costs.sort_by(|a, b| a.from.cmp(&b.from));
        let rows = costs.into_iter().map(|cost| {
            let only = (cost.per == CostPer::Once).then(|| cost.from.clone());
            [
                Cell::Word(match cost.kind {
                    CostKind::Battery => "电池租金",
                    CostKind::Insurance => "保险",
                    CostKind::Other => "其他",
                }),
                cost.name.into(),
                cost.amount.into(),
                Cell::Word(match cost.per {
                    CostPer::Month => "每月",
                    CostPer::Year => "每年",
                    CostPer::Once => "一次",
                }),
                cost.from.into(),
                cost.to.or(only).into(),
                Cell::Word(match cost.bill {
                    None => "手动填写",
                    Some(BillKind::Billed) => "账单",
                    Some(BillKind::Wallet) => "账单，由省钱包扣款",
                    Some(BillKind::Expected) => "还没有账单",
                }),
            ]
        });
        Ok(table(&FIXED_COLUMNS, rows))
    }

    /// Without the VIN and the links that NIO puts into each order.
    fn order_table(&self, profile: &str, vehicle: &str) -> Result<Table> {
        let mut orders = self.orders_for_car(profile, vehicle)?;
        orders.retain(|order| order_vehicle(order, "") == Some(vehicle));
        orders.reverse();
        let rows = orders.iter().map(|order| {
            let place = safe_order_location(order);
            [
                time(epoch_ms(order.get("createTime"))),
                js_string(order.get("orderName")).into(),
                js_string(order.get("orderStatusName")).into(),
                parse_order_cost(order).into(),
                Some(place).filter(|place| place != "—").into(),
                order_no_text(&order["orderNo"]).into(),
            ]
        });
        Ok(table(&ORDER_COLUMNS, rows))
    }

    /// The ways of all trips, oldest first. `keep` gets them one by one: together they are large.
    pub fn export_ways(
        &self,
        profile: &str,
        vehicle: &str,
        mut keep: impl FnMut(Way),
    ) -> Result<()> {
        enum Of {
            Own(String),
            Nio(String),
        }
        let own = self.own_trips(profile, vehicle)?;
        let mut trips: Vec<_> = own
            .into_iter()
            .map(|trip| {
                (
                    trip.drive.start_at,
                    trip.from,
                    trip.to,
                    Of::Own(trip.drive.id),
                )
            })
            .collect();
        for trip in self.labelled_earlier_drives(profile, vehicle)? {
            let from = trip.start_place.or(trip.start_address);
            let to = trip.end_place.or(trip.end_address);
            trips.push((trip.start_at, from, to, Of::Nio(trip.id)));
        }
        trips.sort_by_key(|(at, ..)| *at);
        for (start_at, from, to, of) in trips {
            let points = match of {
                Of::Nio(id) => self
                    .earlier_positions(profile, vehicle, &id)?
                    .unwrap_or_default(),
                Of::Own(id) => {
                    let Some(detail) = self.get_drive_detail(profile, vehicle, &id)? else {
                        continue;
                    };
                    let track = self.track_of_drive(profile, vehicle, &detail.drive)?;
                    if track.len() > 1 {
                        track
                    } else {
                        detail.positions
                    }
                }
            };
            if points.len() > 1 {
                keep(Way {
                    start_at,
                    from,
                    to,
                    points,
                });
            }
        }
        Ok(())
    }
}

struct LabelledParts {
    drive: nio_core::DriveRecord,
    from: Option<String>,
    to: Option<String>,
    category: Option<String>,
    note: Option<String>,
}

fn sample_row(sample: VehicleLogPosition) -> [Cell; 13] {
    [
        Cell::Time(sample.ts),
        sample.lat.into(),
        sample.lng.into(),
        sample.soc.into(),
        sample.range_km.into(),
        sample.actual_range_km.into(),
        sample.mileage.into(),
        sample.vehicle_state.into(),
        sample.charge_state.into(),
        sample
            .charging_power_w
            .map(|watts| round2(watts / 1000.0))
            .into(),
        sample.inside_temp.into(),
        sample.outside_temp.into(),
        sample.software_version.into(),
    ]
}

/// For other programs: numbers stay numbers, and a time is readable.
impl From<&Cell> for Value {
    fn from(cell: &Cell) -> Self {
        match cell {
            Cell::Empty => Value::Null,
            Cell::Text(text) => Value::from(text.as_str()),
            Cell::Word(word) => Value::from(*word),
            Cell::Number(number) => Value::from(*number),
            Cell::Time(at) => Value::from(clock(*at)),
        }
    }
}

/// `2026-12-31 18:40:05` in Shanghai.
pub fn clock(at: i64) -> String {
    let local = at + SHANGHAI_OFFSET_MS;
    let day = local_day_key(at, SHANGHAI_OFFSET_MS);
    let seconds = local.rem_euclid(nio_core::DAY_MS) / 1000;
    let (hour, minute) = (seconds / 3600, seconds / 60 % 60);
    format!("{day} {hour:02}:{minute:02}:{:02}", seconds % 60)
}
