//! What ONVO's app gives away: the tasks on its benefits page, and one scratch card a day (「每日乐到」),
//! which is also ONVO's daily check-in. Reading needs no switch. Scratching and claiming each have one
//! of their own; those of a NIO account do not apply here.

use crate::checkin::{checkin_slot_for, local_day_key};
use crate::welfare::{
    access_token, build_welfare_snapshot_from_responses, env_is_one, mystery_message,
    needs_prize_receive, normalize_auto_state, notify, page_blackbox, parse_mystery_box_prize,
    parse_welfare_task, post_welfare_fetch_log, read_welfare_snapshot_of, request_mystery,
    request_welfare, response_items, result_code, write_welfare_snapshot_of, OnvoDaily,
    WelfareAutoState, WelfareJob, WelfareOpenedBox, WelfareResponses, WelfareSnapshot, WelfareTask,
    ONVO_TASK_GATEWAY,
};
use nio_auth::Brand;
use nio_fetch::Transport;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// The kind of task ONVO's benefits page asks for.
const QUERY: &str = "business_type=105&hash_type=sha256";
const DAILY: &str =
    "/n/a/gameplay/v1/moc/arrange/detail?arrange_code=moc_daily_onvo_detail_v2&hash_type=sha256";
const DAILY_ORIGIN: &str = "https://app.onvo.cn";
const DAILY_PAGE: &str =
    "https://app.onvo.cn/personalized_marketing/module_10014/hundred-day-marketing";
/// One card a day, and one more for every seven days in a row or for a task.
const MAX_CARDS: usize = 3;
const RECEIVED: f64 = 2.0;
/// Under these names `failed_opens` keeps when a card was refused, and when there was no fingerprint.
const REFUSED: &str = "daily";
const NO_FINGERPRINT: &str = "daily-fingerprint";

/// What a check did, and what went wrong.
#[derive(Default)]
struct Report {
    done: Vec<String>,
    errors: Vec<String>,
    /// What failed in an earlier check and is left alone for now.
    waiting: Vec<String>,
}

pub(crate) async fn check<T: Transport>(
    transport: &T,
    job: &WelfareJob,
) -> Result<WelfareSnapshot, String> {
    let prior = read_welfare_snapshot_of(&job.account_dir, Brand::Onvo);
    let mut auto = normalize_auto_state(prior.as_ref().and_then(|value| value.get("auto")));
    auto.forget_old(job.now);
    let mut report = Report::default();
    let mut snapshot = read_tasks(transport, job).await?;
    // First, because a reward can be one more card.
    if env_is_one(&job.env, "NIO_ONVO_AUTO_CLAIM")
        && claim(transport, job, &snapshot.claimable, &mut auto, &mut report).await
    {
        snapshot = read_tasks(transport, job).await.unwrap_or(snapshot);
    }
    snapshot.daily = daily(transport, job, &mut auto, &mut report).await;
    snapshot.auto = auto;
    report.errors.extend(snapshot.error.take());
    let problems = [report.errors.clone(), report.waiting].concat();
    snapshot.error = (!problems.is_empty()).then(|| problems.join("；"));
    write_welfare_snapshot_of(&job.account_dir, Brand::Onvo, &snapshot)?;

    let result = match report.errors.is_empty() {
        true => "success",
        false => "error",
    };
    let mut parts = vec!["乐道福利".to_string()];
    if let Some(daily) = &snapshot.daily {
        let state = if daily.done { "已" } else { "未" };
        parts.push(format!("今日{state}刮卡"));
    }
    parts.push(format!("进行中任务 {}", snapshot.tasks.len()));
    parts.push(format!("可领取 {}", snapshot.claimable.len()));
    parts.extend(report.done.iter().cloned());
    post_welfare_fetch_log(
        &job.data_dir,
        result,
        &parts.join(" · "),
        Some(&json!({
            "kind": "welfare", "result": result, "actions": report.done, "errors": report.errors,
        })),
    );
    Ok(snapshot)
}

async fn read_tasks<T: Transport>(
    transport: &T,
    job: &WelfareJob,
) -> Result<WelfareSnapshot, String> {
    let read = async |list: &str| {
        let path = format!("/n/a/csd-task/v2/{list}/page?{QUERY}");
        request_welfare(transport, job, &path, "GET", None, None, true).await
    };
    let in_progress = read("in_progress").await?;
    let finished = read("finished").await;
    let error = finished.as_ref().err();
    let error = error.map(|err| format!("已结束的任务：{err}"));
    let responses = WelfareResponses {
        in_progress: Some(in_progress),
        completed: finished.ok(),
        ..Default::default()
    };
    let over = response_items(responses.completed.as_ref()).iter();
    Ok(WelfareSnapshot {
        finished: over.filter_map(|v| parse_welfare_task(Some(v))).collect(),
        // The tasks they come from are listed anyway.
        boxes: Vec::new(),
        error,
        ..build_welfare_snapshot_from_responses(&responses, job.now)
    })
}

/// Whether anything was claimed. What ONVO answers to this has not been seen yet.
async fn claim<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    tasks: &[WelfareTask],
    auto: &mut WelfareAutoState,
    report: &mut Report,
) -> bool {
    let before = report.done.len();
    for task in tasks {
        let Some(id) = task.record_id.clone() else {
            continue;
        };
        if auto.claimed_record_ids.contains(&id) || auto.waits(&id, job.now, &mut report.waiting) {
            continue;
        }
        let path = "/n/a/csd-task/v2/award/receive?hash_type=sha256";
        let body = json!({"completed_id": id}).to_string();
        let kind = Some("application/json");
        let title = &task.title;
        match request_welfare(transport, job, path, "POST", Some(&body), kind, false).await {
            Ok(_) => {
                let reward = Some(&task.reward).filter(|reward| !reward.is_empty());
                let reward = reward.unwrap_or(title);
                auto.settled(&id);
                auto.claimed_record_ids.push(id);
                report.done.push(format!("领取 {reward}"));
                notify(job, "乐道福利已领取", &format!("{reward}（{title}）"));
            }
            Err(err) => {
                let problem = format!("领取 {title}：{err}");
                if auto.refused(&id, job.now, problem, &mut report.errors) {
                    let body = format!("{title}：{err}。可以在乐道 APP 的福利中心里领取。");
                    notify(job, "乐道福利没有领到", &body);
                }
            }
        }
    }
    report.done.len() > before
}

/// Reads today's card and, with the switch on, scratches it after nine. One more card has to wait for
/// the next check. Once ONVO has refused one, no more are tried that day.
async fn daily<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    auto: &mut WelfareAutoState,
    report: &mut Report,
) -> Option<OnvoDaily> {
    let state = match read_daily(transport, job).await {
        Ok(state) => state,
        Err(err) => {
            report.errors.push(format!("每日乐到：{err}"));
            return None;
        }
    };
    let today = |at: i64| local_day_key(at) == local_day_key(job.now);
    let failed_today = |name: &str| auto.failed_opens.get(name).is_some_and(|at| today(*at));
    let scratched = auto.opened_boxes.iter().filter(|card| today(card.at));
    let wanted = env_is_one(&job.env, "NIO_ONVO_DAILY_AUTO")
        && state.left > 0
        && job.now >= checkin_slot_for(job.now, &BTreeMap::new())
        && scratched.count() < MAX_CARDS
        && !failed_today(REFUSED);
    let Some(plan) = state.plan.clone().filter(|_| wanted) else {
        return Some(state);
    };
    let blackbox = match &job.blackbox {
        Some(provider) => provider(&plan, 0).await,
        None => page_blackbox(job, DAILY_PAGE, access_token(job)).await,
    };
    let blackbox = match blackbox {
        Ok(blackbox) => blackbox,
        // Nothing was asked of ONVO yet, so the next check tries again.
        Err(err) => {
            report.errors.push(format!("每日乐到：{err}"));
            if !failed_today(NO_FINGERPRINT) {
                let body = format!("{err}。稍后会再试，也可以在乐道 APP 的「每日乐到」里刮。");
                notify(job, "乐道今天还没有刮卡", &body);
            }
            let failed = &mut auto.failed_opens;
            failed.insert(NO_FINGERPRINT.to_string(), job.now);
            return Some(state);
        }
    };
    match scratch(transport, job, plan, &blackbox).await {
        Ok((card, problem)) => {
            report.done.push(format!("刮卡 {}", card.prize));
            let mut body = card.prize.clone();
            if let Some(problem) = problem {
                body = format!("{body}。{problem}");
                report.errors.push(format!("每日乐到：{problem}"));
            }
            notify(job, "乐道每日刮卡", &body);
            auto.opened_boxes.push(card);
        }
        Err(err) => {
            auto.failed_opens.insert(REFUSED.to_string(), job.now);
            report.errors.push(format!("每日乐到：{err}"));
            let body = format!("{err}。今天不再尝试，可以在乐道 APP 的「每日乐到」里刮。");
            notify(job, "乐道每日刮卡没有成功", &body);
        }
    }
    read_daily(transport, job).await.ok().or(Some(state))
}

async fn read_daily<T: Transport>(transport: &T, job: &WelfareJob) -> Result<OnvoDaily, String> {
    let raw = request_welfare(transport, job, DAILY, "GET", None, None, true).await?;
    Ok(parse_daily(&raw["data"]))
}

fn parse_daily(data: &Value) -> OnvoDaily {
    let number = |value: &Value| value.as_f64().unwrap_or(0.0) as i64;
    let row = &data["check_in_task_schedule"];
    let (days, cycle) = (number(&row["finished_times"]), number(&row["times"]).max(1));
    let card = &data["cur_lottery"];
    OnvoDaily {
        done: data["checked_in"] == true,
        // Counts on after a full cycle; the page shows where in the cycle it is.
        streak: if days > 0 { (days - 1) % cycle + 1 } else { 0 },
        cycle,
        left: number(&card["remain_times"]),
        plan: card["id"].as_str().map(str::to_string),
    }
}

/// Opens a card, uncovers it and collects the prize, as the page does. An error means that ONVO gave
/// no card; what goes wrong after that comes with the card.
async fn scratch<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    plan: String,
    blackbox: &str,
) -> Result<(WelfareOpenedBox, Option<&'static str>), String> {
    let referer = format!("{DAILY_ORIGIN}/");
    let post = async |path: &str, body: Value| {
        let path = format!("{path}?hash_type=sha256");
        let headers = [
            ("Black-Box", blackbox),
            ("Origin", DAILY_ORIGIN),
            ("Referer", &referer),
            ("User-Agent", crate::login::LOGIN_USER_AGENT),
        ];
        // Only the first step takes the fingerprint.
        let headers = &headers[usize::from(!path.contains("/open?"))..];
        let body = body.to_string();
        let gateway = ONVO_TASK_GATEWAY;
        let raw =
            request_mystery(transport, job, gateway, &path, "POST", Some(&body), headers).await?;
        match result_code(&raw).as_str() {
            "success" => Ok(raw),
            code => {
                let message = mystery_message(&raw, code);
                let detail = if code.is_empty() || message.contains(code) {
                    message
                } else {
                    format!("{message}（{code}）")
                };
                Err(detail)
            }
        }
    };
    let ask = json!({"plan_id": plan, "display_tag": 1, "channel_source": "iOS"});
    let opened = post("/n/a/app/interact/mystery_box/open", ask).await?;
    let prize = parse_mystery_box_prize(opened.get("data")).ok_or("乐道没有返回卡片")?;
    let won = prize.prize_id.is_some();
    let mut card = WelfareOpenedBox {
        plan_id: plan,
        drawing_id: prize.drawing_id.clone(),
        prize: if won {
            prize.show_name.clone()
        } else {
            "没有中奖".into()
        },
        prize_type: if won {
            prize.prize_type.clone()
        } else {
            "none".into()
        },
        received: false,
        at: job.now,
    };
    let id = json!({"mystery_box_id": prize.drawing_id});
    let uncover = "/n/a/gameplay/v1/moc/daily_onvo/mystery_box/expose";
    // Whether that worked shows in the next step, and in what is read afterwards.
    let _ = post(uncover, id.clone()).await;
    if !won {
        return Ok((card, None));
    }
    if !needs_prize_receive(&prize) {
        return Ok((card, Some("请在乐道 APP 里填写收货地址")));
    }
    let got = post("/n/a/app/interact/mystery_box/receive", id).await;
    card.received = got.is_ok_and(|raw| raw["data"]["issue_status"].as_f64() == Some(RECEIVED));
    let hint = "没有领到，请在乐道 APP「每日乐到」的抽奖记录里领取";
    let problem = (!card.received).then_some(hint);
    Ok((card, problem))
}
