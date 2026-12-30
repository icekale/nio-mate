use nio_auth::*;

fn login() -> WebLogin {
    WebLogin {
        token: "test-session-original".to_string(),
        expires_at: None,
        user_id: "user-1".to_string(),
        partition: None,
    }
}

#[test]
fn connect_status_hides_token_and_user_id() {
    let now = 1_000_000;
    let mut machine = SessionMachine::new();
    let saved = machine.connect(&login(), now);
    assert_eq!(saved.device_id.len(), 32);
    assert!(saved
        .device_id
        .bytes()
        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    assert_eq!(saved.profile, derive_profile("user-1"));
    let status = machine.status();
    assert!(status.logged_in);
    let json = serde_json::to_string(&status).unwrap();
    assert!(!json.contains(&login().token));
    assert!(!json.contains("user-1"));
}

#[test]
fn concurrent_pre_expiry_requests_share_one_renewal() {
    let now = 1_000_000;
    let mut machine = SessionMachine::new();
    let mut initial = login();
    initial.expires_at = Some(now + 120_000);
    let saved = machine.connect(&initial, now);
    let prior = machine.begin_refresh(false, now).unwrap();
    assert!(machine.begin_refresh(false, now).is_none());
    assert!(machine.pending());
    let renewed = WebLogin {
        token: "test-session-renewed".to_string(),
        expires_at: Some(now + 120_000),
        user_id: "user-1".to_string(),
        partition: None,
    };
    let next = machine
        .complete_refresh(&prior, Some(renewed), now)
        .unwrap();
    assert_eq!(next.token, "test-session-renewed");
    assert_eq!(next.device_id, saved.device_id);
    assert_eq!(machine.status().last_renewed_at, Some(now));
    assert!(!machine.pending());
}

#[test]
fn stale_user_switch_and_late_response_cannot_overwrite_session() {
    let now = 1_000_000;
    let mut machine = SessionMachine::new();
    machine.connect(&login(), now);
    let prior = machine.begin_refresh(true, now).unwrap();
    assert!(machine.complete_refresh(&prior, None, now).is_none());
    assert_eq!(machine.status().last_renewed_at, None);

    let prior = machine.begin_refresh(true, now).unwrap();
    let switched = WebLogin {
        token: "test-session-renewed".to_string(),
        expires_at: None,
        user_id: "user-2".to_string(),
        partition: None,
    };
    assert!(machine
        .complete_refresh(&prior, Some(switched), now)
        .is_none());
    assert_eq!(machine.current().unwrap().token, "test-session-original");
    assert!(machine.status().message.contains("切换"));

    let prior = machine.begin_refresh(true, now).unwrap();
    machine.disconnect();
    assert!(machine
        .complete_refresh(&prior, Some(login()), now)
        .is_none());
    assert!(machine.current().is_none());
}

#[test]
fn rejected_token_gets_one_retry_then_waits() {
    let now = 1_000_000;
    let mut machine = SessionMachine::new();
    machine.connect(&login(), now);
    let renewed = WebLogin {
        token: "test-session-renewed".to_string(),
        ..login()
    };
    // First auth failure: rejected allows refresh even inside next_check window.
    machine.reject_current(&login().token);
    let prior = machine.begin_refresh(false, now).unwrap();
    let next = machine
        .complete_refresh(&prior, Some(renewed), now)
        .unwrap();
    assert_eq!(next.token, "test-session-renewed");
    // A second rejection right after waits for backoff instead of looping.
    machine.reject_current(&next.token);
    assert!(machine.begin_refresh(false, now + 1).is_none());
}

#[test]
fn website_can_extend_valid_session_and_keep_partition() {
    let now = 1_000_000;
    let expiry = now + 60_000;
    let mut machine = SessionMachine::new();
    let mut initial = login();
    initial.expires_at = Some(expiry);
    initial.partition = Some(1);
    machine.connect(&initial, now);
    let prior = machine.begin_refresh(false, now).unwrap();
    let extended = WebLogin {
        expires_at: Some(expiry + 86_400_000),
        ..login()
    };
    let next = machine
        .complete_refresh(&prior, Some(extended.clone()), now)
        .unwrap();
    assert_eq!(next.expires_at, extended.expires_at);
    assert_eq!(next.partition, Some(1));
}

#[test]
fn extending_a_rejected_token_is_insufficient() {
    let now = 1_000_000;
    let expiry = now + 3_600_000;
    let mut machine = SessionMachine::new();
    let mut initial = login();
    initial.expires_at = Some(expiry);
    machine.connect(&initial, now);
    machine.reject_current(&initial.token);
    let prior = machine.begin_refresh(false, now).unwrap();
    let extended = WebLogin {
        expires_at: Some(expiry + 86_400_000),
        ..login()
    };
    assert!(machine
        .complete_refresh(&prior, Some(extended), now)
        .is_none());
    assert_eq!(machine.status().last_renewed_at, None);
    assert!(machine.status().message.contains("重新登录"));
}

#[test]
fn renewal_io_failure_sets_retry_message() {
    let now = 1_000_000;
    let mut machine = SessionMachine::new();
    machine.connect(&login(), now);
    let prior = machine.begin_refresh(true, now).unwrap();
    machine.fail_refresh(&prior);
    assert!(machine.status().message.contains("暂时失败"));
    assert!(!machine.pending());
}

#[test]
fn docker_and_electron_stores_round_trip_and_remove() {
    let base = std::env::temp_dir().join(format!("nio-auth-store-{}", random_uuid()));
    std::fs::create_dir_all(&base).unwrap();

    let account: SavedAccount = serde_json::from_value(
        serde_json::from_str::<serde_json::Value>(
            &std::fs::read_to_string(
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../fixtures/session/vectors.json"),
            )
            .unwrap(),
        )
        .unwrap()["shapes"]["savedAccount"]
            .clone(),
    )
    .unwrap();

    let docker =
        DockerAccountStore::open(base.join("session.enc"), base.join("session.key")).unwrap();
    assert!(docker.read().unwrap().is_none());
    docker.write(Some(&account)).unwrap();
    assert_eq!(docker.read().unwrap().as_ref(), Some(&account));
    let reopened =
        DockerAccountStore::open(base.join("session.enc"), base.join("session.key")).unwrap();
    assert_eq!(reopened.read().unwrap().as_ref(), Some(&account));
    reopened.write(None).unwrap();
    assert!(reopened.read().unwrap().is_none());

    let electron = ElectronSessionStore::open(base.join("electron")).unwrap();
    assert!(electron.read().unwrap().is_none());
    let plain = serde_json::to_string(&account).unwrap();
    electron.write(Some(&plain)).unwrap();
    assert_eq!(electron.read().unwrap().as_deref(), Some(plain.as_str()));
    let reopened = ElectronSessionStore::open(base.join("electron")).unwrap();
    assert_eq!(reopened.read().unwrap().as_deref(), Some(plain.as_str()));
    reopened.write(None).unwrap();
    assert!(reopened.read().unwrap().is_none());
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
fn brand_is_saved_by_name_and_older_logins_stay_nio() {
    let mut saved = SessionMachine::new().connect(&login(), 1_000_000);
    saved.brand = Brand::Firefly;
    let mut json = serde_json::to_value(&saved).unwrap();
    assert_eq!(json["brand"], "firefly");
    let read: SavedLogin = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(read.brand, Brand::Firefly);
    json.as_object_mut().unwrap().remove("brand");
    let older: SavedLogin = serde_json::from_value(json).unwrap();
    assert_eq!(older.brand, Brand::Nio);
}

#[test]
fn several_logins_are_kept_and_an_older_version_still_opens_the_first() {
    let base = std::env::temp_dir().join(format!("nio-auth-many-{}", random_uuid()));
    std::fs::create_dir_all(&base).unwrap();
    let open = || DockerAccountStore::open(base.join("session.enc"), base.join("session.key"));
    let site = SiteLogin {
        login: login(),
        state: serde_json::json!({}),
    };
    let nio = signed_in(&site, 1_000_000);
    let mut onvo = nio.clone();
    onvo.login.brand = Brand::Onvo;
    onvo.name = Some("家人".into());
    // The same person has one user id with every brand.
    assert_eq!(nio.login.profile, onvo.login.profile);
    let key = onvo.login.account_key();
    assert_ne!(nio.login.account_key(), key);

    let both = [nio.clone(), onvo];
    let saved = SavedAccounts::new(&both, Some(key.clone()));
    open().unwrap().write_all(&saved).unwrap();
    let read = open().unwrap().read_all().unwrap();
    assert_eq!(read.current, Some(key));
    assert_eq!(read.into_accounts(), both);
    assert_eq!(open().unwrap().read().unwrap(), Some(nio));
    std::fs::remove_dir_all(base).unwrap();
}
