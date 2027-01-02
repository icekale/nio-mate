//! The card of the day (日签卡). NIO hands it out by itself after a check-in. What is done here is
//! what its app does on opening the benefits page: fetch a card that did not arrive, and mark
//! today's as seen, as the app shows it until then.

use crate::checkin::{load_checkin_fetch_config, send_checkin_request, CheckinError, CheckinJob};
use nio_fetch::Transport;
use serde_json::{json, Value};

pub const GATEWAY: &str = "https://gateway-front-external.nio.com/moat/2001244";
const PAGE_CONFIG: &str =
    "/n/c/csd-config/config?key=nio-community-h5.nio-community-h5.new-checkin-activity&biz_code=nio-h5-cn";
/// The activity as of 2026-12-31, for when the page's own settings cannot be read.
const ACTIVITY: &str = "2120113138001854466";

/// Whether the app still has today's card to show.
#[derive(Debug, Clone, PartialEq)]
pub enum Popup {
    /// It was shown before.
    Seen,
    Marked,
    NotMarked(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SignCards {
    /// The names of the cards that were fetched now.
    pub claimed: Vec<String>,
    /// Nothing is left to fetch for today: the card is in the collection, or there is none.
    pub today: bool,
    /// `None` without a card for today.
    pub popup: Option<Popup>,
    pub errors: Vec<String>,
}

async fn request<T: Transport>(
    transport: &T,
    job: &CheckinJob,
    path: &str,
    body: Option<Value>,
) -> Result<Value, CheckinError> {
    let config = load_checkin_fetch_config(&job.env, job.active_session())
        .map_err(CheckinError::generic)?
        .ok_or_else(|| CheckinError::generic("请先登录蔚来账号或配置签到 Token"))?;
    let mut headers = config.headers;
    let body = body.map(|body| body.to_string());
    if body.is_some() {
        headers.insert("Content-Type".into(), "application/json".into());
    }
    let method = if body.is_some() { "POST" } else { "GET" };
    let url = format!("{GATEWAY}{path}");
    let (status, payload, _) =
        send_checkin_request(transport, job, &url, method, &headers, body.as_deref()).await?;
    if status >= 400 {
        return Err(CheckinError::generic(format!("日签卡接口 HTTP {status}")));
    }
    let raw = payload.unwrap_or_default();
    if raw["result_code"] == "success" {
        return Ok(raw["data"].clone());
    }
    let reason = ["display_msg", "message", "result_code"]
        .iter()
        .find_map(|key| raw[*key].as_str().filter(|text| !text.is_empty()));
    Err(CheckinError::generic(format!(
        "日签卡接口失败: {}",
        reason.unwrap_or("返回格式异常")
    )))
}

/// The page keeps its settings as JSON, or as text with JSON in it.
fn activity_id(config: &Value) -> Option<String> {
    let parsed = config
        .as_str()
        .and_then(|text| serde_json::from_str::<Value>(text).ok());
    let id = parsed.as_ref().unwrap_or(config)["common"]["moc_id"].as_str()?;
    let valid = !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
    valid.then(|| id.to_string())
}

fn card_name(card: &Value) -> String {
    ["slogan", "name"]
        .iter()
        .find_map(|key| card[*key].as_str().map(str::trim).filter(|s| !s.is_empty()))
        .unwrap_or("日签卡")
        .to_string()
}

/// Fetches every card that is waiting, also of earlier days, and marks today's as seen, as the
/// button in the app does. Only for days that are checked in: nothing here uses a make-up card.
pub async fn claim_sign_cards_with<T: Transport>(
    transport: &T,
    job: &CheckinJob,
    today: &str,
) -> Result<SignCards, CheckinError> {
    let config = request(transport, job, PAGE_CONFIG, None).await.ok();
    let activity = config.as_ref().and_then(activity_id);
    let activity = activity.as_deref().unwrap_or(ACTIVITY);
    let page = format!("/n/c/award/v2/square?moc_id={activity}");
    let detail = request(transport, job, &page, None).await?;
    // The spelling is NIO's.
    let Some(days) = detail["calender"].as_array() else {
        return Err(CheckinError::generic("日签卡接口没有返回签到日历"));
    };

    let mut cards = SignCards::default();
    for item in days {
        let Some(day) = item["date_str"].as_str() else {
            continue;
        };
        let status = item["display_status"].as_str().unwrap_or_default();
        let mut held = status == "signed_with_card";
        let mut unseen = detail["today_card_popup"] == true;
        if status == "signed_no_card" && day == today {
            cards.today = true;
        }
        if status == "card_claimable" {
            let path = "/n/a/gameplay/v1/moc/checkin_activity/card/claim";
            match request(transport, job, path, Some(json!({ "date_str": day }))).await {
                Ok(result) if result["card"].is_object() => {
                    (held, unseen) = (true, true);
                    cards.claimed.push(card_name(&result["card"]));
                }
                Ok(_) => cards.errors.push(format!("{day} 的日签卡还没有发放")),
                Err(err) => cards.errors.push(format!("{day}：{}", err.message)),
            }
        }
        if held && day == today {
            cards.today = true;
            cards.popup = Some(Popup::Seen);
            if unseen {
                // The card is there either way, so a failure is told but not tried again.
                let path = "/n/a/gameplay/v1/moc/checkin_activity/card/ack";
                let body = Some(json!({ "date_str": day }));
                cards.popup = Some(match request(transport, job, path, body).await {
                    Ok(_) => Popup::Marked,
                    Err(err) => Popup::NotMarked(err.message),
                });
            }
        }
    }
    Ok(cards)
}
