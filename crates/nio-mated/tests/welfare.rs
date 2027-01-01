use nio_api::WorkspaceScope;
use nio_api::{StoreWorkspace, WorkspaceHandler, WorkspaceRequest};
use nio_auth::{SavedLogin, WebLogin};
use nio_fetch::{HttpRequest, HttpResponse, Transport};
use nio_mated::welfare::{
    auto_flags, browse_welfare_task, build_welfare_snapshot_from_responses, check_in_activity,
    claim_welfare_reward, compensate_yesterday, fetch_activity_registration, fetch_landing_boxes,
    fetch_mystery_box_plan, fetch_online_activity_ids, fetch_welfare_snapshot_with,
    has_welfare_login, normalize_auto_state, normalize_welfare_center, open_landing_boxes,
    open_mystery_box_plan, parse_activity_feed, parse_activity_scenes, parse_browse_target,
    parse_center_task, parse_group_box_link, parse_mystery_box_plan, parse_mystery_box_prize,
    parse_welfare_task, read_welfare_snapshot_value, receive_group_box, run_welfare_once_with,
    trigger_welfare, welfare_schedule_detail, write_welfare_snapshot, RenewHook, WelfareJob,
    WelfareProgress, WelfareResponses, WELFARE_INTERVAL_MS,
};
use nio_mated::workspace::DaemonWorkspace;
use nio_store::Store;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn temp_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("nio-welfare-{tag}-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn test_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn http_body(status: u16, body: String) -> HttpResponse {
    HttpResponse {
        status,
        body: body.into_bytes(),
    }
}

fn ok(data: Value) -> HttpResponse {
    http_body(
        200,
        json!({"result_code": "success", "data": data}).to_string(),
    )
}

type MockHandler = dyn Fn(&HttpRequest, usize) -> HttpResponse + Send + Sync + 'static;

struct MockTransport {
    requests: Mutex<Vec<HttpRequest>>,
    count: AtomicUsize,
    handler: Box<MockHandler>,
}

impl MockTransport {
    fn new(handler: impl Fn(&HttpRequest, usize) -> HttpResponse + Send + Sync + 'static) -> Self {
        Self {
            requests: Mutex::new(Vec::new()),
            count: AtomicUsize::new(0),
            handler: Box::new(handler),
        }
    }

    fn requests(&self) -> Vec<HttpRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl Transport for MockTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let idx = self.count.fetch_add(1, Ordering::SeqCst);
        self.requests.lock().unwrap().push(request.clone());
        Ok((self.handler)(&request, idx))
    }
}

fn base_square_data(life_done: bool) -> Value {
    json!({
        "today_date": "2027-01-01",
        "check_in_info": {"event": "checkin", "checked_in": false, "can_compensate": false, "continuous_days": 5, "accumulate_days": 40},
        "exchange_card": {"total_count": 1, "normal_count": 1, "special_count": 0},
        "task_page": {
            "task_list": [
                {
                    "task_id": "2120120220359401473", "task_name": "连续浏览惊喜商城30天", "drawable": false,
                    "records": [{"step_status": 1, "schedules": [{"times": 30, "finished_times": if life_done { 3 } else { 2 }, "today_check_in": life_done}]}]
                },
                {
                    "task_id": "2122632689600204801", "task_name": "完成1次充电", "drawable": false,
                    "link": "nio://service/charge_map",
                    "records": [{"step_status": 1, "schedules": [{"times": 1, "finished_times": 0}]}]
                },
                {
                    "task_id": "2138188981361782785", "task_name": "了解场站接送服务", "drawable": true,
                    "link": "https://generallayout.nio.com/module_10111/landingPage?wv=lg&pageCode=P202611259F6B0D9B&showHeader=true",
                    "records": []
                }
            ]
        }
    })
}

fn snapshot_transport() -> MockTransport {
    MockTransport::new(|request, _| {
        let path = request.url.path();
        let query = request.url.query().unwrap_or("");
        match path {
            "/moat/10086/n/c/user/checkin/info" => ok(json!({
                "checked_in": true,
                "can_compensate": true,
                "continuous_checkin_days": 5,
                "credit": 12
            })),
            "/moat/10086/n/c/award/task/home" => ok(json!({
                "check_in_info": {"continuous_days": 5, "accumulate_days": 40, "credit": 100},
                "calender": [{"date_str": "2026-02-26", "has_checked": true, "is_today": true, "is_future": false, "tips": "已签"}],
                "medal_task": [{"id": "m1", "name": "打卡", "award_name": "勋章", "threshold": 7, "remain_days": 2}]
            })),
            "/moat/10086/n/a/app/bs/csd-task/in/v2/welfare/task/in_progress"
                if query.contains("business_type=7") =>
            {
                ok(json!([{
                    "id": "bt7-1", "name": "海报任务", "step_status": 0,
                    "link": "https://app.nio.com/poster?posterId=2137918487972151298"
                }]))
            }
            "/moat/10086/n/c/award/v2/square" => ok({
                let mut data = base_square_data(false);
                data["exchange_card"] =
                    json!({"total_count": 3, "normal_count": 2, "special_count": 1});
                data
            }),
            "/moat/10086/n/a/app/bs/csd-task/in/v2/welfare/task/in_progress" => ok(json!({
                "items": [{
                    "id": "t1",
                    "name": "签到任务",
                    "award_name": "积分",
                    "step_status": 2,
                    "record_id": "r1",
                    "record_status": 0,
                    "award_type": "lottery",
                    "award_id": "plan-1"
                }]
            })),
            "/moat/10086/n/a/app/bs/csd-task/in/v2/completed/page" => ok(json!({"list": []})),
            "/moat/10086/n/a/csd/reward/config" => ok(json!({"credit": 250})),
            "/moat/10086/n/a/app/bs/csd-task/in/v2/page" => {
                if query.contains("resource_id=123") {
                    ok(json!({
                        "items": [{
                            "id": "c2",
                            "name": "社群任务",
                            "finished_task": {"id": "rf1", "status": 0, "expire_time": 1900000000}
                        }],
                        "has_more": false
                    }))
                } else {
                    ok(json!({
                        "items": [{
                            "id": "c1",
                            "name": "社群浏览",
                            "award_name": "5积分",
                            "award_type": "lottery",
                            "award_id": "plan-2",
                            "link": "https://app.nio.com/content?id=abc&type=video&ruleName=r1",
                            "finished_times": 1,
                            "times": 2,
                            "end_time": 1900000000
                        }],
                        "has_more": false
                    }))
                }
            }
            "/moat/10086/n/a/csd_community/h5/community/joined" => {
                ok(json!({"communities": [{"id": 123, "community_id": "c-1", "name": "车主群"}]}))
            }
            _ => ok(json!({})),
        }
    })
}

fn env_job(root: &Path, envs: &[(&str, &str)], now: i64) -> WelfareJob {
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    WelfareJob::new(data.clone(), data.clone(), data, env(envs), None, now)
}

fn session_login() -> SavedLogin {
    SavedLogin {
        token: "tok_session_old_1234567890".into(),
        expires_at: None,
        user_id: "user-1".into(),
        partition: None,
        device_id: "device-1".into(),
        profile: "profile-1".into(),
        cars: Vec::new(),
        vehicle_id: Some("vehicle-1".into()),
        brand: Default::default(),
        last_renewed_at: None,
    }
}

fn session_job(root: &Path, envs: &[(&str, &str)], now: i64) -> WelfareJob {
    let profile_dir = root.join("profiles").join("profile-1");
    let data_dir = profile_dir.join("vehicle-1");
    std::fs::create_dir_all(&data_dir).unwrap();
    let mut job = WelfareJob::new(
        profile_dir,
        data_dir,
        root.join("data"),
        env(envs),
        Some("profile-1".to_string()),
        now,
    );
    job.login = Some(session_login());
    job
}

// ---------------------------------------------------------------- parsers / normalization

#[test]
fn parsers_match_node_shapes() {
    let task = parse_welfare_task(Some(&json!({
        "task_id": "t1",
        "title": "看文章",
        "award_name": "10 积分",
        "step_status": 2,
        "record_id": 99,
        "record_status": 0,
        "award_type": "lottery",
        "award_id": "plan-9",
        "expire_time": 1800000000,
        "progress": {"finished_times": 1, "times": 3}
    })))
    .unwrap();
    assert_eq!(task.id, "t1");
    assert_eq!(task.title, "看文章");
    assert_eq!(task.reward, "10 积分");
    assert_eq!(task.status, "claimable");
    assert_eq!(task.status_label, "可领取");
    assert!(task.claimable);
    assert_eq!(task.record_id.as_deref(), Some("99"));
    assert_eq!(task.record_status, Some(0));
    assert_eq!(task.expires_at, Some(1_800_000_000_000));
    assert_eq!(
        task.progress,
        Some(WelfareProgress {
            finished: Some(1),
            total: Some(3)
        })
    );
    assert_eq!(task.award_type.as_deref(), Some("lottery"));
    assert_eq!(task.award_id.as_deref(), Some("plan-9"));

    let expired = parse_welfare_task(Some(&json!({
        "id": "t2",
        "step_status": -2,
        "record_status": 1,
        "expire_time": 1700000000000i64
    })))
    .unwrap();
    assert_eq!(expired.title, "福利任务");
    assert_eq!(expired.status, "award_expired");
    assert_eq!(expired.status_label, "奖励已过期");
    assert!(!expired.claimable);
    assert_eq!(expired.progress, None);
    assert!(parse_welfare_task(Some(&json!({"id": ""}))).is_none());

    let box_item = nio_mated::welfare::parse_welfare_box(&task).unwrap();
    assert_eq!(box_item.plan_id, "plan-9");
    assert_eq!(box_item.task_id, "t1");

    let now = 1_700_000_000_000i64;
    let claimable = parse_center_task(
        Some(&json!({
            "id": "c2",
            "name": "社群任务",
            "award_name": "盲盒",
            "award_type": "lottery",
            "award_id": "p2",
            "finished_task": {"id": "rf", "status": 0, "expire_time": 1800000000},
            "finished_times": 2,
            "times": 2,
            "link": "https://app.nio.com/content?id=1",
            "start_time": 1600000000
        })),
        now,
        "车主群",
    )
    .unwrap();
    assert_eq!(claimable.state, "claimable");
    assert_eq!(claimable.record_id.as_deref(), Some("rf"));
    assert_eq!(claimable.source, "车主群");
    assert_eq!(claimable.plan_id.as_deref(), Some("p2"));
    assert_eq!(claimable.start_at, Some(1_600_000_000_000));

    let claimed = parse_center_task(
        Some(&json!({"id": "c3", "finished_task": {"id": "rf", "status": 1}})),
        now,
        "福利中心",
    )
    .unwrap();
    assert_eq!(claimed.state, "claimed");
    let expired_center = parse_center_task(
        Some(&json!({"id": "c4", "finished_task": {"id": "rf", "status": 0, "expire_time": 1600000000}})),
        now,
        "福利中心",
    )
    .unwrap();
    assert_eq!(expired_center.state, "expired");
    let in_progress = parse_center_task(
        Some(&json!({"id": "c5", "finished_times": 1, "times": 3})),
        now,
        "福利中心",
    )
    .unwrap();
    assert_eq!(in_progress.state, "in_progress");
    assert_eq!(in_progress.title, "任务");

    assert_eq!(
        parse_browse_target("https://app.nio.com/content?id=abc&type=video&ruleName=rule-1"),
        Some(nio_mated::welfare::BrowseTarget {
            content_id: "abc".into(),
            sub_type: "video".into(),
            rule_name: Some("rule-1".into()),
            scene: "browse_video",
        })
    );
    assert_eq!(
        parse_browse_target("https://app.nio.com/content?id=abc"),
        Some(nio_mated::welfare::BrowseTarget {
            content_id: "abc".into(),
            sub_type: "article".into(),
            rule_name: None,
            scene: "browse_content",
        })
    );
    assert!(parse_browse_target("http://app.nio.com/content?id=abc").is_none());
    assert!(parse_browse_target("https://evil.com/content?id=abc").is_none());
    assert!(parse_browse_target("https://app.nio.com/other?id=abc").is_none());
    assert!(parse_browse_target("").is_none());

    assert_eq!(
        parse_group_box_link(
            "https://app.nio.com/box?group_id=g1&mystery_box_instance_id=123&drawing_task_id=p1"
        ),
        Some(nio_mated::welfare::GroupBoxLink {
            group_id: "g1".into(),
            instance_id: "123".into(),
            plan_id: Some("p1".into()),
        })
    );
    assert_eq!(
        parse_group_box_link("g2:456"),
        Some(nio_mated::welfare::GroupBoxLink {
            group_id: "g2".into(),
            instance_id: "456".into(),
            plan_id: None,
        })
    );
    assert_eq!(
        parse_group_box_link("g3 789 p3"),
        Some(nio_mated::welfare::GroupBoxLink {
            group_id: "g3".into(),
            instance_id: "789".into(),
            plan_id: Some("p3".into()),
        })
    );
    assert!(parse_group_box_link("g1:abc").is_none());
    assert!(parse_group_box_link("").is_none());

    let scenes = parse_activity_scenes(Some(&json!({
        "activity_list": [
            {"activity_id": "s1", "activity_name": "签到场", "start_time": 1700000000, "end_time": 1800000000},
            {"activity_id": ""}
        ]
    })));
    assert_eq!(scenes.len(), 1);
    assert_eq!(scenes[0].id, "s1");
    assert_eq!(scenes[0].name, "签到场");
    assert_eq!(scenes[0].start_at, Some(1_700_000_000_000));

    let feed = parse_activity_feed(Some(&json!({
        "data": {"blocks": [
            {"detail": {"activity_collection_id": "a1", "title": "线上", "online": true}},
            {"detail": {"activity_collection_id": "a2", "title": "线下", "online": false}}
        ]}
    })));
    assert_eq!(feed.len(), 2);
    assert!(feed[0].online);
    assert!(!feed[1].online);

    let plan = parse_mystery_box_plan(Some(&json!({
        "id": "p1",
        "name": "抽奖",
        "template_type": "box",
        "status": 1,
        "remain_times": 3,
        "start_time": 1700000000,
        "campaign_code": "c"
    })))
    .unwrap();
    assert_eq!(plan.id, "p1");
    assert_eq!(plan.remain_times, 3);
    assert_eq!(plan.start_at, Some(1_700_000_000_000));
    assert_eq!(plan.campaign_code.as_deref(), Some("c"));
    assert_eq!(parse_mystery_box_plan(Some(&json!({}))), None);

    let prize = parse_mystery_box_prize(Some(&json!({
        "drawing_id": "d1",
        "prize_id": "pz",
        "show_name": "5 积分",
        "prize_type": "points",
        "issue_status": 0
    })))
    .unwrap();
    assert_eq!(prize.drawing_id.as_deref(), Some("d1"));
    assert_eq!(prize.show_name, "5 积分");
    assert_eq!(parse_mystery_box_prize(Some(&json!({}))), None);
}

#[test]
fn normalize_center_and_auto_state_match_node() {
    let center = normalize_welfare_center(Some(&json!({
        "credit": 88,
        "medals": [{"id": "m1", "name": "勋章", "award_name": "a", "threshold": null, "remain_days": 1}, {"id": ""}],
        "tasks": [
            {"id": "t1", "title": "任务", "award": "奖", "state": "claimable", "source": "车主群", "link": "L"},
            {"id": "t2", "state": "bogus"}
        ],
        "communities": [{"id": "c1", "communityId": "cc", "name": "群"}]
    })));
    assert_eq!(center.credit, Some(88));
    assert_eq!(center.medals.len(), 1);
    assert_eq!(center.medals[0].threshold, None);
    assert_eq!(center.tasks.len(), 2);
    assert_eq!(center.tasks[0].state, "claimable");
    assert_eq!(center.tasks[0].source, "车主群");
    assert_eq!(center.tasks[1].state, "todo");
    assert_eq!(center.tasks[1].source, "福利中心");
    assert_eq!(center.communities[0].community_id, "cc");
    assert_eq!(normalize_welfare_center(None).credit, None);

    let auto = normalize_auto_state(Some(&json!({
        "lastCompensateDay": "2026-02-26",
        "lastAction": " ok ",
        "lastActionAt": 1700000000000i64,
        "claimedRecordIds": ["r1", "r1", "r2"],
        "failedClaims": {"r3": 123, "bad": "x"},
        "openedBoxes": [{"planId": "p1", "prize": "奖", "received": 1, "at": 5}, {"planId": ""}],
        "failedOpens": {"p1": 999},
        "browsedTasks": {"t1": 2, "t2": 0},
        "receivedGroupBoxes": ["g1", "g1"],
        "checkedInActivities": {"s1": "2026-02-26", "s2": ""}
    })));
    assert_eq!(auto.last_compensate_day.as_deref(), Some("2026-02-26"));
    assert_eq!(auto.last_action.as_deref(), Some("ok"));
    assert_eq!(auto.last_action_at, Some(1_700_000_000_000));
    assert_eq!(auto.claimed_record_ids, vec!["r1", "r2"]);
    assert_eq!(auto.failed_claims.get("r3"), Some(&123));
    assert_eq!(auto.failed_claims.len(), 1);
    assert_eq!(auto.opened_boxes.len(), 1);
    assert!(auto.opened_boxes[0].received);
    assert_eq!(auto.failed_opens.get("p1"), Some(&999));
    assert_eq!(auto.browsed_tasks.get("t1"), Some(&2));
    assert_eq!(auto.browsed_tasks.len(), 1);
    assert_eq!(auto.received_group_boxes, vec!["g1"]);
    assert_eq!(
        auto.checked_in_activities.get("s1").map(String::as_str),
        Some("2026-02-26")
    );
    assert_eq!(auto.checked_in_activities.len(), 1);
}

#[test]
fn config_flags_and_schedule_detail_match_node() {
    let empty = env(&[]);
    assert!(!has_welfare_login(&empty, false));
    assert!(has_welfare_login(&empty, true));
    assert!(has_welfare_login(
        &env(&[("NIO_CHECKIN_ACCESS_TOKEN", "tok_x")]),
        false
    ));
    assert!(!has_welfare_login(
        &env(&[("NIO_WELFARE_AUTO_CLAIM", "true")]),
        false
    ));

    assert_eq!(
        welfare_schedule_detail(&env(&[("NIO_WELFARE_AUTO_CLAIM", "true")])),
        "每 30 分钟检查签到与福利任务"
    );
    let envs = env(&[
        ("NIO_WELFARE_AUTO_COMPENSATE", "1"),
        ("NIO_WELFARE_AUTO_CLAIM", "1"),
        ("NIO_WELFARE_AUTO_CLAIM_CENTER", "1"),
        ("NIO_WELFARE_AUTO_BROWSE", "1"),
        ("NIO_MYSTERY_BOX_AUTO_OPEN", "1"),
        ("NIO_GROUP_BOX_AUTO_RECEIVE", "1"),
        ("NIO_LANDING_BOX_AUTO_OPEN", "1"),
        ("NIO_ACTIVITY_AUTO_CHECKIN", "1"),
    ]);
    assert_eq!(
        auto_flags(&envs),
        vec![
            "自动补签",
            "自动领奖",
            "自动领取任务中心与社群奖励",
            "自动浏览",
            "自动开盒",
            "自动领取群盲盒",
            "自动开落地页盲盒",
            "自动活动签到"
        ]
    );
    assert_eq!(
        welfare_schedule_detail(&envs),
        "每 30 分钟检查签到与福利任务 · 自动补签 / 自动领奖 / 自动领取任务中心与社群奖励 / 自动浏览 / 自动开盒 / 自动领取群盲盒 / 自动开落地页盲盒 / 自动活动签到"
    );
    assert_eq!(WELFARE_INTERVAL_MS, 1_800_000);
}

#[test]
fn build_snapshot_from_responses_and_file_roundtrip() {
    let now = 1_767_225_600_000i64;
    let snapshot = build_welfare_snapshot_from_responses(
        &WelfareResponses {
            checkin_info: Some(json!({"data": {
                "checked_in": true, "can_compensate": true,
                "continuous_checkin_days": "7", "accumulate_days": 30, "credit": 20, "tip": " 提示 "
            }})),
            task_home: Some(json!({"data": {
                "check_in_info": {"continuous_days": 7, "accumulate_days": 30, "credit": 100},
                "calender": [{"date_str": "2026-01-01", "has_checked": 1, "is_today": true, "tips": ""}],
                "medal_task": [{"id": "m1", "name": "连续打卡", "award_name": "勋章", "threshold": 7, "remain_days": 1}]
            }})),
            in_progress: Some(json!({"data": {"items": [
                {"id": "t1", "name": "任务一", "award_name": "积分", "step_status": 2, "record_id": "r1", "record_status": 0, "award_type": "lottery", "award_id": "plan-1"},
                {"id": "t2", "name": "任务二", "step_status": 1, "record_status": 0}
            ]}})),
            completed: Some(json!({"data": {"list": [
                {"id": "t3", "name": "已完成", "step_status": 2, "record_id": "r3", "record_status": 1, "award_type": "lottery", "award_id": "plan-3"},
                {"id": "t4", "name": "已领盲盒", "step_status": 2, "record_id": "r4", "record_status": 1, "award_type": "lottery", "award_id": "plan-4", "expire_time": 1_700_000_000_000i64}
            ]}})),
            reward_config: Some(json!({"data": {"credit": 250}})),
            center_tasks: vec![(
                json!({"id": "c1", "name": "中心任务", "state": "claimable", "finished_task": {"id": "rf1", "status": 0}}),
                "福利中心".to_string(),
            )],
            communities: Some(
                json!({"data": {"communities": [{"id": 99, "community_id": "cc", "name": "社群"}]}}),
            ),
        },
        now,
    );
    assert!(snapshot.ok);
    assert_eq!(snapshot.at, now);
    assert_eq!(snapshot.error, None);
    let checkin = snapshot.checkin.clone().unwrap();
    assert!(checkin.checked_in);
    assert!(checkin.can_compensate);
    assert_eq!(checkin.continuous_days, 7);
    assert_eq!(checkin.accumulate_days, 30);
    assert_eq!(checkin.credit, 100);
    assert_eq!(checkin.tip.as_deref(), Some("提示"));
    assert_eq!(snapshot.calendar.len(), 1);
    assert!(snapshot.calendar[0].checked);
    assert_eq!(snapshot.calendar[0].tips, None);
    assert_eq!(snapshot.tasks.len(), 2);
    assert_eq!(snapshot.claimable.len(), 1);
    assert_eq!(snapshot.claimable[0].record_id.as_deref(), Some("r1"));
    assert_eq!(snapshot.boxes.len(), 2);
    assert_eq!(snapshot.boxes[0].plan_id, "plan-1");
    assert_eq!(snapshot.boxes[1].plan_id, "plan-3");
    assert_eq!(snapshot.center.credit, Some(250));
    assert_eq!(snapshot.center.medals.len(), 1);
    assert_eq!(snapshot.center.tasks.len(), 1);
    assert_eq!(snapshot.center.tasks[0].state, "claimable");
    assert_eq!(snapshot.center.communities[0].id, "99");

    let root = temp_root("roundtrip");
    write_welfare_snapshot(&root, &snapshot).unwrap();
    let raw = read_json(&root.join("welfare.json"));
    assert!(raw.get("snapshot").is_some());
    let loaded = read_welfare_snapshot_value(&root).unwrap();
    assert_eq!(loaded["ok"], true);
    assert_eq!(loaded["at"], now);
    assert_eq!(loaded["checkin"]["continuousDays"], 7);
    assert_eq!(loaded["center"]["tasks"][0]["state"], "claimable");
    assert_eq!(loaded["auto"]["claimedRecordIds"], json!([]));
    let typed = nio_mated::welfare::read_welfare_snapshot_typed(&root).unwrap();
    assert!(typed.ok);
    assert_eq!(typed.tasks.len(), 2);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn read_snapshot_accepts_bare_shape_and_rejects_invalid() {
    let root = temp_root("read");
    std::fs::write(
        root.join("welfare.json"),
        json!({"ok": true, "at": 5, "tasks": [{"id": "t"}]}).to_string(),
    )
    .unwrap();
    let value = read_welfare_snapshot_value(&root).unwrap();
    assert_eq!(value["ok"], true);
    assert_eq!(value["at"], 5);
    assert_eq!(value["error"], Value::Null);
    assert_eq!(value["calendar"], json!([]));
    assert_eq!(value["tasks"][0]["id"], "t");
    assert_eq!(value["center"]["tasks"], json!([]));
    assert_eq!(value["auto"]["openedBoxes"], json!([]));

    std::fs::write(root.join("welfare.json"), json!({"ok": "yes"}).to_string()).unwrap();
    assert!(read_welfare_snapshot_value(&root).is_none());
    std::fs::write(root.join("welfare.json"), "[1,2]").unwrap();
    assert!(read_welfare_snapshot_value(&root).is_none());
    std::fs::write(root.join("welfare.json"), "not json").unwrap();
    assert!(read_welfare_snapshot_value(&root).is_none());
    std::fs::remove_dir_all(root).unwrap();
}

// ---------------------------------------------------------------- request shapes / run

#[test]
fn env_token_fetch_snapshot_parses_center_and_boxes() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("fetch");
        let job = env_job(
            &root,
            &[("NIO_CHECKIN_ACCESS_TOKEN", "tok_welfare_1234567890")],
            1_767_225_600_000,
        );
        let transport = snapshot_transport();
        let snapshot = fetch_welfare_snapshot_with(&transport, &job, job.now)
            .await
            .unwrap();
        assert!(snapshot.ok);
        assert!(snapshot.error.is_none());
        assert_eq!(snapshot.checkin.unwrap().continuous_days, 5);
        assert_eq!(snapshot.claimable.len(), 1);
        assert_eq!(snapshot.boxes[0].plan_id, "plan-1");
        assert_eq!(snapshot.center.credit, Some(250));
        assert_eq!(snapshot.center.tasks.len(), 2);
        assert_eq!(snapshot.center.tasks[1].source, "车主群");
        let cards = snapshot.exchange_card.as_ref().unwrap();
        assert_eq!((cards.total, cards.normal), (3, 2));
        assert_eq!(snapshot.square_tasks.len(), 3);
        assert_eq!(snapshot.benefit_tasks.len(), 1);
        let requests = transport.requests();
        assert_eq!(requests.len(), 10);
        assert_eq!(requests[0].url.path(), "/moat/10086/n/c/user/checkin/info");
        assert_eq!(
            requests[0].headers.get("Authorization").map(String::as_str),
            Some("Bearer tok_welfare_1234567890")
        );
        assert_eq!(
            requests[0].headers.get("Accept").map(String::as_str),
            Some("application/json")
        );
        assert!(requests[2]
            .url
            .query()
            .unwrap_or("")
            .contains("business_type=5"));
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn the_check_in_history_is_filled_from_the_nio_calendar() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let root = temp_root("calendar");
    let transport = MockTransport::new(|request, _| match request.url.path() {
        "/moat/10086/n/c/award/task/home" => ok(json!({
            "check_in_info": {"continuous_days": 1},
            "calender": [
                {"date_str": "2025-12-29", "has_checked": false},
                {"date_str": "2025-12-30", "has_checked": true},
                {"date_str": "2025-12-31", "has_checked": true},
                {"date_str": "2026-01-01", "has_checked": false, "is_today": true},
                {"date_str": "2026-01-02", "has_checked": false, "is_future": true}
            ]
        })),
        _ => (snapshot_transport().handler)(request, 0),
    });
    // 2026-01-01 08:00 in Shanghai
    let job = session_job(&root, &[], 1_767_225_600_000);
    let store = Store::open_data_dir(&job.db_dir).unwrap();
    let who = Some("profile-1");
    // Recorded as missed before the make-up check-in, and recorded by the check-in itself.
    store
        .record_checkin_history(who, "2025-12-30", false, 0, "checkin_api", 1)
        .unwrap();
    store
        .record_checkin_history(who, "2025-12-31", true, 2, "checkin_submit", 1)
        .unwrap();

    rt.block_on(run_welfare_once_with(&job, &transport))
        .unwrap();

    let rows: Vec<(String, bool, i64)> = store
        .read_checkin_history(who, 10)
        .unwrap()
        .into_iter()
        .map(|row| (row.day, row.checked_in, row.continuous_days))
        .collect();
    assert_eq!(
        rows,
        vec![
            ("2025-12-29".to_string(), false, 0),
            ("2025-12-30".to_string(), true, 0),
            ("2025-12-31".to_string(), true, 2),
        ],
        "an unfinished today and future days are not recorded"
    );
}

#[test]
fn auto_compensate_and_claim_run_actions_persist_auto_and_notify() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let root = temp_root("actions");
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let (notify_url, notify_reqs, notify_handle) =
            spawn_server(2, |_, _| (200, r#"{"ok":true}"#.to_string())).await;
        let transport = MockTransport::new(|request, _| match request.url.path() {
            "/moat/10086/c/award_cn/reparation" => ok(json!({})),
            "/moat/10086/n/a/app/bs/csd-task/in/v2/award/receive" => ok(
                json!({"award_type": "lottery", "award_id": "plan-new", "task_name": "开盒任务"}),
            ),
            other => {
                // Reuse the shared snapshot fixture for every other path.
                let single = snapshot_transport();
                let _ = other;
                let inner = single.handler;
                (inner)(request, 0)
            }
        });
        let now = 1_767_225_600_000i64;
        let day = nio_mated::checkin::local_day_key(now);
        let built_env = env(&[
            ("NIO_CHECKIN_ACCESS_TOKEN", "tok_welfare_1234567890"),
            ("NIO_WELFARE_AUTO_COMPENSATE", "1"),
            ("NIO_WELFARE_AUTO_CLAIM", "1"),
            ("NIO_NOTIFY_WEBHOOK", notify_url.as_str()),
        ]);
        let job = WelfareJob::new(
            root.clone(),
            data.clone(),
            data.clone(),
            built_env,
            None,
            now,
        );
        let snapshot = run_welfare_once_with(&job, &transport).await.unwrap();
        assert!(snapshot.ok);
        assert_eq!(
            snapshot.auto.last_compensate_day.as_deref(),
            Some(day.as_str())
        );
        assert_eq!(snapshot.auto.claimed_record_ids, vec!["r1".to_string()]);
        assert_eq!(snapshot.auto.last_action.as_deref(), Some("已领取 积分"));
        let requests = transport.requests();
        let compensate = requests
            .iter()
            .find(|r| r.url.path() == "/moat/10086/c/award_cn/reparation")
            .unwrap();
        assert_eq!(compensate.method, "POST");
        let query = compensate.url.query().unwrap_or("");
        assert!(query.contains("app_id=10086"));
        assert!(query.contains("timestamp="));
        assert_eq!(
            compensate.headers.get("Content-Type").map(String::as_str),
            Some("application/x-www-form-urlencoded")
        );
        assert_eq!(compensate.body.as_deref(), Some(""));
        let claim = requests
            .iter()
            .find(|r| r.url.path() == "/moat/10086/n/a/app/bs/csd-task/in/v2/award/receive")
            .unwrap();
        assert_eq!(claim.method, "POST");
        assert_eq!(claim.body.as_deref(), Some(r#"{"completed_id":"r1"}"#));
        assert_eq!(
            claim.headers.get("Content-Type").map(String::as_str),
            Some("application/json")
        );
        // 10 snapshot requests twice + compensate + claim.
        assert_eq!(requests.len(), 22);
        let written = read_json(&root.join("welfare.json"));
        assert_eq!(
            written["snapshot"]["auto"]["claimedRecordIds"],
            json!(["r1"])
        );
        assert_eq!(written["snapshot"]["auto"]["failedOpens"], json!({}));
        assert_eq!(written["snapshot"]["auto"]["lastCompensateDay"], json!(day));

        let entries = read_json(&data.join("fetch-log.json"));
        let entries = entries.as_array().unwrap();
        assert_eq!(entries.len(), 1);
        let body = &entries[0];
        assert_eq!(body["slot"], "welfare");
        assert_eq!(body["level"], "success");
        assert_eq!(
            body["message"],
            "福利 · 今日已签到 · 连续 5 天 · 进行中任务 1 · 可领取 1 · 自动补签、领取奖励 积分"
        );
        let detail = &body["detail"];
        assert_eq!(detail["kind"], "welfare");
        assert_eq!(detail["result"], "success");
        assert_eq!(detail["checkedIn"], true);
        assert_eq!(detail["continuousDays"], 5);
        assert_eq!(detail["accumulateDays"], 40);
        assert_eq!(detail["canCompensate"], true);
        assert!(detail["tasks"]
            .as_array()
            .is_some_and(|tasks| tasks.len() == 1));
        assert!(detail["claimable"]
            .as_array()
            .is_some_and(|tasks| tasks.len() == 1));
        assert!(detail["boxes"].is_array());
        assert!(detail["center"]["tasks"]
            .as_u64()
            .is_some_and(|count| count > 0));
        assert!(detail["opened"].is_array());
        assert!(detail["browsed"].is_number());
        assert!(detail["groupBoxes"].is_number());
        assert!(detail["activities"].is_number());
        assert!(detail["actions"]
            .as_array()
            .is_some_and(|actions| actions.len() == 2));
        assert_eq!(detail["errors"], json!([]));

        tokio::time::timeout(std::time::Duration::from_secs(5), notify_handle)
            .await
            .unwrap()
            .unwrap();
        let notify_requests = notify_reqs.lock().unwrap().clone();
        assert_eq!(notify_requests.len(), 2);
        assert!(notify_requests
            .iter()
            .any(|req| req.contains("福利自动补签成功") && req.contains(r#""tag":"welfare""#)));
        assert!(notify_requests
            .iter()
            .any(|req| req.contains("福利奖励已领取")));
        drop(_guard);
        // Detached notification threads may still be closing the SQLite store.
        let _ = std::fs::remove_dir_all(root);
    });
}

#[test]
fn claim_and_compensate_request_shapes_use_welfare_gateway() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("claim-shape");
        let job = env_job(
            &root,
            &[("NIO_CHECKIN_ACCESS_TOKEN", "tok_welfare_1234567890")],
            1_767_225_600_000,
        );
        let transport = MockTransport::new(|_, _| ok(json!({"ok": true})));
        compensate_yesterday(&transport, &job).await.unwrap();
        claim_welfare_reward(&transport, &job, "rec-1")
            .await
            .unwrap();
        let requests = transport.requests();
        assert_eq!(requests[0].method, "POST");
        assert_eq!(requests[0].url.path(), "/moat/10086/c/award_cn/reparation");
        assert!(requests[0]
            .url
            .query()
            .unwrap()
            .starts_with("app_id=10086&timestamp="));
        assert_eq!(
            requests[1].url.path(),
            "/moat/10086/n/a/app/bs/csd-task/in/v2/award/receive"
        );
        assert!(requests[1].url.query().unwrap().contains("app_id=10086"));
        assert_eq!(
            requests[1].body.as_deref(),
            Some(r#"{"completed_id":"rec-1"}"#)
        );
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn browse_task_reports_event_and_confirms_claimed_state() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("browse");
        let mut job = env_job(
            &root,
            &[("NIO_CHECKIN_ACCESS_TOKEN", "tok_welfare_1234567890")],
            1_767_225_600_000,
        );
        let sleeps = Arc::new(Mutex::new(Vec::<u64>::new()));
        let sleeps_clone = sleeps.clone();
        job.sleep = Some(Arc::new(move |ms| {
            let sleeps = sleeps_clone.clone();
            Box::pin(async move {
                sleeps.lock().unwrap().push(ms);
            })
        }));
        let transport = MockTransport::new(|request, idx| match request.url.path() {
            "/moat/10086/n/a/app/bs/csd-task/in/v2/detail" => {
                if idx >= 4 {
                    ok(json!({"id": "bt", "name": "浏览任务", "finished_task": {"id": "rb", "status": 0, "expire_time": 1900000000}}))
                } else {
                    ok(json!({"id": "bt", "name": "浏览任务", "task_record_list": []}))
                }
            }
            "/moat/10086/n/a/app/bs/csd-task/in/v2/task/draw" => ok(json!({})),
            "/moat/10086/n/c/csd-config/config" => http_body(
                200,
                json!({"result_code": "success", "data": "{\"duration\":0,\"isReadComplate\":true}"})
                    .to_string(),
            ),
            "/moat/10086/n/c/app/event/sync" => ok(json!({})),
            _ => ok(json!({})),
        });
        let outcome = browse_welfare_task(
            &transport,
            &job,
            "bt",
            Some("https://app.nio.com/content?id=abc&type=article&ruleName=rule-1"),
            1_767_225_600_000,
        )
        .await
        .unwrap();
        assert!(outcome.reported);
        assert!(outcome.achieved);
        assert_eq!(outcome.waited_ms, 15_000);
        assert_eq!(&*sleeps.lock().unwrap(), &[15_000]);
        let requests = transport.requests();
        assert_eq!(requests.len(), 5);
        assert_eq!(
            requests[1].url.path(),
            "/moat/10086/n/a/app/bs/csd-task/in/v2/task/draw"
        );
        assert!(requests[1].url.query().is_none());
        assert_eq!(requests[2].url.path(), "/moat/10086/n/c/csd-config/config");
        assert_eq!(requests[3].url.path(), "/moat/10086/n/c/app/event/sync");
        assert!(requests[3].url.query().is_none());
        let event_body: Value =
            serde_json::from_str(requests[3].body.as_deref().unwrap()).unwrap();
        assert_eq!(event_body["scene_code"], "browse_content");
        assert!(event_body["time"].as_i64().unwrap() > 0);
        assert_eq!(
            event_body["biz_data"],
            json!({"content_id": "abc", "base_type": "pgc", "sub_type": "article", "source": ""})
        );
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn mystery_box_plan_open_receive_and_blackbox_errors() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("mystery");
        let mut job = env_job(
            &root,
            &[
                ("NIO_CHECKIN_ACCESS_TOKEN", "tok_welfare_1234567890"),
                ("NIO_MYSTERY_BOX_BLACKBOX", "bb-test-1"),
                ("NIO_MYSTERY_BOX_CHANNEL", "iOS"),
                ("NIO_MYSTERY_BOX_APPVER", "6.10.0"),
                ("NIO_MYSTERY_BOX_DEVICE_ID", "dev-1"),
            ],
            1_767_225_600_000,
        );
        job.sleep = Some(Arc::new(|_| Box::pin(async {})));
        let transport = MockTransport::new(|request, _| match request.url.path() {
            "/moat/2001244/n/a/app/interact/lottery/plan_info" => ok(json!({
                "id": "plan-1",
                "name": "盲盒",
                "status": 1,
                "remain_times": 1
            })),
            "/moat/2001244/n/a/app/interact/mystery_box/open" => ok(json!({
                "drawing_id": "d1",
                "prize_id": "pz",
                "show_name": "5 积分",
                "prize_type": "points",
                "issue_status": 0
            })),
            "/moat/2001244/n/a/app/interact/mystery_box/receive" => ok(json!({"issue_status": 1})),
            _ => ok(json!({})),
        });
        let plan = fetch_mystery_box_plan(&transport, &job, "plan-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(plan.id, "plan-1");
        let summary = open_mystery_box_plan(&transport, &job, "plan-1")
            .await
            .unwrap();
        assert_eq!(summary.stopped, "done");
        assert_eq!(summary.attempts, 1);
        assert!(summary.error.is_none());
        assert_eq!(summary.opened.len(), 1);
        assert!(summary.opened[0].received);
        assert_eq!(
            summary.opened[0].prize.as_ref().unwrap().show_name,
            "5 积分"
        );
        let requests = transport.requests();
        assert_eq!(requests.len(), 4);
        let open = requests
            .iter()
            .find(|r| r.url.path() == "/moat/2001244/n/a/app/interact/mystery_box/open")
            .unwrap();
        assert_eq!(open.method, "POST");
        assert_eq!(
            open.url.path(),
            "/moat/2001244/n/a/app/interact/mystery_box/open"
        );
        assert_eq!(
            open.headers.get("Black-Box").map(String::as_str),
            Some("bb-test-1")
        );
        assert_eq!(
            open.headers.get("Content-Type").map(String::as_str),
            Some("application/json")
        );
        let body: Value = serde_json::from_str(open.body.as_deref().unwrap()).unwrap();
        assert_eq!(body["plan_id"], "plan-1");
        assert_eq!(body["channel_source"], "iOS");
        assert_eq!(body["appver"], "6.10.0");
        assert_eq!(body["device_id"], "dev-1");
        let receive = requests
            .iter()
            .find(|r| r.url.path() == "/moat/2001244/n/a/app/interact/mystery_box/receive")
            .unwrap();
        assert_eq!(receive.body.as_deref(), Some(r#"{"mystery_box_id":"d1"}"#));

        // A failing fingerprint provider (e.g. profile.json rejects the request) surfaces its error.
        let no_bb_root = temp_root("mystery-no-bb");
        let mut no_bb_job = env_job(
            &no_bb_root,
            &[("NIO_CHECKIN_ACCESS_TOKEN", "tok_welfare_1234567890")],
            1_767_225_600_000,
        );
        no_bb_job.blackbox = Some(Arc::new(|_, _| {
            Box::pin(async { Err("盲盒指纹生成失败：模拟".to_string()) })
        }));
        let err = open_mystery_box_plan(&transport, &no_bb_job, "plan-1")
            .await
            .unwrap_err();
        assert!(err.contains("盲盒指纹生成失败"), "{err}");
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(no_bb_root).unwrap();
    });
}

#[test]
fn group_box_landing_box_and_activity_request_shapes() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("misc");
        let job = env_job(
            &root,
            &[("NIO_CHECKIN_ACCESS_TOKEN", "tok_welfare_1234567890")],
            1_767_225_600_000,
        );
        let transport = MockTransport::new(|request, _| match request.url.path() {
            "/moat/2001248/v1/in/group-mystery-box/receive" => ok(json!({
                "is_drew_lottery": false,
                "remain_draw_times": 1,
                "is_received": true
            })),
            "/moat/2001244/app/api/mercury/v1/landing-page/boxes" => ok(json!({
                "result": [{"box_code": "b1", "show_name": "落地盒"}]
            })),
            "/moat/2001244/app/api/mercury/v1/landing-page/open-box/batch" => {
                http_body(500, r#"{"result_code":"error","message":"batch down"}"#.to_string())
            }
            "/moat/2001244/app/api/mercury/v1/landing-page/open-box" => ok(json!({
                "box_code": "b1", "show_name": "1 积分", "prize_type": "points"
            })),
            "/moat/2001244/n/a/csd-activity/collection/list" => ok(json!({
                "blocks": [{"detail": {"activity_collection_id": "a1", "title": "线上活动", "online": true}}],
                "has_more": false
            })),
            "/moat/10086/n/a/csd-activity/collection/my_detail" => ok(json!({"ok": 1})),
            "/moat/10086/n/a/csd-activity/collection/participation/detail" => ok(json!({
                "title": "线上活动",
                "activity_list": [{"activity_id": "s1", "activity_name": "第一场", "start_time": 1700000000, "end_time": 1800000000}]
            })),
            "/moat/10086/n/a/csd-activity/collection/detail" => ok(json!({
                "online": true,
                "title": "线上活动",
                "checkin_start_time": 1600000000,
                "checkin_end_time": 1900000000
            })),
            "/moat/10086/n/a/csd-activity/checkin" => ok(json!({
                "action_result": true,
                "checkin_credit": 10
            })),
            _ => ok(json!({})),
        });

        let link = parse_group_box_link("g1:123:p1").unwrap();
        let received = receive_group_box(&transport, &job, &link).await.unwrap();
        assert!(received.ok);
        assert!(received.received);
        assert_eq!(received.remain_times, 1);
        let request = &transport.requests()[0];
        assert_eq!(
            request.url.path(),
            "/moat/2001248/v1/in/group-mystery-box/receive"
        );
        let body: Value = serde_json::from_str(request.body.as_deref().unwrap()).unwrap();
        assert_eq!(body["group_id"], "g1");
        assert_eq!(body["mystery_box_instance_id"], "123");

        let boxes = fetch_landing_boxes(&transport, &job).await.unwrap();
        assert_eq!(boxes.len(), 1);
        assert_eq!(boxes[0].name, "落地盒");
        let results = open_landing_boxes(&transport, &job, &boxes).await;
        assert_eq!(results.len(), 1);
        assert!(results[0].opened);
        assert!(results[0].received);
        assert_eq!(results[0].prize, "1 积分");

        let ids = fetch_online_activity_ids(&transport, &job, 3).await.unwrap();
        assert_eq!(ids, vec!["a1".to_string()]);
        let registration = fetch_activity_registration(&transport, &job, "col-1")
            .await
            .unwrap();
        assert!(registration.registered);
        assert!(registration.online);
        assert_eq!(registration.title.as_deref(), Some("线上活动"));
        assert_eq!(registration.scenes.len(), 1);
        assert_eq!(registration.check_in_start_at, Some(1_600_000_000_000));
        let checked = check_in_activity(&transport, &job, "s1").await.unwrap();
        assert!(checked.ok);
        assert_eq!(checked.credit, 10);

        let requests = transport.requests();
        let checkin = requests
            .iter()
            .find(|r| r.url.path() == "/moat/10086/n/a/csd-activity/checkin")
            .unwrap();
        assert_eq!(checkin.method, "POST");
        assert_eq!(checkin.url.query(), Some("activity_collection_id=s1"));
        assert_eq!(checkin.body.as_deref(), Some("{}"));
        assert_eq!(
            checkin.headers.get("Content-Type").map(String::as_str),
            Some("application/json")
        );
        let feed = requests
            .iter()
            .find(|r| r.url.path() == "/moat/2001244/n/a/csd-activity/collection/list")
            .unwrap();
        assert_eq!(feed.method, "GET");
        let my_detail = requests
            .iter()
            .find(|r| r.url.path() == "/moat/10086/n/a/csd-activity/collection/my_detail")
            .unwrap();
        assert_eq!(
            my_detail.url.query(),
            Some("activity_collection_id=col-1&channel_source=10086")
        );
        std::fs::remove_dir_all(root).unwrap();
    });
}

// ---------------------------------------------------------------- active session

#[test]
fn active_session_uses_login_token_renews_once_and_scopes_snapshot() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let root = temp_root("session");
        let now = 1_767_225_600_000i64;
        let profile_dir = root.join("profiles").join("profile-1");
        let data_dir = profile_dir.join("vehicle-1");
        let db_dir = root.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&db_dir).unwrap();
        let transport = MockTransport::new(move |request, idx| {
            if idx == 0 {
                return http_body(
                    401,
                    json!({"resultCode": "0002", "resultMsg": "token invalid"}).to_string(),
                );
            }
            (snapshot_transport().handler)(request, idx)
        });
        let mut job = WelfareJob::new(
            profile_dir.clone(),
            data_dir.clone(),
            db_dir.clone(),
            env(&[("NIO_CHECKIN_ACCESS_TOKEN", "tok_env_should_be_ignored")]),
            Some("profile-1".to_string()),
            now,
        );
        job.login = Some(session_login());
        let renew_calls = Arc::new(AtomicUsize::new(0));
        let counter = renew_calls.clone();
        job.renew = Some(RenewHook::new(move |prior| {
            let counter = counter.clone();
            Box::pin(async move {
                counter.fetch_add(1, Ordering::SeqCst);
                assert_eq!(prior.token, "tok_session_old_1234567890");
                Some(WebLogin {
                    token: "tok_session_new_1234567890".into(),
                    expires_at: None,
                    user_id: "user-1".into(),
                    partition: None,
                })
            })
        }));
        let snapshot = run_welfare_once_with(&job, &transport).await.unwrap();
        assert!(snapshot.ok);
        assert_eq!(renew_calls.load(Ordering::SeqCst), 1);
        let requests = transport.requests();
        assert_eq!(requests.len(), 11);
        assert_eq!(
            requests[0].headers.get("Authorization").map(String::as_str),
            Some("Bearer tok_session_old_1234567890")
        );
        for request in &requests[1..] {
            assert_eq!(
                request.headers.get("Authorization").map(String::as_str),
                Some("Bearer tok_session_new_1234567890")
            );
            assert!(!request.url.as_str().contains("tok_env_should_be_ignored"));
            assert!(!request
                .headers
                .keys()
                .any(|key| key.eq_ignore_ascii_case("cookie")));
        }
        assert_eq!(
            requests[1].headers.get("User-Agent").map(String::as_str),
            Some(nio_mated::checkin::DEFAULT_USER_AGENT)
        );
        let written = read_json(&profile_dir.join("welfare.json"));
        assert_eq!(written["snapshot"]["ok"], true);
        assert!(!data_dir.join("welfare.json").exists());
        std::fs::remove_dir_all(root).unwrap();
        drop(_guard);
    });
}

/// One person has the same directory and switches with NIO and ONVO.
#[test]
fn onvo_benefits_are_only_read_with_the_switches_of_nio_and_kept_apart() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let f = ws_fixture("");
    let now = 1_800_000_000_000;
    let switches = [
        ("NIO_WELFARE_AUTO_CLAIM", "1"),
        ("NIO_WELFARE_AUTO_BROWSE", "1"),
        ("NIO_MYSTERY_BOX_AUTO_OPEN", "1"),
    ];
    let mut job = session_job(f.base.parent().unwrap(), &switches, now);
    job.login.as_mut().unwrap().brand = nio_auth::Brand::Onvo;
    let of_nio = json!({"snapshot": {"ok": true, "at": 42, "center": {}, "auto": {}}}).to_string();
    std::fs::write(job.account_dir.join("welfare.json"), &of_nio).unwrap();

    let task = move |id: &str, step: i64| {
        json!({
            "id": id, "name": id, "award_name": "盲盒", "award_type": "lottery", "award_id": "plan-1",
            "record_id": format!("r-{id}"), "record_status": 0, "step_status": step,
            "check_time": 1_756_000_000_000_i64, "expire_time": now + 1000,
        })
    };
    let transport = MockTransport::new(move |request, _| match request.url.path() {
        "/onvo/moat/2001251/n/a/csd-task/v2/in_progress/page" => {
            ok(json!([task("浏览", 1), task("分享", 2)]))
        }
        "/onvo/moat/2001251/n/a/csd-task/v2/finished/page" => {
            ok(json!({"has_more": false, "items": [task("试驾", 3)]}))
        }
        "/onvo/moat/2001251/n/a/gameplay/v1/moc/arrange/detail" => ok(onvo_daily(false, 3)),
        other => panic!("{other}"),
    });
    rt.block_on(run_welfare_once_with(&job, &transport))
        .unwrap();
    let requests = transport.requests();
    assert_eq!(requests.len(), 3);
    assert!(requests.iter().all(|request| request.method == "GET"));

    let kept = std::fs::read_to_string(job.account_dir.join("welfare.json")).unwrap();
    assert_eq!(kept, of_nio);
    let shown = |login: SavedLogin| {
        let scope = WorkspaceScope {
            profile: login.profile.clone(),
            vehicle_id: login.vehicle_id.clone(),
            login: Some(login),
            ..Default::default()
        };
        let request = WorkspaceRequest {
            scope: Some(scope),
            ..get_req("/api/welfare")
        };
        let answer = rt.block_on(f.ws.serve(request));
        serde_json::from_slice::<Value>(&answer.body).unwrap()["welfare"].take()
    };
    let onvo = shown(job.login.clone().unwrap());
    assert_eq!(onvo["tasks"].as_array().unwrap().len(), 2);
    assert_eq!(onvo["claimable"][0]["title"], "分享");
    assert_eq!(onvo["finished"][0]["finishedAt"], 1_756_000_000_000_i64);
    let daily = json!({"done": false, "streak": 3, "cycle": 7, "left": 1});
    assert_eq!(onvo["daily"], daily);
    assert_eq!(shown(session_login())["at"], 42);
}

fn onvo_daily(done: bool, days: i64) -> Value {
    let card = json!({"id": "plan-1", "name": "每日抽奖 每日乐到", "remain_times": 1});
    json!({
        "checked_in": done,
        "check_in_task_schedule": {"times": 7, "finished_times": days},
        "cur_lottery": if done { Value::Null } else { card },
    })
}

/// The answers of ONVO, which gives one card unless it refuses; `asked` holds what was sent to it.
async fn onvo_day(root: &Path, now: i64, refuse: bool) -> (Value, Vec<HttpRequest>) {
    let switches = [("NIO_ONVO_DAILY_AUTO", "1"), ("NIO_ONVO_AUTO_CLAIM", "1")];
    let mut job = session_job(root, &switches, now);
    job.login.as_mut().unwrap().brand = nio_auth::Brand::Onvo;
    job.blackbox = Some(Arc::new(|_, _| {
        Box::pin(async { Ok("made-up-box".into()) })
    }));
    let scratched = AtomicUsize::new(0);
    let transport = MockTransport::new(move |request, _| {
        let path = request.url.path().strip_prefix("/onvo/moat/2001251/n/a");
        match path.unwrap() {
            "/csd-task/v2/in_progress/page" => ok(json!([{
                "id": "t1", "name": "分享海报", "award_name": "换电券", "step_status": 2,
                "record_id": "r1", "record_status": 0,
            }])),
            "/csd-task/v2/finished/page" => ok(json!({"items": []})),
            "/csd-task/v2/award/receive" => ok(json!({})),
            "/gameplay/v1/moc/arrange/detail" => {
                let done = scratched.load(Ordering::SeqCst) == 1;
                ok(onvo_daily(done, i64::from(done)))
            }
            "/app/interact/mystery_box/open" if refuse => http_body(
                200,
                json!({"result_code": "risk", "message": "操作异常"}).to_string(),
            ),
            "/app/interact/mystery_box/open" => {
                scratched.store(1, Ordering::SeqCst);
                ok(json!({
                    "prize_id": "p1", "show_name": "5幸运好礼积分", "prize_type": "credit",
                    "mystery_box_id": "box-1",
                }))
            }
            "/gameplay/v1/moc/daily_onvo/mystery_box/expose" => ok(Value::Null),
            "/app/interact/mystery_box/receive" => ok(json!({"issue_status": 2})),
            other => panic!("{other}"),
        }
    });
    run_welfare_once_with(&job, &transport).await.unwrap();
    let saved = read_json(&job.account_dir.join("welfare-onvo.json"))["snapshot"].take();
    let mut asked = transport.requests();
    asked.retain(|request| request.method == "POST");
    (saved, asked)
}

#[test]
fn the_onvo_card_of_the_day_is_scratched_once_and_a_refusal_ends_the_day() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let hour = 3_600_000;
    let midnight = 1_800_028_800_000 - 8 * hour; // 2027-01-15 in Shanghai is 16:00 the day before
    let midnight = midnight - (midnight + 8 * hour) % (24 * hour);
    let bodies = |asked: &[HttpRequest]| -> Vec<Value> {
        let body = |request: &HttpRequest| request.body.clone().unwrap();
        let read = |text: String| serde_json::from_str(&text).unwrap();
        asked.iter().map(body).map(read).collect()
    };

    let root = temp_root("onvo-card");
    let (early, asked) = rt.block_on(onvo_day(&root, midnight + 8 * hour, false));
    assert_eq!(early["daily"]["left"], 1);
    assert_eq!(bodies(&asked), [json!({"completed_id": "r1"})]);
    let (done, asked) = rt.block_on(onvo_day(&root, midnight + 10 * hour, false));
    let card = json!({"mystery_box_id": "box-1"});
    let open = json!({"plan_id": "plan-1", "display_tag": 1, "channel_source": "iOS"});
    // What was claimed in the morning is not claimed again.
    assert_eq!(bodies(&asked), [open, card.clone(), card]);
    assert_eq!(asked[0].headers["Black-Box"], "made-up-box");
    assert_eq!(done["daily"]["done"], true);
    assert_eq!(done["auto"]["openedBoxes"][0]["prize"], "5幸运好礼积分");
    assert_eq!(done["auto"]["openedBoxes"][0]["received"], true);

    let root = temp_root("onvo-refused");
    let (refused, _) = rt.block_on(onvo_day(&root, midnight + 10 * hour, true));
    assert!(refused["error"].as_str().unwrap().contains("操作异常"));
    let (_, asked) = rt.block_on(onvo_day(&root, midnight + 11 * hour, true));
    assert!(asked.is_empty(), "{asked:?}");
    let (_, asked) = rt.block_on(onvo_day(&root, midnight + 34 * hour, true));
    assert_eq!(asked.len(), 1);
}

/// As Firefly answered a real account on 2027-01-01, without the greeting of the day.
fn firefly_checkin(done: bool, days: i64) -> Value {
    json!({
        "checkin": {
            "accumulate_days": days, "can_compensate": false, "checked_in": done,
            "continuous_checkin_days": days,
        },
        "moment": {"title": "0101元旦", "type": 1},
    })
}

/// One check of a Firefly account whose app says `state`; checking in is answered with `after`.
async fn firefly_day(
    root: &Path,
    now: i64,
    switch: &str,
    state: Value,
    after: HttpResponse,
) -> (Value, Vec<HttpRequest>) {
    let mut job = session_job(root, &[("NIO_FIREFLY_CHECKIN_AUTO", switch)], now);
    job.login.as_mut().unwrap().brand = nio_auth::Brand::Firefly;
    let transport = MockTransport::new(move |request, _| match request.method.as_str() {
        // No season is on.
        "GET" if request.url.path().ends_with("/task_center") => ok(json!({})),
        "GET" => ok(state.clone()),
        _ => http_body(after.status, String::from_utf8(after.body.clone()).unwrap()),
    });
    let _ = run_welfare_once_with(&job, &transport).await;
    let saved = read_json(&job.account_dir.join("welfare-firefly.json"))["snapshot"].take();
    let mut requests = transport.requests();
    requests.retain(|request| !request.url.path().ends_with("/task_center"));
    for request in &requests {
        assert_eq!(request.url.host_str(), Some("app.firefly.com.cn"));
        assert_eq!(request.url.path(), "/n/c/user/award/checkin");
        assert_eq!(request.headers["X-Request-Brand"], "fy");
    }
    (saved, requests)
}

#[test]
fn firefly_checks_in_once_a_day_after_nine_and_only_with_its_switch() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let hour = 3_600_000;
    let midnight = 1_800_028_800_000 - 8 * hour;
    let midnight = midnight - (midnight + 8 * hour) % (24 * hour);
    let root = temp_root("firefly-checkin");
    let day = |at: i64, switch: &str, state: Value, after: HttpResponse| {
        rt.block_on(firefly_day(
            &root,
            midnight + at * hour,
            switch,
            state,
            after,
        ))
    };
    let open = || firefly_checkin(false, 0);
    let done = || ok(firefly_checkin(true, 1));
    let of_nio = json!({"snapshot": {"ok": true, "at": 42, "center": {}, "auto": {}}}).to_string();
    std::fs::create_dir_all(root.join("profiles").join("profile-1")).unwrap();
    let nio_file = root.join("profiles").join("profile-1").join("welfare.json");
    std::fs::write(&nio_file, &of_nio).unwrap();

    for (at, switch) in [(10, "0"), (8, "1")] {
        let (saved, asked) = day(at, switch, open(), done());
        assert_eq!(asked.len(), 1, "{at} {switch}");
        assert_eq!(asked[0].method, "GET");
        assert_eq!(saved["checkin"]["checkedIn"], false);
        assert_eq!(saved["error"], Value::Null);
    }
    let (saved, asked) = day(10, "1", open(), done());
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1].method, "POST");
    assert_eq!(asked[1].body.as_deref(), Some("event=checkin"));
    let kind = "application/x-www-form-urlencoded";
    assert_eq!(asked[1].headers["Content-Type"], kind);
    assert_eq!(saved["checkin"]["checkedIn"], true);
    assert_eq!(saved["checkin"]["continuousDays"], 1);
    assert_eq!(saved["auto"]["lastAction"], "自动签到");
    // Also when it was done in the app.
    let (_, asked) = day(11, "1", firefly_checkin(true, 1), done());
    assert_eq!(asked.len(), 1);
    // Nothing is sent on a guess.
    let (saved, asked) = day(12, "1", json!({"checkin": {"accumulate_days": 3}}), done());
    assert_eq!(asked.len(), 1);
    assert!(saved["error"].as_str().unwrap().contains("格式无法识别"));
    assert_eq!(saved["checkin"]["checkedIn"], true);
    assert_eq!(std::fs::read_to_string(nio_file).unwrap(), of_nio);
}

#[test]
fn a_refused_firefly_check_in_is_tried_again_hours_later() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let hour = 3_600_000;
    let midnight = 1_800_028_800_000 - 8 * hour;
    let midnight = midnight - (midnight + 8 * hour) % (24 * hour);
    let root = temp_root("firefly-refused");
    let day = |at: i64, state: Value, after: HttpResponse| {
        rt.block_on(firefly_day(&root, midnight + at * hour, "1", state, after))
    };
    let open = || firefly_checkin(false, 0);
    let refusal = || {
        let body = json!({"result_code": "risk", "display_msg": "操作异常"});
        http_body(200, body.to_string())
    };
    let (saved, asked) = day(10, open(), refusal());
    assert_eq!(asked.len(), 2);
    assert!(saved["error"].as_str().unwrap().contains("操作异常"));
    let (saved, asked) = day(11, open(), refusal());
    assert_eq!(asked.len(), 1);
    assert!(saved["error"].as_str().unwrap().contains("操作异常"));
    // An answer that does not say it is done counts as a failure too.
    let (saved, asked) = day(17, open(), ok(open()));
    assert_eq!(asked.len(), 2);
    assert!(saved["error"].as_str().unwrap().contains("没有确认签到"));
    // Done in the app meanwhile: nothing is left to complain about.
    let (saved, asked) = day(18, firefly_checkin(true, 1), refusal());
    assert_eq!(asked.len(), 1);
    assert_eq!(saved["error"], Value::Null);
    assert_eq!(saved["auto"]["problems"], json!({}));
}

/// A season of Firefly with made-up tasks in the form of the two a real account was given on
/// 2027-01-01. `counts` is whether Firefly takes what is reported.
async fn firefly_season(
    root: &Path,
    now: i64,
    switch: &str,
    joined: bool,
    counts: bool,
) -> (Value, Vec<HttpRequest>) {
    let mut job = session_job(root, &[("NIO_FIREFLY_BROWSE_AUTO", switch)], now);
    job.login.as_mut().unwrap().brand = nio_auth::Brand::Firefly;
    job.sleep = Some(Arc::new(|_| Box::pin(async {})));
    let seen = Arc::new(Mutex::new((0, 0)));
    let transport = MockTransport::new(move |request, _| {
        let mut seen = seen.lock().unwrap();
        let task = |id: &str, name: &str, words: &str, done: i64, times: i64, status: i64| {
            json!({
                "task_id": id, "task_name": name, "task_description": words, "show": true,
                "show_status": status, "task_type": 0,
                "records": [{"step_status": 1, "schedules": [{"finished_times": done, "times": times}]}],
                "task_tags": r#"[{"tag_type":"value","tag_value":50},{"tag_type":"boost","tag_value":5}]"#,
            })
        };
        let path = request.url.path();
        let of = |path: &str| format!("/firefly/moat/2001347{path}");
        if path == "/n/c/user/award/checkin" {
            ok(firefly_checkin(true, 1))
        } else if path == of("/n/a/gameplay/lumin-season/task_center") {
            ok(json!({"season": {
                "moc_id": "season-1", "name": "闪闪启程", "status": "PROCESSING",
                "signed_up": joined, "glow_value": 7, "end_time": 1_801_065_600_000i64,
            }}))
        } else if path == of("/n/a/gameplay/visitor/v1/brick/task/list/schedule") {
            assert_eq!(request.method, "PUT");
            let read = i64::from(counts && seen.0 >= 10);
            let goods = if counts { 2 + seen.1 } else { 2 };
            ok(json!({"task_list": [
                task("t1", "社区浏览", "报名后，浏览10篇社区内容", read, 1, 1),
                task("t2", "浏览好物详情页", "报名后，浏览商品详情页6个", goods, 6, 1),
                task("t3", "点赞转发", "报名后，点赞转发帖子10篇内容", 0, 1, 1),
                task("t4", "本人首试", "报名后，本人完成历史首次试驾", 0, 1, 1),
                task("t5", "社区浏览", "报名后，浏览10篇社区内容", 0, 1, 0),
            ]}))
        } else if path == "/n/c/csd/search/augment/tabular" {
            let goods = request.url.query().unwrap().contains("app_nio_life");
            let entity = if goods { "nio_mall" } else { "content" };
            let row = |n: i32| {
                json!({"entity": entity, "detail": {
                    "id": format!("g{n}"), "sku_code": format!("s{n}"), "content_id": format!("a{n}"),
                }})
            };
            let mut rows = vec![json!({"type": "folded_title", "detail": {}})];
            rows.extend((0..20).map(row));
            ok(json!({ "blocks": rows }))
        } else if path == of("/n/c/csd/counter") {
            seen.0 += 1;
            ok(Value::Null)
        } else if path == of("/n/c/app/event/sync") {
            seen.1 += 1;
            ok(json!(true))
        } else {
            panic!("{path}")
        }
    });
    run_welfare_once_with(&job, &transport).await.unwrap();
    let saved = read_json(&job.account_dir.join("welfare-firefly.json"))["snapshot"].take();
    let mut asked = transport.requests();
    asked.retain(|request| request.method == "POST");
    (saved, asked)
}

#[test]
fn a_firefly_season_is_shown_and_only_its_browsing_is_done() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let hour = 3_600_000;
    let midnight = 1_800_028_800_000 - 8 * hour;
    let midnight = midnight - (midnight + 8 * hour) % (24 * hour);
    let root = temp_root("firefly-season");
    let day = |at: i64, switch: &str, joined: bool, counts: bool| {
        let now = midnight + at * hour;
        rt.block_on(firefly_season(&root, now, switch, joined, counts))
    };

    let (saved, asked) = day(10, "1", false, true);
    assert!(asked.is_empty(), "{asked:?}");
    assert_eq!(saved["season"]["joined"], false);
    assert_eq!(saved["season"]["tasks"], json!([]));
    for (at, switch) in [(10, "0"), (8, "1")] {
        let (saved, asked) = day(at, switch, true, true);
        assert!(asked.is_empty(), "{asked:?}");
        assert_eq!(saved["season"]["points"], 7);
        assert_eq!(saved["season"]["tasks"].as_array().unwrap().len(), 5);
        assert_eq!(saved["season"]["tasks"][1]["points"], 50);
    }

    let (saved, asked) = day(10, "1", true, true);
    let bodies: Vec<Value> = asked
        .iter()
        .map(|request| serde_json::from_str(request.body.as_deref().unwrap()).unwrap())
        .collect();
    // Ten articles in words, and four goods, because two were seen before.
    assert_eq!(bodies.len(), 14);
    assert_eq!(bodies[0]["action"], "view");
    assert_eq!(bodies[0]["resource_id"], "a0");
    assert_eq!(bodies[9]["resource_id"], "a9");
    assert_eq!(bodies[10]["scene_code"], "browse_product");
    let item = json!({"item_code": "g0", "sku_code": "s0", "biz_code": "PT003"});
    assert_eq!(bodies[10]["biz_data"], item);
    assert!(bodies.iter().all(|body| body["action"] != "like"));
    assert_eq!(saved["error"], Value::Null);
    assert_eq!(saved["season"]["tasks"][0]["finished"], 1);
    assert_eq!(saved["auto"]["lastAction"], "完成 浏览好物详情页");

    // What is not counted is tried again after six hours, then after twelve.
    let root = temp_root("firefly-season-uncounted");
    let tries = |at: i64| {
        let now = midnight + at * hour;
        let (saved, asked) = rt.block_on(firefly_season(&root, now, "1", true, false));
        let error = saved["error"].as_str().unwrap().to_string();
        assert!(error.contains("还没有算完成"), "{error}");
        asked.len()
    };
    assert_eq!([10, 12, 17, 20, 33, 40].map(tries), [14, 0, 14, 0, 14, 0]);
}

/// What is stored is read field by field for the page; one that is not named there gets lost.
#[test]
fn the_page_of_a_firefly_account_gets_its_season() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let f = ws_fixture("");
    let mut login = session_login();
    login.brand = nio_auth::Brand::Firefly;
    login.profile = "profile-firefly".into();
    let folder = f
        .base
        .parent()
        .unwrap()
        .join("profiles")
        .join(&login.profile);
    std::fs::create_dir_all(&folder).unwrap();
    let season = json!({"name": "闪闪启程", "joined": true, "points": 7, "tasks": []});
    let stored = json!({"snapshot": {
        "ok": true, "at": 42, "center": {}, "auto": {}, "season": season,
    }});
    std::fs::write(folder.join("welfare-firefly.json"), stored.to_string()).unwrap();
    let request = WorkspaceRequest {
        headers: vec![("x-account".into(), login.account_key())],
        scope: Some(WorkspaceScope {
            profile: login.profile.clone(),
            settings: Some("profile-1".into()),
            nio: Some("profile-1".into()),
            login: Some(login),
            ..Default::default()
        }),
        ..get_req("/api/welfare")
    };
    let answer = rt.block_on(f.ws.serve(request));
    let answer: Value = serde_json::from_slice(&answer.body).unwrap();
    assert_eq!(answer["welfare"]["season"], season);
}

/// The first account keeps the settings of all; an ONVO or Firefly account added later has its
/// switches apart.
#[test]
fn the_switches_of_an_onvo_or_firefly_account_are_its_own() {
    use nio_auth::Brand::{Firefly, Onvo};
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    for (brand, name, key) in [
        (Onvo, "onvo", "NIO_ONVO_DAILY_AUTO"),
        (Firefly, "firefly", "NIO_FIREFLY_CHECKIN_AUTO"),
    ] {
        let f = ws_fixture("NIO_CHECKIN_AUTO=1\n");
        let mut login = session_login();
        login.brand = brand;
        login.profile = format!("profile-{name}");
        let request = WorkspaceRequest {
            method: "PUT".into(),
            headers: vec![("x-account".into(), login.account_key())],
            body: serde_json::to_vec(&json!({ key: "1" })).unwrap(),
            scope: Some(WorkspaceScope {
                profile: login.profile.clone(),
                settings: Some("profile-1".into()),
                nio: Some("profile-1".into()),
                login: Some(login.clone()),
                ..Default::default()
            }),
            ..get_req("/api/config/vehicle")
        };
        let flags = nio_mated::workspace::triggers();
        flags.welfare_pending.lock().unwrap().clear();
        assert_eq!(rt.block_on(f.ws.serve(request)).status, 200);
        let root = f.base.parent().unwrap();
        let own = root.join("profiles").join(&login.profile);
        let own = std::fs::read_to_string(own.join("account.env")).unwrap();
        assert!(own.contains(&format!("{key}=1")), "{own}");
        let shared = std::fs::read_to_string(root.join("config.env")).unwrap();
        assert_eq!(shared, "NIO_CHECKIN_AUTO=1\n");
        let woken = flags.welfare_pending.lock().unwrap().pop_front().unwrap();
        assert_eq!(woken.account, Some(format!("{name}:{}", login.profile)));
        flags.welfare.store(false, Ordering::SeqCst);
    }
}

#[test]
fn active_session_without_login_fails_before_request() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("session-no-login");
        let transport = MockTransport::new(|_, _| ok(json!({})));
        let job = WelfareJob::new(
            root.clone(),
            root.clone(),
            root.clone(),
            env(&[]),
            Some("profile-1".to_string()),
            1_767_225_600_000,
        );
        let err = fetch_welfare_snapshot_with(&transport, &job, job.now)
            .await
            .unwrap_err();
        assert_eq!(err, "请先登录蔚来账号");
        assert!(transport.requests().is_empty());
        std::fs::remove_dir_all(root).unwrap();
    });
}

// ---------------------------------------------------------------- HTTP routes

struct WsFixture {
    base: PathBuf,
    ws: DaemonWorkspace,
}

fn ws_fixture(env_content: &str) -> WsFixture {
    let root = temp_root("ws");
    let base = root.join("data");
    std::fs::create_dir_all(&base).unwrap();
    let env_file = root.join("config.env");
    std::fs::write(&env_file, env_content).unwrap();
    let store = Store::open_file(&base.join("nio-mate.db")).unwrap();
    let ws = DaemonWorkspace::new_with_data_dir(
        Arc::new(StoreWorkspace::new(store, "p", "v")),
        env_file,
        root.join("card-layout.json"),
        base.clone(),
    );
    WsFixture { base, ws }
}

fn get_req(path: &str) -> WorkspaceRequest {
    WorkspaceRequest {
        method: "GET".into(),
        path: path.into(),
        query: String::new(),
        headers: vec![],
        body: vec![],
        scope: None,
    }
}

fn post_req(path: &str) -> WorkspaceRequest {
    WorkspaceRequest {
        method: "POST".into(),
        path: path.into(),
        query: String::new(),
        headers: vec![],
        body: vec![],
        scope: None,
    }
}

#[test]
fn welfare_routes_get_snapshot_and_refresh_success_error() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let f = ws_fixture("");
        let res = f.ws.serve(get_req("/api/welfare")).await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(body["welfare"], Value::Null);

        std::fs::write(
            f.base.join("welfare.json"),
            json!({"snapshot": {"ok": true, "at": 42, "tasks": [], "center": {}, "auto": {}}})
                .to_string(),
        )
        .unwrap();
        let res = f.ws.serve(get_req("/api/welfare")).await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(body["welfare"]["at"], 42);
        assert_eq!(body["welfare"]["center"]["tasks"], json!([]));

        // Refresh without login fails with Node's 400 error shape.
        let res = f.ws.serve(post_req("/api/welfare/refresh")).await;
        assert_eq!(res.status, 400);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["ok"], false);
        assert_eq!(body["error"], "请先登录蔚来账号或配置签到 Token");

        // Refresh with env token + loopback gateway runs directly.
        let (gateway_url, gateway_reqs, gateway_handle) = spawn_server(7, |_, _| {
            (200, r#"{"result_code":"success","data":{}}"#.to_string())
        })
        .await;
        let env_content = format!(
            "NIO_CHECKIN_ACCESS_TOKEN=tok_welfare_1234567890\nNIO_WELFARE_GATEWAY_ORIGIN={gateway_url}\n"
        );
        let f2 = ws_fixture(&env_content);
        let res = f2.ws.serve(post_req("/api/welfare/refresh")).await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(body["welfare"]["ok"], true);
        assert!(body["welfare"]["at"].as_i64().unwrap() > 0);
        assert_eq!(body["welfare"]["auto"]["claimedRecordIds"], json!([]));
        gateway_handle.await.unwrap();
        let gateway_requests = gateway_reqs.lock().unwrap().clone();
        assert_eq!(gateway_requests.len(), 7);
        assert!(gateway_requests[0].starts_with("GET /moat/10086/n/c/user/checkin/info "));
        assert!(gateway_requests[0]
            .to_lowercase()
            .contains("authorization: bearer tok_welfare_1234567890"));
        let entries = read_json(&f2.base.join("fetch-log.json"));
        let entries = entries.as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["slot"], "welfare");
        assert_eq!(entries[0]["level"], "success");
        assert_eq!(
            read_json(&f2.base.join("welfare.json"))["snapshot"]["ok"],
            true
        );

        // Gateway failure surfaces as 400 {ok:false,error}.
        let (error_url, _, error_handle) =
            spawn_server(4, |_, _| (500, r#"{"result_code":"error"}"#.to_string())).await;
        let env_error = format!(
            "NIO_CHECKIN_ACCESS_TOKEN=tok_welfare_1234567890\nNIO_WELFARE_GATEWAY_ORIGIN={error_url}\n"
        );
        let f3 = ws_fixture(&env_error);
        let res = f3.ws.serve(post_req("/api/welfare/refresh")).await;
        error_handle.await.unwrap();
        assert_eq!(res.status, 400);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["ok"], false);
        assert_eq!(body["error"], "福利接口 HTTP 500");
        drop(f);
        drop(f2);
        drop(f3);
        drop(_guard);
    });
}

#[test]
fn welfare_routes_scope_to_account_dir_and_fetch_log_reports_running() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let f = ws_fixture("");
        let profile_dir = f.base.parent().unwrap().join("profiles/profile-9");
        std::fs::create_dir_all(profile_dir.join("vehicle-9")).unwrap();
        std::fs::write(
            profile_dir.join("welfare.json"),
            json!({"ok": true, "at": 77, "center": {}, "auto": {}}).to_string(),
        )
        .unwrap();
        let res =
            f.ws.serve(WorkspaceRequest {
                method: "GET".into(),
                path: "/api/welfare".into(),
                query: String::new(),
                headers: vec![],
                body: vec![],
                scope: Some(WorkspaceScope {
                    profile: "profile-9".into(),
                    vehicle_id: Some("vehicle-9".into()),
                    cars: vec![],
                    login: None,
                    ..Default::default()
                }),
            })
            .await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["welfare"]["at"], 77);

        let flags = nio_mated::workspace::triggers();
        flags.welfare.store(true, Ordering::SeqCst);
        let res = f.ws.serve(get_req("/api/fetch-log")).await;
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["running"]["welfare"], true);
        assert_eq!(body["running"]["all"], true);
        flags.welfare.store(false, Ordering::SeqCst);
        let res = f.ws.serve(get_req("/api/fetch-log")).await;
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["running"]["welfare"], false);
        drop(f);
        drop(_guard);
    });
}

#[test]
fn trigger_welfare_without_scheduler_runs_inline() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let root = temp_root("trigger");
        let mut job = env_job(
            &root,
            &[("NIO_CHECKIN_ACCESS_TOKEN", "tok_welfare_1234567890")],
            1_767_225_600_000,
        );
        job.env.insert(
            "NIO_WELFARE_GATEWAY_ORIGIN".to_string(),
            "http://127.0.0.1:1".to_string(),
        );
        let err = trigger_welfare(job).await.unwrap_err();
        assert!(!err.is_empty());
        std::fs::remove_dir_all(root).unwrap();
        drop(_guard);
    });
}

#[test]
fn active_session_mystery_group_landing_and_activity_routes_use_login_token() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("session-misc");
        let mut job = session_job(
            &root,
            &[("NIO_MYSTERY_BOX_BLACKBOX", "bb-session-1")],
            1_767_225_600_000,
        );
        job.sleep = Some(Arc::new(|_| Box::pin(async {})));
        let transport = MockTransport::new(|request, _| match request.url.path() {
            "/moat/2001244/n/a/csd-activity/collection/list" => ok(json!({
                "blocks": [{"detail": {"activity_collection_id": "a1", "title": "线上活动", "online": true}}],
                "has_more": false
            })),
            "/moat/10086/n/a/csd-activity/collection/my_detail" => ok(json!({"ok": 1})),
            "/moat/10086/n/a/csd-activity/collection/participation/detail" => ok(json!({
                "title": "线上活动",
                "activity_list": [{"activity_id": "s1", "activity_name": "第一场", "start_time": 1700000000, "end_time": 1800000000}]
            })),
            "/moat/10086/n/a/csd-activity/collection/detail" => ok(json!({
                "online": true,
                "title": "线上活动",
                "checkin_start_time": 1600000000,
                "checkin_end_time": 1900000000
            })),
            "/moat/10086/n/a/csd-activity/checkin" => ok(json!({
                "action_result": true,
                "checkin_credit": 10
            })),
            "/moat/2001244/n/a/app/interact/lottery/plan_info" => ok(json!({
                "id": "plan-1",
                "name": "盲盒",
                "status": 1,
                "remain_times": 1
            })),
            "/moat/2001244/n/a/app/interact/mystery_box/open" => ok(json!({
                "drawing_id": "d1",
                "prize_id": "pz",
                "show_name": "5 积分",
                "prize_type": "points",
                "issue_status": 0
            })),
            "/moat/2001244/n/a/app/interact/mystery_box/receive" => ok(json!({"issue_status": 1})),
            "/moat/2001244/app/api/mercury/v1/landing-page/boxes" => ok(json!({
                "result": [{"box_code": "b1", "show_name": "落地盒"}]
            })),
            "/moat/2001244/app/api/mercury/v1/landing-page/open-box/batch" => {
                http_body(500, r#"{"result_code":"error","message":"batch down"}"#.to_string())
            }
            "/moat/2001244/app/api/mercury/v1/landing-page/open-box" => ok(json!({
                "box_code": "b1", "show_name": "1 积分", "prize_type": "points"
            })),
            "/moat/2001248/v1/in/group-mystery-box/receive" => ok(json!({
                "is_drew_lottery": false,
                "remain_draw_times": 1,
                "is_received": true
            })),
            _ => ok(json!({})),
        });
        assert_eq!(
            fetch_online_activity_ids(&transport, &job, 3).await.unwrap(),
            vec!["a1".to_string()]
        );
        let registration = fetch_activity_registration(&transport, &job, "col-1")
            .await
            .unwrap();
        assert!(registration.registered);
        assert!(registration.online);
        assert_eq!(registration.scenes.len(), 1);
        let checked = check_in_activity(&transport, &job, "s1").await.unwrap();
        assert!(checked.ok);
        assert!(fetch_mystery_box_plan(&transport, &job, "plan-1")
            .await
            .unwrap()
            .is_ok());
        let summary = open_mystery_box_plan(&transport, &job, "plan-1")
            .await
            .unwrap();
        assert_eq!(summary.stopped, "done");
        assert_eq!(summary.opened.len(), 1);
        let boxes = fetch_landing_boxes(&transport, &job).await.unwrap();
        let opened = open_landing_boxes(&transport, &job, &boxes).await;
        assert!(opened[0].opened);
        let link = parse_group_box_link("g1:123:p1").unwrap();
        assert!(receive_group_box(&transport, &job, &link).await.unwrap().ok);

        let requests = transport.requests();
        assert!(requests
            .iter()
            .any(|request| request.url.path() == "/moat/10086/n/a/csd-activity/collection/detail"));
        assert!(requests
            .iter()
            .any(|request| request.url.path() == "/moat/2001248/v1/in/group-mystery-box/receive"));
        for request in &requests {
            assert_eq!(
                request.headers.get("Authorization").map(String::as_str),
                Some("Bearer tok_session_old_1234567890"),
                "route {}",
                request.url.path()
            );
            assert!(!request
                .headers
                .keys()
                .any(|key| key.eq_ignore_ascii_case("cookie")));
        }
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn fetch_log_reports_the_welfare_run() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let f = ws_fixture("");
        std::fs::write(
            f.base.join("fetch-log.json"),
            json!([{"id": "1", "at": 7, "slot": "welfare", "level": "success", "message": "福利 · x", "detail": null}])
                .to_string(),
        )
        .unwrap();
        let flags = nio_mated::workspace::triggers();
        flags.welfare_running.store(true, Ordering::SeqCst);
        flags.welfare_next_at.store(1_234_567, Ordering::SeqCst);
        *flags.welfare_schedule_detail.lock().unwrap() =
            Some("每 30 分钟检查签到与福利任务".to_string());
        let res = f.ws.serve(get_req("/api/fetch-log")).await;
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(body["logCount"], 1);
        assert_eq!(body["logLimit"], 500);
        assert_eq!(body["logs"][0]["message"], "福利 · x");
        assert_eq!(body["running"]["welfare"], true);
        assert_eq!(body["running"]["all"], true);
        assert_eq!(body["schedule"]["welfare"]["nextAt"], 1_234_567);
        assert_eq!(body["schedule"]["welfare"]["intervalSec"], 1800);
        assert_eq!(
            body["schedule"]["welfare"]["detail"],
            "每 30 分钟检查签到与福利任务"
        );
        flags.welfare_running.store(false, Ordering::SeqCst);
        flags.welfare_next_at.store(0, Ordering::SeqCst);
        *flags.welfare_schedule_detail.lock().unwrap() = None;
        drop(f);
        drop(_guard);
    });
}

#[test]
fn vehicle_config_save_wakes_rust_welfare_scheduler() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let f = ws_fixture("");
        let flags = nio_mated::workspace::triggers();
        flags.welfare.store(false, Ordering::SeqCst);
        flags.welfare_pending.lock().unwrap().clear();
        // Each switch is saved on its own. A check that has not started covers them all.
        for key in ["NIO_WELFARE_AUTO_CLAIM", "NIO_WELFARE_AUTO_BROWSE"] {
            let res =
                f.ws.serve(WorkspaceRequest {
                    method: "PUT".into(),
                    path: "/api/config/vehicle".into(),
                    query: String::new(),
                    headers: vec![],
                    body: format!(r#"{{"{key}":"1"}}"#).into_bytes(),
                    scope: None,
                })
                .await;
            assert_eq!(res.status, 200);
        }
        assert!(flags.welfare.load(Ordering::SeqCst));
        assert_eq!(flags.welfare_pending.lock().unwrap().len(), 1);
        flags.welfare.store(false, Ordering::SeqCst);
        flags.welfare_pending.lock().unwrap().clear();
        drop(f);
        drop(_guard);
    });
}

// ---------------------------------------------------------------- loopback server

type ServerHandler = dyn Fn(usize, &str) -> (u16, String) + Send + Sync + 'static;

async fn read_request(socket: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    loop {
        let n = socket.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..pos]).to_string();
            let length = head
                .lines()
                .find_map(|line| {
                    let lower = line.to_ascii_lowercase();
                    lower
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                })
                .unwrap_or(0);
            if buf.len() >= pos + 4 + length {
                break;
            }
        }
    }
    String::from_utf8_lossy(&buf).to_string()
}

async fn spawn_server(
    expected: usize,
    handler: impl Fn(usize, &str) -> (u16, String) + Send + Sync + 'static,
) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let captured_clone = captured.clone();
    let handler: Arc<ServerHandler> = Arc::new(handler);
    let handle = tokio::spawn(async move {
        for idx in 0..expected {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let request = read_request(&mut socket).await;
            captured_clone.lock().unwrap().push(request.clone());
            let (status, body) = handler(idx, &request);
            let response = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    (
        format!("http://127.0.0.1:{}", addr.port()),
        captured,
        handle,
    )
}

#[tokio::test]
async fn mystery_box_fingerprint_comes_from_the_desktop_app() {
    use std::io::{BufRead, BufReader, Write};
    let root = temp_root("mystery-desktop");
    // Socket paths have to be short.
    let socket = PathBuf::from(format!("/tmp/nio-fp-{}.sock", std::process::id()));
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let desktop = std::thread::spawn(move || {
        let answers = [r#"{"blackbox":"bb-1"}"#, r#"{"blackbox":"bb-2"}"#];
        answers.map(|answer| {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            writeln!(stream, "{answer}").unwrap();
            serde_json::from_str::<Value>(&line).unwrap()
        })
    });
    let mut job = env_job(
        &root,
        &[
            ("NIO_CHECKIN_ACCESS_TOKEN", "tok_welfare_1234567890"),
            ("NIO_DESKTOP_FINGERPRINT_SOCKET", socket.to_str().unwrap()),
        ],
        1_767_225_600_000,
    );
    job.sleep = Some(Arc::new(|_| Box::pin(async {})));
    let transport = MockTransport::new(|request, _| match request.url.path() {
        "/moat/2001244/n/a/app/interact/lottery/plan_info" => ok(json!({
            "id": "plan-1", "name": "盲盒", "status": 1, "remain_times": 1
        })),
        "/moat/2001244/n/a/app/interact/mystery_box/open" => ok(json!({
            "drawing_id": "d1", "prize_id": "pz", "show_name": "5 积分",
            "prize_type": "points", "issue_status": 0
        })),
        "/moat/2001244/n/a/app/interact/mystery_box/receive" => ok(json!({"issue_status": 1})),
        _ => ok(json!({})),
    });
    let summary = open_mystery_box_plan(&transport, &job, "plan-1")
        .await
        .unwrap();
    assert_eq!(summary.stopped, "done");
    let open = transport
        .requests()
        .into_iter()
        .find(|request| request.url.path().ends_with("/mystery_box/open"))
        .unwrap();
    assert_eq!(
        open.headers.get("Black-Box").map(String::as_str),
        Some("bb-1")
    );

    // A second box asks the desktop socket again for a fresh fingerprint.
    let second_summary = open_mystery_box_plan(&transport, &job, "plan-2")
        .await
        .unwrap();
    assert_eq!(second_summary.stopped, "done");
    let opens: Vec<_> = transport
        .requests()
        .into_iter()
        .filter(|request| request.url.path().ends_with("/mystery_box/open"))
        .collect();
    assert_eq!(
        opens
            .last()
            .unwrap()
            .headers
            .get("Black-Box")
            .map(String::as_str),
        Some("bb-2")
    );
    let [first, second] = desktop.join().unwrap();
    assert_eq!(first["token"], "tok_welfare_1234567890");
    assert_eq!(first["user_agent"], nio_mated::login::LOGIN_USER_AGENT);
    let page = first["page"].as_str().unwrap();
    assert!(page.ends_with("/lottery_page?drawing_task_id=plan-1&is_nav_show=false&wv=lg"));
    assert!(second["page"].as_str().unwrap().contains("plan-2"));
    std::fs::remove_file(socket).unwrap();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn welfare_status_reads_cards_progress_and_benefit_tasks_read_only() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("welfare-status-readonly");
        let transport = MockTransport::new(|request, _| match request.url.path() {
            "/moat/10086/n/c/award/v2/square" => ok(base_square_data(false)),
            "/moat/10086/n/a/app/bs/csd-task/in/v2/welfare/task/in_progress"
                if request.url.query().unwrap_or("").contains("business_type=7") => ok(json!([
                    {"id": "p-1", "name": "分享海报A", "step_status": 0, "link": "https://app.nio.com/poster?posterId=2137918487972151298"},
                    {"id": "l-0", "name": "了解场站接送服务", "step_status": 0, "link": "https://generallayout.nio.com/module_10111/landingPage?pageCode=P202611259F6B0D9B"},
                    {"id": "l-1", "name": "了解驾享", "step_status": 1, "record_id": "rec-l1", "link": "https://generallayout.nio.com/module_10111/landingPage?pageCode=P2026101434E1472D&ruleName=r"},
                    {"id": "sign", "name": "日签卡任务", "step_status": 2, "record_status": 0, "record_id": "rec-s1"},
                    {"id": "sign", "name": "日签卡任务", "step_status": 2, "record_status": 0, "record_id": "rec-s2"}
                ])),
            "/moat/10086/n/a/app/bs/csd-task/in/v2/page" => ok(json!({"items": [], "has_more": false})),
            "/moat/10086/n/a/csd_community/h5/community/joined" => ok(json!({"communities": []})),
            _ => (snapshot_transport().handler)(request, 0),
        });
        // All auto switches are off: status must still be read, with zero write requests.
        let job = env_job(&root, &[("NIO_CHECKIN_ACCESS_TOKEN", "tok_welfare_1234567890")], 1_767_225_600_000);
        let snap = fetch_welfare_snapshot_with(&transport, &job, job.now).await.unwrap();
        assert_eq!(snap.exchange_card.unwrap().total, 1);
        assert_eq!(snap.square_tasks.len(), 3);
        assert_eq!(snap.square_tasks[0].today_done, Some(false));
        assert_eq!(snap.square_tasks[0].progress.as_ref().unwrap().finished, Some(2));
        assert_eq!(snap.square_tasks[0].progress.as_ref().unwrap().total, Some(30));
        assert_eq!(snap.square_tasks[2].status_label, "可领取");
        assert_eq!(snap.benefit_tasks.len(), 5);
        assert_eq!(snap.benefit_tasks[3].status_label, "已达成");
        assert!(!snap.benefit_tasks[3].claimable);
        assert!(transport.requests().iter().all(|r| r.method == "GET"));
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn welfare_auto_run_completes_benefit_events_and_the_visit_to_the_mall() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    rt.block_on(async {
        let root = temp_root("welfare-run-benefits");
        let state = std::sync::Arc::new(Mutex::new((false, Vec::<Value>::new())));
        let transport = MockTransport::new({
            let state = state.clone();
            move |request, _| {
                let path = request.url.path();
                let query = request.url.query().unwrap_or("");
                let body = request.body.as_deref().unwrap_or("");
                let body_json: Value = serde_json::from_str(body).unwrap_or(Value::Null);
                match path {
                    "/moat/10086/n/c/award/v2/square" => {
                        let life_done = state.lock().unwrap().0;
                        ok(base_square_data(life_done))
                    }
                    "/moat/10086/n/a/app/bs/csd-task/in/v2/welfare/task/in_progress"
                        if query.contains("business_type=7") => ok(json!([
                            {"id": "p-1", "name": "分享海报A", "step_status": 0, "link": "https://app.nio.com/poster?posterId=2137918487972151298"},
                            {"id": "l-0", "name": "未领落地页", "step_status": 0, "link": "https://generallayout.nio.com/module_10111/landingPage?pageCode=PAGE_ZERO"},
                            {"id": "l-1", "name": "已领落地页", "step_status": 1, "record_id": "rec-l1", "link": "https://generallayout.nio.com/module_10111/landingPage?pageCode=PAGE_ONE&ruleName=r"},
                            {"id": "biz", "name": "完成1次充电", "step_status": 0, "link": "nio://service/charge_map"},
                            {"id": "sign", "name": "日签卡任务", "step_status": 2, "record_status": 0, "record_id": "rec-sign"}
                        ])),
                    "/moat/10086/n/a/app/bs/csd-task/in/v2/task/draw" => {
                        let tid = body_json["task_id"].as_str().unwrap_or("").to_string();
                        let rec = format!("rec-{tid}");
                        ok(json!(rec))
                    }
                    "/moat/10086/n/c/app/event/sync" => {
                        state.lock().unwrap().1.push(body_json.clone());
                        ok(json!({}))
                    }
                    "/moat/10086/n/a/app/bs/csd-task/in/v2/welfare/task/schedule" => {
                        let ids = body_json["task_record_ids"].as_array().cloned().unwrap_or_default();
                        let events = state.lock().unwrap().1.clone();
                        let rows: Vec<Value> = ids.iter().map(|id| {
                            let rid = id.as_str().unwrap_or("").to_string();
                            // Simulate server counting progress once matching event arrives.
                            let done = if rid == "rec-p-1" {
                                events.iter().any(|e| e["scene_code"] == "share_poster")
                            } else if rid == "rec-l-0" || rid == "rec-l1" {
                                let page = if rid == "rec-l1" { "PAGE_ONE" } else { "PAGE_ZERO" };
                                events.iter().any(|e| e["biz_data"]["content_id"] == page)
                            } else { false };
                            json!({"record_id": rid, "times": 1, "finished_times": if done { 1 } else { 0 }})
                        }).collect();
                        ok(json!(rows))
                    }
                    "/moat/10086/n/a/csd-page/recommendation/detail/area" => ok(json!({
                        "feed_list": [{"resource_id": "TG20260423000145", "resource_type": "recommend_product"}]
                    })),
                    "/moat/10086/c/award_cn/checkin" if body.contains("event=life_view") => {
                        state.lock().unwrap().0 = true;
                        ok(json!({"checked_in": true, "tip": "已连续签到 3 天"}))
                    }
                    "/moat/10086/n/a/gameplay/v1/moc/checkin_activity/reward/pending" => {
                        ok(json!({"log_ids": ["log-1", "log-2"]}))
                    }
                    "/moat/10086/n/a/gameplay/v1/moc/checkin_activity/reward/ack" => ok(json!({})),
                    "/moat/10086/n/a/app/bs/csd-task/in/v2/page" => ok(json!({"items": [], "has_more": false})),
            "/moat/10086/n/a/csd_community/h5/community/joined" => ok(json!({"communities": []})),
            _ => (snapshot_transport().handler)(request, 0),
                }
            }
        });
        let now = 1_767_225_600_000i64; // 2026-01-01 CST? local_day_key handles month range
        let job = env_job(
            &root,
            &[
                ("NIO_CHECKIN_ACCESS_TOKEN", "tok_welfare_1234567890"),
                ("NIO_WELFARE_AUTO_BROWSE", "1"),
                ("NIO_WELFARE_AUTO_DAILY", "1"),
            ],
            now,
        );
        let mut job = job;
        job.sleep = Some(std::sync::Arc::new(|_| Box::pin(async {})));
        let snap = run_welfare_once_with(&job, &transport).await.unwrap();
        assert_eq!(snap.error, None, "unexpected errors in snapshot: {:?}", snap.error);

        let reqs = transport.requests();
        let draws: Vec<String> = reqs
            .iter()
            .filter(|r| r.url.path().ends_with("/task/draw"))
            .map(|r| {
                let v: Value = serde_json::from_str(r.body.as_deref().unwrap()).unwrap();
                v["task_id"].as_str().unwrap().to_string()
            })
            .collect();
        assert_eq!(draws, vec!["p-1".to_string(), "l-0".to_string()], "draw poster st=0 and undrawn landing st=0 only");

        let scene_kinds: Vec<String> = state
            .lock()
            .unwrap()
            .1
            .iter()
            .map(|e| e["scene_code"].as_str().unwrap_or("").to_string())
            .collect();
        assert_eq!(scene_kinds, vec!["share_poster", "general_layout", "general_layout"]);

        // Daily point check-in is NOT submitted by welfare run.
        assert!(!reqs.iter().any(|r| r.url.path().ends_with("/award/v2/checkin")));
        // No award/receive for non-award_type schedule tasks.
        assert!(!reqs.iter().any(|r| r.url.path().ends_with("/award/receive")));

        // life_view form uses resource from recommendation feed.
        let life_form = reqs
            .iter()
            .find(|r| r.body.as_deref().unwrap_or("").contains("event=life_view"))
            .expect("life_view form sent");
        assert!(life_form.body.as_deref().unwrap().contains("resource_id=TG20260423000145"));

        // The cards of the days belong to the check-in.
        assert!(!reqs.iter().any(|r| r.url.path().ends_with("/card/claim")));

        // Reward popup acknowledged.
        assert!(reqs.iter().any(|r| r.url.path().ends_with("/reward/ack")));

        // Final refreshed snapshot reflects life_view now checked in today.
        assert_eq!(snap.square_tasks[0].today_done, Some(true));
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn life_view_skipped_when_done_and_uncompleted_benefits_are_capped() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    rt.block_on(async {
        // Part 1: life_view already done today -> no life_view write calls.
        let root1 = temp_root("welfare-life-skip");
        let transport1 = MockTransport::new(|request, _| match request.url.path() {
            "/moat/10086/n/c/award/v2/square" => ok(base_square_data(true)),
            "/moat/10086/n/a/app/bs/csd-task/in/v2/page" => {
                ok(json!({"items": [], "has_more": false}))
            }
            "/moat/10086/n/a/csd_community/h5/community/joined" => ok(json!({"communities": []})),
            _ => (snapshot_transport().handler)(request, 0),
        });
        let job1 = env_job(
            &root1,
            &[
                ("NIO_CHECKIN_ACCESS_TOKEN", "tok_welfare_1234567890"),
                ("NIO_WELFARE_AUTO_DAILY", "1"),
            ],
            1_767_225_600_000,
        );
        run_welfare_once_with(&job1, &transport1).await.unwrap();
        let reqs1 = transport1.requests();
        assert!(!reqs1
            .iter()
            .any(|r| r.url.path() == "/moat/10086/c/award_cn/checkin"));
        assert!(!reqs1.iter().any(|r| r.url.path().ends_with("/re-checkin")));
        assert!(!reqs1.iter().any(|r| r.url.path().ends_with("/detail/area")));

        // Part 2: benefit task never progresses -> honest error and max 2 draw attempts across 3 runs.
        let root2 = temp_root("welfare-stuck-cap");
        let draws = std::sync::Arc::new(AtomicUsize::new(0));
        let transport2 = MockTransport::new({
            let draws = draws.clone();
            move |request, _| {
                let path = request.url.path();
                if path.ends_with("/task/draw") {
                    draws.fetch_add(1, Ordering::SeqCst);
                    return ok(json!("rec-stuck"));
                }
                if path == "/moat/10086/n/a/app/bs/csd-task/in/v2/welfare/task/in_progress"
                    && request
                        .url
                        .query()
                        .unwrap_or("")
                        .contains("business_type=7")
                {
                    return ok(json!([{
                        "id": "stuck-1", "name": "卡住的海报", "step_status": 0,
                        "link": "https://app.nio.com/poster?posterId=2137918487972151298"
                    }]));
                }
                if path.ends_with("/welfare/task/schedule") {
                    return ok(
                        json!([{"record_id": "rec-stuck", "times": 1, "finished_times": 0}]),
                    );
                }
                if path.ends_with("/csd-task/in/v2/page") {
                    return ok(json!({"items": [], "has_more": false}));
                }
                if path.ends_with("/community/joined") {
                    return ok(json!({"communities": []}));
                }
                (snapshot_transport().handler)(request, 0)
            }
        });
        for run in 0..3 {
            let job2 = env_job(
                &root2,
                &[
                    ("NIO_CHECKIN_ACCESS_TOKEN", "tok_welfare_1234567890"),
                    ("NIO_WELFARE_AUTO_BROWSE", "1"),
                ],
                1_767_225_600_000 + run * 7 * 3_600_000,
            );
            // Avoid hitting the flight mutex leftover and reuse sleep-less job each run.
            run_welfare_once_with(&job2, &transport2).await.unwrap();
        }
        assert_eq!(
            draws.load(Ordering::SeqCst),
            2,
            "stuck task must not be retried forever"
        );
        std::fs::remove_dir_all(root1).unwrap();
        std::fs::remove_dir_all(root2).unwrap();
    });
}

/// Two boxes: the prize of the first one cannot be fetched at first, the second cannot be opened.
#[test]
fn a_prize_that_could_not_be_fetched_is_asked_for_again() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let root = temp_root("prize-later");
    let hour = 3_600_000;
    let check = |now: i64, works: bool| {
        let switches = [
            ("NIO_CHECKIN_ACCESS_TOKEN", "tok_welfare_1234567890"),
            ("NIO_MYSTERY_BOX_AUTO_OPEN", "1"),
            ("NIO_MYSTERY_BOX_BLACKBOX", "made-up-box"),
        ];
        let mut job = env_job(&root, &switches, now);
        job.sleep = Some(Arc::new(|_| Box::pin(async {})));
        let opened = AtomicUsize::new(0);
        let transport = MockTransport::new(move |request, _| match request.url.path() {
            "/moat/2001244/n/a/app/interact/lottery/plan_info" => ok(json!({
                "id": "plan-1", "name": "盲盒", "status": 1, "remain_times": if works { 0 } else { 2 },
            })),
            "/moat/2001244/n/a/app/interact/mystery_box/open" => {
                match opened.fetch_add(1, Ordering::SeqCst) {
                    0 => ok(json!({
                        "drawing_id": "d1", "prize_id": "pz", "show_name": "5 积分",
                        "prize_type": "points", "issue_status": 0,
                    })),
                    _ => http_body(502, "bad gateway".into()),
                }
            }
            "/moat/2001244/n/a/app/interact/mystery_box/receive" if works => {
                ok(json!({"issue_status": 1}))
            }
            "/moat/2001244/n/a/app/interact/mystery_box/receive" => {
                http_body(502, "bad gateway".into())
            }
            path if path.ends_with("/task_event/list") || path.contains("/event/list") => {
                ok(json!([]))
            }
            _ => ok(json!({"items": [{
                "id": "box-task", "business_type": 1, "award_type": "lottery", "award_id": "plan-1",
                "award_name": "盲盒", "name": "盲盒", "record_id": "r1", "record_status": 1,
                "step_status": 3,
            }]})),
        });
        let snapshot = rt
            .block_on(run_welfare_once_with(&job, &transport))
            .unwrap();
        let fetched = |r: &HttpRequest| r.url.path().ends_with("/mystery_box/receive");
        let asked = transport.requests().iter().filter(|r| fetched(r)).count();
        (snapshot.auto, asked)
    };
    let start = 1_800_000_000_000;
    let (auto, asked) = check(start, false);
    assert_eq!(asked, 1);
    assert_eq!(auto.opened_boxes.len(), 1, "the box is open and is kept");
    assert_eq!(auto.opened_boxes[0].prize, "5 积分");
    assert!(!auto.opened_boxes[0].received);
    assert_eq!(auto.pending_prizes["d1"].tries, 1);

    let (auto, asked) = check(start + hour, true);
    assert_eq!(asked, 0, "not right away");
    assert_eq!(auto.pending_prizes["d1"].tries, 1);

    let (auto, asked) = check(start + 7 * hour, true);
    assert_eq!(asked, 1);
    assert!(auto.opened_boxes[0].received);
    assert!(auto.pending_prizes.is_empty());

    let (_, asked) = check(start + 14 * hour, true);
    assert_eq!(asked, 0, "only until it is there");
    std::fs::remove_dir_all(root).unwrap();
}

/// One check this long after nine in the morning in Shanghai, against answers that `reply` changes:
/// what was written to NIO, and what is saved.
async fn check_at(
    root: &Path,
    switches: &[(&str, &str)],
    minutes: i64,
    reply: impl Fn(&HttpRequest) -> Option<HttpResponse> + Send + Sync + 'static,
) -> (Vec<String>, Value) {
    let mut env = vec![
        ("NIO_CHECKIN_ACCESS_TOKEN", "tok_welfare_1234567890"),
        ("NIO_MYSTERY_BOX_BLACKBOX", "made-up-box"),
    ];
    env.extend(switches);
    let mut job = env_job(root, &env, 1_798_765_200_000 + minutes * 60_000);
    job.sleep = Some(Arc::new(|_| Box::pin(async {})));
    let transport = MockTransport::new(move |request, _| {
        let path = request.url.path();
        reply(request).unwrap_or_else(|| match path {
            "/moat/10086/n/a/app/bs/csd-task/in/v2/page" => ok(json!({"items": []})),
            "/moat/10086/n/a/csd_community/h5/community/joined" => ok(json!({"communities": []})),
            _ if path.ends_with("/welfare/task/in_progress") => ok(json!([])),
            _ => (snapshot_transport().handler)(request, 0),
        })
    });
    let _ = run_welfare_once_with(&job, &transport).await;
    let written = transport.requests().into_iter();
    let written = written.filter(|request| request.method == "POST");
    let sent = written.map(|request| request.url.path().to_string());
    let saved = read_json(&root.join("data/welfare.json"))["snapshot"].take();
    (sent.collect(), saved)
}

/// A check every half hour, see [`check_at`].
async fn checks(
    tag: &str,
    switches: &[(&str, &str)],
    times: i64,
    reply: impl Fn(&HttpRequest) -> Option<HttpResponse> + Send + Sync + Clone + 'static,
) -> (Vec<String>, Value) {
    checks_every(30, tag, switches, times, reply).await
}

async fn checks_every(
    minutes: i64,
    tag: &str,
    switches: &[(&str, &str)],
    times: i64,
    reply: impl Fn(&HttpRequest) -> Option<HttpResponse> + Send + Sync + Clone + 'static,
) -> (Vec<String>, Value) {
    let root = temp_root(tag);
    let (mut sent, mut saved) = (Vec::new(), Value::Null);
    for n in 0..times {
        let (more, now) = check_at(&root, switches, n * minutes, reply.clone()).await;
        sent.extend(more);
        saved = now;
    }
    std::fs::remove_dir_all(root).unwrap();
    (sent, saved)
}

fn count(sent: &[String], end: &str) -> usize {
    sent.iter().filter(|path| path.ends_with(end)).count()
}

const SQUARE: &str = "/moat/10086/n/c/award/v2/square";

#[tokio::test]
async fn the_mall_is_visited_only_when_nio_says_it_was_not() {
    let _guard = test_lock().lock().await;
    let daily = [("NIO_WELFARE_AUTO_DAILY", "1")];
    let feed = json!({"feed_list": [{"resource_id": "TG1", "resource_type": "recommend_product"}]});
    let square = |today: Value| {
        // Another task that has the same mark comes first.
        let other = json!({"task_id": "0", "task_name": "另一个打卡任务",
            "records": [{"step_status": 1, "schedules": [{"times": 7, "finished_times": 1, "today_check_in": false}]}]});
        let mut data = base_square_data(false);
        data["task_page"]["task_list"][0]["records"][0]["schedules"][0]["today_check_in"] = today;
        let list = data["task_page"]["task_list"].as_array_mut().unwrap();
        list.insert(0, other);
        data
    };
    let answer = move |square: Option<Value>, refused: bool| {
        let feed = feed.clone();
        move |request: &HttpRequest| match request.url.path() {
            SQUARE => Some(match &square {
                Some(square) => ok(square.clone()),
                None => http_body(502, "bad gateway".into()),
            }),
            path if path.ends_with("/detail/area") => Some(ok(feed.clone())),
            "/moat/10086/c/award_cn/checkin" if refused => Some(http_body(
                200,
                json!({"result_code": "repeat_checkin", "display_msg": "今天已签到"}).to_string(),
            )),
            "/moat/10086/c/award_cn/checkin" => Some(ok(json!({}))),
            _ => None,
        }
    };
    let visits = async |tag: &str, square: Option<Value>, refused: bool| {
        let (sent, saved) = checks(tag, &daily, 20, answer(square, refused)).await;
        assert_eq!(count(&sent, "/re-checkin"), 0, "may use up a make-up card");
        (count(&sent, "/award_cn/checkin"), saved)
    };
    // Already there, not said, or not read: nothing may be sent.
    assert_eq!(
        visits("mall-done", Some(square(json!(true))), false)
            .await
            .0,
        0
    );
    assert_eq!(
        visits("mall-unsaid", Some(square(Value::Null)), false)
            .await
            .0,
        0
    );
    let (sent, saved) = visits("mall-unread", None, false).await;
    assert_eq!(sent, 0);
    assert_eq!(
        saved["exchangeCard"],
        Value::Null,
        "not known, and not none"
    );
    // NIO refuses, or takes it and does not count it: three times a day at most, hours apart.
    let missing = || Some(square(json!(false)));
    let (sent, saved) = visits("mall-refused", missing(), true).await;
    assert_eq!(sent, 3);
    assert!(
        saved["auto"]["lastAction"].is_null(),
        "not reported as done"
    );
    assert_eq!(visits("mall-uncounted", missing(), false).await.0, 3);
}

#[tokio::test]
async fn what_nio_refuses_is_not_asked_for_all_day() {
    let _guard = test_lock().lock().await;
    let switches = [
        ("NIO_WELFARE_AUTO_BROWSE", "1"),
        ("NIO_GROUP_BOX_AUTO_RECEIVE", "1"),
        (
            "NIO_GROUP_BOX_LINKS",
            "https://app.nio.com/box?group_id=g1&mystery_box_instance_id=123456789012&drawing_task_id=p1",
        ),
    ];
    let refused = || {
        let text = json!({"result_code": "not_available", "message": "任务已失效"}).to_string();
        Some(http_body(200, text))
    };
    let (sent, _) = checks("refused", &switches, 24, move |request| {
        let path = request.url.path();
        match path {
            "/moat/10086/n/a/app/bs/csd-task/in/v2/page" => Some(ok(json!({"items": [{
                "id": "c1", "name": "浏览推文", "start_time": 1_700_000_000,
                "link": "https://app.nio.com/content?id=77&type=article",
            }]}))),
            _ if path.ends_with("/v2/detail") => Some(ok(json!({"id": "c1", "name": "浏览推文"}))),
            _ if path.ends_with("/task/draw") => refused(),
            _ if path.ends_with("/group-mystery-box/receive") => refused(),
            _ => None,
        }
    })
    .await;
    // Twelve hours: once, and once more after six.
    assert_eq!(count(&sent, "/task/draw"), 2);
    assert_eq!(count(&sent, "/group-mystery-box/receive"), 2);
}

#[tokio::test]
async fn a_finished_benefit_task_with_a_reward_is_claimed() {
    let _guard = test_lock().lock().await;
    let of_benefits = |request: &HttpRequest| {
        let query = request
            .url
            .query()
            .unwrap_or("")
            .contains("business_type=7");
        query && request.url.path().ends_with("/welfare/task/in_progress")
    };
    let reply = move |request: &HttpRequest| {
        if of_benefits(request) {
            return Some(ok(json!([
                {"id": "sign", "name": "日签卡任务", "step_status": 2, "record_status": 0, "record_id": "rs"},
                {"id": "share", "name": "分享海报", "award_type": "credit", "award_name": "5 积分",
                 "step_status": 2, "record_status": 0, "record_id": "r5"},
            ])));
        }
        let claims = request.url.path().ends_with("/award/receive");
        claims.then(|| ok(json!({})))
    };
    let (sent, saved) = checks("benefit-off", &[], 1, reply).await;
    assert_eq!(count(&sent, "/award/receive"), 0);
    let shown = saved["claimable"].as_array().unwrap();
    assert_eq!(shown.len(), 1, "the sign cards are claimed elsewhere");
    assert_eq!(shown[0]["reward"], "5 积分");
    let on = [("NIO_WELFARE_AUTO_CLAIM", "1")];
    let (sent, _) = checks("benefit-on", &on, 3, reply).await;
    assert_eq!(count(&sent, "/award/receive"), 1);
}

/// One share of three does not finish the task, and a report that failed is sent again.
#[tokio::test]
async fn a_poster_is_shared_again_after_a_report_that_failed() {
    let _guard = test_lock().lock().await;
    let on = [("NIO_WELFARE_AUTO_BROWSE", "1")];
    let drawn = Arc::new(AtomicUsize::new(0));
    let reports = Arc::new(AtomicUsize::new(0));
    let reply = {
        let (drawn, reports) = (drawn.clone(), reports.clone());
        move |request: &HttpRequest| {
            let path = request.url.path();
            let query = request.url.query().unwrap_or("");
            let step = drawn.load(Ordering::SeqCst).min(1);
            match path {
                _ if path.ends_with("/welfare/task/in_progress") && query.contains("=7") => {
                    Some(ok(json!([{
                        "id": "p1", "name": "分享海报", "step_status": step,
                        "record_id": if step == 1 { json!("rp") } else { Value::Null },
                        "link": "https://app.nio.com/poster?posterId=42",
                    }])))
                }
                _ if path.ends_with("/task/draw") => {
                    drawn.fetch_add(1, Ordering::SeqCst);
                    Some(ok(json!("rp")))
                }
                _ if path.ends_with("/event/sync") => {
                    Some(match reports.fetch_add(1, Ordering::SeqCst) {
                        0 => http_body(502, "bad gateway".into()),
                        _ => ok(json!({})),
                    })
                }
                _ if path.ends_with("/welfare/task/schedule") => Some(ok(json!([
                    {"record_id": "rp", "times": 3, "finished_times": 1}
                ]))),
                _ => None,
            }
        }
    };
    let (sent, saved) = checks("poster", &on, 24, reply).await;
    assert_eq!(count(&sent, "/task/draw"), 1);
    assert_eq!(count(&sent, "/event/sync"), 2);
    assert!(saved["auto"]["lastAction"].is_null(), "1 of 3 is not done");
}

#[tokio::test]
async fn a_check_that_reads_nothing_says_so() {
    let _guard = test_lock().lock().await;
    let root = temp_root("unread");
    let switches = [("NIO_CHECKIN_ACCESS_TOKEN", "tok_welfare_1234567890")];
    let job = env_job(&root, &switches, 1_798_765_200_000);
    run_welfare_once_with(&job, &snapshot_transport())
        .await
        .unwrap();
    let down = MockTransport::new(|_, _| http_body(502, "bad gateway".into()));
    let later = env_job(&root, &switches, 1_798_765_200_000 + 3_600_000);
    assert!(run_welfare_once_with(&later, &down).await.is_err());
    let saved = read_json(&root.join("data/welfare.json"))["snapshot"].take();
    assert_eq!(saved["at"], 1_798_765_200_000_i64, "still from before");
    assert_eq!(saved["checkin"]["continuousDays"], 5);
    let error = saved["error"].as_str().unwrap();
    assert!(error.contains("下面是上次的内容"), "{error}");
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn an_outage_does_not_use_up_the_visits_to_the_mall() {
    let _guard = test_lock().lock().await;
    let root = temp_root("mall-outage");
    let daily = [("NIO_WELFARE_AUTO_DAILY", "1")];
    let works = |works: bool| {
        move |request: &HttpRequest| match request.url.path() {
            SQUARE => {
                // The task of last month is over and says that there was no visit today.
                let mut data = base_square_data(false);
                let over = json!({"task_id": "9", "task_name": "连续浏览惊喜商城30天",
                    "records": [{"step_status": 3, "schedules": [{"today_check_in": true}]}]});
                data["task_page"]["task_list"]
                    .as_array_mut()
                    .unwrap()
                    .insert(0, over);
                Some(ok(data))
            }
            path if path.ends_with("/detail/area") && works => {
                Some(ok(json!({"feed_list": [{"resource_id": "TG1"}]})))
            }
            path if path.ends_with("/detail/area") => Some(http_body(502, "bad gateway".into())),
            _ => None,
        }
    };
    for n in 0..5 {
        let (sent, _) = check_at(&root, &daily, n * 30, works(false)).await;
        assert_eq!(count(&sent, "/award_cn/checkin"), 0);
    }
    let (sent, _) = check_at(&root, &daily, 150, works(true)).await;
    assert_eq!(count(&sent, "/award_cn/checkin"), 1);
    let (sent, saved) = check_at(&root, &daily, 180, works(true)).await;
    assert_eq!(count(&sent, "/award_cn/checkin"), 0, "three hours apart");
    let error = saved["error"].as_str().unwrap();
    assert!(error.contains("还没有算上"), "still says why: {error}");
    std::fs::remove_dir_all(root).unwrap();
}

/// Only what was reported is one of the two tries, and a task is left alone until it begins.
#[tokio::test]
async fn an_outage_does_not_use_up_the_tries_of_a_task() {
    let _guard = test_lock().lock().await;
    let root = temp_root("browse-outage");
    let on = [("NIO_WELFARE_AUTO_BROWSE", "1")];
    let begins = 1_798_765_200 + 22 * 3600;
    let reply = |works: bool| {
        move |request: &HttpRequest| {
            let path = request.url.path();
            let query = request.url.query().unwrap_or("");
            match path {
                "/moat/10086/n/a/app/bs/csd-task/in/v2/page" => Some(ok(json!({"items": [
                    {"id": "c1", "name": "浏览推文", "link": "https://app.nio.com/content?id=77&type=article"},
                    {"id": "c2", "name": "明天开始", "start_time": begins,
                     "link": "https://app.nio.com/content?id=78&type=article"},
                ]}))),
                _ if path.ends_with("/welfare/task/in_progress") && query.contains("=7") => Some(
                    ok(json!([{"id": "p1", "name": "分享海报", "step_status": 0,
                        "link": "https://app.nio.com/poster?posterId=42"}])),
                ),
                _ if path.ends_with("/task/draw") && !works => {
                    Some(http_body(502, "bad gateway".into()))
                }
                _ if path.ends_with("/task/draw") => Some(ok(json!("rp"))),
                _ if path.ends_with("/welfare/task/schedule") => Some(ok(json!([
                    {"record_id": "rp", "times": 1, "finished_times": 0}
                ]))),
                _ if path.ends_with("/v2/detail") && query.contains("c2") => {
                    panic!("has not begun")
                }
                _ if path.ends_with("/v2/detail") => {
                    Some(ok(json!({"id": "c1", "name": "浏览推文"})))
                }
                _ => None,
            }
        }
    };
    for hours in [0, 7, 14] {
        let (sent, _) = check_at(&root, &on, hours * 60, reply(false)).await;
        assert_eq!(count(&sent, "/event/sync"), 0);
        assert_eq!(count(&sent, "/task/draw"), 2, "asked for again");
    }
    let (sent, _) = check_at(&root, &on, 21 * 60, reply(true)).await;
    assert_eq!(count(&sent, "/event/sync"), 2);
    std::fs::remove_dir_all(root).unwrap();
}

/// NIO counts one share at a time; three are wanted.
#[tokio::test]
async fn a_poster_that_wants_three_shares_gets_them() {
    let _guard = test_lock().lock().await;
    let on = [
        ("NIO_WELFARE_AUTO_BROWSE", "1"),
        ("NIO_WELFARE_AUTO_CLAIM", "1"),
    ];
    let shares = Arc::new(AtomicUsize::new(0));
    let reply = {
        let shares = shares.clone();
        move |request: &HttpRequest| {
            let path = request.url.path();
            let query = request.url.query().unwrap_or("");
            let done = shares.load(Ordering::SeqCst);
            match path {
                _ if path.ends_with("/welfare/task/in_progress") && query.contains("=7") => {
                    Some(ok(json!([{
                        "id": "p1", "name": "分享海报", "record_id": "rp", "record_status": 0,
                        "award_type": "credit", "award_name": "5 积分",
                        "step_status": if done >= 3 { 2 } else { 1 },
                        "link": "https://app.nio.com/poster?posterId=42",
                    }])))
                }
                _ if path.ends_with("/event/sync") => {
                    shares.fetch_add(1, Ordering::SeqCst);
                    Some(ok(json!({})))
                }
                _ if path.ends_with("/welfare/task/schedule") => Some(ok(json!([
                    {"record_id": "rp", "times": 3, "finished_times": done}
                ]))),
                _ => None,
            }
        }
    };
    let (sent, saved) = checks("three-shares", &on, 26, reply).await;
    assert_eq!(count(&sent, "/event/sync"), 3);
    // The reward is there right after the last one, and claimed in the same check.
    assert_eq!(count(&sent, "/award/receive"), 1);
    assert_eq!(saved["auto"]["claimedRecordIds"], json!(["rp"]));
    assert!(saved["error"].is_null(), "{}", saved["error"]);
}

/// The reward of a task and a group box are boxes that no list names. What was taken is saved before
/// the boxes are opened, and a box that could not be opened is tried again.
#[tokio::test]
async fn a_box_that_came_with_a_reward_is_opened_later() {
    let _guard = test_lock().lock().await;
    let root = temp_root("box-later");
    let on = [
        ("NIO_WELFARE_AUTO_CLAIM", "1"),
        ("NIO_GROUP_BOX_AUTO_RECEIVE", "1"),
        ("NIO_GROUP_BOX_LINKS", "g1:123456789012:plan-g"),
        ("NIO_MYSTERY_BOX_AUTO_OPEN", "1"),
    ];
    let file = root.join("data/welfare.json");
    let reply = |works: bool, claimed: bool| {
        let file = file.clone();
        move |request: &HttpRequest| {
            let path = request.url.path();
            let query = request.url.query().unwrap_or("");
            match path {
                _ if path.ends_with("/welfare/task/in_progress") && query.contains("=7") => {
                    let task = json!({"id": "share", "name": "分享海报", "award_type": "lottery",
                        "award_id": "plan-t", "award_name": "盲盒", "step_status": 2,
                        "record_status": 0, "record_id": "r5"});
                    Some(ok(if claimed { json!([]) } else { json!([task]) }))
                }
                _ if path.ends_with("/group-mystery-box/receive") => Some(ok(
                    json!({"is_received": true, "is_drew_lottery": false, "remain_draw_times": 1}),
                )),
                _ if path.ends_with("/award/receive") => Some(ok(json!({}))),
                _ if path.ends_with("/lottery/plan_info") => {
                    let auto = read_json(&file)["snapshot"]["auto"].take();
                    assert_eq!(auto["claimedRecordIds"], json!(["r5"]));
                    assert_eq!(auto["receivedGroupBoxes"], json!(["123456789012"]));
                    let plan =
                        json!({"id": "plan", "name": "盲盒", "status": 1, "remain_times": 1});
                    Some(match works {
                        true => ok(plan),
                        false => http_body(502, "bad gateway".into()),
                    })
                }
                _ if path.ends_with("/mystery_box/open") => Some(ok(
                    json!({"prize_id": "pz", "show_name": "5 积分", "prize_type": "points", "issue_status": 1}),
                )),
                _ => None,
            }
        }
    };
    let (_, saved) = check_at(&root, &on, 0, reply(false, false)).await;
    assert_eq!(saved["auto"]["openedBoxes"], json!([]));
    let (_, saved) = check_at(&root, &on, 7 * 60, reply(true, true)).await;
    let opened = saved["auto"]["openedBoxes"].as_array().unwrap();
    let mut plans: Vec<_> = opened.iter().map(|entry| &entry["planId"]).collect();
    plans.sort_by_key(|plan| plan.to_string());
    assert_eq!(plans, ["plan-g", "plan-t"]);
    assert_eq!(saved["auto"]["pendingBoxes"], json!({}), "only once");
    std::fs::remove_dir_all(root).unwrap();
}

/// What fails is not asked for again right away, is told once and stays on the page.
#[tokio::test]
async fn what_failed_is_told_once_and_stays_on_the_page() {
    let _guard = test_lock().lock().await;
    let (notify_url, told, server) =
        spawn_server(20, |_, _| (200, r#"{"ok":true}"#.to_string())).await;
    let on = [
        ("NIO_NOTIFY_WEBHOOK", notify_url.as_str()),
        ("NIO_WELFARE_AUTO_BROWSE", "1"),
        ("NIO_WELFARE_AUTO_DAILY", "1"),
        ("NIO_WELFARE_AUTO_CLAIM", "1"),
        ("NIO_MYSTERY_BOX_AUTO_OPEN", "1"),
        ("NIO_LANDING_BOX_AUTO_OPEN", "1"),
        ("NIO_ACTIVITY_AUTO_CHECKIN", "1"),
        ("NIO_ACTIVITY_IDS", "col-1"),
    ];
    let reply = |request: &HttpRequest| {
        let path = request.url.path();
        let refused = json!({"result_code": "not_available", "message": "任务已失效"}).to_string();
        let down = || Some(http_body(502, "bad gateway".into()));
        match path {
            SQUARE => Some(ok(base_square_data(true))),
            "/moat/10086/n/a/app/bs/csd-task/in/v2/page" => Some(ok(json!({"items": [{
                "id": "c1", "name": "浏览推文", "link": "https://app.nio.com/content?id=77&type=article",
            }]}))),
            _ if path.ends_with("/welfare/task/in_progress") => Some(ok(json!([
                {"id": "t1", "name": "签到任务", "step_status": 2, "record_id": "r1", "record_status": 0},
                {"id": "t2", "name": "盲盒", "step_status": 3, "record_id": "r2", "record_status": 1,
                 "award_type": "lottery", "award_id": "plan-1"},
            ]))),
            _ if path.ends_with("/v2/detail") => Some(ok(json!({"id": "c1", "name": "浏览推文"}))),
            _ if path.ends_with("/task/draw") => Some(http_body(200, refused)),
            _ if path.ends_with("/award/receive") => Some(http_body(200, refused)),
            _ if path.ends_with("/lottery/plan_info") => down(),
            _ if path.ends_with("/reward/pending") => Some(ok(json!({"log_ids": ["l1"]}))),
            _ if path.ends_with("/reward/ack") => down(),
            _ if path.ends_with("/landing-page/boxes") => Some(ok(
                json!({"result": [{"box_code": "b1", "show_name": "落地盒"}]}),
            )),
            _ if path.contains("/landing-page/open-box") => Some(http_body(200, refused)),
            _ if path.ends_with("/collection/my_detail") => Some(ok(json!({"ok": 1}))),
            _ if path.ends_with("/participation/detail") => Some(ok(json!({"activity_list": [
                {"activity_id": "s1", "start_time": 1_700_000_000, "end_time": 1_900_000_000},
            ]}))),
            _ if path.ends_with("/collection/detail") => Some(ok(json!({"online": true}))),
            _ if path.ends_with("/csd-activity/checkin") => down(),
            _ => None,
        }
    };
    // Twelve and a half hours: once, and twice more after six hours each. A task that NIO refuses to
    // begin is given up after two.
    let (sent, saved) = checks("told-once", &on, 25, reply).await;
    for (asked, times) in [
        ("/task/draw", 2),
        ("/award/receive", 3),
        ("/reward/ack", 3),
        ("/landing-page/open-box", 3),
        ("/csd-activity/checkin", 3),
    ] {
        assert_eq!(count(&sent, asked), times, "{asked}");
    }
    let root = temp_root("told-page");
    for minutes in [0, 30] {
        let (_, saved) = check_at(&root, &on[1..], minutes, reply).await;
        let error = saved["error"].as_str().unwrap();
        for part in [
            "浏览推文",
            "签到任务",
            "开盒",
            "奖励弹窗",
            "落地页盲盒",
            "活动签到",
        ] {
            assert!(
                error.contains(part),
                "{part} after {minutes} minutes: {error}"
            );
        }
    }
    assert!(saved["auto"]["lastAction"].is_string());
    std::fs::remove_dir_all(root).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let told = told.lock().unwrap().clone();
    let times = |text: &str| told.iter().filter(|request| request.contains(text)).count();
    assert_eq!(times("浏览任务自动完成失败"), 1);
    assert_eq!(times("福利自动领奖失败"), 1);
    assert_eq!(times("盲盒自动开启失败"), 1);
    server.abort();
}

/// The check-in of an event can close before the event itself begins. Nothing is sent before it
/// opens, because a refusal would keep it from being sent in time.
#[tokio::test]
async fn an_activity_is_checked_in_while_its_check_in_is_open() {
    let _guard = test_lock().lock().await;
    let on = [
        ("NIO_ACTIVITY_AUTO_CHECKIN", "1"),
        ("NIO_ACTIVITY_IDS", "col-1"),
    ];
    let hour = |hours: i64| 1_798_765_200 + hours * 3600;
    let first = async |tag: &str, opens: Option<i64>, closes: Option<i64>, begins: i64| {
        let root = temp_root(tag);
        let mut at = None;
        for hours in 0..8 {
            let reply = move |request: &HttpRequest| match request.url.path() {
                path if path.ends_with("/collection/my_detail") => Some(ok(json!({"ok": 1}))),
                path if path.ends_with("/participation/detail") => {
                    Some(ok(json!({"activity_list": [
                        {"activity_id": "s1", "start_time": begins, "end_time": begins + 7200},
                    ]})))
                }
                path if path.ends_with("/collection/detail") => Some(ok(json!({
                    "online": true, "checkin_start_time": opens, "checkin_end_time": closes,
                }))),
                path if path.ends_with("/csd-activity/checkin") => {
                    Some(ok(json!({"action_result": true})))
                }
                _ => None,
            };
            let (sent, _) = check_at(&root, &on, hours * 60 + 1, reply).await;
            if count(&sent, "/csd-activity/checkin") > 0 {
                at = at.or(Some(hours));
            }
        }
        std::fs::remove_dir_all(root).unwrap();
        at
    };
    let window = (Some(hour(2)), Some(hour(4)));
    assert_eq!(
        first("activity-early", window.0, window.1, hour(5)).await,
        Some(2)
    );
    assert_eq!(first("activity-plain", None, None, hour(3)).await, Some(3));
}

#[tokio::test]
async fn what_could_not_be_read_stays_as_it_was() {
    let _guard = test_lock().lock().await;
    let root = temp_root("partly");
    let tasks = |request: &HttpRequest| {
        request
            .url
            .path()
            .ends_with("/welfare/task/in_progress")
            .then(|| (snapshot_transport().handler)(request, 0))
    };
    check_at(&root, &[], 0, tasks).await;
    let (_, saved) = check_at(&root, &[], 30, move |request| {
        let path = request.url.path();
        let read = path.ends_with("/completed/page") || path.ends_with("/reward/config");
        (!read).then(|| http_body(502, "bad gateway".into()))
    })
    .await;
    assert_eq!(saved["checkin"]["continuousDays"], 5);
    assert_eq!(saved["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(saved["claimable"][0]["recordId"], "r1");
    assert_eq!(saved["exchangeCard"]["total"], 3);
    assert_eq!(saved["squareTasks"].as_array().unwrap().len(), 3);
    let error = saved["error"].as_str().unwrap();
    assert!(error.contains("没有读到的部分是上次的内容"), "{error}");
    let log = read_json(&root.join("data/fetch-log.json"));
    let last = log.as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["level"], "error");
    assert!(last["message"]
        .as_str()
        .unwrap()
        .contains("有些内容没有读到"));

    // What is about today does not count for tomorrow.
    let (_, saved) = check_at(&root, &[], 24 * 60, |request| {
        let read = request.url.path().ends_with("/completed/page");
        (!read).then(|| http_body(502, "bad gateway".into()))
    })
    .await;
    assert!(saved["checkin"].is_null());
    assert!(saved["squareTasks"].is_null() || saved["squareTasks"] == json!([]));
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn the_very_first_check_says_why_there_is_nothing() {
    let _guard = test_lock().lock().await;
    let root = temp_root("first-fails");
    let down = |_: &HttpRequest| Some(http_body(502, "bad gateway".into()));
    for minutes in [0, 30] {
        let (_, saved) = check_at(&root, &[], minutes, down).await;
        let error = saved["error"].as_str().unwrap();
        assert!(error.contains("这次没有读到"), "{error}");
        assert!(!error.contains("上次的内容"), "there is none: {error}");
        assert_eq!(saved["at"], 0);
    }
    std::fs::remove_dir_all(root).unwrap();
}

const HOUR: i64 = 60;
const DAY: i64 = 24 * HOUR;

fn is_benefits(request: &HttpRequest) -> bool {
    let query = request.url.query().unwrap_or("");
    request.url.path().ends_with("/welfare/task/in_progress") && query.contains("business_type=7")
}

fn refusal(code: &str, words: &str) -> HttpResponse {
    let answer = json!({"result_code": code, "display_msg": words});
    http_body(200, answer.to_string())
}

/// A poster that wants to be shared this often, and how often NIO has counted it.
fn poster(times: i64, done: i64) -> impl Fn(&HttpRequest) -> Option<HttpResponse> + Clone {
    move |request| {
        let path = request.url.path();
        if is_benefits(request) {
            return Some(ok(json!([{
                "id": "p1", "name": "分享海报", "step_status": 1, "record_id": "rp",
                "link": "https://app.nio.com/poster?posterId=42",
            }])));
        }
        let schedule = path.ends_with("/welfare/task/schedule");
        schedule.then(|| ok(json!([{"record_id": "rp", "times": times, "finished_times": done}])))
    }
}

/// Only an answer that says so ends a lottery. Everything else can work in the next days.
#[tokio::test]
async fn a_box_waits_until_its_lottery_is_over() {
    let _guard = test_lock().lock().await;
    let on = [
        ("NIO_GROUP_BOX_AUTO_RECEIVE", "1"),
        ("NIO_GROUP_BOX_LINKS", "g1:123456789012:plan-g"),
        ("NIO_MYSTERY_BOX_AUTO_OPEN", "1"),
    ];
    let plan = |status: i64, left: i64| {
        ok(json!({"id": "plan-g", "name": "盲盒", "status": status, "remain_times": left}))
    };
    type Answer = Box<dyn Fn(&str) -> Option<HttpResponse> + Send + Sync>;
    let of_plan = |answer: HttpResponse| -> Answer {
        Box::new(move |path| path.ends_with("/plan_info").then(|| answer.clone()))
    };
    let of_open = |answer: HttpResponse| -> Answer {
        Box::new(move |path| path.ends_with("/mystery_box/open").then(|| answer.clone()))
    };
    let later = [
        of_plan(refusal("server_error", "系统繁忙，请稍后再试")),
        of_plan(plan(1, 0)),
        of_plan(plan(0, 1)),
        of_open(refusal("not_start", "敬请期待")),
        of_open(refusal("auth_failed", "请重新进入活动")),
        of_open(refusal("exceed_times", "今日次数已用完，请明天再来")),
    ];
    let over = [
        of_plan(plan(2, 1)),
        of_open(refusal("server_error", "活动已结束")),
        of_open(refusal("activity_not_exist", "找不到")),
    ];
    // How many draws are there after the first check, and how many boxes are open in the end.
    let opened = async |first: Answer, left: i64| {
        let root = temp_root("box-waits");
        let draws = Arc::new(AtomicUsize::new(left as usize));
        let reply = |first: Option<Answer>| {
            let draws = draws.clone();
            move |request: &HttpRequest| {
                let path = request.url.path();
                if let Some(answer) = first.as_ref().and_then(|first| first(path)) {
                    return Some(answer);
                }
                match path {
                    _ if path.ends_with("/group-mystery-box/receive") => Some(ok(
                        json!({"is_received": true, "is_drew_lottery": false, "remain_draw_times": 1}),
                    )),
                    _ if path.ends_with("/lottery/plan_info") => {
                        Some(plan(1, draws.load(Ordering::SeqCst) as i64))
                    }
                    _ if path.ends_with("/mystery_box/open") => {
                        draws.fetch_sub(1, Ordering::SeqCst);
                        Some(ok(json!({"show_name": "5 积分", "prize_type": "points"})))
                    }
                    _ => None,
                }
            }
        };
        check_at(&root, &on, 0, reply(Some(first))).await;
        for hours in [7, 14, 21] {
            check_at(&root, &on, hours * HOUR, reply(None)).await;
        }
        std::fs::remove_dir_all(root).unwrap();
        left as usize - draws.load(Ordering::SeqCst)
    };
    for (n, first) in later.into_iter().enumerate() {
        assert_eq!(opened(first, 1).await, 1, "later {n}");
    }
    for (n, first) in over.into_iter().enumerate() {
        assert_eq!(opened(first, 1).await, 0, "over {n}");
    }
    // No more than ten in one check; the others are for the next.
    assert_eq!(opened(Box::new(|_| None), 12).await, 12);
}

/// The list of NIO goes on naming the box of a lottery that is over.
#[tokio::test]
async fn a_lottery_that_is_over_is_mentioned_once() {
    let _guard = test_lock().lock().await;
    let root = temp_root("lottery-over");
    let on = [("NIO_MYSTERY_BOX_AUTO_OPEN", "1")];
    let reply = |request: &HttpRequest| match request.url.path() {
        path if path.ends_with("/plan_info") => Some(refusal("activity_not_exist", "活动不存在")),
        path if path.ends_with("/welfare/task/in_progress") => {
            Some((snapshot_transport().handler)(request, 0))
        }
        _ => None,
    };
    let mut said = Vec::new();
    for n in 0..30 {
        let (_, saved) = check_at(&root, &on, n * 30, reply).await;
        said.push(saved["error"].as_str().unwrap_or("").contains("活动不存在"));
    }
    assert!(said[0]);
    assert_eq!(said.iter().filter(|said| **said).count(), 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn what_nio_goes_on_refusing_is_asked_for_less_and_less() {
    let _guard = test_lock().lock().await;
    let on = [("NIO_WELFARE_AUTO_BROWSE", "1")];
    let task = json!({"id": "c1", "name": "浏览推文",
        "link": "https://app.nio.com/content?id=77&type=article"});
    let reply = move |refused: &'static str| {
        let task = task.clone();
        move |request: &HttpRequest| {
            let path = request.url.path();
            if path.ends_with(refused) {
                return Some(refusal("invalid_param", "不符合条件"));
            }
            match path {
                "/moat/10086/n/a/app/bs/csd-task/in/v2/page" => {
                    Some(ok(json!({"items": [task.clone()]})))
                }
                _ if is_benefits(request) => Some(ok(json!([{"id": "p1", "name": "分享海报",
                    "step_status": 0, "link": "https://app.nio.com/poster?posterId=42"}]))),
                _ if path.ends_with("/v2/detail") => Some(ok(task.clone())),
                _ if path.ends_with("/task/draw") => Some(ok(json!("rp"))),
                _ if path.ends_with("/task/schedule") => Some(ok(json!([]))),
                _ => None,
            }
        }
    };
    // Ten days.
    let tag = "refused-report";
    let (sent, _) = checks_every(3 * HOUR, tag, &on, 80, reply("/event/sync")).await;
    // After 0, 6, 18, 42, 90 and 186 hours.
    assert_eq!(count(&sent, "/event/sync"), 12, "six for each task");
    let tag = "refused-draw";
    let (sent, _) = checks_every(3 * HOUR, tag, &on, 80, reply("/task/draw")).await;
    assert_eq!(count(&sent, "/task/draw"), 12);
}

/// NIO may count one share a day, or count it only hours later.
#[tokio::test]
async fn a_poster_gets_its_shares_on_several_days() {
    let _guard = test_lock().lock().await;
    let on = [("NIO_WELFARE_AUTO_BROWSE", "1")];
    let root = temp_root("share-a-day");
    let (mut days, mut sent) = (std::collections::BTreeSet::new(), 0);
    for hours in 0..4 * 24 {
        // The first check is at nine.
        let day = (hours + 9) / 24;
        let (more, _) = check_at(&root, &on, hours * HOUR, {
            let done = days.len() as i64;
            let today = days.contains(&day);
            let shared = AtomicUsize::new(0);
            move |request: &HttpRequest| {
                if request.url.path().ends_with("/event/sync") {
                    shared.store(1, Ordering::SeqCst);
                    return Some(ok(json!({})));
                }
                let new = !today && shared.load(Ordering::SeqCst) == 1;
                let done = done + i64::from(new);
                if is_benefits(request) && done >= 3 {
                    return Some(ok(json!([])));
                }
                poster(3, done)(request)
            }
        })
        .await;
        let shares = count(&more, "/event/sync");
        sent += shares;
        if shares > 0 {
            days.insert(day);
        }
    }
    assert_eq!(days.len(), 3, "one of three counted on each day");
    assert!(sent <= 7, "{sent}");
    std::fs::remove_dir_all(root).unwrap();

    // Each share is counted after the check that sent it.
    let root = temp_root("share-late");
    let mut shares = 0;
    for hours in 0..3 * 24 {
        let before = shares as i64;
        let (more, _) = check_at(&root, &on, hours * HOUR, move |request| {
            if is_benefits(request) && before >= 3 {
                return Some(ok(json!([])));
            }
            poster(3, before)(request)
        })
        .await;
        shares += count(&more, "/event/sync");
    }
    assert_eq!(shares, 3);
    std::fs::remove_dir_all(root).unwrap();

    // It stays at one of three.
    let (sent, _) = checks_every(3 * HOUR, "share-stuck", &on, 20 * 8, poster(3, 1)).await;
    assert_eq!(count(&sent, "/event/sync"), 7);
}

/// The list of NIO names a task that is done for a while longer.
#[tokio::test]
async fn a_finished_poster_is_not_shared_again() {
    let _guard = test_lock().lock().await;
    let on = [("NIO_WELFARE_AUTO_BROWSE", "1")];
    let root = temp_root("poster-lag");
    let mut shares = 0;
    for hours in 0..10 * 24 {
        let (sent, saved) = check_at(&root, &on, hours * HOUR, poster(1, shares)).await;
        // Reported, and counted at once.
        let sent = count(&sent, "/event/sync") as i64;
        shares += sent;
        assert!(hours > 0 || sent == 1);
        if sent == 0 && hours > 6 {
            assert!(saved["error"].is_null(), "{}", saved["error"]);
        }
    }
    assert_eq!(shares, 1);
    std::fs::remove_dir_all(root).unwrap();
}

/// Each reward belongs to the list it came from; one that is gone from a list that was read is gone.
#[tokio::test]
async fn only_what_was_not_read_is_put_back() {
    let _guard = test_lock().lock().await;
    let root = temp_root("put-back");
    let center = |expires: i64| {
        json!({"items": [{"id": "c9", "name": "中心任务",
            "finished_task": {"id": "rc", "status": 0, "expire_time": expires}}]})
    };
    let page = "/moat/10086/n/a/app/bs/csd-task/in/v2/page";
    let tomorrow = 1_798_765_200 + 86_400;
    let (_, saved) = check_at(&root, &[], 0, move |request| {
        let path = request.url.path();
        match path {
            _ if path == page => Some(ok(center(tomorrow))),
            _ if is_benefits(request) => Some(ok(json!([{"id": "share", "name": "分享海报",
                "award_type": "credit", "step_status": 2, "record_status": 0, "record_id": "r5"}]))),
            _ if path.ends_with("/welfare/task/in_progress") => {
                Some((snapshot_transport().handler)(request, 0))
            }
            _ => None,
        }
    })
    .await;
    assert_eq!(saved["claimable"].as_array().unwrap().len(), 2);
    assert_eq!(saved["center"]["tasks"][0]["state"], "claimable");
    // The first one was claimed in the app; the feed of the other one and the center do not answer.
    let down = move |request: &HttpRequest| {
        let path = request.url.path();
        (is_benefits(request) || path == page).then(|| http_body(502, "bad gateway".into()))
    };
    let (_, saved) = check_at(&root, &[], 30, down).await;
    let left = saved["claimable"].as_array().unwrap();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0]["recordId"], "r5");
    assert_eq!(saved["center"]["tasks"][0]["state"], "claimable");
    // Later its time is over.
    let (_, saved) = check_at(&root, &[], 2 * DAY, down).await;
    assert_eq!(saved["center"]["tasks"][0]["state"], "expired");

    // What was claimed here does not come back either.
    let root = temp_root("put-back-claimed");
    let on = [
        ("NIO_WELFARE_AUTO_CLAIM", "1"),
        ("NIO_WELFARE_AUTO_CLAIM_CENTER", "1"),
    ];
    let claimed = Arc::new(AtomicUsize::new(0));
    let reply = {
        let claimed = claimed.clone();
        move |request: &HttpRequest| {
            let path = request.url.path();
            // After the claims nothing else answers.
            if path.ends_with("/award/receive") {
                claimed.fetch_add(1, Ordering::SeqCst);
                return Some(ok(json!({})));
            }
            let gone = claimed.load(Ordering::SeqCst) > 0
                && (path == page || path.ends_with("/welfare/task/in_progress"));
            match path {
                _ if gone => Some(http_body(502, "bad gateway".into())),
                _ if path == page => Some(ok(center(tomorrow))),
                _ if is_benefits(request) => Some(ok(json!([]))),
                _ if path.ends_with("/welfare/task/in_progress") => {
                    Some((snapshot_transport().handler)(request, 0))
                }
                _ => None,
            }
        }
    };
    let (_, saved) = check_at(&root, &on, 0, reply).await;
    assert_eq!(claimed.load(Ordering::SeqCst), 2);
    assert_eq!(saved["claimable"], json!([]));
    assert_eq!(saved["tasks"], json!([]));
    assert_eq!(saved["center"]["tasks"][0]["state"], "claimed");
    std::fs::remove_dir_all(root).unwrap();
}

/// The page of the tasks does not say whether today is checked in, and the other answer does not
/// know all the numbers.
#[tokio::test]
async fn a_missing_answer_does_not_undo_the_check_in() {
    let _guard = test_lock().lock().await;
    for lost in ["/checkin/info", "/award/task/home"] {
        let root = temp_root("half-checkin");
        check_at(&root, &[], 0, |_| None).await;
        let (_, saved) = check_at(&root, &[], 30, move |request| {
            let lost = request.url.path().ends_with(lost);
            lost.then(|| http_body(502, "bad gateway".into()))
        })
        .await;
        let checkin = &saved["checkin"];
        assert_eq!(checkin["checkedIn"], true, "{lost}");
        assert_eq!(checkin["continuousDays"], 5, "{lost}");
        assert_eq!(checkin["accumulateDays"], 40, "{lost}");
        assert_eq!(checkin["credit"], 100, "{lost}");
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[tokio::test]
async fn the_tasks_of_a_community_survive_two_kinds_of_outage() {
    let _guard = test_lock().lock().await;
    let root = temp_root("community-tasks");
    let normal = |request: &HttpRequest| Some((snapshot_transport().handler)(request, 0));
    let without = |part: &'static str| {
        move |request: &HttpRequest| {
            let lost = request.url.as_str().contains(part);
            match lost {
                true => Some(http_body(502, "bad gateway".into())),
                false => normal(request),
            }
        }
    };
    let (_, saved) = check_at(&root, &[], 0, normal).await;
    let tasks = saved["center"]["tasks"].clone();
    assert_eq!(tasks.as_array().unwrap().len(), 2);
    for (n, part) in ["resource_id=123", "/community/joined", "resource_id=123"]
        .into_iter()
        .enumerate()
    {
        let (_, saved) = check_at(&root, &[], (n as i64 + 1) * 30, without(part)).await;
        assert_eq!(saved["center"]["tasks"], tasks, "{part}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// A file with something in it that cannot be read still says what was claimed.
#[tokio::test]
async fn an_outage_keeps_what_was_claimed() {
    let _guard = test_lock().lock().await;
    for at in [json!(1_798_765_200_000_i64), json!(0)] {
        let root = temp_root("keep-claimed");
        check_at(&root, &[], 0, |_| None).await;
        let file = root.join("data/welfare.json");
        let mut saved = read_json(&file);
        saved["snapshot"]["at"] = at.clone();
        saved["snapshot"]["tasks"] = json!([{"id": "from another version"}]);
        saved["snapshot"]["auto"]["claimedRecordIds"] = json!(["r-old"]);
        std::fs::write(&file, saved.to_string()).unwrap();
        let down = |_: &HttpRequest| Some(http_body(502, "bad gateway".into()));
        let (_, saved) = check_at(&root, &[], 30, down).await;
        assert_eq!(saved["auto"]["claimedRecordIds"], json!(["r-old"]), "{at}");
        assert!(saved["error"].as_str().unwrap().contains("这次没有读到"));
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// First the server of NIO is out of order, and then it says what is wrong.
#[tokio::test]
async fn a_new_reason_is_told_and_an_outage_is_not_told_again() {
    let _guard = test_lock().lock().await;
    let (notify_url, told, server) =
        spawn_server(20, |_, _| (200, r#"{"ok":true}"#.to_string())).await;
    let on = [
        ("NIO_NOTIFY_WEBHOOK", notify_url.as_str()),
        ("NIO_WELFARE_AUTO_CLAIM", "1"),
    ];
    let root = temp_root("new-reason");
    let reply = |answer: HttpResponse| {
        move |request: &HttpRequest| {
            let path = request.url.path();
            match path {
                _ if path.ends_with("/award/receive") => Some(answer.clone()),
                _ if path.ends_with("/welfare/task/in_progress") && !is_benefits(request) => {
                    Some((snapshot_transport().handler)(request, 0))
                }
                _ => None,
            }
        }
    };
    let down = || http_body(502, "bad gateway".into());
    let refused = || refusal("not_verified", "请先完成实名认证");
    for (n, answer) in [down(), down(), refused(), down(), refused()]
        .iter()
        .enumerate()
    {
        let (_, saved) = check_at(&root, &on, n as i64 * 7 * HOUR, reply(answer.clone())).await;
        let error = saved["error"].as_str().unwrap();
        let known = &saved["auto"]["problems"]["r1"];
        let known = known.as_str().unwrap();
        assert_eq!(known.contains("实名认证"), n >= 2, "{n}: {known}");
        assert!(error.contains("签到任务"), "{error}");
    }
    std::fs::remove_dir_all(root).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let told = told.lock().unwrap().clone();
    let times = |text: &str| told.iter().filter(|request| request.contains(text)).count();
    assert_eq!(times("HTTP 502"), 1);
    assert_eq!(times("实名认证"), 1);
    server.abort();
}

/// The check-in of the event is open, and NIO refuses this part of it until it begins.
#[tokio::test]
async fn a_part_of_an_event_is_checked_in_when_it_begins() {
    let _guard = test_lock().lock().await;
    let on = [
        ("NIO_ACTIVITY_AUTO_CHECKIN", "1"),
        ("NIO_ACTIVITY_IDS", "col-1"),
    ];
    let at = |hours: i64| 1_798_765_200 + hours * 3600;
    let root = temp_root("activity-part");
    let mut done = None;
    for hours in 0..28 {
        let reply = move |request: &HttpRequest| {
            let path = request.url.path();
            match path {
                _ if path.ends_with("/collection/my_detail") => Some(ok(json!({"ok": 1}))),
                _ if path.ends_with("/participation/detail") => Some(ok(json!({"activity_list": [
                    {"activity_id": "s2", "start_time": at(25), "end_time": at(27)},
                ]}))),
                _ if path.ends_with("/collection/detail") => Some(ok(json!({
                    "online": true, "checkin_start_time": at(0), "checkin_end_time": at(30),
                }))),
                _ if path.ends_with("/csd-activity/checkin") => Some(match hours >= 25 {
                    true => ok(json!({"action_result": true})),
                    false => refusal("not_start", "还没有开始"),
                }),
                _ => None,
            }
        };
        let (_, saved) = check_at(&root, &on, hours * HOUR + 1, reply).await;
        if !saved["auto"]["checkedInActivities"]["s2"].is_null() {
            done = done.or(Some(hours));
        }
    }
    assert_eq!(done, Some(25));
    std::fs::remove_dir_all(root).unwrap();
}

/// The answer names no box at all.
#[tokio::test]
async fn a_landing_box_without_an_answer_is_left_alone_for_a_while() {
    let _guard = test_lock().lock().await;
    let on = [("NIO_LANDING_BOX_AUTO_OPEN", "1")];
    let (sent, saved) = checks("landing-empty", &on, 24, |request| {
        let path = request.url.path();
        match path {
            _ if path.ends_with("/landing-page/boxes") => Some(ok(
                json!({"result": [{"box_code": "b1", "show_name": "落地盒"}]}),
            )),
            _ if path.contains("/landing-page/open-box") => Some(ok(json!({"list": []}))),
            _ => None,
        }
    })
    .await;
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(saved["error"].as_str().unwrap().contains("b1"));
}

#[tokio::test]
async fn old_failures_are_forgotten() {
    let _guard = test_lock().lock().await;
    let root = temp_root("forgotten");
    check_at(&root, &[], 0, |_| None).await;
    let file = root.join("data/welfare.json");
    let mut saved = read_json(&file);
    let first = 1_798_765_200_000_i64;
    let auto = &mut saved["snapshot"]["auto"];
    auto["failedClaims"] = json!({"browse:old": first, "browse:new": first + DAY * 60_000});
    auto["problems"] = json!({"browse:old": "以前的原因", "browse:new": "新的原因"});
    auto["pendingBoxes"] = json!({"plan": {"title": "盲盒", "at": first}});
    std::fs::write(&file, saved.to_string()).unwrap();
    let (_, saved) = check_at(&root, &[], 6 * DAY, |_| None).await;
    assert_eq!(saved["auto"]["pendingBoxes"]["plan"]["title"], "盲盒");
    let (_, saved) = check_at(&root, &[], 30 * DAY + HOUR, |_| None).await;
    assert_eq!(saved["auto"]["problems"], json!({"browse:new": "新的原因"}));
    assert_eq!(saved["auto"]["pendingBoxes"], json!({}));
    std::fs::remove_dir_all(root).unwrap();
}

/// The first check that reads something has nothing from before.
#[tokio::test]
async fn the_first_answer_after_an_outage_is_not_from_before() {
    let _guard = test_lock().lock().await;
    let root = temp_root("first-partly");
    check_at(&root, &[], 0, |_| {
        Some(http_body(502, "bad gateway".into()))
    })
    .await;
    let (_, saved) = check_at(&root, &[], 30, |request| {
        let lost = request.url.path().ends_with("/reward/config");
        lost.then(|| http_body(502, "bad gateway".into()))
    })
    .await;
    let error = saved["error"].as_str().unwrap();
    assert!(error.contains("积分") && !error.contains("上次"), "{error}");
    std::fs::remove_dir_all(root).unwrap();
}

/// A reward ONVO refuses is asked for again after hours, and the page says why in between.
#[test]
fn a_reward_onvo_refuses_stays_on_the_page() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let root = temp_root("onvo-claim-refused");
    let mut claims = 0;
    for n in 0..4 {
        let now = 1_798_765_200_000 + n * 30 * 60_000;
        let mut job = session_job(&root, &[("NIO_ONVO_AUTO_CLAIM", "1")], now);
        job.login.as_mut().unwrap().brand = nio_auth::Brand::Onvo;
        let transport = MockTransport::new(|request, _| {
            let path = request.url.path();
            match path {
                _ if path.ends_with("/in_progress/page") => ok(json!([{
                    "id": "t1", "name": "分享海报", "award_name": "换电券", "step_status": 2,
                    "record_id": "r1", "record_status": 0,
                }])),
                _ if path.ends_with("/award/receive") => refusal("not_allowed", "不符合条件"),
                _ if path.ends_with("/moc/arrange/detail") => ok(onvo_daily(true, 1)),
                _ => ok(json!({"items": []})),
            }
        });
        rt.block_on(run_welfare_once_with(&job, &transport))
            .unwrap();
        let sent = transport.requests();
        claims += sent
            .iter()
            .filter(|request| request.method == "POST")
            .count();
        let saved = read_json(&job.account_dir.join("welfare-onvo.json"))["snapshot"].take();
        let error = saved["error"].as_str().unwrap();
        assert!(error.contains("不符合条件"), "check {n}: {error}");
    }
    assert_eq!(claims, 1);
    std::fs::remove_dir_all(root).unwrap();
}

/// Twice "busy" is no reason to lose the reward, and a file of an earlier version is none either.
#[tokio::test]
async fn a_task_that_was_refused_before_is_reported_when_it_works() {
    let _guard = test_lock().lock().await;
    let on = [("NIO_WELFARE_AUTO_BROWSE", "1")];
    let root = temp_root("busy-before");
    let shared = Arc::new(AtomicUsize::new(0));
    for hours in 0..48 {
        if hours == 24 {
            // Version 2.12 had counted two.
            let file = root.join("data/welfare.json");
            let mut saved = read_json(&file);
            saved["snapshot"]["auto"]["browsedTasks"] = json!({"benefit:p1": 2, "old": 2});
            std::fs::write(&file, saved.to_string()).unwrap();
        }
        let shared = shared.clone();
        check_at(&root, &on, hours * HOUR, move |request| {
            if !request.url.path().ends_with("/event/sync") {
                let done = shared.load(Ordering::SeqCst) as i64;
                return poster(1, done)(request);
            }
            if hours < 24 {
                return Some(refusal("server_error", "系统繁忙"));
            }
            shared.fetch_add(1, Ordering::SeqCst);
            Some(ok(json!({})))
        })
        .await;
    }
    assert_eq!(shared.load(Ordering::SeqCst), 1);
    std::fs::remove_dir_all(root).unwrap();
}

/// The same task comes back with a new record, and wants its three shares again.
#[tokio::test]
async fn a_poster_that_comes_back_gets_its_shares_again() {
    let _guard = test_lock().lock().await;
    let on = [("NIO_WELFARE_AUTO_BROWSE", "1")];
    let root = temp_root("new-record");
    for round in 0..4_i64 {
        let shares = Arc::new(AtomicUsize::new(0));
        for hours in 0..24 {
            let shares = shares.clone();
            check_at(&root, &on, (round * 48 + hours) * HOUR, move |request| {
                if request.url.path().ends_with("/event/sync") {
                    shares.fetch_add(1, Ordering::SeqCst);
                    return Some(ok(json!({})));
                }
                let done = shares.load(Ordering::SeqCst) as i64;
                // Listed for a while after it is done.
                poster(3, done)(request)
            })
            .await;
        }
        assert_eq!(shares.load(Ordering::SeqCst), 3, "round {round}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// The words of a refusal can be different each time.
#[tokio::test]
async fn changing_words_are_told_once() {
    let _guard = test_lock().lock().await;
    let (notify_url, told, server) =
        spawn_server(40, |_, _| (200, r#"{"ok":true}"#.to_string())).await;
    let on = [
        ("NIO_NOTIFY_WEBHOOK", notify_url.as_str()),
        ("NIO_WELFARE_AUTO_CLAIM", "1"),
        ("NIO_MYSTERY_BOX_AUTO_OPEN", "1"),
    ];
    let root = temp_root("changing-words");
    let listed = json!([
        {"id": "t1", "name": "签到任务", "step_status": 2, "record_id": "r1", "record_status": 0},
        {"id": "t2", "name": "开不了", "step_status": 3, "record_id": "r2", "record_status": 1,
         "award_type": "lottery", "award_id": "plan-busy"},
        {"id": "t3", "name": "结束了", "step_status": 3, "record_id": "r3", "record_status": 1,
         "award_type": "lottery", "award_id": "plan-over"},
    ]);
    for n in 0..12 {
        let listed = listed.clone();
        let words = format!("请 {} 秒后再试", 30 + n);
        let reply = move |request: &HttpRequest| {
            let path = request.url.path();
            let over = request.url.query().unwrap_or("").contains("plan-over");
            match path {
                _ if path.ends_with("/welfare/task/in_progress") && !is_benefits(request) => {
                    Some(ok(listed.clone()))
                }
                _ if path.ends_with("/award/receive") => Some(refusal("busy", &words)),
                _ if path.ends_with("/plan_info") && n % 3 == 2 => {
                    Some(http_body(502, "bad gateway".into()))
                }
                _ if path.ends_with("/plan_info") && over && n % 3 == 0 => {
                    Some(refusal("activity_not_exist", "活动不存在"))
                }
                _ if path.ends_with("/plan_info") => Some(refusal("busy", &words)),
                _ => None,
            }
        };
        let (_, saved) = check_at(&root, &on, n * 7 * HOUR, reply).await;
        let error = saved["error"].as_str().unwrap();
        assert!(
            error.contains("签到任务") && error.contains("开不了"),
            "{error}"
        );
        assert_eq!(error.contains("结束了"), n == 0, "{error}");
    }
    std::fs::remove_dir_all(root).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let told = told.lock().unwrap().clone();
    let times = |text: &str| told.iter().filter(|request| request.contains(text)).count();
    assert_eq!(times("福利自动领奖失败"), 1);
    assert_eq!(times("开不了"), 1);
    assert_eq!(times("结束了"), 1);
    server.abort();
}

/// A file of version 2.12 knows that a box failed, and not why.
#[tokio::test]
async fn a_box_that_failed_with_an_earlier_version_says_why() {
    let _guard = test_lock().lock().await;
    let root = temp_root("failed-before");
    let on = [("NIO_MYSTERY_BOX_AUTO_OPEN", "1")];
    let reply = |request: &HttpRequest| {
        let path = request.url.path();
        match path {
            _ if path.ends_with("/welfare/task/in_progress") && !is_benefits(request) => {
                Some((snapshot_transport().handler)(request, 0))
            }
            _ if path.ends_with("/plan_info") => Some(http_body(502, "bad gateway".into())),
            _ => None,
        }
    };
    check_at(&root, &on, 0, reply).await;
    let file = root.join("data/welfare.json");
    let mut saved = read_json(&file);
    let auto = saved["snapshot"]["auto"].as_object_mut().unwrap();
    assert!(!auto["failedOpens"].as_object().unwrap().is_empty());
    auto.remove("problems");
    std::fs::write(&file, saved.to_string()).unwrap();
    let (_, saved) = check_at(&root, &on, 7 * HOUR, reply).await;
    assert!(saved["error"].as_str().unwrap().contains("开盒"));
    std::fs::remove_dir_all(root).unwrap();
}

/// Why a box that was received stays closed is on the page, and NIO is not asked all the time.
#[tokio::test]
async fn a_box_that_has_to_wait_says_why() {
    let _guard = test_lock().lock().await;
    let on = [
        ("NIO_GROUP_BOX_AUTO_RECEIVE", "1"),
        ("NIO_GROUP_BOX_LINKS", "g1:123456789012:plan-g"),
        ("NIO_MYSTERY_BOX_AUTO_OPEN", "1"),
    ];
    let begins = 1_798_765_200 + 10 * 24 * 3600;
    let visit = async |tag: &str, plan: Value, hours: Vec<i64>| {
        let root = temp_root(tag);
        let asked = Arc::new(AtomicUsize::new(0));
        let mut said = Vec::new();
        for hour in hours {
            let (plan, asked) = (plan.clone(), asked.clone());
            let (_, saved) = check_at(&root, &on, hour * HOUR, move |request| {
                let path = request.url.path();
                match path {
                    _ if path.ends_with("/group-mystery-box/receive") => Some(ok(
                        json!({"is_received": true, "is_drew_lottery": false, "remain_draw_times": 1}),
                    )),
                    _ if path.ends_with("/plan_info") => {
                        asked.fetch_add(1, Ordering::SeqCst);
                        let mut plan = plan.clone();
                        if plan["start_time"].as_i64().is_some_and(|at| at <= begins && hour >= 10 * 24) {
                            plan["status"] = json!(1);
                        }
                        Some(ok(plan))
                    }
                    _ if path.ends_with("/mystery_box/open") => {
                        Some(ok(json!({"show_name": "5 积分", "prize_type": "points"})))
                    }
                    _ => None,
                }
            })
            .await;
            said.push(saved["error"].as_str().unwrap_or("").to_string());
            if hour == 10 * 24 {
                let opened = &saved["auto"]["openedBoxes"];
                assert_eq!(opened[0]["prize"], "5 积分", "{tag}");
            }
        }
        std::fs::remove_dir_all(root).unwrap();
        (said, asked.load(Ordering::SeqCst))
    };
    let plan = |status: i64, left: i64, start: Value| json!({"id": "plan-g", "name": "盲盒", "status": status, "remain_times": left, "start_time": start});
    let (said, asked) = visit("no-draws", plan(1, 0, Value::Null), (0..24).collect()).await;
    assert!(
        said.iter().all(|text| text.contains("还没有可以开的次数")),
        "{said:?}"
    );
    assert_eq!(asked, 4, "every six hours");
    let (said, asked) = visit("over", plan(2, 1, Value::Null), (0..24).collect()).await;
    assert!(said[0].contains("活动已结束"), "{}", said[0]);
    assert_eq!((said[1].as_str(), asked), ("", 1));
    // It begins after more than a week.
    let (said, _) = visit("late", plan(0, 1, json!(begins)), vec![0, 100, 200, 240]).await;
    assert!(said[2].contains("还没有开始"), "{}", said[2]);
}

/// A box that could not be handed out stays on the list.
#[tokio::test]
async fn a_landing_box_is_opened_once_a_day_at_most() {
    let _guard = test_lock().lock().await;
    let on = [("NIO_LANDING_BOX_AUTO_OPEN", "1")];
    let (sent, saved) = checks("landing-stays", &on, 24, |request| {
        let path = request.url.path();
        match path {
            _ if path.ends_with("/landing-page/boxes") => Some(ok(
                json!({"result": [{"box_code": "b1", "show_name": "落地盒"}]}),
            )),
            _ if path.ends_with("/open-box/batch") => Some(ok(
                json!({"list": [{"box_code": "b1", "show_name": "5 积分", "fail_stage": 2}]}),
            )),
            _ => None,
        }
    })
    .await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(saved["auto"]["openedBoxes"].as_array().unwrap().len(), 1);
}

/// The list still says that the article has to be read; the task itself says that it is done.
#[tokio::test]
async fn an_article_that_counted_is_not_reported_again() {
    let _guard = test_lock().lock().await;
    let on = [("NIO_WELFARE_AUTO_BROWSE", "1")];
    let root = temp_root("article-lag");
    let link = "https://app.nio.com/content?id=77&type=article";
    let reports = Arc::new(AtomicUsize::new(0));
    for hours in 0..5 * 24 {
        let reports = reports.clone();
        check_at(&root, &on, hours * HOUR, move |request| {
            let path = request.url.path();
            let done = reports.load(Ordering::SeqCst) > 0;
            match path {
                "/moat/10086/n/a/app/bs/csd-task/in/v2/page" => Some(ok(
                    json!({"items": [{"id": "c1", "name": "浏览推文", "link": link}]}),
                )),
                _ if path.ends_with("/v2/detail") => Some(ok(match done {
                    true => json!({"id": "c1", "name": "浏览推文", "finished_task": {"id": "rf", "status": 0}}),
                    false => json!({"id": "c1", "name": "浏览推文"}),
                })),
                _ if path.ends_with("/event/sync") => {
                    reports.fetch_add(1, Ordering::SeqCst);
                    Some(ok(json!({})))
                }
                _ => None,
            }
        })
        .await;
    }
    assert_eq!(reports.load(Ordering::SeqCst), 1);
    std::fs::remove_dir_all(root).unwrap();
}

/// It was reported, and whether it counted cannot be read. The title has nothing to do with it.
#[tokio::test]
async fn a_report_counts_as_a_try_whatever_comes_after_it() {
    let _guard = test_lock().lock().await;
    let on = [("NIO_WELFARE_AUTO_BROWSE", "1")];
    let link = "https://app.nio.com/content?id=77&type=article";
    let reported = Arc::new(AtomicUsize::new(0));
    let reply = move |request: &HttpRequest| {
        let path = request.url.path();
        match path {
            "/moat/10086/n/a/app/bs/csd-task/in/v2/page" => {
                reported.store(0, Ordering::SeqCst);
                Some(ok(
                    json!({"items": [{"id": "c1", "name": "了解指纹解锁", "link": link}]}),
                ))
            }
            _ if path.ends_with("/v2/detail") => Some(match reported.load(Ordering::SeqCst) {
                0 => ok(json!({"id": "c1", "name": "了解指纹解锁"})),
                _ => http_body(502, "bad gateway".into()),
            }),
            _ if path.ends_with("/event/sync") => {
                reported.store(1, Ordering::SeqCst);
                Some(ok(json!({})))
            }
            _ => None,
        }
    };
    let (sent, _) = checks_every(3 * HOUR, "report-unread", &on, 80, reply).await;
    assert_eq!(count(&sent, "/event/sync"), 6);
}

/// First it had no draws, which is for the page only. The refusal after that has to be told.
#[tokio::test]
async fn a_box_that_waited_and_is_refused_is_told() {
    let _guard = test_lock().lock().await;
    let (notify_url, told, server) =
        spawn_server(20, |_, _| (200, r#"{"ok":true}"#.to_string())).await;
    let on = [
        ("NIO_NOTIFY_WEBHOOK", notify_url.as_str()),
        ("NIO_GROUP_BOX_AUTO_RECEIVE", "1"),
        ("NIO_GROUP_BOX_LINKS", "g1:123456789012:plan-g"),
        ("NIO_MYSTERY_BOX_AUTO_OPEN", "1"),
    ];
    let root = temp_root("waited-refused");
    for n in 0..6 {
        let reply = move |request: &HttpRequest| {
            let path = request.url.path();
            match path {
                _ if path.ends_with("/group-mystery-box/receive") => Some(ok(
                    json!({"is_received": true, "is_drew_lottery": false, "remain_draw_times": 1}),
                )),
                _ if path.ends_with("/plan_info") => Some(ok(json!({
                    "id": "plan-g", "name": "盲盒", "status": 1, "remain_times": i64::from(n % 2 == 1),
                }))),
                _ if path.ends_with("/mystery_box/open") => Some(refusal("risk", "操作异常")),
                _ => None,
            }
        };
        let (_, saved) = check_at(&root, &on, n * 7 * HOUR, reply).await;
        assert!(saved["error"].as_str().unwrap().contains("开盒"));
    }
    std::fs::remove_dir_all(root).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let told = told.lock().unwrap().clone();
    let times = |text: &str| told.iter().filter(|request| request.contains(text)).count();
    assert_eq!(times("操作异常"), 1);
    assert_eq!(times("还没有可以开的次数"), 0);
    server.abort();
}

/// NIO says with another code that there is no such lottery, and is out of order in between.
#[tokio::test]
async fn a_box_nobody_knows_is_told_once() {
    let _guard = test_lock().lock().await;
    let (notify_url, told, server) =
        spawn_server(40, |_, _| (200, r#"{"ok":true}"#.to_string())).await;
    let on = [
        ("NIO_NOTIFY_WEBHOOK", notify_url.as_str()),
        ("NIO_GROUP_BOX_AUTO_RECEIVE", "1"),
        ("NIO_GROUP_BOX_LINKS", "g1:123456789012:plan-g"),
        ("NIO_MYSTERY_BOX_AUTO_OPEN", "1"),
    ];
    let root = temp_root("nobody-knows");
    for n in 0..12 {
        let reply = move |request: &HttpRequest| {
            let path = request.url.path();
            match path {
                _ if path.ends_with("/group-mystery-box/receive") => Some(ok(
                    json!({"is_received": true, "is_drew_lottery": false, "remain_draw_times": 1}),
                )),
                _ if path.ends_with("/plan_info") && n % 2 == 1 => {
                    Some(http_body(502, "bad gateway".into()))
                }
                _ if path.ends_with("/plan_info") => Some(refusal("server_error", "活动不存在")),
                _ => None,
            }
        };
        let (_, saved) = check_at(&root, &on, n * 7 * HOUR, reply).await;
        assert!(saved["error"].as_str().unwrap().contains("开盒"), "{n}");
        assert_eq!(saved["auto"]["pendingBoxes"]["plan-g"]["title"], "群聊盲盒");
    }
    std::fs::remove_dir_all(root).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let told = told.lock().unwrap().clone();
    let pushed = told.iter().filter(|text| text.contains("盲盒自动开启失败"));
    assert_eq!(pushed.count(), 1);
    server.abort();
}
