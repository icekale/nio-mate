//! Runs the real scheduler without a network.
//! Kept in its own test binary because it sets process-wide proxy variables.

use nio_api::AppState;
use nio_mated::DaemonConfig;
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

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
async fn only_a_refusal_by_nio_ends_a_login() {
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
    let token = account.login.token.clone();

    // As the Mac app starts it: one fixed config file and a queue for system notifications.
    let hook = std::net::TcpListener::bind("localhost:0").unwrap();
    hook.set_nonblocking(true).unwrap();
    let env_file = root.join("config.env");
    let url = format!(
        "http://localhost:{}/hook",
        hook.local_addr().unwrap().port()
    );
    // An ended login is told even with every other alert off and in the quiet hours.
    let muted = "NIO_ALERT_OFF=rewards\nNIO_ALERT_QUIET=00:00-23:59\n";
    std::fs::write(&env_file, format!("NIO_NOTIFY_WEBHOOK={url}\n{muted}")).unwrap();
    let notices = root.join("desktop-notifications.json");
    std::env::set_var("NIO_ENV_FILE", &env_file);
    std::env::set_var("NIO_DESKTOP_NOTIFY_FILE", &notices);

    let mut config: DaemonConfig = DaemonConfig::from_env();
    config.data_dir = root.join("data");
    config.keys_dir = root.join("keys");
    config.web_dir = root.join("web");
    config.profile = account.login.profile.clone();
    let state = nio_api::build_state_with_actions(
        nio_api::SessionCore::memory(Some(account)),
        "",
        Arc::new(nio_api::NoWorkspace),
        Arc::new(nio_mated::actions::DaemonActions::new(&config)),
        root.join("web"),
        root.join("data/data"),
    );
    let idle = || state.core.lock().unwrap().session.phase == nio_api::Phase::Idle;
    let cancel = Arc::new(AtomicBool::new(false));
    let scheduler = tokio::spawn(nio_mated::fetch::run_scheduler(
        config.clone(),
        state.clone(),
        cancel.clone(),
    ));

    // No network: keep the login and try again soon.
    wait_for(|| saved(&state).result == nio_auth::AccountResult::Retry && idle()).await;
    let kept = saved(&state);
    assert_eq!(kept.login.token, token);
    let now = nio_mated::persist::current_timestamp();
    assert!(kept.next_at > now + 200_000, "waits before retrying");

    // Past its date the login is still checked with NIO instead of being thrown away.
    {
        let mut core = state.core.lock().unwrap();
        let mut account = core.session.account().cloned().unwrap();
        account.login.expires_at = Some(now - 1);
        account.next_at = 0;
        core.session.persist(Some(account)).unwrap();
    }
    // The check runs in the background, so only its result says that it is over.
    wait_for(|| {
        let account = saved(&state);
        account.login.expires_at.is_none() && account.result == nio_auth::AccountResult::Retry
    })
    .await;
    assert_eq!(saved(&state).login.token, token);

    // NIO refuses it: the login is over, and the page asks for a new one.
    let refused = Err(nio_fetch::errors::NioError::auth("refused"));
    let key = kept.login.account_key();
    nio_mated::actions::finish_check(&state, &config, &key, refused, now);
    assert_eq!(saved(&state).result, nio_auth::AccountResult::Reauth);
    let notice = state.core.lock().unwrap().session.notice.clone();
    assert_eq!(notice, "登录已失效，请重新登录");
    wait_for(|| notices.exists() && hook.accept().is_ok()).await;
    let queued = std::fs::read_to_string(&notices).unwrap();
    assert!(queued.contains("蔚来登录需要重新验证"));

    cancel.store(true, Ordering::Relaxed);
    let _ = tokio::time::timeout(Duration::from_secs(3), scheduler).await;
    std::fs::remove_dir_all(root).unwrap();
}
