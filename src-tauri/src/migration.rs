//! One-shot, resumable migration from legacy Electron / NIO-Dash Plus user data.
//!
//! Electron's `migrateLegacyUserData()` returned early as soon as `config.env` existed,
//! which could permanently skip the remaining items after an interrupted copy. This
//! migration merges missing files item by item, records a state marker, and converts the
//! Electron JSON session envelope into the Rust/Docker binary store used by `nio-mated`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use nio_auth::{
    next_visit, AccountResult, DockerAccountStore, ElectronSessionStore, SavedAccount, SavedLogin,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MARKER: &str = ".tauri-migration.json";
const COPY_ITEMS: &[&str] = &[
    "config.env",
    "login-device.json",
    "window-state.json",
    "data",
    "profiles",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationState {
    pub version: u32,
    pub source: Option<String>,
    pub imported: Vec<String>,
    pub session_converted: bool,
    pub complete: bool,
    pub at: i64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationReport {
    pub source: Option<String>,
    pub target: String,
    pub imported: Vec<String>,
    pub session_converted: bool,
    pub skipped: bool,
    pub error: Option<String>,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// Candidate legacy directories, newest conventions first. Tests override with an explicit list.
pub fn legacy_sources() -> Vec<PathBuf> {
    if let Ok(raw) = std::env::var("NIO_LEGACY_USER_DATA") {
        return raw
            .split(':')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .collect();
    }
    let Some(home) = home_dir() else {
        return Vec::new();
    };
    let base = home.join("Library/Application Support");
    vec![
        base.join("nio-mate"),
        base.join("NIO Mate"),
        base.join("nio-dash-plus"),
    ]
}

fn copy_file_atomic(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建目录失败 {}: {e}", parent.display()))?;
    }
    let tmp = dst.with_extension(format!(
        "{}.tmp",
        dst.extension().and_then(|v| v.to_str()).unwrap_or("file")
    ));
    fs::copy(src, &tmp).map_err(|e| format!("复制失败 {}: {e}", src.display()))?;
    fs::rename(&tmp, dst).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("写入失败 {}: {e}", dst.display())
    })
}

/// Recursively copy files that do not yet exist in `dst`; safe to re-run after an interruption.
fn copy_tree_merge(
    src: &Path,
    dst: &Path,
    imported: &mut Vec<String>,
    root: &Path,
) -> Result<(), String> {
    if src.is_file() {
        if !dst.exists() {
            copy_file_atomic(src, dst)?;
            let label = dst
                .strip_prefix(root)
                .unwrap_or(dst)
                .to_string_lossy()
                .to_string();
            imported.push(label);
        }
        return Ok(());
    }
    if !src.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dst).map_err(|e| format!("创建目录失败 {}: {e}", dst.display()))?;
    let entries = fs::read_dir(src).map_err(|e| format!("读取目录失败 {}: {e}", src.display()))?;
    for entry in entries.flatten() {
        let from = entry.path();
        let to = dst.join(entry.file_name());
        copy_tree_merge(&from, &to, imported, root)?;
    }
    Ok(())
}

fn convert_electron_session(source: &Path, target: &Path) -> Result<bool, String> {
    if target.join("session.enc").exists() {
        return Ok(false);
    }
    if !source.join("nio-session.enc").exists() || !source.join("session.key").exists() {
        return Ok(false);
    }
    let store = ElectronSessionStore::open(source).map_err(|e| format!("读取旧会话失败: {e:?}"))?;
    let Some(plain) = store.read().map_err(|e| format!("解密旧会话失败: {e:?}"))? else {
        return Ok(false);
    };
    let login: SavedLogin =
        serde_json::from_str(&plain).map_err(|e| format!("旧会话格式无效: {e}"))?;
    let account = SavedAccount {
        next_at: next_visit(login.expires_at, now_ms()),
        login,
        state: Value::Null,
        checked_at: None,
        rotated_at: None,
        extended_at: None,
        result: AccountResult::Initial,
        name: None,
        ordered: Vec::new(),
        missing_cars: Default::default(),
        unbound_at: None,
    };
    let docker = DockerAccountStore::open(target.join("session.enc"), target.join("session.key"))
        .map_err(|e| format!("创建会话存储失败: {e:?}"))?;
    docker
        .write(Some(&account))
        .map_err(|e| format!("写入新会话失败: {e:?}"))?;
    Ok(true)
}

/// Run migration for the first existing source other than `target`.
pub fn migrate_legacy(target: &Path, skip: bool) -> MigrationReport {
    let target_label = target.to_string_lossy().to_string();
    if skip {
        return MigrationReport {
            source: None,
            target: target_label,
            imported: Vec::new(),
            session_converted: false,
            skipped: true,
            error: None,
        };
    }
    let source = legacy_sources().into_iter().find(|candidate| {
        canonical(candidate) != canonical(target)
            && candidate.is_dir()
            && candidate.join("config.env").exists()
    });
    let Some(source) = source else {
        return MigrationReport {
            source: None,
            target: target_label,
            imported: Vec::new(),
            session_converted: false,
            skipped: false,
            error: None,
        };
    };

    let mut imported = Vec::new();
    let mut error: Option<String> = None;
    let mut session_converted = false;
    if let Err(err) = fs::create_dir_all(target) {
        error = Some(format!("创建目标目录失败: {err}"));
    }
    if error.is_none() {
        for item in COPY_ITEMS {
            let from = source.join(item);
            if !from.exists() {
                continue;
            }
            let to = target.join(item);
            if let Err(err) = copy_tree_merge(&from, &to, &mut imported, target) {
                error = Some(err);
                break;
            }
        }
    }
    if error.is_none() {
        match convert_electron_session(&source, target) {
            Ok(converted) => session_converted = converted,
            Err(err) => error = Some(err),
        }
    }

    let state = MigrationState {
        version: 1,
        source: Some(source.to_string_lossy().to_string()),
        imported: imported.clone(),
        session_converted,
        complete: error.is_none(),
        at: now_ms(),
        error: error.clone(),
    };
    let bytes = serde_json::to_vec_pretty(&state).unwrap_or_default();
    let _ = nio_auth::write_private_atomic(&target.join(MARKER), &bytes);

    MigrationReport {
        source: Some(source.to_string_lossy().to_string()),
        target: target_label,
        imported,
        session_converted,
        skipped: false,
        error,
    }
}

fn canonical(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nio_auth::{encrypt_electron, load_or_create_electron_key};

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("nio-desktop-{name}-{}", nio_auth::random_uuid()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn migrates_files_and_converts_electron_session_idempotently() {
        let source = temp_dir("src");
        let target = temp_dir("dst");
        fs::write(source.join("config.env"), "NIO_VEHICLE_POLL_DAY_SEC=900\n").unwrap();
        fs::create_dir_all(source.join("data")).unwrap();
        fs::write(source.join("data/vehicle.json"), "{\"ok\":true}").unwrap();
        fs::create_dir_all(source.join("profiles/p1/v1")).unwrap();
        fs::write(source.join("profiles/p1/v1/change.json"), "{}").unwrap();

        let key = load_or_create_electron_key(&source.join("session.key"), false).unwrap();
        let login = SavedLogin {
            token: "test-token-1234567890".into(),
            expires_at: Some(now_ms() + 3_600_000),
            user_id: "user-1".into(),
            partition: None,
            device_id: "device-1".into(),
            profile: "p1".into(),
            cars: vec![nio_auth::NioCar {
                id: "v1".into(),
                name: "我的车".into(),
                model: None,
                image: None,
            }],
            vehicle_id: Some("v1".into()),
            brand: Default::default(),
            last_renewed_at: None,
        };
        let payload = encrypt_electron(&serde_json::to_string(&login).unwrap(), &key).unwrap();
        fs::write(source.join("nio-session.enc"), payload).unwrap();

        std::env::set_var("NIO_LEGACY_USER_DATA", &source);
        let report = migrate_legacy(&target, false);
        assert!(report.error.is_none(), "{:?}", report.error);
        assert_eq!(report.imported.len(), 3);
        assert!(report.session_converted);
        assert_eq!(
            fs::read_to_string(target.join("config.env")).unwrap(),
            "NIO_VEHICLE_POLL_DAY_SEC=900\n"
        );
        assert!(target.join("data/vehicle.json").exists());
        assert!(target.join("profiles/p1/v1/change.json").exists());
        assert!(target.join(MARKER).exists());

        let store =
            DockerAccountStore::open(target.join("session.enc"), target.join("session.key"))
                .unwrap();
        let account = store.read().unwrap().unwrap();
        assert_eq!(account.login.token, "test-token-1234567890");
        assert_eq!(account.login.vehicle_id.as_deref(), Some("v1"));

        let second = migrate_legacy(&target, false);
        assert!(second.imported.is_empty());
        assert!(!second.session_converted);
        assert!(second.error.is_none());
    }

    #[test]
    fn skip_leaves_target_untouched() {
        let target = temp_dir("skip");
        let report = migrate_legacy(&target, true);
        assert!(report.skipped);
        assert!(!target.join(MARKER).exists());
    }
}
