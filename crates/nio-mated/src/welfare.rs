//! Welfare (福利) snapshot fetch, auto tasks, mystery boxes, group/landing boxes and
//! activity check-in, ported from `scripts/fetch-welfare.ts`, `scripts/nio-welfare.ts`,
//! `scripts/nio-mystery-box.ts` and `scripts/nio-activity.ts`.

use crate::checkin::{now_ms, read_json_file, write_json_atomic};
use nio_auth::{Brand, SavedLogin, SessionMachine};
use nio_fetch::{allowed_route, classify_session_response, HttpRequest, NioErrorKind, Transport};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use url::Url;

pub const WELFARE_INTERVAL_MS: i64 = 30 * 60_000;
pub const CLAIM_RETRY_COOLDOWN_MS: i64 = 6 * 3_600_000;
pub const OPEN_RETRY_COOLDOWN_MS: i64 = 6 * 3_600_000;
pub const MAX_OPENED_BOXES: usize = 50;
/// The task on the square that counts the days with a visit to the mall.
const MALL: &str = "惊喜商城";
const MALL_KEY: &str = "mall:";
const REWARD_POPUP: &str = "reward-popup";
/// How often a visit is reported on one day while NIO says that there was none, and how long after
/// another.
const MAX_MALL_TRIES: i64 = 3;
const MALL_PAUSE_MS: i64 = 3 * 3_600_000;
/// How long a box waits to be opened while that does not work.
const PENDING_BOX_MS: i64 = 7 * 24 * 3_600_000;
/// How long it is known that something failed before, so that nobody is told twice.
const FORGET_FAILURES_MS: i64 = 30 * 24 * 3_600_000;
/// How often a prize is asked for that was not handed out with its box, with
/// [`OPEN_RETRY_COOLDOWN_MS`] in between.
const MAX_PRIZE_TRIES: i64 = 5;
const MAX_GROUP_BOXES: usize = 100;

pub const GATEWAY_ORIGIN: &str = "https://gateway-front-external.nio.com";
pub const WELFARE_COLLECTION_ID: &str = "1843940587332317185";
pub const WELFARE_BUSINESS_TYPE: &str = "5";
pub const WELFARE_CENTER_RESOURCE_ID: &str = "5";
const CENTER: &str = "福利中心";
const TASK_GATEWAY: &str = "/moat/10086";
/// Welfare square (`module_10655`) and its benefit task feed (`business_type=7`).
const SQUARE_MOC_ID: &str = "2120113138001854466";
const WELFARE_BENEFIT_BUSINESS_TYPE: &str = "7";
const FIREFLY_TASK_GATEWAY: &str = "/firefly/moat/2001347";
pub(crate) const ONVO_TASK_GATEWAY: &str = "/onvo/moat/2001251";
const MYSTERY_GATEWAY: &str = "/moat/2001244";
const GROUP_GATEWAY: &str = "/moat/2001248";
const MYSTERY_BOX_STATUS_ACTIVE: i64 = 1;
const MYSTERY_BOX_STATUS_OVER: i64 = 2;
const DEFAULT_MAX_OPENS: i64 = 10;
const TERMINAL_CODES: &[&str] = &[
    "task_finished",
    "exceed_times",
    "not_start",
    "task_not_start",
    "auth_failed",
    "invalid_param",
    "activity_not_exist",
];
/// With these a lottery is over for good. What else is refused can work later.
const GONE_CODES: &[&str] = &["task_finished", "activity_not_exist"];
/// A box that was received and cannot be opened yet.
const NOT_YET: &str = "先留着";
/// What did not get an answer from NIO about the matter itself: an outage, the login, no fingerprint
/// to send along, or nothing was asked yet.
const UNANSWERED: &[&str] = &[
    "网络没有连通",
    "接口返回",
    "接口 HTTP 3",
    "接口 HTTP 5",
    "接口 HTTP 401",
    "接口 HTTP 403",
    "接口 HTTP 408",
    "接口 HTTP 429",
    "盲盒指纹",
    "桌面指纹",
    "同盾 Black-Box",
    NOT_YET,
];
/// The longest pause between two reports of a task that NIO does not count.
const MAX_TASK_PAUSE_MS: i64 = 7 * 24 * 3_600_000;
const BROWSE_DEFAULT_WAIT_MS: u64 = 15_000;
const BROWSE_MAX_WAIT_MS: u64 = 120_000;

pub type SleepFn = Arc<dyn Fn(u64) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;
pub type RenewHook = crate::change::RenewHook;
pub type BlackboxFn = Arc<
    dyn Fn(&str, i64) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send>> + Send + Sync,
>;
pub type PauseFn = Arc<dyn Fn(u32) -> u64 + Send + Sync>;

// ---------------------------------------------------------------- types

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WelfareTask {
    pub id: String,
    pub title: String,
    pub reward: String,
    pub step_status: i64,
    pub status: String,
    pub status_label: String,
    pub claimable: bool,
    pub record_id: Option<String>,
    pub expires_at: Option<i64>,
    pub progress: Option<WelfareProgress>,
    pub award_type: Option<String>,
    pub award_id: Option<String>,
    pub record_status: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WelfareProgress {
    pub finished: Option<i64>,
    pub total: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WelfareBox {
    pub plan_id: String,
    pub task_id: String,
    pub title: String,
    pub reward: String,
    pub record_id: Option<String>,
    pub record_status: Option<i64>,
    pub step_status: i64,
    pub expires_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WelfareCheckin {
    pub checked_in: bool,
    pub can_compensate: bool,
    pub continuous_days: i64,
    pub accumulate_days: i64,
    pub credit: i64,
    pub tip: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WelfareExchangeCard {
    pub total: i64,
    pub normal: i64,
    pub special: i64,
}

/// One task on the welfare square (`v2/square.task_page.task_list`), with today's schedule progress.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WelfareSquareTask {
    pub id: String,
    pub title: String,
    pub step_status: Option<i64>,
    pub status_label: String,
    pub drawable: bool,
    pub progress: Option<WelfareProgress>,
    pub today_done: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WelfareCalendarDay {
    pub day: String,
    pub checked: bool,
    pub today: bool,
    pub future: bool,
    pub tips: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WelfareOpenedBox {
    pub plan_id: String,
    pub drawing_id: Option<String>,
    pub prize: String,
    pub prize_type: String,
    pub received: bool,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WelfareCenterTask {
    pub id: String,
    pub title: String,
    pub award: String,
    pub award_type: Option<String>,
    pub plan_id: Option<String>,
    pub state: String,
    pub record_id: Option<String>,
    pub start_at: Option<i64>,
    pub end_at: Option<i64>,
    pub expires_at: Option<i64>,
    pub finished: Option<i64>,
    pub total: Option<i64>,
    pub link: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WelfareMedal {
    pub id: String,
    pub name: String,
    pub award_name: String,
    pub threshold: Option<i64>,
    pub remain_days: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WelfareCommunity {
    pub id: String,
    pub community_id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WelfareCenter {
    pub credit: Option<i64>,
    pub medals: Vec<WelfareMedal>,
    pub tasks: Vec<WelfareCenterTask>,
    pub communities: Vec<WelfareCommunity>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PendingPrize {
    pub tries: i64,
    /// When it was last tried.
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PendingBox {
    pub title: String,
    /// When it was received, or when its lottery begins after that.
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WelfareAutoState {
    pub last_compensate_day: Option<String>,
    pub last_action: Option<String>,
    pub last_action_at: Option<i64>,
    pub claimed_record_ids: Vec<String>,
    pub failed_claims: BTreeMap<String, i64>,
    pub opened_boxes: Vec<WelfareOpenedBox>,
    /// Prizes of opened boxes that were not handed out yet.
    #[serde(default)]
    pub pending_prizes: BTreeMap<String, PendingPrize>,
    /// Boxes that came with a reward or from a group and were not opened yet, by their plan. No list
    /// of NIO names them again.
    #[serde(default)]
    pub pending_boxes: BTreeMap<String, PendingBox>,
    /// Why something in `failed_claims` or `failed_opens` did not work. Empty for a box whose lottery
    /// is over, after that was told.
    #[serde(default)]
    pub problems: BTreeMap<String, String>,
    pub failed_opens: BTreeMap<String, i64>,
    /// How often a task was reported without NIO counting it.
    pub browsed_tasks: BTreeMap<String, i64>,
    pub received_group_boxes: Vec<String>,
    pub checked_in_activities: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WelfareSnapshot {
    pub ok: bool,
    pub at: i64,
    pub error: Option<String>,
    pub checkin: Option<WelfareCheckin>,
    pub calendar: Vec<WelfareCalendarDay>,
    pub tasks: Vec<WelfareTask>,
    pub claimable: Vec<WelfareTask>,
    pub boxes: Vec<WelfareBox>,
    pub center: WelfareCenter,
    /// Not there when the square could not be read.
    #[serde(default)]
    pub exchange_card: Option<WelfareExchangeCard>,
    /// Tasks and schedule progress on the welfare square (`task_page.task_list`), read-only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub square_tasks: Vec<WelfareSquareTask>,
    /// Welfare-center tasks from the business type 7 feed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub benefit_tasks: Vec<WelfareTask>,
    pub auto: WelfareAutoState,
    /// Today's scratch card. Only ONVO has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily: Option<OnvoDaily>,
    /// The season that is on. Only Firefly has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<FireflySeason>,
    /// Tasks that are over. Only read for ONVO.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub finished: Vec<WelfareTask>,
    /// Which answers of NIO are missing in here, see [`completed_from`].
    #[serde(skip)]
    pub unread: Vec<String>,
}

/// The season of Firefly's 「萤光计划」. Its tasks give points for prizes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FireflySeason {
    pub name: String,
    /// Tasks only count after the season was joined in the app.
    pub joined: bool,
    pub points: i64,
    pub ends_at: Option<i64>,
    pub tasks: Vec<SeasonTask>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeasonTask {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub points: i64,
    pub finished: i64,
    pub total: i64,
    /// It has begun and is not over.
    pub open: bool,
}

/// ONVO's daily scratch card, which is also its daily check-in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnvoDaily {
    pub done: bool,
    /// Days in a row out of `cycle`, which give one more card.
    pub streak: i64,
    pub cycle: i64,
    /// Cards that can still be scratched today.
    pub left: i64,
    #[serde(skip)]
    pub(crate) plan: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct WelfareResponses {
    pub checkin_info: Option<Value>,
    pub task_home: Option<Value>,
    pub in_progress: Option<Value>,
    pub completed: Option<Value>,
    pub reward_config: Option<Value>,
    pub center_tasks: Vec<(Value, String)>,
    pub communities: Option<Value>,
}

// ---------------------------------------------------------------- JS-compatible helpers

fn obj(v: Option<&Value>) -> Option<&Map<String, Value>> {
    v.and_then(Value::as_object)
}

fn arr(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn text(v: Option<&Value>) -> String {
    v.and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

fn non_empty(s: String) -> Option<String> {
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn num_text(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e21 {
        (n as i64).to_string()
    } else {
        format!("{n}")
    }
}

fn scalar_text(v: Option<&Value>) -> String {
    match v {
        Some(Value::Number(n)) => n
            .as_f64()
            .filter(|f| f.is_finite())
            .map(num_text)
            .unwrap_or_default(),
        _ => text(v),
    }
}

fn js_number(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Null => Some(0.0),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64().filter(|f| f.is_finite()),
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() {
                Some(0.0)
            } else {
                t.parse::<f64>().ok().filter(|f| f.is_finite())
            }
        }
        Value::Array(a) if a.is_empty() => Some(0.0),
        Value::Array(a) if a.len() == 1 => js_number(a.first()),
        _ => None,
    }
}

fn int_num(v: Option<&Value>) -> Option<i64> {
    js_number(v).map(|n| n as i64)
}

fn nullable_int(v: Option<&Value>) -> Option<i64> {
    match v {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.is_empty() => None,
        _ => int_num(v),
    }
}

fn boolv(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(true)) => true,
        Some(Value::Number(n)) => n.as_f64() == Some(1.0),
        Some(Value::String(s)) => s == "1" || s == "true",
        _ => false,
    }
}

fn timestamp(v: Option<&Value>) -> Option<i64> {
    let n = js_number(v)?;
    if n <= 0.0 {
        return None;
    }
    Some(if n < 1e11 {
        (n * 1000.0) as i64
    } else {
        n as i64
    })
}

fn seconds(v: Option<&Value>) -> Option<i64> {
    let n = js_number(v)?;
    if n <= 0.0 {
        None
    } else {
        Some((n * 1000.0) as i64)
    }
}

fn first_non_null<'a>(values: &[Option<&'a Value>]) -> Option<&'a Value> {
    values
        .iter()
        .flatten()
        .copied()
        .find(|value| !value.is_null())
}

fn js_string_value(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.as_f64().map(num_text).unwrap_or_default(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn encode_uri_component(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            )
        {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn dedupe(values: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for value in values {
        if !out.contains(&value) {
            out.push(value);
        }
    }
    out
}

// ---------------------------------------------------------------- env / config

fn env_trim<'a>(env: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    env.get(key).map(|v| v.trim())
}

pub fn env_is_one(env: &BTreeMap<String, String>, key: &str) -> bool {
    env.get(key).map(String::as_str) == Some("1")
}

pub fn has_welfare_login(env: &BTreeMap<String, String>, active_session: bool) -> bool {
    crate::checkin::has_checkin_login(env, active_session)
}

pub fn auto_flags(env: &BTreeMap<String, String>) -> Vec<&'static str> {
    let mut flags = Vec::new();
    if env_is_one(env, "NIO_WELFARE_AUTO_COMPENSATE") {
        flags.push("自动补签");
    }
    if env_is_one(env, "NIO_WELFARE_AUTO_CLAIM") {
        flags.push("自动领奖");
    }
    if env_is_one(env, "NIO_WELFARE_AUTO_CLAIM_CENTER") {
        flags.push("自动领取任务中心与社群奖励");
    }
    if env_is_one(env, "NIO_WELFARE_AUTO_BROWSE") {
        flags.push("自动浏览");
    }
    if env_is_one(env, "NIO_WELFARE_AUTO_DAILY") {
        flags.push("自动逛商城与补领日签卡");
    }
    if env_is_one(env, "NIO_MYSTERY_BOX_AUTO_OPEN") {
        flags.push("自动开盒");
    }
    if env_is_one(env, "NIO_GROUP_BOX_AUTO_RECEIVE") {
        flags.push("自动领取群盲盒");
    }
    if env_is_one(env, "NIO_LANDING_BOX_AUTO_OPEN") {
        flags.push("自动开落地页盲盒");
    }
    if env_is_one(env, "NIO_ACTIVITY_AUTO_CHECKIN") {
        flags.push("自动活动签到");
    }
    flags
}

pub fn welfare_schedule_detail(env: &BTreeMap<String, String>) -> String {
    let minutes = WELFARE_INTERVAL_MS / 60_000;
    let flags = auto_flags(env);
    if flags.is_empty() {
        format!("每 {minutes} 分钟检查签到与福利任务")
    } else {
        format!(
            "每 {minutes} 分钟检查签到与福利任务 · {}",
            flags.join(" / ")
        )
    }
}

fn gateway_origin(env: &BTreeMap<String, String>) -> String {
    env_trim(env, "NIO_WELFARE_GATEWAY_ORIGIN")
        .filter(|v| !v.is_empty())
        .unwrap_or(GATEWAY_ORIGIN)
        .trim_end_matches('/')
        .to_string()
}

fn mystery_box_channel(env: &BTreeMap<String, String>) -> &'static str {
    if env_trim(env, "NIO_MYSTERY_BOX_CHANNEL")
        .map(str::to_lowercase)
        .as_deref()
        == Some("ios")
    {
        "iOS"
    } else {
        "Android"
    }
}

fn header_config(job: &WelfareJob) -> Result<BTreeMap<String, String>, String> {
    let config = crate::checkin::load_checkin_fetch_config(&job.env, job.active_session())?
        .ok_or_else(|| "请先登录蔚来账号或配置签到 Token".to_string())?;
    let mut headers = config.headers;
    headers.insert("Accept".to_string(), "application/json".to_string());
    Ok(headers)
}

// ---------------------------------------------------------------- strings

pub fn welfare_task_status(step_status: i64) -> &'static str {
    match step_status {
        0 => "not_drawn",
        1 => "in_progress",
        2 => "claimable",
        3 => "claimed",
        -1 => "task_expired",
        -2 => "award_expired",
        _ => "unknown",
    }
}

pub fn welfare_status_label(status: &str) -> &'static str {
    match status {
        "not_drawn" => "待领取任务",
        "in_progress" => "进行中",
        "claimable" => "可领取",
        "claimed" => "已领取",
        "task_expired" => "任务已失效",
        "award_expired" => "奖励已过期",
        _ => "未知状态",
    }
}

// ---------------------------------------------------------------- parsers

fn source_get<'a>(item: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    item.get(key)
}

pub fn parse_welfare_task(raw: Option<&Value>) -> Option<WelfareTask> {
    let item = obj(raw)?;
    let g = |key: &str| source_get(item, key);
    let id = {
        let candidate = text(first_non_null(&[g("id"), g("task_id"), g("todo_id")]));
        if candidate.is_empty() {
            text(g("record_id"))
        } else {
            candidate
        }
    };
    if id.is_empty() {
        return None;
    }
    let step_status = int_num(first_non_null(&[g("step_status"), g("stepStatus")])).unwrap_or(-99);
    let status = welfare_task_status(step_status);
    let record_id = match first_non_null(&[g("record_id"), g("recordId")]) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.is_empty() => None,
        Some(v) => Some(js_string_value(Some(v))),
    };
    let progress_raw = obj(g("progress"));
    let pg = |key: &str| progress_raw.and_then(|m| m.get(key));
    let finished = int_num(first_non_null(&[
        pg("finished_times"),
        pg("finished"),
        g("finished_times"),
    ]));
    let total = int_num(first_non_null(&[pg("times"), pg("total"), g("times")]));
    let progress = if finished.is_some() || total.is_some() {
        Some(WelfareProgress { finished, total })
    } else {
        None
    };
    let title = {
        let t = text(first_non_null(&[
            g("name"),
            g("title"),
            g("task_name"),
            g("award_name"),
        ]));
        if t.is_empty() {
            "福利任务".to_string()
        } else {
            t
        }
    };
    let reward = text(first_non_null(&[g("award_name"), g("award"), g("reward")]));
    let expires_at = timestamp(first_non_null(&[
        g("expire_time"),
        g("task_expire_time"),
        pg("task_expire_time"),
    ]));
    let award_type = non_empty(text(g("award_type")));
    let award_id = non_empty(text(g("award_id")));
    let record_status = int_num(first_non_null(&[g("record_status"), g("recordStatus")]));
    let link = non_empty(text(g("link")));
    Some(WelfareTask {
        id,
        title,
        reward,
        step_status,
        status: status.to_string(),
        status_label: welfare_status_label(status).to_string(),
        claimable: status == "claimable",
        record_id,
        expires_at,
        progress,
        award_type,
        award_id,
        record_status,
        link,
        finished_at: timestamp(g("check_time")),
    })
}

pub fn parse_welfare_box(task: &WelfareTask) -> Option<WelfareBox> {
    if task.award_type.as_deref() != Some("lottery") {
        return None;
    }
    let plan_id = task.award_id.clone()?;
    Some(WelfareBox {
        plan_id,
        task_id: task.id.clone(),
        title: task.title.clone(),
        reward: task.reward.clone(),
        record_id: task.record_id.clone(),
        record_status: task.record_status,
        step_status: task.step_status,
        expires_at: task.expires_at,
    })
}

pub fn parse_welfare_medal(raw: Option<&Value>) -> Option<WelfareMedal> {
    let item = obj(raw)?;
    let id = text(item.get("id"));
    if id.is_empty() {
        return None;
    }
    let name = {
        let n = text(item.get("name"));
        if n.is_empty() {
            "勋章任务".to_string()
        } else {
            n
        }
    };
    Some(WelfareMedal {
        id,
        name,
        award_name: text(item.get("award_name")),
        threshold: int_num(first_non_null(&[item.get("threshold"), item.get("times")])),
        remain_days: int_num(item.get("remain_days")),
    })
}

pub fn parse_welfare_communities(raw: Option<&Value>) -> Vec<WelfareCommunity> {
    let root = obj(raw);
    let data = obj(root.and_then(|m| m.get("data")));
    arr(data.and_then(|m| m.get("communities")))
        .iter()
        .filter_map(Value::as_object)
        .filter(|item| {
            !scalar_text(item.get("id")).is_empty() || !text(item.get("community_id")).is_empty()
        })
        .map(|item| WelfareCommunity {
            id: scalar_text(item.get("id")),
            community_id: text(item.get("community_id")),
            name: {
                let n = text(item.get("name"));
                if n.is_empty() {
                    "社群".to_string()
                } else {
                    n
                }
            },
        })
        .collect()
}

pub fn parse_center_task(raw: Option<&Value>, now: i64, source: &str) -> Option<WelfareCenterTask> {
    let item = obj(raw)?;
    let id = text(first_non_null(&[item.get("id"), item.get("task_id")]));
    if id.is_empty() {
        return None;
    }
    let finished_task = obj(item.get("finished_task"));
    let ft = |key: &str| finished_task.and_then(|m| m.get(key));
    let record_id = non_empty(text(ft("id")));
    let expires_at = timestamp(ft("expire_time"));
    let end_at = timestamp(item.get("end_time"));
    let status = int_num(ft("status"));
    let finished = int_num(item.get("finished_times"));
    let total = int_num(item.get("times"));
    let state = if record_id.is_some() {
        if status != Some(0) {
            "claimed"
        } else if expires_at.is_some_and(|at| at <= now) {
            "expired"
        } else {
            "claimable"
        }
    } else if end_at.is_some_and(|at| at <= now) {
        "expired"
    } else if finished.is_some_and(|n| n > 0) {
        "in_progress"
    } else {
        "todo"
    };
    let title = {
        let t = text(item.get("name"));
        if t.is_empty() {
            "任务".to_string()
        } else {
            t
        }
    };
    Some(WelfareCenterTask {
        id,
        title,
        award: text(item.get("award_name")),
        award_type: non_empty(text(item.get("award_type"))),
        plan_id: non_empty(text(item.get("award_id"))),
        state: state.to_string(),
        record_id,
        start_at: timestamp(item.get("start_time")),
        end_at,
        expires_at,
        finished,
        total,
        link: non_empty(text(item.get("link"))),
        source: source.to_string(),
    })
}

pub fn normalize_welfare_center(value: Option<&Value>) -> WelfareCenter {
    let raw = obj(value);
    let g = |key: &str| raw.and_then(|m| m.get(key));
    let medals = arr(g("medals"))
        .iter()
        .filter_map(Value::as_object)
        .filter(|item| !text(item.get("id")).is_empty())
        .map(|item| WelfareMedal {
            id: text(item.get("id")),
            name: text(item.get("name")),
            award_name: text(item.get("award_name")),
            threshold: nullable_int(item.get("threshold")),
            remain_days: nullable_int(item.get("remain_days")),
        })
        .collect();
    let states = ["todo", "in_progress", "claimable", "claimed", "expired"];
    let tasks = arr(g("tasks"))
        .iter()
        .filter_map(Value::as_object)
        .filter(|item| !text(item.get("id")).is_empty())
        .map(|item| {
            let state = text(item.get("state"));
            WelfareCenterTask {
                id: text(item.get("id")),
                title: text(item.get("title")),
                award: text(item.get("award")),
                award_type: non_empty(text(item.get("awardType"))),
                plan_id: non_empty(text(item.get("planId"))),
                state: if states.contains(&state.as_str()) {
                    state
                } else {
                    "todo".to_string()
                },
                record_id: non_empty(text(item.get("recordId"))),
                start_at: nullable_int(item.get("startAt")),
                end_at: nullable_int(item.get("endAt")),
                expires_at: nullable_int(item.get("expiresAt")),
                finished: nullable_int(item.get("finished")),
                total: nullable_int(item.get("total")),
                link: non_empty(text(item.get("link"))),
                source: {
                    let s = text(item.get("source"));
                    if s.is_empty() {
                        "福利中心".to_string()
                    } else {
                        s
                    }
                },
            }
        })
        .collect();
    let communities = arr(g("communities"))
        .iter()
        .filter_map(Value::as_object)
        .filter(|item| !text(item.get("id")).is_empty())
        .map(|item| WelfareCommunity {
            id: text(item.get("id")),
            community_id: text(item.get("communityId")),
            name: text(item.get("name")),
        })
        .collect();
    WelfareCenter {
        credit: nullable_int(g("credit")),
        medals,
        tasks,
        communities,
    }
}

fn normalize_number_map(value: Option<&Value>) -> BTreeMap<String, i64> {
    let mut out = BTreeMap::new();
    if let Some(map) = obj(value) {
        for (key, val) in map {
            if let Some(n) = int_num(Some(val)) {
                out.insert(key.clone(), n);
            }
        }
    }
    out
}

pub fn normalize_auto_value(value: Option<&Value>) -> Value {
    let raw = obj(value);
    let g = |key: &str| raw.and_then(|m| m.get(key));
    let claimed = dedupe(
        arr(g("claimedRecordIds"))
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
    );
    let mut opened_boxes: Vec<Value> = Vec::new();
    for item in arr(g("openedBoxes")).iter().filter_map(Value::as_object) {
        let plan_id = text(item.get("planId"));
        if plan_id.is_empty() {
            continue;
        }
        opened_boxes.push(json!({
            "planId": plan_id,
            "drawingId": non_empty(text(item.get("drawingId"))),
            "prize": text(item.get("prize")),
            "prizeType": text(item.get("prizeType")),
            "received": boolv(item.get("received")),
            "at": int_num(item.get("at")).unwrap_or(0),
        }));
    }
    if opened_boxes.len() > MAX_OPENED_BOXES {
        let keep = opened_boxes.len() - MAX_OPENED_BOXES;
        opened_boxes.drain(0..keep);
    }
    let mut pending_prizes = serde_json::Map::new();
    for (id, last) in obj(g("pendingPrizes")).into_iter().flatten() {
        let number = |key: &str| int_num(last.get(key));
        if let (Some(tries), Some(at)) = (number("tries"), number("at")) {
            pending_prizes.insert(id.clone(), json!({"tries": tries, "at": at}));
        }
    }
    let mut pending_boxes = serde_json::Map::new();
    for (id, held) in obj(g("pendingBoxes")).into_iter().flatten() {
        if let Some(at) = int_num(held.get("at")) {
            let title = text(held.get("title"));
            pending_boxes.insert(id.clone(), json!({"title": title, "at": at}));
        }
    }
    let problems = obj(g("problems")).into_iter().flatten();
    let problems = problems.filter(|(_, problem)| problem.is_string());
    let problems: Map<String, Value> = problems.map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut browsed = BTreeMap::new();
    if let Some(map) = obj(g("browsedTasks")) {
        for (key, val) in map {
            if let Some(n) = int_num(Some(val)) {
                if n > 0 {
                    browsed.insert(key.clone(), n);
                }
            }
        }
    }
    let mut activities = BTreeMap::new();
    if let Some(map) = obj(g("checkedInActivities")) {
        for (key, val) in map {
            let day = text(Some(val));
            if !day.is_empty() {
                activities.insert(key.clone(), day);
            }
        }
    }
    let received = dedupe(
        arr(g("receivedGroupBoxes"))
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
    );
    json!({
        "lastCompensateDay": non_empty(text(g("lastCompensateDay"))),
        "lastAction": non_empty(text(g("lastAction"))),
        "lastActionAt": int_num(g("lastActionAt")),
        "claimedRecordIds": claimed,
        "failedClaims": normalize_number_map(g("failedClaims")),
        "openedBoxes": opened_boxes,
        "pendingPrizes": pending_prizes,
        "pendingBoxes": pending_boxes,
        "problems": problems,
        "failedOpens": normalize_number_map(g("failedOpens")),
        "browsedTasks": browsed,
        "receivedGroupBoxes": received,
        "checkedInActivities": activities,
    })
}

pub fn normalize_auto_state(value: Option<&Value>) -> WelfareAutoState {
    serde_json::from_value(normalize_auto_value(value)).unwrap_or_default()
}

pub(crate) fn response_items(value: Option<&Value>) -> &[Value] {
    if let Some(items) = value.and_then(Value::as_array) {
        return items;
    }
    let data = obj(value).and_then(|m| m.get("data"));
    if let Some(items) = data.and_then(Value::as_array) {
        return items;
    }
    let data_record = obj(data);
    if let Some(items) = data_record
        .and_then(|m| m.get("items"))
        .and_then(Value::as_array)
    {
        return items;
    }
    data_record
        .and_then(|m| m.get("list"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

pub fn is_not_expired(expires_at: Option<i64>, now: i64) -> bool {
    expires_at.is_none_or(|at| at > now)
}

pub fn is_unclaimed(record_status: Option<i64>) -> bool {
    record_status != Some(1)
}

/// A finished task whose reward is still there.
fn can_be_claimed(task: &WelfareTask, now: i64) -> bool {
    task.claimable
        && task.record_id.is_some()
        && is_unclaimed(task.record_status)
        && is_not_expired(task.expires_at, now)
}

/// Whether NIO said this about the matter itself.
pub(crate) fn answered(problem: &str) -> bool {
    !UNANSWERED.iter().any(|words| problem.contains(words))
}

/// Whether this failed in the last hours. Meanwhile nothing is asked of NIO for it again.
fn failed_lately(failed: &BTreeMap<String, i64>, key: &str, now: i64) -> bool {
    failed
        .get(key)
        .is_some_and(|&at| at != 0 && now - at < CLAIM_RETRY_COOLDOWN_MS)
}

/// Under which names a task is in `failed_claims` and in `browsed_tasks`.
pub(crate) struct TaskKeys {
    pub(crate) failed: String,
    pub(crate) tries: String,
}

impl WelfareAutoState {
    /// Nothing is asked of NIO for this in the next hours, and the page goes on saying why. Whether
    /// to tell, see [`Self::explain`].
    pub(crate) fn refused(
        &mut self,
        key: &str,
        now: i64,
        problem: String,
        errors: &mut Vec<String>,
    ) -> bool {
        errors.push(problem.clone());
        self.failed_claims.insert(key.to_string(), now);
        self.explain(key, problem)
    }

    /// Keeps the reason for the page. Whether to tell: there was none before, or only now NIO gives
    /// one. Its words can change with every answer; that is for the page. What was not answered does
    /// not replace what NIO said.
    fn explain(&mut self, key: &str, problem: String) -> bool {
        let known = self.problems.get(key);
        let tell = known.is_none_or(|known| answered(&problem) && !answered(known));
        if known.is_none() || answered(&problem) {
            self.problems.insert(key.to_string(), problem);
        }
        tell
    }

    pub(crate) fn settled(&mut self, key: &str) {
        self.problems.remove(key);
        self.failed_claims.remove(key);
    }

    /// Whether this failed in the last hours; the reason goes to `waiting`.
    pub(crate) fn waits(&self, key: &str, now: i64, waiting: &mut Vec<String>) -> bool {
        self.waits_for(CLAIM_RETRY_COOLDOWN_MS, key, now, waiting)
    }

    fn waits_for(&self, pause: i64, key: &str, now: i64, waiting: &mut Vec<String>) -> bool {
        let failed = self.failed_claims.get(key);
        let waits = failed.is_some_and(|at| now - at < pause);
        if waits {
            waiting.extend(self.problems.get(key).cloned());
        }
        waits
    }

    /// The same for a task that is reported to NIO. Whether NIO counts it can take a day, or several
    /// reports, or it never does: each pause is twice as long as the one before.
    pub(crate) fn task_waits(&self, task: &TaskKeys, now: i64, waiting: &mut Vec<String>) -> bool {
        let tries = self.browsed_tasks.get(&task.tries).copied().unwrap_or(0);
        let pause = CLAIM_RETRY_COOLDOWN_MS << (tries - 1).clamp(0, 5);
        self.waits_for(pause.min(MAX_TASK_PAUSE_MS), &task.failed, now, waiting)
    }

    /// A task was reported, or refused, and is not done: the next pause is longer.
    pub(crate) fn task_tried(&mut self, task: &TaskKeys) {
        *self.browsed_tasks.entry(task.tries.clone()).or_insert(0) += 1;
    }

    /// NIO can go on listing a task that is done; it is not looked at again for some hours.
    pub(crate) fn task_done(&mut self, task: &TaskKeys, now: i64) {
        self.settled(&task.failed);
        self.browsed_tasks.remove(&task.tries);
        self.failed_claims.insert(task.failed.clone(), now);
    }

    fn hold_box(&mut self, (plan_id, title): (String, String), now: i64) {
        self.pending_boxes
            .insert(plan_id, PendingBox { title, at: now });
    }

    pub(crate) fn forget_old(&mut self, now: i64) {
        let recent = |_: &String, at: &mut i64| now - *at < FORGET_FAILURES_MS;
        self.failed_claims.retain(recent);
        self.failed_opens.retain(recent);
        let (claims, opens) = (&self.failed_claims, &self.failed_opens);
        self.problems
            .retain(|key, _| claims.contains_key(key) || opens.contains_key(key));
        self.pending_boxes
            .retain(|_, held| now - held.at < PENDING_BOX_MS);
    }
}

pub fn build_welfare_snapshot_from_responses(
    input: &WelfareResponses,
    now: i64,
) -> WelfareSnapshot {
    let checkin_root = obj(input.checkin_info.as_ref());
    let checkin_data = obj(checkin_root.and_then(|m| m.get("data")));
    let home_root = obj(input.task_home.as_ref());
    let home_data = obj(home_root.and_then(|m| m.get("data")));
    let home_info = obj(home_data.and_then(|m| m.get("check_in_info")));
    let cd = |key: &str| checkin_data.and_then(|m| m.get(key));
    let hd = |key: &str| home_data.and_then(|m| m.get(key));
    let hi = |key: &str| home_info.and_then(|m| m.get(key));

    // Without its own answer, the page of the tasks has to say whether today is checked in.
    let checkin = if checkin_data.is_some_and(|m| !m.is_empty())
        || hi("checked_in").is_some_and(|value| !value.is_null())
    {
        Some(WelfareCheckin {
            checked_in: boolv(first_non_null(&[cd("checked_in"), hi("checked_in")])),
            can_compensate: boolv(first_non_null(&[
                cd("can_compensate"),
                hi("can_compensate"),
            ])),
            continuous_days: int_num(first_non_null(&[
                cd("continuous_checkin_days"),
                hi("continuous_days"),
            ]))
            .unwrap_or(0),
            accumulate_days: int_num(first_non_null(&[
                hi("accumulate_days"),
                cd("accumulate_days"),
            ]))
            .unwrap_or(0),
            credit: int_num(first_non_null(&[hi("credit"), cd("credit")])).unwrap_or(0),
            tip: non_empty(text(cd("tip"))),
        })
    } else {
        None
    };

    let calendar = arr(hd("calender"))
        .iter()
        .filter_map(Value::as_object)
        .filter_map(|item| {
            let day = text(item.get("date_str"));
            if day.is_empty() {
                return None;
            }
            Some(WelfareCalendarDay {
                day,
                checked: boolv(item.get("has_checked")),
                today: boolv(item.get("is_today")),
                future: boolv(item.get("is_future")),
                tips: non_empty(text(item.get("tips"))),
            })
        })
        .collect();

    let in_progress: Vec<WelfareTask> = response_items(input.in_progress.as_ref())
        .iter()
        .filter_map(|v| parse_welfare_task(Some(v)))
        .collect();
    let completed: Vec<WelfareTask> = response_items(input.completed.as_ref())
        .iter()
        .filter_map(|v| parse_welfare_task(Some(v)))
        .collect();

    let mut claimable: Vec<(String, WelfareTask)> = Vec::new();
    for task in in_progress.iter().chain(completed.iter()) {
        let Some(record_id) = task.record_id.as_ref() else {
            continue;
        };
        if !can_be_claimed(task, now) {
            continue;
        }
        if let Some(entry) = claimable.iter_mut().find(|(id, _)| id == record_id) {
            entry.1 = task.clone();
        } else {
            claimable.push((record_id.clone(), task.clone()));
        }
    }

    let mut boxes_by_plan: Vec<(String, WelfareBox)> = Vec::new();
    for task in in_progress.iter().chain(completed.iter()) {
        let Some(box_item) = parse_welfare_box(task) else {
            continue;
        };
        if !is_not_expired(box_item.expires_at, now) {
            continue;
        }
        if let Some(entry) = boxes_by_plan
            .iter_mut()
            .find(|(id, _)| id == &box_item.plan_id)
        {
            entry.1 = box_item;
        } else {
            boxes_by_plan.push((box_item.plan_id.clone(), box_item));
        }
    }

    let reward_root = obj(input.reward_config.as_ref());
    let reward_data = obj(reward_root.and_then(|m| m.get("data")));
    let center = WelfareCenter {
        credit: int_num(reward_data.and_then(|m| m.get("credit"))),
        medals: arr(hd("medal_task"))
            .iter()
            .filter_map(|v| parse_welfare_medal(Some(v)))
            .collect(),
        tasks: input
            .center_tasks
            .iter()
            .filter_map(|(raw, source)| parse_center_task(Some(raw), now, source))
            .collect(),
        communities: parse_welfare_communities(input.communities.as_ref()),
    };

    WelfareSnapshot {
        ok: true,
        at: now,
        error: None,
        checkin,
        calendar,
        tasks: in_progress,
        claimable: claimable.into_iter().map(|(_, task)| task).collect(),
        boxes: boxes_by_plan.into_iter().map(|(_, b)| b).collect(),
        center,
        exchange_card: None,
        square_tasks: Vec::new(),
        benefit_tasks: Vec::new(),
        auto: WelfareAutoState::default(),
        daily: None,
        season: None,
        finished: Vec::new(),
        unread: Vec::new(),
    }
}

/// The answers a check cannot do without.
const CORE: [&str; 4] = ["info", "home", "in_progress", "completed"];

/// Puts back what could not be read this time but was there before. What is about one day is only
/// used on that day.
fn completed_from(mut new: WelfareSnapshot, old: Option<&WelfareSnapshot>) -> WelfareSnapshot {
    let Some(old) = old.filter(|old| old.at > 0 && !new.unread.is_empty()) else {
        return new;
    };
    let unread = std::mem::take(&mut new.unread);
    let lost = |answer: &str| unread.iter().any(|missing| missing == answer);
    let day = crate::checkin::local_day_key;
    let same_day = day(new.at) == day(old.at);
    match (&mut new.checkin, &old.checkin) {
        // These two are not about one day, and only the page of the tasks has them.
        (Some(checkin), Some(before)) if lost("home") => {
            checkin.accumulate_days = checkin.accumulate_days.max(before.accumulate_days);
            checkin.credit = before.credit;
        }
        (None, before) if same_day && (lost("info") || lost("home")) => {
            new.checkin = before.clone();
        }
        _ => {}
    }
    if lost("home") {
        new.center.medals = old.center.medals.clone();
        if same_day {
            new.calendar = old.calendar.clone();
        }
    }
    let claimed = new.auto.claimed_record_ids.clone();
    let claimed = |id: &Option<String>| id.as_ref().is_some_and(|id| claimed.contains(id));
    if lost("in_progress") {
        let tasks = old.tasks.iter().filter(|task| !claimed(&task.record_id));
        new.tasks = tasks.cloned().collect();
    }
    // Only what came with an answer that is missing: the others say that it is gone.
    for task in &old.claimable {
        let same = |other: &WelfareTask| other.record_id == task.record_id;
        let from = match task {
            _ if old.tasks.iter().any(same) => "in_progress",
            _ if old.benefit_tasks.iter().any(same) => "benefits",
            _ => "completed",
        };
        if lost(from)
            && can_be_claimed(task, new.at)
            && !claimed(&task.record_id)
            && !new.claimable.iter().any(same)
        {
            new.claimable.push(task.clone());
        }
    }
    for item in &old.boxes {
        let running = old.tasks.iter().any(|task| task.id == item.task_id);
        let from = if running { "in_progress" } else { "completed" };
        let listed = |other: &WelfareBox| other.plan_id == item.plan_id;
        if lost(from) && is_not_expired(item.expires_at, new.at) && !new.boxes.iter().any(listed) {
            new.boxes.push(item.clone());
        }
    }
    if lost("benefits") {
        new.benefit_tasks = old.benefit_tasks.clone();
    }
    if lost("credit") {
        new.center.credit = old.center.credit;
    }
    if lost("joined") {
        new.center.communities = old.center.communities.clone();
    }
    for task in &old.center.tasks {
        let community = task.source != CENTER && lost("joined");
        let same = |other: &WelfareCenterTask| other.id == task.id && other.source == task.source;
        if !community && !lost(&format!("tasks:{}", task.source))
            || new.center.tasks.iter().any(same)
        {
            continue;
        }
        let mut task = task.clone();
        let over = match task.state.as_str() {
            "claimable" => task.expires_at,
            "todo" | "in_progress" => task.end_at,
            _ => None,
        };
        if claimed(&task.record_id) {
            task.state = "claimed".to_string();
        } else if over.is_some_and(|at| at <= new.at) {
            task.state = "expired".to_string();
        }
        new.center.tasks.push(task);
    }
    if lost("square") {
        new.exchange_card = old.exchange_card.clone();
        if same_day {
            new.square_tasks = old.square_tasks.clone();
        }
    }
    const NOTE: &str = "（没有读到的部分是上次的内容）";
    new.error = new.error.map(|error| match error.contains(NOTE) {
        true => error,
        false => error + NOTE,
    });
    // What the one before did not have either. Without the list of communities nobody asked for the
    // tasks of each.
    let of_community =
        |answer: &String| answer.starts_with("tasks:") && *answer != format!("tasks:{CENTER}");
    let joined = |unread: &[String]| unread.iter().any(|answer| answer == "joined");
    let mut missing = unread.clone();
    missing.retain(|answer| {
        old.unread.contains(answer) || of_community(answer) && joined(&old.unread)
    });
    if joined(&unread) {
        missing.extend(old.unread.iter().filter(|a| of_community(a)).cloned());
    }
    new.unread = missing;
    new
}

// ---------------------------------------------------------------- file persistence

pub(crate) const ONVO_FILE: &str = "welfare-onvo.json";
pub(crate) const FIREFLY_FILE: &str = "welfare-firefly.json";

/// One person has the same directory with every brand, but each brand has tasks of its own.
fn snapshot_file(brand: Brand) -> &'static str {
    match brand {
        Brand::Onvo => ONVO_FILE,
        Brand::Firefly => FIREFLY_FILE,
        Brand::Nio => "welfare.json",
    }
}

pub fn write_welfare_snapshot(
    account_dir: &Path,
    snapshot: &WelfareSnapshot,
) -> Result<(), String> {
    write_welfare_snapshot_of(account_dir, Brand::Nio, snapshot)
}

pub(crate) fn write_welfare_snapshot_of(
    account_dir: &Path,
    brand: Brand,
    snapshot: &WelfareSnapshot,
) -> Result<(), String> {
    let value = serde_json::to_value(snapshot).map_err(|e| e.to_string())?;
    write_json_atomic(
        &account_dir.join(snapshot_file(brand)),
        &json!({ "snapshot": value }),
    )
}

/// Mirrors `readWelfareSnapshot` in `scripts/fetch-welfare.ts` (accepts `{snapshot}` or bare snapshot).
pub fn read_welfare_snapshot_value(account_dir: &Path) -> Option<Value> {
    read_welfare_snapshot_of(account_dir, Brand::Nio)
}

pub(crate) fn read_welfare_snapshot_of(account_dir: &Path, brand: Brand) -> Option<Value> {
    let value = read_json_file(&account_dir.join(snapshot_file(brand)))?;
    let raw = match &value {
        Value::Object(map) if map.contains_key("snapshot") => {
            map.get("snapshot").unwrap_or(&Value::Null)
        }
        _ => &value,
    };
    let object = raw.as_object()?;
    let ok = object.get("ok")?;
    if !ok.is_boolean() {
        return None;
    }
    let at = object
        .get("at")
        .filter(|v| v.is_number())
        .cloned()
        .unwrap_or_else(|| json!(0));
    let error = object
        .get("error")
        .filter(|v| v.is_string())
        .cloned()
        .unwrap_or(Value::Null);
    let checkin = object
        .get("checkin")
        .filter(|v| !v.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    let list = |key: &str| {
        object
            .get(key)
            .filter(|v| v.is_array())
            .cloned()
            .unwrap_or_else(|| json!([]))
    };
    let center = serde_json::to_value(normalize_welfare_center(object.get("center"))).ok()?;
    let auto = normalize_auto_value(object.get("auto"));
    let exchange_card = object.get("exchangeCard").cloned().unwrap_or_default();
    let square_tasks = list("squareTasks");
    let benefit_tasks: Vec<Value> = object
        .get("benefitTasks")
        .or_else(|| object.get("scriptTasks"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut snapshot = json!({
        "ok": ok,
        "at": at,
        "error": error,
        "checkin": checkin,
        "calendar": list("calendar"),
        "tasks": list("tasks"),
        "claimable": list("claimable"),
        "boxes": list("boxes"),
        "center": center,
        "exchangeCard": exchange_card,
        "squareTasks": square_tasks,
        "benefitTasks": benefit_tasks,
        "auto": auto,
    });
    if brand == Brand::Onvo {
        snapshot["finished"] = list("finished");
        snapshot["daily"] = object.get("daily").cloned().unwrap_or_default();
    }
    if brand == Brand::Firefly {
        snapshot["season"] = object.get("season").cloned().unwrap_or_default();
    }
    Some(snapshot)
}

pub fn read_welfare_snapshot_typed(account_dir: &Path) -> Option<WelfareSnapshot> {
    serde_json::from_value(read_welfare_snapshot_value(account_dir)?).ok()
}

// ---------------------------------------------------------------- job & session transport

#[derive(Clone)]
pub struct WelfareJob {
    pub account_dir: PathBuf,
    pub data_dir: PathBuf,
    pub db_dir: PathBuf,
    pub env: BTreeMap<String, String>,
    pub profile: Option<String>,
    pub login: Option<SavedLogin>,
    pub renew: Option<RenewHook>,
    pub now: i64,
    pub sleep: Option<SleepFn>,
    pub blackbox: Option<BlackboxFn>,
    pub pause_ms: Option<PauseFn>,
    /// Named in notifications when several accounts collect benefits.
    pub account: Option<String>,
    session: Arc<Mutex<Option<SavedLogin>>>,
}

impl WelfareJob {
    pub fn new(
        account_dir: PathBuf,
        data_dir: PathBuf,
        db_dir: PathBuf,
        env: BTreeMap<String, String>,
        profile: Option<String>,
        now: i64,
    ) -> Self {
        Self {
            account_dir,
            data_dir,
            db_dir,
            env,
            profile,
            login: None,
            renew: None,
            now,
            sleep: None,
            blackbox: None,
            pause_ms: None,
            account: None,
            session: Arc::new(Mutex::new(None)),
        }
    }

    pub fn active_session(&self) -> bool {
        self.profile.is_some()
    }

    pub(crate) fn brand(&self) -> Brand {
        let login = self.login.as_ref();
        login.map(|login| login.brand).unwrap_or_default()
    }

    pub(crate) fn sleep(&self) -> SleepFn {
        self.sleep.clone().unwrap_or_else(|| {
            Arc::new(|ms| Box::pin(tokio::time::sleep(Duration::from_millis(ms))))
        })
    }

    fn pause(&self) -> PauseFn {
        self.pause_ms
            .clone()
            .unwrap_or_else(|| Arc::new(default_pause))
    }
}

pub fn default_pause(attempt: u32) -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or(0);
    1200 + (attempt as u64 % 4) * 400 + nanos % 600
}

fn session_headers(
    headers: &BTreeMap<String, String>,
    token: &str,
) -> Result<BTreeMap<String, String>, String> {
    let mut out = headers.clone();
    out.retain(|key, _| {
        let lower = key.to_lowercase();
        lower != "cookie" && lower != "host" && lower != "authorization"
    });
    out.insert("Authorization".to_string(), format!("Bearer {token}"));
    nio_fetch::sanitize_headers(&out)
}

async fn refresh_session(machine: &mut SessionMachine, job: &WelfareJob) -> bool {
    let Some(hook) = job.renew.as_ref() else {
        return false;
    };
    if machine.pending() {
        return false;
    }
    let Some(prior) = machine.begin_refresh(false, job.now) else {
        return false;
    };
    let web = (hook.0)(prior.clone()).await;
    let prior_token = prior.token.clone();
    machine
        .complete_refresh(&prior, web, job.now)
        .is_some_and(|next| next.token != prior_token)
}

fn store_login(session: &Arc<Mutex<Option<SavedLogin>>>, machine: &SessionMachine) {
    if let (Some(current), Ok(mut cell)) = (machine.current(), session.lock()) {
        *cell = Some(current.clone());
    }
}

/// Sends one request with active-session bearer auth, renewal and a single replay after
/// the token rotates (same pattern as `send_checkin_request`).
pub(crate) async fn send_welfare_request<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    url: &str,
    method: &str,
    headers: &BTreeMap<String, String>,
    body: Option<&str>,
) -> Result<(u16, Option<Value>, String), String> {
    let unreached = |error: String| format!("{}：{error}", UNANSWERED[0]);
    let upper = method.to_uppercase();
    let request_body = if upper == "GET" || upper == "HEAD" {
        None
    } else {
        body.map(str::to_string)
    };
    let parsed = Url::parse(url).map_err(|e| e.to_string())?;
    if !job.active_session() {
        let response = transport
            .send(HttpRequest {
                url: parsed,
                method: upper,
                headers: headers.clone(),
                body: request_body,
            })
            .await
            .map_err(unreached)?;
        let text = String::from_utf8_lossy(&response.body).into_owned();
        let payload = serde_json::from_str::<Value>(text.trim()).ok();
        return Ok((response.status, payload, text));
    }
    if allowed_route(&parsed, &upper).is_none() {
        // Explicit self-hosted/test override (`NIO_WELFARE_GATEWAY_ORIGIN`) redirects welfare
        // traffic to an operator-configured origin; keep rejecting credentials in the URL.
        let origin = parsed.origin().ascii_serialization();
        let overridden = parsed.username().is_empty()
            && parsed.password().is_none()
            && env_trim(&job.env, "NIO_WELFARE_GATEWAY_ORIGIN")
                .filter(|value| !value.is_empty())
                .map(|value| value.trim_end_matches('/') == origin)
                .unwrap_or(false);
        if !overridden {
            return Err("该地址不支持蔚来账号授权".to_string());
        }
    }
    let login = job
        .login
        .clone()
        .ok_or_else(|| "请先登录蔚来账号".to_string())?;
    if let Ok(mut cell) = job.session.lock() {
        if cell.is_none() {
            *cell = Some(login.clone());
        }
    }
    let current_login = job
        .session
        .lock()
        .ok()
        .and_then(|cell| cell.clone())
        .unwrap_or(login);
    let mut machine = SessionMachine::new();
    machine.restore(Some(current_login.clone()), job.now);
    refresh_session(&mut machine, job).await;
    store_login(&job.session, &machine);
    let mut retried = false;
    loop {
        let current = machine
            .current()
            .cloned()
            .unwrap_or_else(|| current_login.clone());
        let out_headers = session_headers(headers, &current.token)?;
        let response = transport
            .send(HttpRequest {
                url: parsed.clone(),
                method: upper.clone(),
                headers: out_headers,
                body: request_body.clone(),
            })
            .await
            .map_err(unreached)?;
        let text = String::from_utf8_lossy(&response.body).into_owned();
        let payload = serde_json::from_str::<Value>(text.trim()).ok();
        let session_error =
            classify_session_response(false, false, response.status, payload.as_ref())
                .filter(|err| matches!(err.kind, NioErrorKind::Auth | NioErrorKind::Sign));
        if let Some(err) = session_error {
            if !retried {
                retried = true;
                machine.reject_current(&current.token);
                if refresh_session(&mut machine, job).await {
                    store_login(&job.session, &machine);
                    continue;
                }
            }
            return Err(err.message);
        }
        store_login(&job.session, &machine);
        return Ok((response.status, payload, text));
    }
}

// ---------------------------------------------------------------- gateway requests

pub(crate) async fn request_welfare<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    path: &str,
    method: &str,
    body: Option<&str>,
    content_type: Option<&str>,
    gateway_params: bool,
) -> Result<Value, String> {
    let gateway = match job.brand() {
        Brand::Onvo => ONVO_TASK_GATEWAY,
        Brand::Firefly => FIREFLY_TASK_GATEWAY,
        _ => TASK_GATEWAY,
    };
    let mut url = Url::parse(&format!("{}{gateway}{path}", gateway_origin(&job.env)))
        .map_err(|e| e.to_string())?;
    if method == "POST" && gateway_params {
        url.query_pairs_mut()
            .append_pair("app_id", "10086")
            .append_pair("timestamp", &(now_ms() / 1000).to_string());
    }
    let mut headers = header_config(job)?;
    if let Some(ct) = content_type {
        headers.insert("Content-Type".to_string(), ct.to_string());
    }
    let (status, payload, _) =
        send_welfare_request(transport, job, url.as_str(), method, &headers, body).await?;
    if !(200..300).contains(&status) {
        return Err(format!("福利接口 HTTP {status}"));
    }
    let Some(raw) = payload else {
        return Err("福利接口返回不是合法 JSON".to_string());
    };
    let Some(map) = raw.as_object() else {
        return Err("福利接口返回格式异常".to_string());
    };
    let code = first_non_null(&[map.get("result_code"), map.get("resultCode")]);
    if let Some(code) = code {
        let code_text = js_string_value(Some(code));
        if !code_text.is_empty() && code_text != "success" && code_text != "0000" {
            let message = first_non_null(&[
                map.get("display_msg"),
                map.get("message"),
                map.get("debug_msg"),
                map.get("result_desc"),
            ])
            .map(|v| js_string_value(Some(v)))
            .unwrap_or(code_text);
            return Err(format!("福利接口失败: {message}"));
        }
    }
    Ok(raw)
}

pub(crate) async fn request_mystery<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    gateway: &str,
    path: &str,
    method: &str,
    body: Option<&str>,
    extra: &[(&str, &str)],
) -> Result<Value, String> {
    let url = format!("{}{}{}", gateway_origin(&job.env), gateway, path);
    let mut headers = header_config(job)?;
    for (key, value) in extra {
        headers.insert((*key).to_string(), (*value).to_string());
    }
    if body.is_some_and(|b| !b.is_empty()) {
        headers.insert("Content-Type".to_string(), "application/json".to_string());
    }
    let (status, payload, _) =
        send_welfare_request(transport, job, &url, method, &headers, body).await?;
    if !(200..300).contains(&status) {
        return Err(format!("盲盒接口 HTTP {status}"));
    }
    let Some(raw) = payload else {
        return Err("盲盒接口返回不是合法 JSON".to_string());
    };
    if !raw.is_object() {
        return Err("盲盒接口返回格式异常".to_string());
    }
    Ok(raw)
}

async fn request_activity<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    gateway: &str,
    path: &str,
    method: &str,
    body: Option<&str>,
) -> Result<Value, String> {
    let url = format!("{}{}{}", gateway_origin(&job.env), gateway, path);
    let mut headers = header_config(job)?;
    if body.is_some() {
        headers.insert("Content-Type".to_string(), "application/json".to_string());
    }
    let (status, payload, _) =
        send_welfare_request(transport, job, &url, method, &headers, body).await?;
    if !(200..300).contains(&status) {
        return Err(format!("活动接口 HTTP {status}"));
    }
    let Some(raw) = payload else {
        return Err("活动接口返回格式异常".to_string());
    };
    if !raw.is_object() {
        return Err("活动接口返回格式异常".to_string());
    }
    Ok(raw)
}

pub(crate) fn result_code(raw: &Value) -> String {
    let map = raw.as_object();
    text(first_non_null(&[
        map.and_then(|m| m.get("result_code")),
        map.and_then(|m| m.get("resultCode")),
    ]))
    .to_lowercase()
}

fn result_message(raw: &Value, keys: &[&str], fallback: &str) -> String {
    let map = raw.as_object();
    let values: Vec<Option<&Value>> = keys
        .iter()
        .map(|key| map.and_then(|m| m.get(*key)))
        .collect();
    let message = text(first_non_null(&values));
    if message.is_empty() {
        fallback.to_string()
    } else {
        message
    }
}

pub(crate) fn mystery_message(raw: &Value, fallback: &str) -> String {
    result_message(
        raw,
        &["display_msg", "message", "debug_msg", "result_desc"],
        fallback,
    )
}

fn activity_message(raw: &Value, fallback: &str) -> String {
    result_message(raw, &["display_msg", "message", "debug_msg"], fallback)
}

// ---------------------------------------------------------------- welfare snapshot fetch

async fn fetch_task_center_items<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    resource_id: &str,
    max_pages: usize,
) -> Result<Vec<Value>, String> {
    let mut items = Vec::new();
    for page in 1..=max_pages {
        let path = format!(
            "/n/a/app/bs/csd-task/in/v2/page?resource_id={}&page_no={page}",
            encode_uri_component(resource_id)
        );
        let raw = request_welfare(transport, job, &path, "GET", None, None, true).await?;
        let data = obj(raw.get("data"));
        let page_items = arr(data.and_then(|m| m.get("items")));
        items.extend(page_items.iter().cloned());
        if !boolv(data.and_then(|m| m.get("has_more"))) || page_items.is_empty() {
            break;
        }
    }
    Ok(items)
}

pub async fn fetch_welfare_snapshot_with<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    now: i64,
) -> Result<WelfareSnapshot, String> {
    let core_paths = [
        "/n/c/user/checkin/info".to_string(),
        format!(
            "/n/c/award/task/home?collection_id={WELFARE_COLLECTION_ID}&event=checkin"
        ),
        format!(
            "/n/a/app/bs/csd-task/in/v2/welfare/task/in_progress?business_type={WELFARE_BUSINESS_TYPE}"
        ),
        format!(
            "/n/a/app/bs/csd-task/in/v2/completed/page?business_type={WELFARE_BUSINESS_TYPE}"
        ),
    ];
    let mut values: Vec<Option<Value>> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let mut unread: Vec<String> = Vec::new();
    for (path, answer) in core_paths.iter().zip(CORE) {
        match request_welfare(transport, job, path, "GET", None, None, true).await {
            Ok(value) => values.push(Some(value)),
            Err(err) => {
                values.push(None);
                unread.push(answer.to_string());
                errors.push(err);
            }
        }
    }
    if errors.len() == core_paths.len() {
        return Err(errors
            .first()
            .cloned()
            .unwrap_or_else(|| "福利接口失败".to_string()));
    }

    let reward_config = request_welfare(
        transport,
        job,
        "/n/a/csd/reward/config",
        "GET",
        None,
        None,
        true,
    )
    .await;
    // Read-only square summary (exchange cards + schedule tasks) and the business_type=7 feed
    // are always loaded so the status view works even when every auto switch is off.
    let square = read_square(transport, job).await;
    let benefit_feed = request_welfare(
        transport,
        job,
        &format!("/n/a/app/bs/csd-task/in/v2/welfare/task/in_progress?business_type={WELFARE_BENEFIT_BUSINESS_TYPE}"),
        "GET",
        None,
        None,
        true,
    )
    .await;
    let center_items = fetch_task_center_items(transport, job, WELFARE_CENTER_RESOURCE_ID, 6).await;
    let joined = request_welfare(
        transport,
        job,
        "/n/a/csd_community/h5/community/joined",
        "GET",
        None,
        None,
        true,
    )
    .await;
    let communities = joined
        .as_ref()
        .ok()
        .map(|value| parse_welfare_communities(Some(value)))
        .unwrap_or_default();
    let mut center_tasks: Vec<(Value, String)> = center_items
        .as_ref()
        .map(|items| {
            items
                .iter()
                .map(|raw| (raw.clone(), CENTER.to_string()))
                .collect()
        })
        .unwrap_or_default();
    for community in &communities {
        match fetch_task_center_items(transport, job, &community.id, 2).await {
            Ok(items) => {
                for raw in items {
                    center_tasks.push((raw, community.name.clone()));
                }
            }
            Err(err) => {
                unread.push(format!("tasks:{}", community.name));
                errors.push(format!("{}：{err}", community.name));
            }
        }
    }
    if let Err(err) = &reward_config {
        errors.push(format!("积分：{err}"));
        unread.push("credit".to_string());
    }
    if let Err(err) = &center_items {
        errors.push(format!("任务中心：{err}"));
        unread.push(format!("tasks:{CENTER}"));
    }
    if let Err(err) = &joined {
        errors.push(format!("社群：{err}"));
        unread.push("joined".to_string());
    }
    if let Err(err) = &square {
        errors.push(format!("兑换卡与广场任务：{err}"));
        unread.push("square".to_string());
    }
    if let Err(err) = &benefit_feed {
        errors.push(format!("福利中心任务：{err}"));
        unread.push("benefits".to_string());
    }

    let mut snapshot = build_welfare_snapshot_from_responses(
        &WelfareResponses {
            checkin_info: values.first().cloned().flatten(),
            task_home: values.get(1).cloned().flatten(),
            in_progress: values.get(2).cloned().flatten(),
            completed: values.get(3).cloned().flatten(),
            reward_config: reward_config.ok(),
            center_tasks,
            communities: joined.ok(),
        },
        now,
    );
    if let Ok(square) = &square {
        snapshot.exchange_card = Some(parse_exchange_card(Some(square)));
        snapshot.square_tasks = parse_square_tasks(Some(square));
    }
    if let Ok(tasks) = &benefit_feed {
        snapshot.benefit_tasks = response_items(Some(tasks))
            .iter()
            .filter_map(parse_benefit_task)
            .collect();
        for task in &snapshot.benefit_tasks {
            let listed = |other: &WelfareTask| other.record_id == task.record_id;
            if can_be_claimed(task, now) && !snapshot.claimable.iter().any(listed) {
                snapshot.claimable.push(task.clone());
            }
        }
    }
    if !errors.is_empty() {
        snapshot.error = Some(errors.join("；"));
    }
    snapshot.unread = unread;
    Ok(snapshot)
}

pub async fn compensate_yesterday<T: Transport>(
    transport: &T,
    job: &WelfareJob,
) -> Result<Value, String> {
    request_welfare(
        transport,
        job,
        "/c/award_cn/reparation",
        "POST",
        Some(""),
        Some("application/x-www-form-urlencoded"),
        true,
    )
    .await
}

pub async fn claim_welfare_reward<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    record_id: &str,
) -> Result<Value, String> {
    request_welfare(
        transport,
        job,
        "/n/a/app/bs/csd-task/in/v2/award/receive",
        "POST",
        Some(&json!({ "completed_id": record_id }).to_string()),
        Some("application/json"),
        true,
    )
    .await
}

fn parse_exchange_card(raw: Option<&Value>) -> WelfareExchangeCard {
    let card = raw
        .and_then(|value| obj(value.get("data")).or_else(|| obj(Some(value))))
        .and_then(|map| obj(map.get("exchange_card")));
    let read = |keys: &[&str]| {
        keys.iter()
            .find_map(|key| int_num(card.and_then(|m| m.get(*key))))
            .unwrap_or(0)
    };
    WelfareExchangeCard {
        total: read(&["total_count", "total"]),
        normal: read(&["normal_count", "normal"]),
        special: read(&["special_count", "special"]),
    }
}

pub fn parse_square_tasks(raw: Option<&Value>) -> Vec<WelfareSquareTask> {
    let Some(data) = raw.and_then(|value| obj(value.get("data")).or_else(|| obj(Some(value))))
    else {
        return Vec::new();
    };
    let Some(page) = obj(data.get("task_page")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in arr(page.get("task_list")) {
        let Some(map) = item.as_object() else {
            continue;
        };
        let id = text(map.get("task_id"));
        if id.is_empty() {
            continue;
        }
        let title = {
            let t = text(map.get("task_name"));
            if t.is_empty() {
                "广场任务".to_string()
            } else {
                t
            }
        };
        let record = arr(map.get("records")).first().and_then(Value::as_object);
        let schedule = record
            .and_then(|rec| arr(rec.get("schedules")).first())
            .and_then(Value::as_object);
        let step_status = int_num(record.and_then(|m| m.get("step_status")))
            .or_else(|| int_num(map.get("step_status")));
        let finished = int_num(schedule.and_then(|m| m.get("finished_times")));
        let total = int_num(schedule.and_then(|m| m.get("times")));
        let progress = if finished.is_some() || total.is_some() {
            Some(WelfareProgress { finished, total })
        } else {
            None
        };
        let today_done = match schedule.and_then(|m| m.get("today_check_in")) {
            Some(Value::Bool(flag)) => Some(*flag),
            Some(Value::Number(n)) => Some(n.as_i64() == Some(1)),
            _ => None,
        };
        let drawable = boolv(map.get("drawable"));
        let status_label = if let Some(done) = today_done {
            if done {
                "今日已打卡"
            } else {
                "今日未打卡"
            }
            .to_string()
        } else if let Some(step) = step_status {
            welfare_status_label(welfare_task_status(step)).to_string()
        } else if drawable {
            "可领取".to_string()
        } else {
            "进行中".to_string()
        };
        out.push(WelfareSquareTask {
            id,
            title,
            step_status,
            status_label,
            drawable,
            progress,
            today_done,
            link: non_empty(text(map.get("link"))),
        });
    }
    out
}

/// Business type 7 tasks that finished without an `award_type` (e.g. sign-card schedule tasks)
/// cannot be claimed through `award/receive` (`invalid_param`); label them as achieved, not claimable.
fn parse_benefit_task(raw: &Value) -> Option<WelfareTask> {
    let mut task = parse_welfare_task(Some(raw))?;
    if task.step_status == 2 && task.award_type.is_none() {
        task.status = "done".to_string();
        task.status_label = "已达成".to_string();
        task.claimable = false;
    }
    Some(task)
}

/// Whether the visit to the mall (`life_view`) is done today. `None` when NIO does not say so: then
/// nothing may be sent, as it could be done already. A task that is over stays listed and says
/// nothing about today.
fn mall_visited_today(tasks: &[WelfareSquareTask]) -> Option<bool> {
    let running = |task: &&WelfareSquareTask| matches!(task.step_status, None | Some(0 | 1));
    let mall = tasks.iter().filter(|task| task.title.contains(MALL));
    let said: Vec<_> = mall
        .filter(running)
        .filter_map(|task| task.today_done)
        .collect();
    (!said.is_empty()).then(|| said.contains(&true))
}

async fn read_square<T: Transport>(transport: &T, job: &WelfareJob) -> Result<Value, String> {
    let path = format!("/n/c/award/v2/square?moc_id={SQUARE_MOC_ID}");
    request_welfare(transport, job, &path, "GET", None, None, true).await
}

/// Something in the mall to look at, as the form that reports the visit.
async fn mall_visit_form<T: Transport>(transport: &T, job: &WelfareJob) -> Result<String, String> {
    let seconds = job.now / 1000;
    let ask = json!({
        "area_code": "common_surprise_mall_recommend",
        "num": 4,
        "public_features": {}
    });
    let (ask, kind) = (ask.to_string(), Some("application/json"));
    let path = "/n/a/csd-page/recommendation/detail/area";
    let feed = request_welfare(transport, job, path, "POST", Some(&ask), kind, true).await?;
    let first = feed.pointer("/data/feed_list/0").and_then(Value::as_object);
    let read = |keys: &[&str]| {
        let values: Vec<_> = keys
            .iter()
            .map(|key| first.and_then(|m| m.get(*key)))
            .collect();
        non_empty(js_string_value(first_non_null(&values)))
    };
    let resource_id = read(&["resource_id", "feed_id"]).ok_or("没有读到商城里的内容")?;
    let kind = read(&["resource_type"]).unwrap_or_else(|| "recommend_product".to_string());
    Ok(format!(
        "event=life_view&resource_id={}&resource_type={}&report_time={seconds}",
        encode_uri_component(&resource_id),
        encode_uri_component(&kind),
    ))
}

/// Reports one visit to the mall and asks NIO whether it counted.
async fn visit_mall<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    form: &str,
) -> Result<(), String> {
    let kind = Some("application/x-www-form-urlencoded");
    let path = "/c/award_cn/checkin";
    request_welfare(transport, job, path, "POST", Some(form), kind, true).await?;
    let square = read_square(transport, job).await?;
    let tasks = parse_square_tasks(Some(&square));
    // The last day of the task ends it.
    let over = |task: &WelfareSquareTask| {
        task.title.contains(MALL) && matches!(task.step_status, Some(2 | 3))
    };
    match mall_visited_today(&tasks) {
        Some(true) => Ok(()),
        None if tasks.iter().any(over) => Ok(()),
        _ => Err("已上报，蔚来还没有算上".to_string()),
    }
}

async fn ack_pending_rewards<T: Transport>(
    transport: &T,
    job: &WelfareJob,
) -> Result<bool, String> {
    let pending = request_welfare(
        transport,
        job,
        "/n/a/gameplay/v1/moc/checkin_activity/reward/pending",
        "GET",
        None,
        None,
        true,
    )
    .await?;
    let ids = pending
        .get("data")
        .and_then(|value| value.get("log_ids"))
        .or_else(|| pending.get("log_ids"))
        .cloned()
        .unwrap_or_else(|| json!([]));
    if !ids.as_array().is_some_and(|items| !items.is_empty()) {
        return Ok(false);
    }
    request_welfare(
        transport,
        job,
        "/n/a/gameplay/v1/moc/checkin_activity/reward/ack",
        "POST",
        Some(&json!({"log_ids": ids}).to_string()),
        Some("application/json"),
        true,
    )
    .await?;
    Ok(true)
}

// ---------------------------------------------------------------- browse tasks

#[derive(Debug, Clone, PartialEq)]
pub struct BrowseTarget {
    pub content_id: String,
    pub sub_type: String,
    pub rule_name: Option<String>,
    pub scene: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BrowseRule {
    pub duration_ms: i64,
    pub read_complete: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BrowseOutcome {
    pub reported: bool,
    pub achieved: bool,
    pub waited_ms: u64,
    pub error: Option<String>,
}

pub fn parse_browse_target(link: &str) -> Option<BrowseTarget> {
    if link.trim().is_empty() {
        return None;
    }
    let url = Url::parse(link).ok()?;
    if url.scheme() != "https" {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    if !(host == "nio.com" || host.ends_with(".nio.com")) {
        return None;
    }
    if !url.path().ends_with("/content") {
        return None;
    }
    let query = |key: &str| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.trim().to_string())
    };
    let content_id = query("id").filter(|v| !v.is_empty())?;
    let sub_type = query("type")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "article".to_string());
    let rule_name = query("ruleName").filter(|v| !v.is_empty());
    Some(BrowseTarget {
        content_id,
        sub_type: sub_type.clone(),
        rule_name,
        scene: if sub_type == "video" {
            "browse_video"
        } else {
            "browse_content"
        },
    })
}

pub async fn fetch_browse_rule<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    rule_name: &str,
) -> Result<Option<BrowseRule>, String> {
    let path = format!(
        "/n/c/csd-config/config?key={}&biz_code=nio-h5-cn",
        encode_uri_component(rule_name)
    );
    let raw = request_welfare(transport, job, &path, "GET", None, None, true).await?;
    let Some(data) = raw.get("data").and_then(Value::as_str) else {
        return Ok(None);
    };
    let Ok(rule) = serde_json::from_str::<Value>(data) else {
        return Ok(None);
    };
    let Some(map) = rule.as_object() else {
        return Ok(None);
    };
    Ok(Some(BrowseRule {
        duration_ms: int_num(map.get("duration")).unwrap_or(0).max(0),
        read_complete: boolv(map.get("isReadComplate")),
    }))
}

pub async fn draw_welfare_task<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    task_id: &str,
) -> Result<(), String> {
    draw_welfare_task_record(transport, job, task_id)
        .await
        .map(|_| ())
}

async fn draw_welfare_task_record<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    task_id: &str,
) -> Result<Option<String>, String> {
    let raw = request_welfare(
        transport,
        job,
        "/n/a/app/bs/csd-task/in/v2/task/draw",
        "POST",
        Some(&json!({ "task_id": task_id }).to_string()),
        Some("application/json"),
        false,
    )
    .await?;
    let data = raw.get("data").unwrap_or(&raw);
    let record_id = if let Some(map) = data.as_object() {
        first_non_null(&[
            map.get("record_id"),
            map.get("task_record_id"),
            map.get("id"),
            map.get("recordId"),
        ])
        .map(|value| js_string_value(Some(value)))
        .filter(|value| !value.is_empty())
    } else {
        let value = js_string_value(Some(data));
        (!value.is_empty()).then_some(value)
    };
    Ok(record_id)
}

async fn schedule_welfare_task<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    record_ids: &[String],
) -> Result<Vec<Value>, String> {
    let raw = request_welfare(
        transport,
        job,
        "/n/a/app/bs/csd-task/in/v2/welfare/task/schedule",
        "POST",
        Some(&json!({"task_record_ids": record_ids}).to_string()),
        Some("application/json"),
        true,
    )
    .await?;
    Ok(response_items(Some(&raw)).to_vec())
}

fn query_value(link: &str, key: &str) -> Option<String> {
    let query = Url::parse(link)
        .ok()
        .and_then(|url| url.query().map(str::to_string))
        .or_else(|| {
            link.split_once('?')
                .map(|(_, q)| q.split('#').next().unwrap_or("").to_string())
        })?;
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.into_owned())
        .filter(|value| !value.is_empty())
}

fn safe_id(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn poster_id_from(link: &str) -> Option<String> {
    query_value(link, "posterId").filter(|id| safe_id(id))
}

/// Landing-page browse tasks (`module_10111/landingPage` with `pageCode`) get their `ruleName`
/// appended to `link` only after `task/draw`; undrawn (`step_status == 0`) links have `pageCode` only.
fn landing_page_code(link: &str) -> Option<String> {
    if !(link.contains("/landingPage") || link.contains("module_10111")) {
        return None;
    }
    query_value(link, "pageCode").filter(|code| safe_id(code))
}

/// How often this was done and how often it has to be.
fn schedule_progress(rows: &[Value], record_id: &str) -> Option<(i64, i64)> {
    let row = rows
        .iter()
        .find(|row| text(row.get("record_id")) == record_id)?;
    let done = int_num(row.get("finished_times")).unwrap_or(0);
    Some((done, int_num(row.get("times")).unwrap_or(1).max(1)))
}

/// How far NIO says this record of a task has come.
async fn record_progress<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    record_id: Option<&str>,
) -> Option<(i64, i64)> {
    let id = record_id?;
    let rows = schedule_welfare_task(transport, job, &[id.to_string()]).await;
    schedule_progress(&rows.ok()?, id)
}

/// `Err` says how far the task has come.
async fn benefit_task_finished<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    task: &WelfareTask,
    record_id: Option<&str>,
) -> Result<(), (i64, String)> {
    let mut so_far = (0, "已上报但进度未达成".to_string());
    match record_progress(transport, job, record_id).await {
        Some((done, times)) if done >= times => return Ok(()),
        Some((done, times)) if done > 0 => so_far = (done, format!("进度 {done}/{times}")),
        _ => {}
    }
    // Fallback: re-read the business_type=7 feed, like checking the card on screen.
    let path = format!(
        "/n/a/app/bs/csd-task/in/v2/welfare/task/in_progress?business_type={WELFARE_BENEFIT_BUSINESS_TYPE}"
    );
    let feed = request_welfare(transport, job, &path, "GET", None, None, true).await;
    let finished = response_items(feed.as_ref().ok()).iter().any(|item| {
        let same = match record_id {
            Some(rid) => text(item.get("record_id")) == rid,
            None => text(item.get("id")) == task.id,
        };
        same && matches!(int_num(item.get("step_status")), Some(2 | 3))
    });
    match finished {
        true => Ok(()),
        false => Err(so_far),
    }
}

/// Completes the pure client-event benefit tasks verified from the official H5 (`task/draw` +
/// `event/sync`): poster share (`share_poster`) and landing-page browse (`general_layout`).
/// Business-event tasks (charging, battery upgrade, shop QR check-in) are never touched here.
async fn complete_benefit_tasks<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    tasks: &[WelfareTask],
    auto: &mut WelfareAutoState,
    waiting: &mut Vec<String>,
) -> (Vec<String>, Vec<String>) {
    let mut actions = Vec::new();
    let mut errors = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let now = job.now;
    for task in tasks {
        if task.step_status != 0 && task.step_status != 1 {
            continue;
        }
        if !seen.insert(task.id.clone()) {
            continue;
        }
        let key = format!("benefit:{}", task.id);
        let keys = TaskKeys {
            failed: key.clone(),
            tries: key,
        };
        if auto.task_waits(&keys, now, waiting) {
            continue;
        }
        let Some(link) = task.link.as_deref() else {
            continue;
        };
        let poster_id = poster_id_from(link);
        let page_code = landing_page_code(link);
        if poster_id.is_none() && page_code.is_none() {
            continue;
        }
        // Until it is known to have worked.
        auto.failed_claims.insert(keys.failed.clone(), now);

        let mut record_id = task.record_id.clone();
        if task.step_status == 0 {
            match draw_welfare_task_record(transport, job, &task.id).await {
                Ok(Some(drawn)) => record_id = Some(drawn),
                Ok(None) => record_id = task.record_id.clone(),
                Err(error) => {
                    if answered(&error) {
                        auto.task_tried(&keys);
                    }
                    let problem = format!("领取任务 {}：{error}", task.title);
                    auto.refused(&keys.failed, now, problem, &mut errors);
                    continue;
                }
            }
        }
        let before = record_progress(transport, job, record_id.as_deref()).await;
        if before.is_some_and(|(done, times)| done >= times) {
            auto.task_done(&keys, now);
            continue;
        }

        let reported = if let Some(poster_id) = &poster_id {
            report_welfare_event(
                transport,
                job,
                "share_poster",
                json!({"poster_id": poster_id, "source": ""}),
            )
            .await
        } else if let Some(page_code) = &page_code {
            report_welfare_event(
                transport,
                job,
                "general_layout",
                json!({"content_id": page_code, "base_type": "cms"}),
            )
            .await
        } else {
            unreachable!()
        };
        if let Err(error) = reported {
            if answered(&error) {
                auto.task_tried(&keys);
            }
            let problem = format!("上报任务 {}：{error}", task.title);
            auto.refused(&keys.failed, now, problem, &mut errors);
            continue;
        }
        job.sleep()(1_200).await;
        let finished = benefit_task_finished(transport, job, task, record_id.as_deref()).await;
        if let Err((done, so_far)) = finished {
            if before.is_some_and(|(before, _)| done > before) {
                // One of several times, and that one counted.
                auto.browsed_tasks.remove(&keys.tries);
            }
            auto.task_tried(&keys);
            let problem = format!("任务 {}：{so_far}", task.title);
            auto.refused(&keys.failed, now, problem, &mut errors);
            continue;
        }
        let label = if poster_id.is_some() {
            "完成分享海报"
        } else {
            "完成落地页浏览"
        };
        actions.push(format!("{label} {}", task.title));
        auto.last_action = Some(format!("已{label} {}", task.title));
        auto.last_action_at = Some(now);
        auto.task_done(&keys, now);
    }
    (actions, errors)
}

pub async fn report_welfare_event<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    scene: &str,
    biz_data: Value,
) -> Result<(), String> {
    let body = json!({ "scene_code": scene, "time": now_ms(), "biz_data": biz_data });
    request_welfare(
        transport,
        job,
        "/n/c/app/event/sync",
        "POST",
        Some(&body.to_string()),
        Some("application/json"),
        false,
    )
    .await
    .map(|_| ())
}

pub async fn fetch_welfare_task_detail<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    task_id: &str,
    now: i64,
) -> Result<(Option<WelfareCenterTask>, bool), String> {
    let path = format!(
        "/n/a/app/bs/csd-task/in/v2/detail?task_id={}",
        encode_uri_component(task_id)
    );
    let raw = request_welfare(transport, job, &path, "GET", None, None, true).await?;
    let data = obj(raw.get("data"));
    let drawn = arr(data.and_then(|m| m.get("task_record_list")))
        .iter()
        .filter_map(Value::as_object)
        .any(|entry| {
            int_num(entry.get("step_status")).unwrap_or(0) >= 1
                || !text(entry.get("record_id")).is_empty()
        });
    let task =
        data.and_then(|m| parse_center_task(Some(&Value::Object(m.clone())), now, "福利中心"));
    Ok((task, drawn))
}

pub async fn browse_welfare_task<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    task_id: &str,
    link: Option<&str>,
    now: i64,
) -> Result<BrowseOutcome, String> {
    let sleep = job.sleep();
    let Some(target) = link.and_then(parse_browse_target) else {
        return Ok(BrowseOutcome {
            reported: false,
            achieved: false,
            waited_ms: 0,
            error: Some("不是浏览类任务".to_string()),
        });
    };
    let finished = |task: &Option<WelfareCenterTask>| {
        let state = task.as_ref().map(|task| task.state.as_str());
        matches!(state, Some("claimable" | "claimed"))
    };
    let (known, drawn) = fetch_welfare_task_detail(transport, job, task_id, now).await?;
    if finished(&known) {
        // The list is behind.
        return Ok(BrowseOutcome {
            reported: false,
            achieved: true,
            waited_ms: 0,
            error: None,
        });
    }
    if !drawn {
        if let Err(err) = draw_welfare_task(transport, job, task_id).await {
            if !(err.contains("参数") || err.contains("invalid_param")) {
                return Err(err);
            }
        }
    }
    let rule = match target.rule_name.as_deref() {
        Some(name) => fetch_browse_rule(transport, job, name).await.ok().flatten(),
        None => None,
    };
    let waited_ms = match rule {
        Some(rule) if rule.duration_ms > 0 => rule.duration_ms as u64,
        _ => BROWSE_DEFAULT_WAIT_MS,
    }
    .min(BROWSE_MAX_WAIT_MS);
    sleep(waited_ms).await;
    let biz_data = if target.scene == "browse_video" {
        json!({ "content_id": target.content_id, "source": "welfare" })
    } else {
        json!({
            "content_id": target.content_id,
            "base_type": "pgc",
            "sub_type": target.sub_type,
            "source": "",
        })
    };
    report_welfare_event(transport, job, target.scene, biz_data).await?;
    let mut error = None;
    for attempt in 0..3 {
        match fetch_welfare_task_detail(transport, job, task_id, now).await {
            Ok((task, _)) if finished(&task) => {
                return Ok(BrowseOutcome {
                    reported: true,
                    achieved: true,
                    waited_ms,
                    error: None,
                });
            }
            Ok(_) => {}
            // It is reported all the same.
            Err(unread) => error = Some(unread),
        }
        if attempt < 2 {
            sleep(3000).await;
        }
    }
    Ok(BrowseOutcome {
        reported: true,
        achieved: false,
        waited_ms,
        error,
    })
}

// ---------------------------------------------------------------- mystery box

#[derive(Debug, Clone, PartialEq)]
pub struct MysteryBoxPlan {
    pub id: String,
    pub name: String,
    pub template_type: String,
    pub status: i64,
    pub remain_times: i64,
    pub start_at: Option<i64>,
    pub end_at: Option<i64>,
    pub campaign_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MysteryBoxPrize {
    pub drawing_id: Option<String>,
    pub prize_id: Option<String>,
    pub show_name: String,
    pub prize_type: String,
    pub issue_status: Option<i64>,
    pub image_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MysteryBoxOpened {
    pub prize: Option<MysteryBoxPrize>,
    pub received: bool,
    pub receive_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MysteryBoxOpenSummary {
    pub plan: Option<MysteryBoxPlan>,
    pub opened: Vec<MysteryBoxOpened>,
    pub attempts: i64,
    pub stopped: &'static str,
    /// What NIO calls its refusal.
    pub code: String,
    pub error: Option<String>,
}

impl MysteryBoxOpenSummary {
    /// Whether there is nothing left to open with this plan, now or later.
    fn is_final(&self) -> bool {
        let error = self.error.as_deref().unwrap_or("");
        match self.stopped {
            "done" => true,
            "not_active" => {
                let plan = self.plan.as_ref();
                plan.is_some_and(|plan| plan.status == MYSTERY_BOX_STATUS_OVER)
            }
            "terminal" => GONE_CODES.contains(&self.code.as_str()) || error.contains("已结束"),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MysteryBoxOpenOutcome {
    pub ok: bool,
    pub prize: Option<MysteryBoxPrize>,
    pub code: String,
    pub message: String,
    pub terminal: bool,
    pub raw: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MysteryBoxReceiveOutcome {
    pub ok: bool,
    pub code: String,
    pub message: Option<String>,
    pub issue_status: Option<i64>,
}

pub fn parse_mystery_box_plan(raw: Option<&Value>) -> Option<MysteryBoxPlan> {
    let item = obj(raw)?;
    let id = text(first_non_null(&[
        item.get("id"),
        item.get("lottery_plan_id"),
        item.get("plan_id"),
    ]));
    if id.is_empty() {
        return None;
    }
    let name = {
        let n = text(item.get("name"));
        if n.is_empty() {
            "盲盒活动".to_string()
        } else {
            n
        }
    };
    Some(MysteryBoxPlan {
        id,
        name,
        template_type: text(item.get("template_type")),
        status: int_num(item.get("status")).unwrap_or(-1),
        remain_times: int_num(item.get("remain_times")).unwrap_or(0).max(0),
        start_at: seconds(item.get("start_time")),
        end_at: seconds(item.get("end_time")),
        campaign_code: non_empty(text(item.get("campaign_code"))),
    })
}

pub fn parse_mystery_box_prize(raw: Option<&Value>) -> Option<MysteryBoxPrize> {
    let item = obj(raw)?;
    if item.is_empty() {
        return None;
    }
    Some(MysteryBoxPrize {
        drawing_id: non_empty(text(first_non_null(&[
            item.get("drawing_id"),
            item.get("mystery_box_id"),
            item.get("id"),
        ]))),
        prize_id: non_empty(text(item.get("prize_id"))),
        show_name: text(first_non_null(&[
            item.get("show_name"),
            item.get("name"),
            item.get("prize_name"),
        ])),
        prize_type: text(item.get("prize_type")),
        issue_status: int_num(item.get("issue_status")),
        image_url: non_empty(text(item.get("image_url"))),
    })
}

pub fn needs_prize_receive(prize: &MysteryBoxPrize) -> bool {
    prize.prize_id.is_some() && prize.prize_type != "mall" && prize.prize_type != "car_mall"
}

/// The plan, or the code and the words NIO refuses it with.
pub async fn fetch_mystery_box_plan<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    plan_id: &str,
) -> Result<Result<MysteryBoxPlan, (String, String)>, String> {
    let path = format!(
        "/n/a/app/interact/lottery/plan_info?lottery_plan_id={}&is_major_event=false",
        encode_uri_component(plan_id)
    );
    let raw = request_mystery(transport, job, MYSTERY_GATEWAY, &path, "GET", None, &[]).await?;
    let code = result_code(&raw);
    if code != "success" {
        let words = mystery_message(&raw, "没有读到这个盲盒活动");
        return Ok(Err((code, words)));
    }
    let none = || (code, "活动不存在".to_string());
    Ok(parse_mystery_box_plan(raw.get("data")).ok_or_else(none))
}

pub async fn open_mystery_box<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    plan_id: &str,
    blackbox: &str,
    channel_source: &str,
    appver: Option<&str>,
    device_id: Option<&str>,
) -> Result<MysteryBoxOpenOutcome, String> {
    let mut body = Map::new();
    body.insert("plan_id".to_string(), json!(plan_id));
    body.insert("channel_source".to_string(), json!(channel_source));
    if let Some(appver) = appver {
        body.insert("appver".to_string(), json!(appver));
    }
    if let Some(device_id) = device_id {
        body.insert("device_id".to_string(), json!(device_id));
    }
    let raw = request_mystery(
        transport,
        job,
        MYSTERY_GATEWAY,
        "/n/a/app/interact/mystery_box/open",
        "POST",
        Some(&Value::Object(body).to_string()),
        &[("Black-Box", blackbox)],
    )
    .await?;
    let code = result_code(&raw);
    if code == "success" {
        return Ok(MysteryBoxOpenOutcome {
            ok: true,
            prize: parse_mystery_box_prize(raw.get("data")),
            code,
            message: String::new(),
            terminal: false,
            raw,
        });
    }
    let message = mystery_message(
        &raw,
        if code.is_empty() {
            "开盒失败"
        } else {
            &code
        },
    );
    let terminal = TERMINAL_CODES.contains(&code.as_str())
        || ["已结束", "未开始", "不存在", "登录", "次数"]
            .iter()
            .any(|needle| message.contains(needle));
    Ok(MysteryBoxOpenOutcome {
        ok: false,
        prize: None,
        code,
        message,
        terminal,
        raw,
    })
}

pub async fn receive_mystery_box_prize<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    drawing_id: &str,
) -> Result<MysteryBoxReceiveOutcome, String> {
    let raw = request_mystery(
        transport,
        job,
        MYSTERY_GATEWAY,
        "/n/a/app/interact/mystery_box/receive",
        "POST",
        Some(&json!({ "mystery_box_id": drawing_id }).to_string()),
        &[],
    )
    .await?;
    let code = result_code(&raw);
    let ok = code == "success";
    let message = if ok {
        None
    } else {
        Some(mystery_message(
            &raw,
            if code.is_empty() {
                "领取失败"
            } else {
                &code
            },
        ))
    };
    let data = obj(raw.get("data"));
    Ok(MysteryBoxReceiveOutcome {
        ok,
        code,
        message,
        issue_status: int_num(data.and_then(|m| m.get("issue_status"))),
    })
}

/// The credential the activity page expects in its cookie, so it does not redirect to a login.
pub(crate) fn access_token(job: &WelfareJob) -> Option<String> {
    let session = job.session.lock().ok().and_then(|cell| cell.clone());
    session
        .or_else(|| job.login.clone())
        .map(|login| login.token)
        .or_else(|| crate::checkin::manual_token(&job.env))
}

const LOTTERY_PAGE: &str =
    "https://app.nio.com/app/community_app_h5/module_10018/lottery_draw/lottery_page";

/// The activity page as the app opens it for one draw; `custom` replaces the built-in address.
fn activity_page_url(plan_id: &str, custom: Option<&str>) -> Result<String, String> {
    let custom = custom.filter(|url| !url.is_empty());
    let mut url = Url::parse(custom.unwrap_or(LOTTERY_PAGE)).map_err(|err| err.to_string())?;
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(name, _)| name != "drawing_task_id")
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect();
    let mut query = url.query_pairs_mut();
    query.clear().extend_pairs(kept);
    query.append_pair("drawing_task_id", plan_id);
    if custom.is_none() {
        query.append_pair("is_nav_show", "false");
        query.append_pair("wv", "lg");
    }
    drop(query);
    Ok(url.into())
}

/// The desktop shell opens the activity page in the system's own web view and returns the
/// fingerprint NIO's script produced there.
async fn ask_desktop(socket: &Path, request: &Value) -> Result<String, String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let failed = |err: std::io::Error| format!("无法连接桌面端: {err}");
    let mut stream = tokio::net::UnixStream::connect(socket)
        .await
        .map_err(failed)?;
    stream
        .write_all(format!("{request}\n").as_bytes())
        .await
        .map_err(failed)?;
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .await
        .map_err(failed)?;
    let answer: Value = serde_json::from_str(&line).unwrap_or_default();
    match answer["blackbox"].as_str().map(str::trim) {
        Some(blackbox) if !blackbox.is_empty() => Ok(blackbox.to_string()),
        _ => Err(answer["error"]
            .as_str()
            .unwrap_or("未能生成盲盒指纹")
            .to_string()),
    }
}

async fn blackbox_for(job: &WelfareJob, plan_id: &str, attempt: i64) -> Result<String, String> {
    if let Some(provider) = &job.blackbox {
        return provider(plan_id, attempt).await;
    }
    if let Some(manual) = env_trim(&job.env, "NIO_MYSTERY_BOX_BLACKBOX").filter(|v| !v.is_empty()) {
        return Ok(manual.to_string());
    }
    let page = activity_page_url(plan_id, env_trim(&job.env, "NIO_MYSTERY_BOX_PAGE_URL"))?;
    page_blackbox(job, &page, access_token(job)).await
}

/// The fingerprint that goes with a page. The desktop app opens the page for it, with the login if
/// there is a `token`. When the desktop WebView fails or times out, falls back to the pure-Rust
/// generator on this install's device profile.
pub(crate) async fn page_blackbox(
    job: &WelfareJob,
    page: &str,
    token: Option<String>,
) -> Result<String, String> {
    page_blackbox_with(job, page, token, |data_dir, page| async move {
        crate::blackbox::fetch_mystery_box_blackbox(&data_dir, &page)
            .await
            .map_err(|err| format!("盲盒指纹生成失败：{err}"))
    })
    .await
}

async fn page_blackbox_with<F, Fut>(
    job: &WelfareJob,
    page: &str,
    token: Option<String>,
    pure: F,
) -> Result<String, String>
where
    F: FnOnce(PathBuf, String) -> Fut,
    Fut: std::future::Future<Output = Result<String, String>>,
{
    if let Some(manual) = env_trim(&job.env, "NIO_MYSTERY_BOX_BLACKBOX").filter(|v| !v.is_empty()) {
        return Ok(manual.to_string());
    }
    if let Some(socket) = env_trim(&job.env, "NIO_DESKTOP_FINGERPRINT_SOCKET") {
        let request = json!({
            "page": page,
            "token": token,
            "user_agent": crate::login::LOGIN_USER_AGENT,
        });
        let desktop = tokio::time::timeout(
            Duration::from_secs(90),
            ask_desktop(Path::new(socket), &request),
        )
        .await
        .unwrap_or_else(|_| Err("盲盒指纹生成超时".to_string()));
        match desktop {
            Ok(blackbox) => return Ok(blackbox),
            Err(desktop_err) => {
                return pure(job.data_dir.clone(), page.to_string())
                    .await
                    .map_err(|pure_err| format!("桌面指纹失败（{desktop_err}）；{pure_err}"));
            }
        }
    }
    // 没有桌面端 WebView 时（Docker/无头环境）用本安装的设备画像在 Rust 内现算，
    // 不依赖浏览器，也不复用别人的设备模板。
    pure(job.data_dir.clone(), page.to_string()).await
}

pub async fn open_mystery_box_plan<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    plan_id: &str,
) -> Result<MysteryBoxOpenSummary, String> {
    let channel = mystery_box_channel(&job.env);
    let appver = env_trim(&job.env, "NIO_MYSTERY_BOX_APPVER")
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    let device_id = env_trim(&job.env, "NIO_MYSTERY_BOX_DEVICE_ID")
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    let sleep = job.sleep();
    let pause = job.pause();
    let explicit_pause = job.pause_ms.is_some();
    let mut summary = MysteryBoxOpenSummary {
        plan: None,
        opened: Vec::new(),
        attempts: 0,
        stopped: "error",
        code: String::new(),
        error: None,
    };
    let plan_info = match fetch_mystery_box_plan(transport, job, plan_id).await? {
        Ok(plan) => plan,
        Err((code, words)) => {
            summary.stopped = "terminal";
            (summary.code, summary.error) = (code, Some(words));
            return Ok(summary);
        }
    };
    summary.plan = Some(plan_info.clone());
    if plan_info.status != MYSTERY_BOX_STATUS_ACTIVE {
        summary.stopped = "not_active";
        return Ok(summary);
    }
    if plan_info.remain_times <= 0 {
        summary.stopped = "no_times";
        return Ok(summary);
    }
    let max_opens = DEFAULT_MAX_OPENS.max(1);
    let mut remaining = plan_info.remain_times.min(max_opens);
    let mut failures = 0;
    while remaining > 0 {
        summary.attempts += 1;
        let (appver, device_id) = (appver.as_deref(), device_id.as_deref());
        let asked = async {
            let blackbox = blackbox_for(job, plan_id, summary.attempts).await?;
            let blackbox = blackbox.trim();
            if blackbox.is_empty() {
                return Err("未能生成同盾 Black-Box".to_string());
            }
            open_mystery_box(
                transport, job, plan_id, blackbox, channel, appver, device_id,
            )
            .await
        };
        let outcome = match asked.await {
            Ok(outcome) => outcome,
            // What the boxes before this one held must not get lost with it.
            Err(message) if !summary.opened.is_empty() => {
                summary.error = Some(message);
                summary.stopped = "error";
                break;
            }
            Err(message) => return Err(message),
        };
        if outcome.ok {
            failures = 0;
            summary.code.clear();
            summary.error = None;
            remaining -= 1;
            let mut entry = MysteryBoxOpened {
                prize: outcome.prize.clone(),
                received: false,
                receive_error: None,
            };
            let drawing_id = entry.prize.as_ref().and_then(|p| p.drawing_id.clone());
            let needs_receive = entry.prize.as_ref().is_some_and(needs_prize_receive);
            if needs_receive {
                if let Some(drawing_id) = drawing_id {
                    // The box is open whatever comes of this: later checks ask for it again.
                    match receive_mystery_box_prize(transport, job, &drawing_id).await {
                        Ok(received) => {
                            entry.received = received.ok;
                            entry.receive_error = received.message;
                        }
                        Err(message) => entry.receive_error = Some(message),
                    }
                }
            }
            summary.opened.push(entry);
            summary.stopped = if remaining > 0 { "limit" } else { "done" };
            if remaining > 0 {
                sleep(pause(summary.attempts as u32)).await;
            }
            continue;
        }
        (summary.code, summary.error) = (outcome.code, Some(outcome.message));
        if outcome.terminal {
            summary.stopped = "terminal";
            break;
        }
        failures += 1;
        if failures >= 2 {
            summary.stopped = "error";
            break;
        }
        let wait = pause(summary.attempts as u32) + if explicit_pause { 0 } else { 1500 };
        sleep(wait).await;
    }
    // The rest is for the next check.
    if summary.stopped == "done" && plan_info.remain_times > max_opens {
        summary.stopped = "limit";
    }
    Ok(summary)
}

// ---------------------------------------------------------------- landing boxes & group box

#[derive(Debug, Clone, PartialEq)]
pub struct LandingBox {
    pub box_code: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LandingBoxResult {
    pub box_code: String,
    pub prize: String,
    pub prize_type: String,
    pub opened: bool,
    pub received: bool,
    pub error: Option<String>,
}

pub fn parse_landing_box(raw: Option<&Value>) -> Option<LandingBox> {
    let item = obj(raw)?;
    let box_code = text(item.get("box_code"));
    if box_code.is_empty() {
        return None;
    }
    let name = {
        let n = text(first_non_null(&[
            item.get("show_name"),
            item.get("prize_name"),
            item.get("name"),
            item.get("description"),
        ]));
        if n.is_empty() {
            box_code.clone()
        } else {
            n
        }
    };
    Some(LandingBox { box_code, name })
}

fn parse_landing_result(raw: Option<&Value>, landing_box: &LandingBox) -> LandingBoxResult {
    let item = obj(raw);
    let fail_stage = int_num(item.and_then(|m| m.get("fail_stage")));
    let opened = fail_stage != Some(1);
    let box_code = {
        let code = text(item.and_then(|m| m.get("box_code")));
        if code.is_empty() {
            landing_box.box_code.clone()
        } else {
            code
        }
    };
    let prize = {
        let p = text(item.and_then(|m| {
            first_non_null(&[m.get("show_name"), m.get("prize_name"), m.get("name")])
        }));
        if p.is_empty() {
            landing_box.name.clone()
        } else {
            p
        }
    };
    LandingBoxResult {
        box_code,
        prize,
        prize_type: text(item.and_then(|m| m.get("prize_type"))),
        opened,
        received: opened && fail_stage != Some(2),
        error: if opened {
            None
        } else {
            Some("打开失败".to_string())
        },
    }
}

pub async fn fetch_landing_boxes<T: Transport>(
    transport: &T,
    job: &WelfareJob,
) -> Result<Vec<LandingBox>, String> {
    let raw = request_mystery(
        transport,
        job,
        MYSTERY_GATEWAY,
        "/app/api/mercury/v1/landing-page/boxes",
        "GET",
        None,
        &[],
    )
    .await?;
    if result_code(&raw) != "success" {
        return Ok(Vec::new());
    }
    let data = obj(raw.get("data"));
    Ok(arr(data.and_then(|m| m.get("result")))
        .iter()
        .filter_map(|v| parse_landing_box(Some(v)))
        .collect())
}

pub async fn open_landing_boxes<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    boxes: &[LandingBox],
) -> Vec<LandingBoxResult> {
    if boxes.is_empty() {
        return Vec::new();
    }
    let codes = boxes
        .iter()
        .map(|b| b.box_code.as_str())
        .collect::<Vec<_>>()
        .join(",");
    if let Ok(raw) = request_mystery(
        transport,
        job,
        MYSTERY_GATEWAY,
        "/app/api/mercury/v1/landing-page/open-box/batch",
        "POST",
        Some(&json!({ "box_codes": codes }).to_string()),
        &[],
    )
    .await
    {
        if result_code(&raw) == "success" {
            let list = arr(obj(raw.get("data")).and_then(|m| m.get("list")));
            let mut results: Vec<LandingBoxResult> = list
                .iter()
                .map(|item| {
                    let code = text(obj(Some(item)).and_then(|m| m.get("box_code")));
                    let landing_box = boxes
                        .iter()
                        .find(|b| b.box_code == code)
                        .cloned()
                        .unwrap_or_else(|| LandingBox {
                            box_code: code.clone(),
                            name: code,
                        });
                    parse_landing_result(Some(item), &landing_box)
                })
                .collect();
            for landing_box in boxes {
                let named = |result: &LandingBoxResult| result.box_code == landing_box.box_code;
                if list.len() < boxes.len() && !results.iter().any(named) {
                    results.push(LandingBoxResult {
                        box_code: landing_box.box_code.clone(),
                        prize: landing_box.name.clone(),
                        prize_type: String::new(),
                        opened: false,
                        received: false,
                        error: Some("蔚来没有说开出了什么".to_string()),
                    });
                }
            }
            return results;
        }
    }
    let mut results = Vec::new();
    for landing_box in boxes {
        match request_mystery(
            transport,
            job,
            MYSTERY_GATEWAY,
            "/app/api/mercury/v1/landing-page/open-box",
            "POST",
            Some(&json!({ "box_code": landing_box.box_code }).to_string()),
            &[],
        )
        .await
        {
            Ok(raw) => {
                if result_code(&raw) != "success" {
                    results.push(LandingBoxResult {
                        box_code: landing_box.box_code.clone(),
                        prize: landing_box.name.clone(),
                        prize_type: String::new(),
                        opened: false,
                        received: false,
                        error: Some(mystery_message(&raw, "打开失败")),
                    });
                } else {
                    results.push(parse_landing_result(raw.get("data"), landing_box));
                }
            }
            Err(err) => results.push(LandingBoxResult {
                box_code: landing_box.box_code.clone(),
                prize: landing_box.name.clone(),
                prize_type: String::new(),
                opened: false,
                received: false,
                error: Some(err),
            }),
        }
    }
    results
}

#[derive(Debug, Clone, PartialEq)]
pub struct GroupBoxLink {
    pub group_id: String,
    pub instance_id: String,
    pub plan_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GroupBoxReceive {
    pub ok: bool,
    pub drew_lottery: bool,
    pub remain_times: i64,
    pub received: bool,
    pub error: Option<String>,
}

fn valid_instance_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 20 && value.bytes().all(|b| b.is_ascii_digit())
}

pub fn parse_group_box_link(input: &str) -> Option<GroupBoxLink> {
    let value = input.trim();
    if value.is_empty() {
        return None;
    }
    let lower = value.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let url = Url::parse(value).ok()?;
        let query = |key: &str| {
            url.query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.trim().to_string())
        };
        let group_id = query("group_id").filter(|v| !v.is_empty())?;
        let instance_id = query("mystery_box_instance_id").filter(|v| !v.is_empty())?;
        if !valid_instance_id(&instance_id) {
            return None;
        }
        return Some(GroupBoxLink {
            group_id,
            instance_id,
            plan_id: query("drawing_task_id").filter(|v| !v.is_empty()),
        });
    }
    let parts: Vec<&str> = value
        .split(|c: char| c == ':' || c.is_whitespace())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() < 2 || !valid_instance_id(parts[1]) {
        return None;
    }
    Some(GroupBoxLink {
        group_id: parts[0].to_string(),
        instance_id: parts[1].to_string(),
        plan_id: parts.get(2).map(|s| s.to_string()),
    })
}

pub async fn receive_group_box<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    link: &GroupBoxLink,
) -> Result<GroupBoxReceive, String> {
    let body = json!({
        "group_id": link.group_id,
        "mystery_box_instance_id": link.instance_id,
    });
    let raw = request_mystery(
        transport,
        job,
        GROUP_GATEWAY,
        "/v1/in/group-mystery-box/receive",
        "POST",
        Some(&body.to_string()),
        &[],
    )
    .await?;
    let code = result_code(&raw);
    if code != "success" {
        return Ok(GroupBoxReceive {
            ok: false,
            drew_lottery: false,
            remain_times: 0,
            received: false,
            error: Some(mystery_message(
                &raw,
                if code.is_empty() {
                    "领取失败"
                } else {
                    &code
                },
            )),
        });
    }
    let data = obj(raw.get("data"));
    let has_any = data.is_some_and(|m| {
        m.contains_key("is_drew_lottery")
            || m.contains_key("remain_draw_times")
            || m.contains_key("mystery_box_plan_status")
    });
    if !has_any {
        return Ok(GroupBoxReceive {
            ok: false,
            drew_lottery: false,
            remain_times: 0,
            received: false,
            error: Some("盲盒不存在或已失效".to_string()),
        });
    }
    Ok(GroupBoxReceive {
        ok: true,
        drew_lottery: boolv(data.and_then(|m| m.get("is_drew_lottery"))),
        remain_times: int_num(data.and_then(|m| m.get("remain_draw_times")))
            .unwrap_or(0)
            .max(0),
        received: boolv(data.and_then(|m| m.get("is_received"))),
        error: None,
    })
}

// ---------------------------------------------------------------- activity

#[derive(Debug, Clone, PartialEq)]
pub struct ActivityScene {
    pub id: String,
    pub name: String,
    pub start_at: Option<i64>,
    pub end_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActivityRegistration {
    pub registered: bool,
    pub online: bool,
    pub title: Option<String>,
    pub check_in_start_at: Option<i64>,
    pub check_in_end_at: Option<i64>,
    pub scenes: Vec<ActivityScene>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActivityCheckIn {
    pub ok: bool,
    pub credit: i64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActivityFeedItem {
    pub id: String,
    pub title: String,
    pub online: bool,
}

pub fn parse_activity_scenes(raw: Option<&Value>) -> Vec<ActivityScene> {
    let root = obj(raw);
    arr(root.and_then(|m| m.get("activity_list")))
        .iter()
        .filter_map(Value::as_object)
        .filter(|item| !text(item.get("activity_id")).is_empty())
        .map(|item| ActivityScene {
            id: text(item.get("activity_id")),
            name: text(item.get("activity_name")),
            start_at: seconds(item.get("start_time")),
            end_at: seconds(item.get("end_time")),
        })
        .collect()
}

pub async fn fetch_activity_registration<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    collection_id: &str,
) -> Result<ActivityRegistration, String> {
    let query = format!(
        "activity_collection_id={}",
        encode_uri_component(collection_id)
    );
    let mine = request_activity(
        transport,
        job,
        "/moat/10086",
        &format!("/n/a/csd-activity/collection/my_detail?{query}&channel_source=10086"),
        "GET",
        None,
    )
    .await?;
    let registered =
        result_code(&mine) == "success" && obj(mine.get("data")).is_some_and(|m| !m.is_empty());
    let detail = request_activity(
        transport,
        job,
        "/moat/10086",
        &format!("/n/a/csd-activity/collection/participation/detail?{query}"),
        "GET",
        None,
    )
    .await?;
    let data = obj(detail.get("data"));
    let collection_raw = request_activity(
        transport,
        job,
        "/moat/10086",
        &format!("/n/a/csd-activity/collection/detail?{query}"),
        "GET",
        None,
    )
    .await?;
    let collection = obj(collection_raw.get("data"));
    let title = {
        let t = text(data.and_then(|m| m.get("title")));
        if !t.is_empty() {
            Some(t)
        } else {
            non_empty(text(collection.and_then(|m| m.get("title"))))
        }
    };
    Ok(ActivityRegistration {
        registered,
        online: collection
            .and_then(|m| m.get("online"))
            .is_some_and(|v| matches!(v, Value::Bool(true))),
        title,
        check_in_start_at: seconds(collection.and_then(|m| m.get("checkin_start_time"))),
        check_in_end_at: seconds(collection.and_then(|m| m.get("checkin_end_time"))),
        scenes: parse_activity_scenes(detail.get("data")),
    })
}

pub async fn check_in_activity<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    scene_id: &str,
) -> Result<ActivityCheckIn, String> {
    let path = format!(
        "/n/a/csd-activity/checkin?activity_collection_id={}",
        encode_uri_component(scene_id)
    );
    let raw = request_activity(transport, job, "/moat/10086", &path, "POST", Some("{}")).await?;
    if result_code(&raw) != "success" {
        return Ok(ActivityCheckIn {
            ok: false,
            credit: 0,
            error: Some(activity_message(&raw, "签到失败")),
        });
    }
    let data = obj(raw.get("data"));
    if !matches!(
        data.and_then(|m| m.get("action_result")),
        Some(Value::Bool(true))
    ) {
        let code = text(data.and_then(|m| m.get("result_code")));
        return Ok(ActivityCheckIn {
            ok: false,
            credit: 0,
            error: Some(if code.is_empty() {
                "未报名或不在签到时间".to_string()
            } else {
                code
            }),
        });
    }
    Ok(ActivityCheckIn {
        ok: true,
        credit: int_num(data.and_then(|m| m.get("checkin_credit")))
            .unwrap_or(0)
            .max(0),
        error: None,
    })
}

pub fn parse_activity_feed(raw: Option<&Value>) -> Vec<ActivityFeedItem> {
    let root = obj(raw);
    let data = obj(root.and_then(|m| m.get("data")));
    arr(data.and_then(|m| m.get("blocks")))
        .iter()
        .filter_map(|item| obj(Some(item)).and_then(|m| m.get("detail")))
        .filter_map(Value::as_object)
        .filter(|detail| !text(detail.get("activity_collection_id")).is_empty())
        .map(|detail| ActivityFeedItem {
            id: text(detail.get("activity_collection_id")),
            title: text(detail.get("title")),
            online: matches!(detail.get("online"), Some(Value::Bool(true))),
        })
        .collect()
}

pub async fn fetch_online_activity_ids<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    max_pages: usize,
) -> Result<Vec<String>, String> {
    let mut ids: Vec<String> = Vec::new();
    let mut last_id = String::new();
    for _ in 0..max_pages {
        let path = if last_id.is_empty() {
            "/n/a/csd-activity/collection/list".to_string()
        } else {
            format!(
                "/n/a/csd-activity/collection/list?last_id={}",
                encode_uri_component(&last_id)
            )
        };
        let raw = request_activity(transport, job, MYSTERY_GATEWAY, &path, "GET", None).await?;
        let data = obj(raw.get("data"));
        for item in parse_activity_feed(Some(&raw)) {
            if item.online && !ids.contains(&item.id) {
                ids.push(item.id);
            }
        }
        last_id = text(data.and_then(|m| m.get("last_id")));
        if !boolv(data.and_then(|m| m.get("has_more"))) || last_id.is_empty() {
            break;
        }
    }
    Ok(ids)
}

// ---------------------------------------------------------------- notifications / fetch-log

pub(crate) fn notify(job: &WelfareJob, title: &str, body: &str) {
    crate::checkin::notify_webhook(
        &job.env,
        &job.db_dir,
        &job.data_dir,
        &crate::checkin::titled(&job.account, title),
        body,
        "welfare",
        job.now,
    );
}

pub fn post_welfare_fetch_log(data_dir: &Path, level: &str, message: &str, detail: Option<&Value>) {
    crate::fetch_log::append(data_dir, "welfare", level, message, detail);
}

/// Fire-and-forget wake-up after a config save (Node `welfareScheduler.reschedule()`).
pub fn wake_welfare(account: Option<String>) {
    let flags = crate::workspace::triggers();
    if let Ok(mut pending) = flags.welfare_pending.lock() {
        // A check that has not started yet reads the new settings too, so several switches in a
        // row do not ask NIO once each.
        if !pending.iter().any(|waiting| waiting.account == account) {
            let seq = flags.welfare_request_seq.fetch_add(1, Ordering::SeqCst) + 1;
            pending.push_back(crate::workspace::PendingWelfare { seq, account });
        }
    }
    flags.welfare.store(true, Ordering::SeqCst);
    flags.wake();
}

// ---------------------------------------------------------------- run

fn plan_set(plans: &mut Vec<(String, String)>, plan_id: &str, title: &str) {
    if let Some(entry) = plans.iter_mut().find(|(id, _)| id == plan_id) {
        entry.1 = title.to_string();
    } else {
        plans.push((plan_id.to_string(), title.to_string()));
    }
}

fn lottery_plan_from_claim(raw: &Value) -> Option<(String, String)> {
    let item = obj(obj(Some(raw)).and_then(|m| m.get("data")))?;
    if text(item.get("award_type")) != "lottery" {
        return None;
    }
    let plan_id = item
        .get("award_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    if plan_id.is_empty() {
        return None;
    }
    let title = {
        let t = text(item.get("task_name"));
        if !t.is_empty() {
            t
        } else {
            let a = text(item.get("award_name"));
            if !a.is_empty() {
                a
            } else {
                "盲盒".to_string()
            }
        }
    };
    Some((plan_id, title))
}

fn env_split(env: &BTreeMap<String, String>, key: &str) -> Vec<String> {
    env.get(key)
        .map(String::as_str)
        .unwrap_or("")
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

/// NIO only returns the last two weeks, so every run keeps them. Today counts once it is checked in.
fn record_calendar(job: &WelfareJob, calendar: &[WelfareCalendarDay], today: &str) {
    let days: Vec<(&str, bool)> = calendar
        .iter()
        .filter(|item| !item.future && (item.checked || item.day.as_str() < today))
        .map(|item| (item.day.as_str(), item.checked))
        .collect();
    let written = nio_store::Store::open_data_dir(&job.db_dir)
        .and_then(|store| store.record_checkin_calendar(job.profile.as_deref(), &days, job.now));
    if let Err(err) = written {
        eprintln!("[welfare] 写入签到日历失败: {err}");
    }
}

/// Saves what was done so far. After a restart in the middle it would be done again otherwise, and
/// what a box held would be forgotten.
fn keep_progress(
    job: &WelfareJob,
    prior: Option<&WelfareSnapshot>,
    snapshot: &WelfareSnapshot,
    auto: &WelfareAutoState,
) {
    let mut snapshot = snapshot.clone();
    snapshot.auto = auto.clone();
    let snapshot = completed_from(snapshot, prior);
    if let Err(err) = write_welfare_snapshot(&job.account_dir, &snapshot) {
        eprintln!("[welfare] 保存福利状态失败: {err}");
    }
}

/// Nothing could be read: what the page shows is from before, and it has to say so.
fn keep_failure(job: &WelfareJob, message: &str) {
    let saved = read_welfare_snapshot_of(&job.account_dir, job.brand());
    let error = format!("这次没有读到：{message}");
    let written = match saved {
        // As it is, whatever a part of it looks like: what was claimed must not get lost.
        Some(mut saved) if int_num(saved.get("at")).is_some_and(|at| at > 0) => {
            saved["error"] = json!(format!("{error}。下面是上次的内容"));
            let file = job.account_dir.join(snapshot_file(job.brand()));
            write_json_atomic(&file, &json!({ "snapshot": saved }))
        }
        // Nothing has ever been read.
        saved => {
            let snapshot = WelfareSnapshot {
                error: Some(error),
                auto: normalize_auto_state(saved.as_ref().and_then(|saved| saved.get("auto"))),
                ..build_welfare_snapshot_from_responses(&WelfareResponses::default(), 0)
            };
            write_welfare_snapshot_of(&job.account_dir, job.brand(), &snapshot)
        }
    };
    if let Err(err) = written {
        eprintln!("[welfare] 保存福利状态失败: {err}");
    }
}

async fn perform_welfare<T: Transport>(
    transport: &T,
    job: &WelfareJob,
) -> Result<WelfareSnapshot, String> {
    let now = job.now;
    let saved = read_welfare_snapshot_value(&job.account_dir);
    let prior = read_welfare_snapshot_typed(&job.account_dir);
    let prior = prior.as_ref();
    let mut auto = normalize_auto_state(saved.as_ref().and_then(|value| value.get("auto")));
    auto.forget_old(now);
    let mut snapshot = fetch_welfare_snapshot_with(transport, job, now).await?;
    let mut action_errors: Vec<String> = Vec::new();
    // What failed in an earlier check and is left alone for now.
    let mut waiting: Vec<String> = Vec::new();
    let mut actions: Vec<String> = Vec::new();
    let day = crate::checkin::local_day_key(now);
    let mut box_plans: Vec<(String, String)> = Vec::new();
    for item in &snapshot.boxes {
        plan_set(&mut box_plans, &item.plan_id, &item.title);
    }
    let env = &job.env;

    // Daily point check-in itself is owned by `checkin.rs` under `NIO_CHECKIN_AUTO`; do not
    // submit it a second time from the welfare task run.

    let mut achieved = false;
    // Poster share & landing-page browse tasks (business_type=7 event tasks) under auto browse.
    if env_is_one(env, "NIO_WELFARE_AUTO_BROWSE") && !snapshot.benefit_tasks.is_empty() {
        let tasks = snapshot.benefit_tasks.clone();
        let (completed, errors) =
            complete_benefit_tasks(transport, job, &tasks, &mut auto, &mut waiting).await;
        achieved = !completed.is_empty();
        actions.extend(completed);
        action_errors.extend(errors);
    }

    // A visit to the mall and the acknowledgement of reward popups. The cards of earlier days come
    // with today's (`sign_card.rs`).
    if env_is_one(env, "NIO_WELFARE_AUTO_DAILY") {
        let key = format!("{MALL_KEY}{day}");
        auto.browsed_tasks
            .retain(|other, _| !other.starts_with(MALL_KEY) || *other == key);
        let tries = auto.browsed_tasks.get(&key).copied().unwrap_or(0);
        let paused = auto.failed_claims.get(MALL_KEY);
        let paused = paused.is_some_and(|at| now - at < MALL_PAUSE_MS);
        match mall_visited_today(&snapshot.square_tasks) {
            Some(true) => auto.settled(MALL_KEY),
            Some(false) if tries < MAX_MALL_TRIES && !paused => {
                match mall_visit_form(transport, job).await {
                    Ok(form) => {
                        auto.browsed_tasks.insert(key, tries + 1);
                        auto.failed_claims.insert(MALL_KEY.to_string(), now);
                        match visit_mall(transport, job, &form).await {
                            Ok(()) => {
                                auto.settled(MALL_KEY);
                                actions.push("完成惊喜商城浏览打卡".to_string());
                                auto.last_action = Some("已完成惊喜商城浏览打卡".to_string());
                                auto.last_action_at = Some(now);
                            }
                            Err(error) => {
                                let problem = format!("惊喜商城浏览打卡：{error}");
                                auto.refused(MALL_KEY, now, problem, &mut action_errors);
                            }
                        }
                    }
                    // Nothing was reported, so this is not one of the tries.
                    Err(error) => action_errors.push(format!("惊喜商城浏览打卡：{error}")),
                }
            }
            Some(false) => waiting.extend(auto.problems.get(MALL_KEY).cloned()),
            None => {}
        }
        if !auto.waits(REWARD_POPUP, now, &mut waiting) {
            match ack_pending_rewards(transport, job).await {
                Ok(true) => {
                    auto.settled(REWARD_POPUP);
                    actions.push("确认奖励弹窗".to_string());
                }
                Ok(false) => auto.settled(REWARD_POPUP),
                Err(error) => {
                    let problem = format!("确认奖励弹窗：{error}");
                    auto.refused(REWARD_POPUP, now, problem, &mut action_errors);
                }
            }
        }
    }

    // auto browse
    if env_is_one(env, "NIO_WELFARE_AUTO_BROWSE") {
        for task in snapshot.center.tasks.clone() {
            if task.state != "todo" && task.state != "in_progress"
                || task.start_at.is_some_and(|at| at > now)
            {
                continue;
            }
            let keys = TaskKeys {
                failed: format!("browse:{}", task.id),
                tries: task.id.clone(),
            };
            if task.link.as_deref().and_then(parse_browse_target).is_none()
                || auto.task_waits(&keys, now, &mut waiting)
            {
                continue;
            }
            match browse_welfare_task(transport, job, &task.id, task.link.as_deref(), now).await {
                Ok(outcome) => {
                    if outcome.achieved && !outcome.reported {
                        // Done before, and not by this check.
                        auto.task_done(&keys, now);
                    } else if outcome.achieved {
                        achieved = true;
                        auto.task_done(&keys, now);
                        actions.push(format!("完成浏览 {}", task.title));
                        auto.last_action = Some(format!("已完成浏览 {}", task.title));
                        auto.last_action_at = Some(now);
                    } else {
                        let error = outcome.error.as_deref();
                        let error = error.unwrap_or("已上报，蔚来还没有算上");
                        let problem = format!("浏览 {}：{error}", task.title);
                        auto.task_tried(&keys);
                        auto.refused(&keys.failed, now, problem, &mut action_errors);
                    }
                }
                Err(message) => {
                    if answered(&message) {
                        auto.task_tried(&keys);
                    }
                    let problem = format!("浏览 {}：{message}", task.title);
                    let first = auto.refused(&keys.failed, now, problem, &mut action_errors);
                    auto.last_action = Some(format!("自动浏览失败：{message}"));
                    auto.last_action_at = Some(now);
                    if first {
                        notify(
                            job,
                            "浏览任务自动完成失败",
                            &format!("{}：{message}", task.title),
                        );
                    }
                }
            }
        }
        if achieved {
            if let Ok(mut refreshed) = fetch_welfare_snapshot_with(transport, job, now).await {
                refreshed.auto = auto.clone();
                snapshot = completed_from(refreshed, Some(&snapshot));
                for item in &snapshot.boxes {
                    plan_set(&mut box_plans, &item.plan_id, &item.title);
                }
            }
        }
    }

    // auto compensate
    if env_is_one(env, "NIO_WELFARE_AUTO_COMPENSATE")
        && snapshot
            .checkin
            .as_ref()
            .is_some_and(|checkin| checkin.can_compensate)
        && auto.last_compensate_day.as_deref() != Some(day.as_str())
    {
        match compensate_yesterday(transport, job).await {
            Ok(_) => {
                auto.last_compensate_day = Some(day.clone());
                auto.last_action = Some(format!("已自动补签 {day}"));
                auto.last_action_at = Some(now);
                actions.push("自动补签".to_string());
                notify(
                    job,
                    "福利自动补签成功",
                    &format!("已使用补签卡完成 {day} 的昨日补签"),
                );
            }
            Err(message) => {
                auto.last_compensate_day = Some(day.clone());
                auto.last_action = Some(format!("自动补签失败：{message}"));
                auto.last_action_at = Some(now);
                action_errors.push(format!("补签：{message}"));
                notify(job, "福利自动补签失败", &message);
            }
        }
    }

    if !actions.is_empty() {
        keep_progress(job, prior, &snapshot, &auto);
    }

    // auto claim welfare rewards
    if env_is_one(env, "NIO_WELFARE_AUTO_CLAIM") {
        for task in snapshot.claimable.clone() {
            let Some(record_id) = task.record_id.clone() else {
                continue;
            };
            if auto.claimed_record_ids.contains(&record_id) {
                continue;
            }
            if auto.waits(&record_id, now, &mut waiting) {
                continue;
            }
            match claim_welfare_reward(transport, job, &record_id).await {
                Ok(claimed) => {
                    let named = || parse_welfare_box(&task).map(|item| (item.plan_id, item.title));
                    if let Some(plan) = lottery_plan_from_claim(&claimed).or_else(named) {
                        auto.hold_box(plan, now);
                    }
                    if !auto.claimed_record_ids.contains(&record_id) {
                        auto.claimed_record_ids.push(record_id.clone());
                    }
                    auto.settled(&record_id);
                    let label = if task.reward.is_empty() {
                        task.title.clone()
                    } else {
                        task.reward.clone()
                    };
                    actions.push(format!("领取奖励 {label}"));
                    auto.last_action = Some(format!("已领取 {label}"));
                    auto.last_action_at = Some(now);
                    notify(job, "福利奖励已领取", &format!("{label}（{}）", task.title));
                    keep_progress(job, prior, &snapshot, &auto);
                }
                Err(message) => {
                    let problem = format!("领奖 {}：{message}", task.title);
                    let first = auto.refused(&record_id, now, problem, &mut action_errors);
                    auto.last_action = Some(format!("自动领奖失败：{message}"));
                    auto.last_action_at = Some(now);
                    if first {
                        notify(
                            job,
                            "福利自动领奖失败",
                            &format!("{}：{message}", task.title),
                        );
                    }
                }
            }
        }
    }

    // auto claim task center / community rewards
    if env_is_one(env, "NIO_WELFARE_AUTO_CLAIM_CENTER") {
        for task in snapshot.center.tasks.clone() {
            let Some(record_id) = task.record_id.clone() else {
                continue;
            };
            if task.state != "claimable" || auto.claimed_record_ids.contains(&record_id) {
                continue;
            }
            if auto.waits(&record_id, now, &mut waiting) {
                continue;
            }
            match claim_welfare_reward(transport, job, &record_id).await {
                Ok(claimed) => {
                    let named = || {
                        let lottery = task.award_type.as_deref() == Some("lottery");
                        let plan_id = task.plan_id.clone().filter(|_| lottery)?;
                        Some((plan_id, task.title.clone()))
                    };
                    if let Some(plan) = lottery_plan_from_claim(&claimed).or_else(named) {
                        auto.hold_box(plan, now);
                    }
                    if !auto.claimed_record_ids.contains(&record_id) {
                        auto.claimed_record_ids.push(record_id.clone());
                    }
                    auto.settled(&record_id);
                    let label = if task.award.is_empty() {
                        task.title.clone()
                    } else {
                        task.award.clone()
                    };
                    let scope = if task.source == "福利中心" {
                        "任务中心"
                    } else {
                        "社群"
                    };
                    actions.push(format!("领取{scope}奖励 {label}"));
                    auto.last_action = Some(format!("已领取 {label}"));
                    auto.last_action_at = Some(now);
                    notify(job, "任务奖励已领取", &format!("{label}（{}）", task.title));
                    keep_progress(job, prior, &snapshot, &auto);
                }
                Err(message) => {
                    let problem = format!("领取 {}：{message}", task.title);
                    let first = auto.refused(&record_id, now, problem, &mut action_errors);
                    auto.last_action = Some(format!("自动领取失败：{message}"));
                    auto.last_action_at = Some(now);
                    if first {
                        notify(
                            job,
                            "任务奖励自动领取失败",
                            &format!("{}：{message}", task.title),
                        );
                    }
                }
            }
        }
    }

    // group boxes
    if env_is_one(env, "NIO_GROUP_BOX_AUTO_RECEIVE") {
        let links: Vec<GroupBoxLink> = env_split(env, "NIO_GROUP_BOX_LINKS")
            .iter()
            .filter_map(|value| parse_group_box_link(value))
            .collect();
        for link in &links {
            let failed_key = format!("group:{}", link.instance_id);
            if auto.received_group_boxes.contains(&link.instance_id)
                || auto.waits(&failed_key, now, &mut waiting)
            {
                continue;
            }
            // Until it is known to have worked.
            auto.failed_claims.insert(failed_key.clone(), now);
            match receive_group_box(transport, job, link).await {
                Ok(result) => {
                    if !result.ok {
                        let error = result.error.unwrap_or_default();
                        let problem = format!("群盲盒 {}：{error}", link.instance_id);
                        auto.refused(&failed_key, now, problem, &mut action_errors);
                        continue;
                    }
                    auto.settled(&failed_key);
                    auto.received_group_boxes.push(link.instance_id.clone());
                    actions.push("领取群盲盒".to_string());
                    auto.last_action = Some("已领取群盲盒".to_string());
                    auto.last_action_at = Some(now);
                    let drawable = !result.drew_lottery || result.remain_times > 0;
                    if drawable {
                        if let Some(plan_id) = link.plan_id.as_deref() {
                            auto.hold_box((plan_id.to_string(), "群聊盲盒".to_string()), now);
                        }
                    }
                    let body_text = if !drawable {
                        "已领取，没有可开的次数"
                    } else if link.plan_id.is_some() {
                        "已交给自动开盒"
                    } else {
                        "链接里没有抽奖计划 id，请在 App 里开盒"
                    };
                    notify(job, "群盲盒已领取", body_text);
                    keep_progress(job, prior, &snapshot, &auto);
                }
                Err(message) => {
                    let problem = format!("群盲盒 {}：{message}", link.instance_id);
                    auto.refused(&failed_key, now, problem, &mut action_errors);
                }
            }
        }
        let received = &mut auto.received_group_boxes;
        if received.len() > MAX_GROUP_BOXES {
            let keep = received.len() - MAX_GROUP_BOXES;
            received.drain(0..keep);
        }
    }

    // mystery boxes (welfare + group)
    if env_is_one(env, "NIO_MYSTERY_BOX_AUTO_OPEN") {
        let mut failed = auto.failed_opens.clone();
        let mut opened = auto.opened_boxes.clone();
        for (drawing_id, last) in std::mem::take(&mut auto.pending_prizes) {
            if now - last.at < OPEN_RETRY_COOLDOWN_MS {
                auto.pending_prizes.insert(drawing_id, last);
                continue;
            }
            let entry = opened
                .iter_mut()
                .find(|entry| entry.drawing_id.as_ref() == Some(&drawing_id));
            let label = entry.as_ref().map_or("盲盒奖品", |entry| &entry.prize);
            let label = label.to_string();
            let error = match receive_mystery_box_prize(transport, job, &drawing_id).await {
                Ok(received) if received.ok => {
                    if let Some(entry) = entry {
                        entry.received = true;
                    }
                    actions.push(format!("领取奖品 {label}"));
                    auto.last_action = Some(format!("已领取 {label}"));
                    auto.last_action_at = Some(now);
                    continue;
                }
                Ok(refused) => refused.message.unwrap_or_default(),
                Err(message) => message,
            };
            let tries = last.tries + 1;
            if tries < MAX_PRIZE_TRIES {
                let tried = PendingPrize { tries, at: now };
                auto.pending_prizes.insert(drawing_id, tried);
                action_errors.push(format!("领取奖品 {label}：{error}，6 小时后再试"));
            } else {
                // It may be there already: an answer can get lost as well.
                let hint = format!("{label}：{error}，请到蔚来 APP 里看看有没有到账");
                action_errors.push(format!("领取奖品 {hint}"));
                notify(job, "盲盒奖品没有确认领到", &hint);
            }
        }
        if opened != auto.opened_boxes {
            auto.opened_boxes = opened.clone();
            keep_progress(job, prior, &snapshot, &auto);
        }
        for (plan_id, held) in &auto.pending_boxes {
            if !box_plans.iter().any(|(id, _)| id == plan_id) {
                box_plans.push((plan_id.clone(), held.title.clone()));
            }
        }
        for (plan_id, title) in box_plans {
            if failed_lately(&failed, &plan_id, now) {
                let problem = auto.problems.get(&plan_id);
                waiting.extend(problem.filter(|problem| !problem.is_empty()).cloned());
                continue;
            }
            let was_held = auto.pending_boxes.contains_key(&plan_id);
            let (error, over) = match open_mystery_box_plan(transport, job, &plan_id).await {
                Ok(result) => {
                    for item in &result.opened {
                        let label = item
                            .prize
                            .as_ref()
                            .map(|p| p.show_name.clone())
                            .filter(|name| !name.is_empty())
                            .unwrap_or_else(|| "谢谢参与".to_string());
                        opened.push(WelfareOpenedBox {
                            plan_id: plan_id.clone(),
                            drawing_id: item.prize.as_ref().and_then(|p| p.drawing_id.clone()),
                            prize: label.clone(),
                            prize_type: item
                                .prize
                                .as_ref()
                                .map(|p| p.prize_type.clone())
                                .unwrap_or_default(),
                            received: item.received,
                            at: now,
                        });
                        actions.push(format!("开出 {label}"));
                        auto.last_action = Some(format!("已开出 {label}"));
                        auto.last_action_at = Some(now);
                        notify(job, "盲盒已开启", &format!("{label}（{title}）"));
                        if let Some(error) = &item.receive_error {
                            action_errors.push(format!("领取奖品 {label}：{error}"));
                            let prize = item.prize.as_ref();
                            if let Some(drawing_id) = prize.and_then(|p| p.drawing_id.clone()) {
                                let tried = PendingPrize { tries: 1, at: now };
                                auto.pending_prizes.insert(drawing_id, tried);
                            }
                        }
                    }
                    let held = match result.is_final() {
                        true => auto.pending_boxes.remove(&plan_id),
                        false => auto.pending_boxes.get(&plan_id).cloned(),
                    };
                    // A box that was received has to say why it stays closed. Those on the lists of
                    // NIO are often of lotteries long gone.
                    let closed = match result.stopped {
                        "not_active" if result.is_final() => "活动已结束",
                        "not_active" => "活动还没有开始，先留着",
                        "no_times" => "还没有可以开的次数，先留着",
                        _ => "",
                    };
                    if let Some(held) = held.filter(|_| !closed.is_empty() && !result.is_final()) {
                        let begins = result.plan.as_ref().and_then(|plan| plan.start_at);
                        let at = begins.unwrap_or(0).max(held.at);
                        let problem = format!("开盒 {title}：{closed}");
                        auto.pending_boxes
                            .insert(plan_id.clone(), PendingBox { at, ..held });
                        auto.explain(&plan_id, problem.clone());
                        failed.insert(plan_id.clone(), now);
                        waiting.push(problem);
                        continue;
                    }
                    let closed = (was_held && !closed.is_empty()).then(|| closed.to_string());
                    let error = result.error.clone().or(closed);
                    let gone = error.as_deref().is_some_and(|e| e.contains("不存在"));
                    // A box that was received waits all the same: the words alone are not final.
                    (error, result.is_final() || gone && !was_held)
                }
                Err(message) => (Some(message), false),
            };
            if let Some(error) = error {
                let problem = format!("开盒 {title}：{error}");
                failed.insert(plan_id.clone(), now);
                // The lists of NIO go on naming a box whose lottery is over. That is said once.
                let known = auto.problems.get(&plan_id);
                let known_over = known.is_some_and(String::is_empty);
                let tell = match over {
                    true => {
                        auto.problems.insert(plan_id.clone(), String::new());
                        !known_over
                    }
                    false if known_over && !was_held => false,
                    false => {
                        if known_over {
                            auto.problems.remove(&plan_id);
                        }
                        auto.explain(&plan_id, problem.clone())
                    }
                };
                let known = auto.problems.get(&plan_id);
                if tell || known.is_some_and(|problem| !problem.is_empty()) {
                    action_errors.push(problem);
                    auto.last_action = Some(format!("自动开盒失败：{error}"));
                    auto.last_action_at = Some(now);
                }
                if tell {
                    notify(job, "盲盒自动开启失败", &format!("{title}：{error}"));
                }
            } else {
                failed.remove(&plan_id);
                auto.problems.remove(&plan_id);
            }
            auto.opened_boxes = opened.clone();
            auto.failed_opens = failed.clone();
            keep_progress(job, prior, &snapshot, &auto);
        }
        auto.failed_opens = failed;
        if opened.len() > MAX_OPENED_BOXES {
            let keep = opened.len() - MAX_OPENED_BOXES;
            opened.drain(0..keep);
        }
        auto.opened_boxes = opened;
    }

    // landing boxes
    if env_is_one(env, "NIO_LANDING_BOX_AUTO_OPEN") {
        match fetch_landing_boxes(transport, job).await {
            Ok(mut boxes) => {
                let key = |code: &str| format!("landing:{code}");
                // One that could not be handed out may stay on the list. It is opened once a day at
                // most, as nobody knows whether a code comes back with another box.
                let today = |at: i64| crate::checkin::local_day_key(at) == day;
                let done = |code: &str| {
                    let mut opened = auto.opened_boxes.iter().filter(|entry| today(entry.at));
                    opened.any(|entry| entry.plan_id == key(code))
                };
                boxes.retain(|item| !done(&item.box_code));
                boxes.retain(|item| !auto.waits(&key(&item.box_code), now, &mut waiting));
                let mut opened = auto.opened_boxes.clone();
                for item in open_landing_boxes(transport, job, &boxes).await {
                    if !item.opened {
                        let error = item.error.unwrap_or_else(|| "打开失败".to_string());
                        let problem = format!("落地页盲盒 {}：{error}", item.box_code);
                        auto.refused(&key(&item.box_code), now, problem, &mut action_errors);
                        continue;
                    }
                    auto.settled(&key(&item.box_code));
                    opened.push(WelfareOpenedBox {
                        plan_id: format!("landing:{}", item.box_code),
                        drawing_id: None,
                        prize: item.prize.clone(),
                        prize_type: item.prize_type.clone(),
                        received: item.received,
                        at: now,
                    });
                    actions.push(format!("开出 {}", item.prize));
                    auto.last_action = Some(format!("已开出 {}", item.prize));
                    auto.last_action_at = Some(now);
                    notify(job, "落地页盲盒已开启", &item.prize);
                    if !item.received {
                        action_errors.push(format!(
                            "领取奖品 {}：请在 App「我的奖励」里重试",
                            item.prize
                        ));
                    }
                }
                if opened.len() > MAX_OPENED_BOXES {
                    let keep = opened.len() - MAX_OPENED_BOXES;
                    opened.drain(0..keep);
                }
                if opened != auto.opened_boxes {
                    auto.opened_boxes = opened;
                    keep_progress(job, prior, &snapshot, &auto);
                }
            }
            Err(message) => action_errors.push(format!("落地页盲盒：{message}")),
        }
    }

    // activity check-in
    if env_is_one(env, "NIO_ACTIVITY_AUTO_CHECKIN") {
        let mut ids = env_split(env, "NIO_ACTIVITY_IDS");
        if ids.is_empty() {
            match fetch_online_activity_ids(transport, job, 3).await {
                Ok(found) => ids = found,
                Err(message) => action_errors.push(format!("活动发现：{message}")),
            }
        }
        let mut checked = auto.checked_in_activities.clone();
        for id in &ids {
            let attempt: Result<(), String> = async {
                let registration = fetch_activity_registration(transport, job, id).await?;
                if !registration.registered || !registration.online {
                    return Ok(());
                }
                let title = registration.title.clone().unwrap_or_else(|| id.clone());
                for scene in &registration.scenes {
                    if checked.get(&scene.id).map(String::as_str) == Some(day.as_str()) {
                        continue;
                    }
                    let failed_key = format!("activity:{}", scene.id);
                    // Refused because this part of the event had not begun: now it has.
                    let failed = auto.failed_claims.get(&failed_key);
                    let begun = scene.start_at.filter(|&at| at <= now);
                    if failed.zip(begun).is_some_and(|(at, begun)| *at < begun) {
                        auto.settled(&failed_key);
                    }
                    if auto.waits(&failed_key, now, &mut waiting) {
                        continue;
                    }
                    // Refused before that, and then not asked again for hours. The check-in can open
                    // before the event itself begins.
                    let opens = registration.check_in_start_at.or(scene.start_at);
                    let ends = [scene.end_at, registration.check_in_end_at];
                    if opens.is_some_and(|at| at > now) || ends.iter().flatten().any(|&at| at < now)
                    {
                        continue;
                    }
                    let result = match check_in_activity(transport, job, &scene.id).await {
                        Ok(result) => result,
                        Err(message) => {
                            let problem = format!("活动签到 {title}：{message}");
                            auto.refused(&failed_key, now, problem, &mut action_errors);
                            continue;
                        }
                    };
                    if result.ok {
                        checked.insert(scene.id.clone(), day.clone());
                        auto.settled(&failed_key);
                        actions.push(format!("活动签到 {title}"));
                        auto.last_action = Some(format!("已活动签到 {title}"));
                        auto.last_action_at = Some(now);
                        let credit = if result.credit > 0 {
                            format!(" · +{} 积分", result.credit)
                        } else {
                            String::new()
                        };
                        notify(job, "活动签到成功", &format!("{title}{credit}"));
                    } else {
                        let error = result.error.unwrap_or_default();
                        let problem = format!("活动签到 {title}：{error}");
                        auto.refused(&failed_key, now, problem, &mut action_errors);
                    }
                }
                Ok(())
            }
            .await;
            if let Err(message) = attempt {
                action_errors.push(format!("活动签到 {id}：{message}"));
            }
        }
        auto.checked_in_activities = checked;
    }

    if !actions.is_empty() {
        keep_progress(job, prior, &snapshot, &auto);
        if let Ok(mut refreshed) = fetch_welfare_snapshot_with(transport, job, now).await {
            refreshed.auto = auto.clone();
            snapshot = completed_from(refreshed, Some(&snapshot));
        }
    }
    let incomplete = CORE
        .iter()
        .any(|answer| snapshot.unread.iter().any(|missing| missing == answer));
    snapshot.auto = auto;
    let mut snapshot = completed_from(snapshot, prior);
    let read = snapshot.error.take().into_iter();
    let problems: Vec<String> = read
        .filter(|error| !error.is_empty())
        .chain(action_errors.iter().cloned())
        .chain(waiting)
        .collect();
    snapshot.error = (!problems.is_empty()).then(|| problems.join("；"));

    write_welfare_snapshot(&job.account_dir, &snapshot)?;
    record_calendar(job, &snapshot.calendar, &day);

    let mut parts: Vec<String> = Vec::new();
    if let Some(checkin) = &snapshot.checkin {
        parts.push(if checkin.checked_in {
            "今日已签到".to_string()
        } else {
            "今日未签到".to_string()
        });
        parts.push(format!("连续 {} 天", checkin.continuous_days));
    }
    parts.push(format!("进行中任务 {}", snapshot.tasks.len()));
    parts.push(format!("可领取 {}", snapshot.claimable.len()));
    if !actions.is_empty() {
        parts.push(actions.join("、"));
    }
    if incomplete {
        parts.push("有些内容没有读到".to_string());
    }
    let level = if action_errors.is_empty() && !incomplete {
        "success"
    } else {
        "error"
    };
    let reward_or_null = |reward: &str| -> Value {
        if reward.is_empty() {
            Value::Null
        } else {
            Value::String(reward.to_string())
        }
    };
    let opened: Vec<Value> = snapshot
        .auto
        .opened_boxes
        .iter()
        .skip(snapshot.auto.opened_boxes.len().saturating_sub(10))
        .map(|box_item| json!({"prize": box_item.prize, "received": box_item.received}))
        .collect();
    let detail = json!({
        "kind": "welfare",
        "result": level,
        "checkedIn": snapshot.checkin.as_ref().map(|checkin| checkin.checked_in),
        "continuousDays": snapshot.checkin.as_ref().map(|checkin| checkin.continuous_days),
        "accumulateDays": snapshot.checkin.as_ref().map(|checkin| checkin.accumulate_days),
        "canCompensate": snapshot.checkin.as_ref().map(|checkin| checkin.can_compensate),
        "tasks": snapshot.tasks.iter().map(|task| json!({
            "title": task.title,
            "status": task.status_label,
            "reward": reward_or_null(&task.reward),
        })).collect::<Vec<_>>(),
        "claimable": snapshot.claimable.iter().map(|task| json!({
            "title": task.title,
            "reward": reward_or_null(&task.reward),
        })).collect::<Vec<_>>(),
        "boxes": snapshot.boxes.iter().map(|box_item| json!({
            "title": box_item.title,
            "planId": box_item.plan_id,
        })).collect::<Vec<_>>(),
        "center": {
            "credit": snapshot.center.credit,
            "tasks": snapshot.center.tasks.len(),
            "claimable": snapshot.center.tasks.iter().filter(|task| task.state == "claimable").count(),
        },
        "opened": opened,
        "browsed": snapshot.auto.browsed_tasks.len(),
        "groupBoxes": snapshot.auto.received_group_boxes.len(),
        "activities": snapshot.auto.checked_in_activities.len(),
        "actions": actions,
        "errors": action_errors,
    });
    post_welfare_fetch_log(
        &job.data_dir,
        level,
        &format!("福利 · {}", parts.join(" · ")),
        Some(&detail),
    );
    Ok(snapshot)
}

// ---------------------------------------------------------------- single-flight / trigger

type FlightResult = Result<WelfareSnapshot, String>;
type FlightRx = tokio::sync::watch::Receiver<Option<FlightResult>>;

fn flight_slot() -> &'static tokio::sync::Mutex<Option<FlightRx>> {
    static FLIGHT: OnceLock<tokio::sync::Mutex<Option<FlightRx>>> = OnceLock::new();
    FLIGHT.get_or_init(|| tokio::sync::Mutex::new(None))
}

async fn await_flight(mut rx: FlightRx) -> Option<FlightResult> {
    loop {
        if let Some(result) = rx.borrow_and_update().clone() {
            return Some(result);
        }
        if rx.changed().await.is_err() {
            return None;
        }
    }
}

pub async fn run_welfare_once_with<T: Transport>(job: &WelfareJob, transport: &T) -> FlightResult {
    let mut guard = flight_slot().lock().await;
    if let Some(rx) = guard.clone() {
        drop(guard);
        return await_flight(rx)
            .await
            .unwrap_or_else(|| Err("福利检查已取消".to_string()));
    }
    let (tx, rx) = tokio::sync::watch::channel(None);
    *guard = Some(rx);
    drop(guard);
    let result = match job.brand() {
        Brand::Onvo => crate::onvo_welfare::check(transport, job).await,
        Brand::Firefly => crate::firefly_welfare::check(transport, job).await,
        Brand::Nio => perform_welfare(transport, job).await,
    };
    if let Err(message) = &result {
        keep_failure(job, message);
    }
    let _ = tx.send(Some(result.clone()));
    let mut guard = flight_slot().lock().await;
    *guard = None;
    result
}

pub async fn run_welfare_once(job: WelfareJob) -> FlightResult {
    match nio_fetch::ReqwestTransport::new() {
        Ok(transport) => run_welfare_once_with(&job, &transport).await,
        Err(err) => Err(err),
    }
}

/// What the scheduler calls an account. One person has the same profile with every brand.
pub(crate) fn run_id(brand: Brand, profile: &str) -> String {
    match brand {
        Brand::Onvo => format!("onvo:{profile}"),
        Brand::Firefly => format!("firefly:{profile}"),
        Brand::Nio => profile.to_string(),
    }
}

/// Trigger the Rust welfare poller: with an active scheduler queue a wake-up and await the
/// outcome; otherwise (tests / no scheduler) run inline.
pub async fn trigger_welfare(job: WelfareJob) -> FlightResult {
    let flags = crate::workspace::triggers();
    if flags.scheduler_active.load(Ordering::SeqCst) {
        let seq = flags.welfare_request_seq.fetch_add(1, Ordering::SeqCst) + 1;
        if let Ok(mut pending) = flags.welfare_pending.lock() {
            pending.push_back(crate::workspace::PendingWelfare {
                seq,
                account: job.profile.as_ref().map(|id| run_id(job.brand(), id)),
            });
        }
        flags.welfare.store(true, Ordering::SeqCst);
        flags.wake();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(600);
        loop {
            if flags.welfare_done_seq.load(Ordering::SeqCst) >= seq {
                let error = flags.welfare_error.lock().ok().and_then(|err| err.clone());
                if let Some(message) = error {
                    return Err(message);
                }
                return read_welfare_snapshot_of(&job.account_dir, job.brand())
                    .and_then(|value| serde_json::from_value(value).ok())
                    .ok_or_else(|| "福利检查失败".to_string());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err("福利超时".to_string());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    flags.welfare.store(false, Ordering::SeqCst);
    run_welfare_once(job).await
}

#[cfg(test)]
mod page_blackbox_tests {
    use super::*;

    fn test_job(env: BTreeMap<String, String>, data_dir: PathBuf) -> WelfareJob {
        WelfareJob::new(
            data_dir.clone(),
            data_dir,
            PathBuf::from("/tmp"),
            env,
            None,
            1_700_000_000_000,
        )
    }

    #[tokio::test]
    async fn manual_override_wins_for_any_page() {
        let env = BTreeMap::from([(
            "NIO_MYSTERY_BOX_BLACKBOX".to_string(),
            "manual-box".to_string(),
        )]);
        let job = test_job(env, PathBuf::from("/tmp/nio-pb-manual"));
        let got = page_blackbox_with(&job, "https://app.onvo.cn/x", None, |_, _| async {
            Err("pure should not run".to_string())
        })
        .await
        .unwrap();
        assert_eq!(got, "manual-box");
    }

    #[tokio::test]
    async fn desktop_socket_failure_falls_back_to_pure() {
        let missing =
            std::env::temp_dir().join(format!("nio-missing-sock-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&missing);
        let env = BTreeMap::from([(
            "NIO_DESKTOP_FINGERPRINT_SOCKET".to_string(),
            missing.to_string_lossy().to_string(),
        )]);
        let job = test_job(env, PathBuf::from("/tmp/nio-pb-fallback"));
        let page = "https://app.onvo.cn/personalized_marketing/module_10014/hundred-day-marketing";
        let got = page_blackbox_with(&job, page, Some("tok".into()), |_, seen_page| async move {
            assert_eq!(seen_page, page);
            Ok("pure-onvo-box".to_string())
        })
        .await
        .unwrap();
        assert_eq!(got, "pure-onvo-box");

        // When both fail, the error names both reasons.
        let err = page_blackbox_with(&job, page, None, |_, _| async {
            Err("盲盒指纹生成失败：模拟同盾失败".to_string())
        })
        .await
        .unwrap_err();
        assert!(
            err.contains("桌面指纹失败") && err.contains("模拟同盾失败"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn desktop_request_carries_user_agent_and_token() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let sock = std::env::temp_dir().join(format!("nio-pb-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let listener = tokio::net::UnixListener::bind(&sock).unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = stream.into_split();
            let mut line = String::new();
            BufReader::new(reader).read_line(&mut line).await.unwrap();
            writer
                .write_all(b"{\"blackbox\":\"desktop-box\"}\n")
                .await
                .unwrap();
            serde_json::from_str::<Value>(&line).unwrap()
        });
        let env = BTreeMap::from([(
            "NIO_DESKTOP_FINGERPRINT_SOCKET".to_string(),
            sock.to_string_lossy().to_string(),
        )]);
        let job = test_job(env, PathBuf::from("/tmp/nio-pb-ua"));
        let got = page_blackbox_with(
            &job,
            "https://app.onvo.cn/personalized_marketing/module_10014/hundred-day-marketing",
            Some("onvo-token".into()),
            |_, _| async { Err("pure should not run".to_string()) },
        )
        .await
        .unwrap();
        let request = server.await.unwrap();
        assert_eq!(got, "desktop-box");
        assert_eq!(request["token"], "onvo-token");
        assert_eq!(request["user_agent"], crate::login::LOGIN_USER_AGENT);
        let _ = std::fs::remove_file(sock);
    }
}
