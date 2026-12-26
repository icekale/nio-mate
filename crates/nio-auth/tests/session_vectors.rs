use nio_auth::*;
use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

fn vectors() -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/session/vectors.json");
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn fixture_key(v: &Value) -> [u8; 32] {
    let hex = v["key"]["hex"].as_str().unwrap();
    let bytes = hex::decode(hex).unwrap();
    bytes.try_into().unwrap()
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nio-auth-{name}-{}", random_uuid()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn electron_envelope_matches_fixed_vector() {
    let v = vectors();
    let key = fixture_key(&v);
    let vec = &v["electron"]["vector"];
    let plain = vec["plaintext"].as_str().unwrap();
    let iv: [u8; 12] = hex::decode(vec["hex"]["iv"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let expected_tag = vec["hex"]["tag"].as_str().unwrap();
    let expected_data = vec["hex"]["data"].as_str().unwrap();

    let encrypted = encrypt_electron_with_iv(plain, &key, &iv).unwrap();
    let envelope: ElectronEnvelope = serde_json::from_str(&encrypted).unwrap();
    assert_eq!(envelope.v, 2);
    assert_eq!(envelope.alg, "aes-256-gcm");
    assert_eq!(envelope.iv, vec["iv"].as_str().unwrap());
    assert_eq!(envelope.tag, vec["tag"].as_str().unwrap());
    assert_eq!(envelope.data, vec["data"].as_str().unwrap());
    assert_eq!(
        hex::encode(
            base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &envelope.tag)
                .unwrap()
        ),
        expected_tag
    );
    assert_eq!(
        hex::encode(
            base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &envelope.data)
                .unwrap()
        ),
        expected_data
    );
    assert_eq!(
        serde_json::to_string(&envelope).unwrap(),
        vec["envelopeJson"].as_str().unwrap()
    );

    assert_eq!(
        decrypt_electron(encrypted.as_str(), &key).as_deref(),
        Some(plain)
    );
    let wrong_key = [0u8; 32];
    assert_eq!(decrypt_electron(encrypted.as_str(), &wrong_key), None);
    assert_eq!(decrypt_electron("not-json", &key), None);
}

#[test]
fn docker_raw_envelope_matches_fixed_vector() {
    let v = vectors();
    let key = fixture_key(&v);
    let vec = &v["docker"]["vector"];
    let plain = vec["plaintext"].as_str().unwrap();
    let raw = hex::decode(vec["hex"]["raw"].as_str().unwrap()).unwrap();
    let iv: [u8; 12] = hex::decode(vec["hex"]["iv"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();

    assert_eq!(decrypt_docker_raw(&raw, &key).unwrap(), plain);
    assert_eq!(encrypt_docker_raw_with_iv(plain, &key, &iv).unwrap(), raw);
    assert!(decrypt_docker_raw(&raw[..27], &key).is_err());
    let mut tampered = raw.clone();
    tampered[30] ^= 1;
    assert!(decrypt_docker_raw(&tampered, &key).is_err());
}

#[test]
fn profile_and_vehicle_key_match_vectors() {
    let v = vectors();
    for case in v["profile"]["cases"].as_array().unwrap() {
        let user_id = case["userId"].as_str().unwrap();
        assert_eq!(derive_profile(user_id), case["profile"].as_str().unwrap());
    }
    for case in v["vehicleKey"]["cases"].as_array().unwrap() {
        let profile = case["profile"].as_str().unwrap();
        let vehicle_id = case["vehicleId"].as_str().unwrap();
        assert_eq!(
            vehicle_key(profile, vehicle_id),
            case["key"].as_str().unwrap()
        );
    }
    let random = derive_profile("");
    assert_eq!(random.len(), 36);
    assert_ne!(random, derive_profile(""));
}

#[test]
fn parse_web_login_matches_all_vectors() {
    let v = vectors();
    let cases = v["parseWebLogin"].as_array().unwrap();
    assert_eq!(cases.len(), 26);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let value = case["value"].as_str().unwrap();
        let cookie_expiry = case["cookieExpiry"].as_f64();
        let actual = parse_web_login(value, cookie_expiry);
        let expected = &case["expected"];
        if expected.is_null() {
            assert!(actual.is_none(), "{name}: expected null, got {actual:?}");
            continue;
        }
        let actual = actual.unwrap_or_else(|| panic!("{name}: expected Some"));
        assert_eq!(
            actual.token,
            expected["token"].as_str().unwrap(),
            "{name}: token"
        );
        assert_eq!(
            actual.expires_at,
            expected["expiresAt"].as_i64(),
            "{name}: expiresAt"
        );
        assert_eq!(
            actual.user_id,
            expected["userId"].as_str().unwrap(),
            "{name}: userId"
        );
    }
}

#[test]
fn dash_auth_and_cookies_match_vectors() {
    let v = vectors();
    let auth = &v["dashAuth"];
    let secret = auth["secret"].as_str().unwrap();
    let token = dash_auth_token(secret);
    assert_eq!(token, auth["hex"].as_str().unwrap());
    assert_eq!(
        dash_auth_set_cookie(&token),
        v["cookies"]["dash_auth"]["setCookie"]
            .as_str()
            .unwrap()
            .replace("<authToken()>", &token)
    );
    assert!(verify_dash_auth(
        Some(&format!("foo=1; dash_auth={token}; x=2")),
        secret
    ));
    assert!(!verify_dash_auth(Some("dash_auth=wrong"), secret));
    assert!(!verify_dash_auth(None, secret));
    assert!(verify_dash_auth(None, "  "));
}

#[test]
fn key_matrix_electron_never_overwrites_existing_ciphertext() {
    let dir = temp_dir("electron-key");
    let key_file = dir.join("session.key");
    let cipher_file = dir.join("nio-session.enc");

    // No ciphertext + missing key: create base64 key, mode 0600.
    let key = load_or_create_electron_key(&key_file, cipher_file.exists()).unwrap();
    let text = fs::read_to_string(&key_file).unwrap();
    assert_eq!(
        base64::Engine::decode(&base64::engine::general_purpose::STANDARD, text.trim()).unwrap(),
        key
    );
    assert_eq!(
        fs::metadata(&key_file).unwrap().permissions().mode() & 0o777,
        0o600
    );

    // Valid key + ciphertext: reuse.
    fs::write(&cipher_file, b"cipher").unwrap();
    assert_eq!(load_or_create_electron_key(&key_file, true).unwrap(), key);

    // Missing key + ciphertext: error, do not create key.
    fs::remove_file(&key_file).unwrap();
    assert_eq!(
        load_or_create_electron_key(&key_file, true),
        Err(AuthError::MissingKey)
    );
    assert!(!key_file.exists());

    // Corrupt / wrong length key + ciphertext: error, preserve file.
    fs::write(&key_file, b"AAAA").unwrap();
    assert_eq!(
        load_or_create_electron_key(&key_file, true),
        Err(AuthError::CorruptKey)
    );
    assert_eq!(fs::read(&key_file).unwrap(), b"AAAA");
    fs::write(&key_file, "not base64!!").unwrap();
    assert_eq!(
        load_or_create_electron_key(&key_file, true),
        Err(AuthError::CorruptKey)
    );
    assert_eq!(fs::read_to_string(&key_file).unwrap(), "not base64!!");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn key_matrix_docker_uses_raw_32_bytes() {
    let dir = temp_dir("docker-key");
    let key_file = dir.join("session.key");
    let session = dir.join("session.enc");

    let key = load_or_create_docker_key(&key_file, false).unwrap();
    assert_eq!(fs::read(&key_file).unwrap(), key);
    assert_eq!(
        fs::metadata(&key_file).unwrap().permissions().mode() & 0o777,
        0o600
    );

    fs::write(&session, b"cipher").unwrap();
    assert_eq!(load_or_create_docker_key(&key_file, true).unwrap(), key);

    fs::remove_file(&key_file).unwrap();
    assert_eq!(
        load_or_create_docker_key(&key_file, true),
        Err(AuthError::MissingKey)
    );
    assert!(!key_file.exists());

    fs::write(&key_file, [0u8; 31]).unwrap();
    assert_eq!(
        load_or_create_docker_key(&key_file, true),
        Err(AuthError::InvalidKeyLength)
    );
    assert_eq!(fs::read(&key_file).unwrap(), [0u8; 31]);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn docker_account_store_round_trip_and_delete() {
    let dir = temp_dir("docker-store");
    let key_file = dir.join("session.key");
    let session = dir.join("session.enc");
    let key = load_or_create_docker_key(&key_file, session.exists()).unwrap();

    let account: SavedAccount =
        serde_json::from_value(vectors()["shapes"]["savedAccount"].clone()).unwrap();
    let plain = serde_json::to_string(&account).unwrap();
    let raw = encrypt_docker_raw(&plain, &key).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains(&account.login.token));
    write_private_atomic(&session, &raw).unwrap();
    assert_eq!(
        fs::metadata(&session).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let read = decrypt_docker_raw(&fs::read(&session).unwrap(), &key).unwrap();
    let parsed: SavedAccount = serde_json::from_str(&read).unwrap();
    assert_eq!(parsed, account);
    fs::remove_dir_all(dir).unwrap();
}

/// The Node version stored the browser's cookie expiry, which has fractions of a millisecond.
#[test]
fn login_saved_by_the_node_version_opens() {
    let dir = temp_dir("node-login");
    let (session, key_file) = (dir.join("session.enc"), dir.join("session.key"));
    let key = load_or_create_docker_key(&key_file, false).unwrap();
    let mut saved = vectors()["shapes"]["savedAccount"].clone();
    saved["login"]["expiresAt"] = serde_json::json!(1_900_000_600_000.5);
    saved["nextAt"] = serde_json::json!(1_900_000_000_000.5);
    let raw = encrypt_docker_raw(&saved.to_string(), &key).unwrap();
    write_private_atomic(&session, &raw).unwrap();

    let store = DockerAccountStore::open(&session, &key_file).unwrap();
    let account = store.read().unwrap().unwrap();
    assert_eq!(account.login.expires_at, Some(1_900_000_600_000));
    assert_eq!(account.next_at, 1_900_000_000_000);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn account_visit_schedule_and_transitions() {
    let now = 1_900_000_000_000i64;
    let minute = 60_000i64;
    let site = SiteLogin {
        login: WebLogin {
            token: "fixture-original-credential".to_string(),
            expires_at: Some(now + 60 * minute),
            user_id: "user1".to_string(),
            partition: None,
        },
        state: serde_json::json!({"cookies": [], "origins": []}),
    };
    let saved = signed_in(&site, now);
    assert_eq!(saved.next_at, now + 60 * minute);
    assert_eq!(saved.result, AccountResult::Initial);
    assert_eq!(next_visit(Some(now + minute), now), now + minute);
    assert_eq!(next_visit(None, now), now + 360 * minute);

    let same = checked(&saved, Some(&site), now);
    assert_eq!(same.result, AccountResult::Unchanged);
    assert_eq!(same.login.last_renewed_at, None);

    let mut longer_site = site.clone();
    longer_site.login.expires_at = Some(now + 120 * minute);
    let longer = checked(&same, Some(&longer_site), now + 1);
    assert_eq!(longer.result, AccountResult::Extended);
    assert_eq!(longer.extended_at, Some(now + 1));
    assert_eq!(longer.rotated_at, None);

    let mut rotated_site = longer_site.clone();
    rotated_site.login.token = "fixture-replacement".to_string();
    let rotated = checked(&longer, Some(&rotated_site), now + 2);
    assert_eq!(rotated.result, AccountResult::Rotated);
    assert_eq!(rotated.rotated_at, Some(now + 2));
    assert_eq!(rotated.login.device_id, same.login.device_id);
    assert_eq!(rotated.login.token, "fixture-replacement");

    let mut other = site.clone();
    other.login.user_id = "other".to_string();
    for candidate in [None, Some(&other)] {
        let result = checked(&saved, candidate, now);
        assert_eq!(result.result, AccountResult::Reauth);
        assert_eq!(result.login, saved.login);
        assert_eq!(result.next_at, 0);
    }

    // A past date alone does not end a login.
    let later = now + 61 * minute;
    let past = checked(&saved, Some(&site), later);
    assert_eq!(past.result, AccountResult::Unchanged);
    assert_eq!(past.login.token, saved.login.token);
    assert_eq!(past.login.expires_at, None);
    assert_eq!(past.next_at, later + 360 * minute);
}
