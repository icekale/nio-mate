//! What Firefly's app gives away: the daily check-in on its page 「我的」, and the season of its
//! 「萤光计划」, where tasks give points for prizes. Reading needs no switch. Checking in and looking
//! at articles and goods each have one of their own. Nothing is liked, shared or exchanged, and a
//! season is only joined in the app.

use crate::checkin::checkin_slot_for;
use crate::fetch::NoRenewer;
use crate::welfare::{
    answered, build_welfare_snapshot_from_responses, env_is_one, mystery_message,
    normalize_auto_state, notify, post_welfare_fetch_log, read_welfare_snapshot_of,
    request_welfare, result_code, write_welfare_snapshot_of, FireflySeason, SeasonTask, TaskKeys,
    WelfareAutoState, WelfareCheckin, WelfareJob, WelfareResponses, WelfareSnapshot,
};
use nio_auth::{Brand, SessionMachine};
use nio_fetch::{SessionClient, Transport, FIREFLY_CHECKIN_URL, FIREFLY_SEARCH_URL};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use url::Url;

/// Under this name the state keeps when a check-in did not work, and why.
const CHECKIN: &str = "checkin";

const QUERY: &str =
    "hash_type=sha256&origin_app_id=1100512&token_app_id=1100512&lang=zh-cn&region=cn";
/// The shop 「萤造」, where looking at an item counts.
const SHOP: &str = "PT003";
/// What the app is searched for, another word every day: the same article may not count twice.
const ARTICLE_WORDS: [&str; 10] = [
    "萤火虫",
    "换电",
    "周末",
    "旅行",
    "露营",
    "新年",
    "充电",
    "车主",
    "设计",
    "智驾",
];
const ITEM_WORDS: [&str; 8] = [
    "萤火虫",
    "背包",
    "香氛",
    "玩具",
    "水杯",
    "帽子",
    "T恤",
    "收纳",
];
/// As many as one search finds.
const MAX_VIEWS: i64 = 20;
const VIEW_MS: u64 = 2_500;

pub(crate) async fn check<T: Transport>(
    transport: &T,
    job: &WelfareJob,
) -> Result<WelfareSnapshot, String> {
    let prior = read_welfare_snapshot_of(&job.account_dir, Brand::Firefly);
    let mut auto = normalize_auto_state(prior.as_ref().and_then(|value| value.get("auto")));
    auto.forget_old(job.now);
    let (mut errors, mut waiting, mut done) = (Vec::new(), Vec::new(), Vec::<String>::new());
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
                done.push("自动签到".into());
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
    let browse = env_is_one(&job.env, "NIO_FIREFLY_BROWSE_AUTO");
    // After the check-in, which is a task of the season too.
    let season = match read_season(transport, job).await {
        Ok(Some(season)) if browse && job.now >= checkin_slot_for(job.now, &BTreeMap::new()) => {
            let mut notes = Notes {
                errors: &mut errors,
                waiting: &mut waiting,
                done: &mut done,
            };
            Some(look_around(transport, job, season, &mut auto, &mut notes).await)
        }
        Ok(season) => season,
        // Seasons come and go. Who does not use them need not know that one cannot be read.
        Err(err) => {
            if browse {
                errors.push(format!("萤光赛季：{err}"));
            }
            None
        }
    };

    let result = match errors.is_empty() {
        true => "success",
        false => "error",
    };
    let state = if checkin.checked_in { "已" } else { "未" };
    let days = checkin.continuous_days;
    let detail = json!({
        "kind": "welfare", "result": result, "checkedIn": checkin.checked_in,
        "continuousDays": days, "accumulateDays": checkin.accumulate_days,
        "points": season.as_ref().map(|season| season.points), "actions": done, "errors": errors,
    });
    let problems = [errors, waiting].concat();
    let snapshot = WelfareSnapshot {
        checkin: Some(checkin),
        season,
        auto,
        error: (!problems.is_empty()).then(|| problems.join("；")),
        ..build_welfare_snapshot_from_responses(&WelfareResponses::default(), job.now)
    };
    write_welfare_snapshot_of(&job.account_dir, Brand::Firefly, &snapshot)?;
    let mut parts = vec![format!("萤火虫签到 · 今日{state}签到 · 连续 {days} 天")];
    parts.extend(done);
    post_welfare_fetch_log(&job.data_dir, result, &parts.join(" · "), Some(&detail));
    Ok(snapshot)
}

struct Notes<'a> {
    errors: &'a mut Vec<String>,
    waiting: &'a mut Vec<String>,
    done: &'a mut Vec<String>,
}

/// The season that is on, with its tasks once it was joined.
async fn read_season<T: Transport>(
    transport: &T,
    job: &WelfareJob,
) -> Result<Option<FireflySeason>, String> {
    let path = format!("/n/a/gameplay/lumin-season/task_center?{QUERY}");
    let raw = request_welfare(transport, job, &path, "GET", None, None, false).await?;
    let row = &raw["data"]["season"];
    let Some(id) = row["moc_id"].as_str() else {
        return Ok(None);
    };
    if row["status"] != "PROCESSING" {
        return Ok(None);
    }
    let mut season = FireflySeason {
        name: row["name"].as_str().unwrap_or_default().into(),
        joined: row["signed_up"] == true,
        points: row["glow_value"].as_i64().unwrap_or(0),
        ends_at: row["end_time"].as_i64(),
        tasks: Vec::new(),
    };
    if season.joined {
        let path = format!("/n/a/gameplay/visitor/v1/brick/task/list/schedule?{QUERY}");
        let ask = json!({
            "moc_type": "lumin_season", "moc_id": id,
            "brick_page_scope": "default", "relation_type": 0,
        });
        let (ask, kind) = (ask.to_string(), Some("application/json"));
        let raw = request_welfare(transport, job, &path, "PUT", Some(&ask), kind, false).await?;
        let rows = raw["data"]["task_list"].as_array();
        season.tasks = rows.into_iter().flatten().filter_map(parse_task).collect();
    }
    Ok(Some(season))
}

fn parse_task(row: &Value) -> Option<SeasonTask> {
    let words = |key: &str| row[key].as_str().unwrap_or_default().trim().to_string();
    let schedule = &row["records"][0]["schedules"][0];
    let tags: Value = serde_json::from_str(row["task_tags"].as_str().unwrap_or("[]")).ok()?;
    let mut tags = tags.as_array().into_iter().flatten();
    let points = tags.find(|tag| tag["tag_type"] == "value");
    (row["show"] != false).then_some(())?;
    Some(SeasonTask {
        id: row["task_id"].as_str()?.into(),
        title: words("task_name"),
        detail: words("task_description"),
        points: points
            .and_then(|tag| tag["tag_value"].as_i64())
            .unwrap_or(0),
        finished: schedule["finished_times"].as_i64().unwrap_or(0),
        total: schedule["times"].as_i64().unwrap_or(1).max(1),
        open: row["show_status"] == 1,
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Look {
    Articles,
    Goods,
}

/// What a task asks to look at and how often still. Firefly names no kind of task, so its words
/// have to do; what also asks for likes, shares or posts is left alone.
fn wanted(task: &SeasonTask) -> Option<(Look, usize)> {
    let words = format!("{} {}", task.title, task.detail);
    let has = |any: &[&str]| any.iter().any(|word| words.contains(word));
    let other = ["点赞", "转发", "分享", "评论", "发布", "购买", "消费"];
    if !task.open || task.finished >= task.total || !has(&["浏览"]) || has(&other) {
        return None;
    }
    let look = if has(&["商品", "好物"]) {
        Look::Goods
    } else if has(&["社区", "文章", "帖子"]) {
        Look::Articles
    } else {
        return None;
    };
    // 「浏览10篇社区内容」 can be listed as done once or not at all.
    let numbers = words.split(|c: char| !c.is_ascii_digit());
    let said = numbers.filter_map(|number| number.parse().ok()).max();
    let times = task.total.max(said.unwrap_or(1)).min(MAX_VIEWS);
    Some((look, (times - task.finished).max(1) as usize))
}

/// Does the tasks that only ask to look at something, and reads the season again.
async fn look_around<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    season: FireflySeason,
    auto: &mut WelfareAutoState,
    notes: &mut Notes<'_>,
) -> FireflySeason {
    let keys = |task: &SeasonTask| TaskKeys {
        failed: format!("season:{}", task.id),
        tries: format!("season:{}", task.id),
    };
    let mut reported = Vec::new();
    for task in &season.tasks {
        let Some((look, times)) = wanted(task) else {
            continue;
        };
        let key = keys(task);
        if auto.task_waits(&key, job.now, notes.waiting) {
            continue;
        }
        match look_at(transport, job, look, times).await {
            Ok(()) => reported.push(task),
            Err(err) => {
                if answered(&err) {
                    auto.task_tried(&key);
                }
                let problem = format!("{}：{err}", task.title);
                auto.refused(&key.failed, job.now, problem, notes.errors);
            }
        }
    }
    if reported.is_empty() {
        return season;
    }
    let after = read_season(transport, job).await.ok().flatten();
    for task in reported {
        let key = keys(task);
        let now = after.as_ref().and_then(|season| {
            let mut tasks = season.tasks.iter();
            tasks.find(|now| now.id == task.id)
        });
        if now.is_some_and(|now| now.finished >= now.total) {
            auto.task_done(&key, job.now);
            notes.done.push(format!("完成 {}", task.title));
            auto.last_action = Some(format!("完成 {}", task.title));
            auto.last_action_at = Some(job.now);
            continue;
        }
        if now.is_some_and(|now| now.finished > task.finished) {
            auto.browsed_tasks.remove(&key.tries);
        }
        auto.task_tried(&key);
        let problem = format!("{}：已上报，萤火虫还没有算完成", task.title);
        auto.refused(&key.failed, job.now, problem, notes.errors);
    }
    after.unwrap_or(season)
}

/// Finds as many articles or goods and reports each as seen, as their pages do.
async fn look_at<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    look: Look,
    times: usize,
) -> Result<(), String> {
    let (model, words) = match look {
        Look::Articles => ("app_pgc", &ARTICLE_WORDS[..]),
        Look::Goods => ("app_nio_life", &ITEM_WORDS[..]),
    };
    let word = words[(job.now / 86_400_000) as usize % words.len()];
    let query = [("model", model), ("query_word", word), ("size", "20")];
    let url = Url::parse_with_params(FIREFLY_SEARCH_URL, query).map_err(|e| e.to_string())?;
    let found = signed(transport, job, url.as_str(), None, "萤火虫搜索接口").await?;
    let login = job.login.as_ref();
    let device = login
        .map(|login| login.device_id.as_str())
        .unwrap_or_default();
    let view = |row: &Value| {
        let detail = &row["detail"];
        match look {
            Look::Articles if row["entity"] == "content" => Some(json!({
                "action": "view", "entity_type": "pgc",
                "resource_id": detail["content_id"].as_str()?, "device_id": device,
            })),
            Look::Goods if row["entity"] == "nio_mall" => Some(json!({
                "scene_code": "browse_product",
                "biz_data": {
                    "item_code": detail["id"].as_str()?,
                    "sku_code": detail["sku_code"].as_str()?,
                    "biz_code": SHOP,
                },
            })),
            _ => None,
        }
    };
    let rows = found["data"]["blocks"].as_array();
    let views: Vec<Value> = rows
        .into_iter()
        .flatten()
        .filter_map(view)
        .take(times)
        .collect();
    if views.len() < times {
        return Err("没有找到足够的内容可以浏览".into());
    }
    let path = match look {
        Look::Articles => format!("/n/c/csd/counter?{QUERY}"),
        Look::Goods => format!("/n/c/app/event/sync?{QUERY}"),
    };
    let kind = Some("application/json");
    for (index, mut view) in views.into_iter().enumerate() {
        job.sleep()(VIEW_MS).await;
        if look == Look::Goods {
            view["time"] = json!(job.now + (index as i64 + 1) * VIEW_MS as i64);
        }
        let view = view.to_string();
        request_welfare(transport, job, &path, "POST", Some(&view), kind, false).await?;
    }
    Ok(())
}

/// Today's state, or with a form, what came of checking in. Both answers look the same.
async fn ask<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    form: Option<&str>,
) -> Result<WelfareCheckin, String> {
    let payload = signed(transport, job, FIREFLY_CHECKIN_URL, form, "萤火虫签到接口").await?;
    parse(&payload["data"]["checkin"]).ok_or_else(|| "萤火虫签到的格式无法识别".into())
}

/// A request to the app's own host, signed like the questions about a car.
async fn signed<T: Transport>(
    transport: &T,
    job: &WelfareJob,
    url: &str,
    form: Option<&str>,
    name: &str,
) -> Result<Value, String> {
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
        .fetch(url, method, &headers, form, &mut NoRenewer)
        .await
        .map_err(|err| err.message)?;
    let payload = payload.unwrap_or_default();
    let code = result_code(&payload);
    if (200..300).contains(&response.status) && code == "success" {
        return Ok(payload);
    }
    let reason = mystery_message(&payload, &code);
    let status = format!("{name} HTTP {}", response.status);
    Err(match reason.is_empty() {
        true => status,
        false => format!("{status}：{reason}"),
    })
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
