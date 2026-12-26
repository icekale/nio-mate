//! Runs the real scheduler with a fake browser worker and no network.
//! Kept in its own test binary because it sets process-wide proxy variables.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use nio_api::AppState;
use nio_mated::DaemonConfig;
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

fn visits(root: &Path) -> usize {
    std::fs::read_to_string(root.join("visits")).map_or(0, |text| text.lines().count())
}

fn saved(state: &Arc<AppState>) -> nio_auth::SavedAccount {
    state
        .core
        .lock()
        .unwrap()
        .session
        .account()
        .cloned()
        .unwrap()
}

async fn wait_for(mut done: impl FnMut() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out");
}

#[tokio::test(flavor = "multi_thread")]
async fn due_session_is_renewed_and_refresh_does_not_open_the_browser() {
    std::env::set_var("HTTPS_PROXY", "http://localhost:1");
    let root = std::env::temp_dir().join(format!("nio-renew-{}", nio_auth::random_uuid()));
    for dir in ["data/data", "keys", "web"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    let vectors: Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures")
                .join("session")
                .join("vectors.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let mut account: nio_auth::SavedAccount =
        serde_json::from_value(vectors["shapes"]["savedAccount"].clone()).unwrap();
    account.login.expires_at = None;
    account.result = nio_auth::AccountResult::Initial;
    account.next_at = 0;

    // The worker first issues a new credential, then reports that the website has no session.
    let bridge = root.join("bridge.sh");
    let renewed = serde_json::json!({"type": "done", "result": {
        "login": {"token": "renewed-credential", "expiresAt": null, "userId": account.login.user_id},
        "state": account.state,
    }});
    std::fs::write(
        &bridge,
        format!(
            "read line\necho x >> '{0}/visits'\nif [ $(wc -l < '{0}/visits') -eq 1 ]; then echo '{renewed}'; else echo '{{\"type\":\"done\",\"result\":null}}'; fi\n",
            root.display()
        ),
    )
    .unwrap();
    let mut sidecar = nio_mated::sidecar::SidecarRunner::from_env();
    sidecar.program = "/bin/sh".into();
    sidecar.visit_args = vec![bridge.to_string_lossy().to_string()];
    sidecar.runtime_dir = root.clone();
    let mut config: DaemonConfig = DaemonConfig::from_env();
    config.data_dir = root.join("data");
    config.keys_dir = root.join("keys");
    config.web_dir = root.join("web");
    config.profile = account.login.profile.clone();
    config.sidecar = sidecar.clone();
    let state = nio_api::build_state_with_actions(
        nio_api::SessionCore::memory(Some(account)),
        "",
        Arc::new(nio_api::NoWorkspace),
        Arc::new(nio_mated::actions::DaemonActions::new(sidecar)),
        root.join("web"),
        root.join("data/data"),
    );
    let idle = || state.core.lock().unwrap().session.phase == nio_api::Phase::Idle;
    let cancel = Arc::new(AtomicBool::new(false));
    let scheduler = tokio::spawn(nio_mated::fetch::run_scheduler(
        config,
        state.clone(),
        cancel.clone(),
    ));

    wait_for(|| saved(&state).login.token == "renewed-credential" && idle()).await;
    let now = nio_mated::persist::current_timestamp();
    assert!(
        saved(&state).next_at > now + 200_000,
        "waits before retrying"
    );

    // The refresh button reads the car; it must not start a website visit.
    let before = visits(&root);
    let response = nio_api::router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/verify")
                .header("host", "localhost:17861")
                .header("origin", "http://localhost:17861")
                .header("x-dash", "1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    wait_for(idle).await;
    assert_eq!(visits(&root), before);

    // No website session and no network: keep the login and try again later.
    {
        let mut core = state.core.lock().unwrap();
        let mut account = core.session.account().cloned().unwrap();
        account.next_at = 0;
        core.session.persist(Some(account)).unwrap();
    }
    wait_for(|| visits(&root) > before && idle()).await;
    let kept = saved(&state);
    assert_eq!(kept.login.token, "renewed-credential");
    assert_eq!(kept.result, nio_auth::AccountResult::Retry);

    cancel.store(true, Ordering::Relaxed);
    let _ = tokio::time::timeout(Duration::from_secs(3), scheduler).await;
    std::fs::remove_dir_all(root).unwrap();
}
