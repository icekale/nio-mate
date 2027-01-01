//! Firefly's daily check-in, on the page 「我的」 of its app. Reading it needs no switch, checking in
//! has one of its own. No benefit tasks are read for Firefly.

use crate::checkin::checkin_slot_for;
use crate::fetch::NoRenewer;
use crate::welfare::{
    build_welfare_snapshot_from_responses, env_is_one, mystery_message, normalize_auto_state,
    notify, post_welfare_fetch_log, read_welfare_snapshot_of, result_code,
    write_welfare_snapshot_of, WelfareCheckin, WelfareJob, WelfareResponses, WelfareSnapshot,
};
use nio_auth::{Brand, SessionMachine};
use nio_fetch::{SessionClient, Transport, FIREFLY_CHECKIN_URL};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Under this name the state keeps when a check-in did not work, and why.
const CHECKIN: &str = "checkin";

pub(crate) async fn check<T: Transport>(
    transport: &T,
    job: &WelfareJob,
) -> Result<WelfareSnapshot, String> {
    let prior = read_welfare_snapshot_of(&job.account_dir, Brand::Firefly);
    let mut auto = normalize_auto_state(prior.as_ref().and_then(|value| value.get("auto")));
    auto.forget_old(job.now);
    let (mut errors, mut waiting, mut done) = (Vec::new(), Vec::new(), Vec::new());
    let mut checkin = ask(transport, job, None).await?;
    let wanted = !checkin.checked_in
        && env_is_one(&job.env, "NIO_FIREFLY_CHECKIN_AUTO")
        && job.now >= checkin_slot_for(job.now, &BTreeMap::new())
        && !auto.waits(CHECKIN, job.now, &mut waiting);
    if wanted {
        let answer = ask(transport, job, Some("event=checkin")).await;
        let confirmed = answer.and_then(|after| match after.checked_in {
            true => Ok(after),
            false => Err("萤火虫没有确认签到".into()),
        });
        match confirmed {
            Ok(after) => {
                let days = format!("连续 {} 天", after.continuous_days);
                notify(job, "萤火虫签到成功", &days);
                done.push("自动签到");
                auto.last_action = Some("自动签到".into());
                auto.last_action_at = Some(job.now);
                checkin = after;
            }
            Err(err) => {
                let problem = format!("自动签到：{err}");
                if auto.refused(CHECKIN, job.now, problem, &mut errors) {
                    let body =
                        format!("{err}。几小时后再试，也可以在萤火虫 APP 的「我的」里签到。");
                    notify(job, "萤火虫签到没有成功", &body);
                }
            }
        }
    }
    // Also when it was done in the app: the next failure is news again.
    if checkin.checked_in {
        auto.settled(CHECKIN);
    }

    let result = match errors.is_empty() {
        true => "success",
        false => "error",
    };
    let state = if checkin.checked_in { "已" } else { "未" };
    let days = checkin.continuous_days;
    let detail = json!({
        "kind": "welfare", "result": result, "checkedIn": checkin.checked_in,
        "continuousDays": days, "accumulateDays": checkin.accumulate_days,
        "actions": done, "errors": errors,
    });
    let problems = [errors, waiting].concat();
    let snapshot = WelfareSnapshot {
        checkin: Some(checkin),
        auto,
        error: (!problems.is_empty()).then(|| problems.join("；")),
        ..build_welfare_snapshot_from_responses(&WelfareResponses::default(), job.now)
    };
    write_welfare_snapshot_of(&job.account_dir, Brand::Firefly, &snapshot)?;
    let message = format!("萤火虫签到 · 今日{state}签到 · 连续 {days} 天");
    post_welfare_fetch_log(&job.data_dir, result, &message, Some(&detail));
    Ok(snapshot)
}

/// Today's state, or with a form, what came of checking in. Both answers look the same.
async fn ask<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    form: Option<&str>,
) -> Result<WelfareCheckin, String> {
    let mut machine = SessionMachine::new();
    machine.restore(job.login.clone(), job.now);
    let mut client = SessionClient {
        machine: &mut machine,
        transport,
        now_ms: job.now,
    };
    let mut headers = BTreeMap::from([("X-Request-Brand".into(), "fy".into())]);
    let method = if form.is_some() {
        let kind = "application/x-www-form-urlencoded";
        headers.insert("Content-Type".into(), kind.into());
        "POST"
    } else {
        "GET"
    };
    let (response, payload) = client
        .fetch(FIREFLY_CHECKIN_URL, method, &headers, form, &mut NoRenewer)
        .await
        .map_err(|err| err.message)?;
    let payload = payload.unwrap_or_default();
    let code = result_code(&payload);
    if !(200..300).contains(&response.status) || code != "success" {
        let reason = mystery_message(&payload, &code);
        let status = format!("萤火虫签到接口 HTTP {}", response.status);
        return Err(match reason.is_empty() {
            true => status,
            false => format!("{status}：{reason}"),
        });
    }
    parse(&payload["data"]["checkin"]).ok_or_else(|| "萤火虫签到的格式无法识别".into())
}

/// `None` unless it says whether today is done: nothing is sent on a guess.
fn parse(row: &Value) -> Option<WelfareCheckin> {
    let days = |key: &str| row[key].as_i64().unwrap_or(0);
    Some(WelfareCheckin {
        checked_in: row["checked_in"].as_bool()?,
        can_compensate: row["can_compensate"] == true,
        continuous_days: days("continuous_checkin_days"),
        accumulate_days: days("accumulate_days"),
        credit: 0,
        tip: None,
    })
}
