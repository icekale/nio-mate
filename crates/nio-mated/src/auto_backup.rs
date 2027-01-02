//! Copies everything to places the owner chose, once a day, and brings it back from there. See
//! ADR 0040. The one-car file of `/api/backup` is something else and stays as it is.

mod archive;
mod places;

use crate::fetch::env_file_path;
use crate::persist::current_timestamp;
use crate::vehicle_alerts::{enqueue_desktop_notification, DispatchOptions};
use crate::DaemonConfig;
use archive::Manifest;
use nio_api::AppState;
use nio_auth::sealed::SealKey;
use nio_core::{local_day_key, start_of_local_day, DAY_MS, SHANGHAI_OFFSET_MS};
use places::{folder_url, is_backup, moment, Place};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// In the data directory, readable for the owner only. It holds the key made from the backup
/// password and the passwords of the WebDAV server and the S3 bucket.
pub(crate) const FILE: &str = "auto-backup.json";
const HOUR_MS: i64 = 60 * 60 * 1000;
/// Every day at 04:00 in China; a machine that is off or asleep then does it afterwards.
const AT_MS: i64 = 4 * HOUR_MS;
const KEEP: usize = 30;
const TICK: Duration = Duration::from_secs(60);
const SHORTEST_PASSWORD: usize = 8;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Target {
    place: Option<Place>,
    /// Without it the target is only remembered.
    on: bool,
    /// The last backup that is complete.
    done_at: i64,
    size: u64,
    tried_at: i64,
    error: String,
    /// Since when it has not worked, and when the owner was told so.
    failing_since: i64,
    told_at: i64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Saved {
    /// Tells the backups of several installations in one place apart.
    own: String,
    key: Option<SealKey>,
    folder: Target,
    webdav: Target,
    s3: Target,
    /// The backup this data came from.
    restored: Option<Restored>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Restored {
    /// When it was put back, and when it was made.
    at: i64,
    from: i64,
}

const KINDS: [&str; 3] = ["folder", "webdav", "s3"];

impl Saved {
    fn target(&mut self, kind: &str) -> &mut Target {
        match kind {
            "folder" => &mut self.folder,
            "s3" => &mut self.s3,
            _ => &mut self.webdav,
        }
    }
}

fn read(data_dir: &Path) -> Saved {
    let bytes = std::fs::read(data_dir.join(FILE)).unwrap_or_default();
    serde_json::from_slice(&bytes).unwrap_or_default()
}

/// The page and the daily run may change different parts at the same time.
fn change<T>(data_dir: &Path, edit: impl FnOnce(&mut Saved) -> T) -> Result<T, String> {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|err| err.into_inner());
    let mut saved = read(data_dir);
    let result = edit(&mut saved);
    let bytes = serde_json::to_vec(&saved).map_err(|err| err.to_string())?;
    nio_auth::write_private_atomic(&data_dir.join(FILE), &bytes)
        .map_err(|_| "备份设置没有保存成功，请检查磁盘空间".to_string())?;
    Ok(result)
}

/// What is going on right now, and why the last restore did not work.
#[derive(Clone, Default)]
struct Job {
    running: Option<&'static str>,
    restore_error: String,
}

fn jobs<T>(data_dir: &Path, with: impl FnOnce(&mut Job) -> T) -> T {
    static JOBS: Mutex<BTreeMap<PathBuf, Job>> = Mutex::new(BTreeMap::new());
    let mut jobs = JOBS.lock().unwrap_or_else(|err| err.into_inner());
    with(jobs.entry(data_dir.to_path_buf()).or_default())
}

/// Held while a backup is made or put back; there is only one at a time.
struct Turn(PathBuf);

impl Turn {
    fn take(data_dir: &Path, what: &'static str) -> Result<Self, String> {
        jobs(data_dir, |job| match job.running {
            Some("restore") => Err("正在恢复备份，请等它完成".to_string()),
            Some(_) => Err("正在备份，请等它完成".to_string()),
            None => {
                job.running = Some(what);
                job.restore_error.clear();
                Ok(Self(data_dir.to_path_buf()))
            }
        })
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        jobs(&self.0, |job| job.running = None);
    }
}

/// Without any password or key.
fn status(data_dir: &Path) -> Value {
    let saved = read(data_dir);
    let job = jobs(data_dir, |job| job.clone());
    let target = |target: &Target| {
        let mut shown = json!({
            "on": target.on,
            "doneAt": target.done_at,
            "size": target.size,
            "error": target.error,
        });
        match &target.place {
            Some(Place::Folder { path }) => shown["path"] = json!(path),
            Some(Place::Webdav { url, user, .. }) => {
                shown["url"] = json!(url);
                shown["user"] = json!(user);
            }
            Some(Place::S3 {
                url, region, user, ..
            }) => {
                shown["url"] = json!(url);
                shown["region"] = json!(region);
                shown["user"] = json!(user);
            }
            None => {}
        }
        shown
    };
    json!({
        "app": if crate::updates::on_mac() { "mac" } else { "docker" },
        "own": saved.own,
        "hasPassword": saved.key.is_some(),
        "folder": target(&saved.folder),
        "webdav": target(&saved.webdav),
        "s3": target(&saved.s3),
        "running": job.running,
        "restoreError": job.restore_error,
        "restored": saved.restored,
        "keep": KEEP,
    })
}

/// The place described by the page. An empty password means the saved one, but only for the same
/// server.
fn place_from(config: &DaemonConfig, input: &Value, saved: &Saved) -> Result<Place, String> {
    let given = |key: &str| input[key].as_str().unwrap_or("").trim().to_string();
    if input["kind"] == "folder" {
        let path = PathBuf::from(given("path"));
        if !path.is_absolute() {
            return Err("请填写完整的目录，例如 /backup".to_string());
        }
        // Also when the path takes a detour or is not there yet.
        let real = |path: &Path| path.ancestors().find_map(|path| path.canonicalize().ok());
        let inside = |own: &PathBuf| match (real(&path), own.canonicalize()) {
            (Some(path), Ok(own)) => path.starts_with(own),
            _ => false,
        };
        if [&config.data_dir, &config.keys_dir].into_iter().any(inside) {
            return Err("不能备份到数据目录里面，请选另一块硬盘上的目录".to_string());
        }
        return Ok(Place::Folder { path });
    }
    let url = folder_url(&given("url"))?;
    let mut password = input["password"].as_str().unwrap_or("").to_string();
    let s3 = input["kind"] == "s3";
    let before = if s3 { &saved.s3 } else { &saved.webdav };
    if password.is_empty() {
        if let Some(
            Place::Webdav {
                url: known,
                password: kept,
                ..
            }
            | Place::S3 {
                url: known,
                password: kept,
                ..
            },
        ) = &before.place
        {
            let same = folder_url(known).is_ok_and(|known| known.origin() == url.origin());
            if same {
                password = kept.clone();
            }
        }
    }
    if given("user").is_empty() || password.is_empty() {
        let missing = match s3 {
            true => "请填写 AccessKey ID 和 AccessKey Secret",
            false => "请填写 WebDAV 的账号和密码",
        };
        return Err(missing.to_string());
    }
    if s3 {
        return Ok(Place::S3 {
            url: given("url"),
            region: given("region"),
            user: given("user"),
            password: password.trim().to_string(),
        });
    }
    Ok(Place::Webdav {
        // As it was typed, because the page shows it again.
        url: given("url"),
        user: given("user"),
        password,
    })
}

async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(|err| format!("备份意外中断：{err}"))
}

/// Answers the page. Long work goes on afterwards; the page asks again how it stands.
pub(crate) async fn answer(
    config: &DaemonConfig,
    state: &Arc<AppState>,
    input: Option<Value>,
) -> Result<Value, String> {
    let data_dir = config.data_dir.clone();
    let Some(input) = input else {
        return Ok(status(&data_dir));
    };
    let saved = read(&data_dir);
    match input["action"].as_str().unwrap_or("") {
        "password" => {
            let password = input["password"].as_str().unwrap_or("").to_string();
            if password.chars().count() < SHORTEST_PASSWORD {
                return Err(format!("备份密码至少 {SHORTEST_PASSWORD} 位"));
            }
            let key = off_thread(move || SealKey::new(&password)).await?;
            change(&data_dir, |saved| saved.key = Some(key))?;
        }
        "save" => {
            if saved.key.is_none() {
                return Err("请先设置备份密码".to_string());
            }
            let place = place_from(config, &input, &saved)?;
            place.prepare().await?;
            place.list().await?;
            let kind = kind_of(&place);
            change(&data_dir, |saved| {
                keep_place(saved, place);
            })?;
            back_up_soon(config, state, vec![kind])?;
        }
        "off" => {
            let kind = input["kind"].as_str().unwrap_or("").to_string();
            if !KINDS.contains(&kind.as_str()) {
                return Err("请求内容格式不正确".to_string());
            }
            change(&data_dir, |saved| {
                let target = saved.target(&kind);
                *target = Target {
                    place: target.place.take(),
                    done_at: target.done_at,
                    size: target.size,
                    ..Default::default()
                };
            })?;
        }
        "run" => back_up_soon(config, state, KINDS.to_vec())?,
        "list" => {
            let files = place_from(config, &input, &saved)?.list().await?;
            let own = |name: &str| {
                let own = format!("nio-mate-{}-", saved.own);
                !saved.own.is_empty() && name.starts_with(&own)
            };
            let files = files.iter().map(|file| {
                json!({
                    "name": file.name,
                    "size": file.size,
                    "at": time_of(&file.name),
                    "own": own(&file.name),
                })
            });
            return Ok(files.collect());
        }
        "restore" => {
            let place = place_from(config, &input, &saved)?;
            let name = input["name"].as_str().unwrap_or("").to_string();
            let password = input["backupPassword"].as_str().unwrap_or("").to_string();
            if !is_backup(&name) {
                return Err("请选择一份备份".to_string());
            }
            let turn = Turn::take(&data_dir, "restore")?;
            let config = config.clone();
            tokio::spawn(async move {
                let error = match get_ready(&config, place, &name, password).await {
                    Ok(()) => {
                        // Time for the answer to reach the page.
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        let err = archive::start_again();
                        format!(
                            "备份已准备好，但没能自动重启（{err}）。请手动重启 NIO Mate 完成恢复"
                        )
                    }
                    Err(err) => err,
                };
                eprintln!("[auto-backup] 恢复失败: {error}");
                archive::clear_work(&config);
                drop(turn);
                jobs(&config.data_dir, |job| job.restore_error = error);
            });
        }
        _ => return Err("请求内容格式不正确".to_string()),
    }
    Ok(status(&data_dir))
}

fn kind_of(place: &Place) -> &'static str {
    match place {
        Place::Folder { .. } => "folder",
        Place::Webdav { .. } => "webdav",
        Place::S3 { .. } => "s3",
    }
}

fn keep_place(saved: &mut Saved, place: Place) {
    if saved.own.is_empty() {
        let bytes = nio_auth::random_bytes::<3>();
        saved.own = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    }
    let target = saved.target(kind_of(&place));
    let same = target.place.as_ref() == Some(&place);
    // What is known about another place says nothing about this one.
    *target = Target {
        done_at: if same { target.done_at } else { 0 },
        size: if same { target.size } else { 0 },
        place: Some(place),
        on: true,
        ..Default::default()
    };
}

/// Fetches and opens a backup. Backups go on to the place it came from, with its password.
async fn get_ready(
    config: &DaemonConfig,
    place: Place,
    name: &str,
    password: String,
) -> Result<(), String> {
    let work = archive::work_dir(config)?;
    let file = work.join("backup");
    place.fetch(name, &file).await?;
    let saved = read(&config.data_dir);
    let own = config.clone();
    let opened =
        off_thread(move || archive::unpack(&own, &file, saved.key.as_ref(), &password)).await?;
    let (_, key) = opened?;
    change(&config.data_dir, |saved| {
        // One that is set up already stays as it is.
        if saved.key.is_none() {
            saved.key = Some(key);
            keep_place(saved, place);
        }
    })
}

/// Called before anything is opened, see [`archive::finish_restore`].
pub fn finish_restore(config: &DaemonConfig) -> Result<(), String> {
    let Some(Manifest { at, version, .. }) = archive::finish_restore(config)? else {
        return Ok(());
    };
    eprintln!("[auto-backup] 已恢复 v{version} 的备份");
    let restored = Restored {
        at: current_timestamp(),
        from: at,
    };
    change(&config.data_dir, |saved| saved.restored = Some(restored))
}

fn name_of(own: &str, now: i64) -> String {
    let day = local_day_key(now, SHANGHAI_OFFSET_MS).replace('-', "");
    let seconds = (now - start_of_local_day(now, SHANGHAI_OFFSET_MS)) / 1000;
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    format!("nio-mate-{own}-{day}-{hour:02}{minute:02}{second:02}.nmb")
}

fn time_of(name: &str) -> Option<i64> {
    let (day, time) = moment(name).split_once('-')?;
    let day = format!("{}-{}-{}", day.get(..4)?, day.get(4..6)?, day.get(6..)?);
    let (start, _) = nio_core::day_bounds_from_key(&day, SHANGHAI_OFFSET_MS)?;
    let part = |from: usize| time.get(from..from + 2)?.parse::<i64>().ok();
    Some(start + ((part(0)? * 60 + part(2)?) * 60 + part(4)?) * 1000)
}

fn back_up_soon(
    config: &DaemonConfig,
    state: &Arc<AppState>,
    kinds: Vec<&'static str>,
) -> Result<(), String> {
    let turn = Turn::take(&config.data_dir, "backup")?;
    let (config, state) = (config.clone(), state.clone());
    tokio::spawn(async move { back_up(&config, &state, &kinds, turn).await });
    Ok(())
}

/// Makes one backup and brings it to each of these places that is on.
async fn back_up(config: &DaemonConfig, state: &AppState, kinds: &[&'static str], turn: Turn) {
    let mut saved = read(&config.data_dir);
    let mut wanted = Vec::new();
    for kind in kinds {
        let target = saved.target(kind);
        let place = target.place.clone().filter(|_| target.on);
        wanted.extend(place.map(|place| (*kind, place)));
    }
    let Some(key) = saved.key.clone().filter(|_| !wanted.is_empty()) else {
        return;
    };
    let now = current_timestamp();
    let name = name_of(&saved.own, now);
    let made = make(config, state, key, now).await;
    for (kind, place) in wanted {
        let result = match &made {
            Ok((file, size)) => bring(&place, file, &name, &saved.own).await.map(|()| *size),
            Err(err) => Err(err.clone()),
        };
        if let Err(err) = &result {
            eprintln!("[auto-backup] {kind}: {err}");
        }
        let kept = change(&config.data_dir, |saved| {
            let target = saved.target(kind);
            // The owner may have chosen another place meanwhile.
            if target.on && target.place.as_ref() == Some(&place) {
                note(target, result, current_timestamp());
            }
        });
        if let Err(err) = kept {
            eprintln!("[auto-backup] {err}");
        }
    }
    archive::clear_work(config);
    drop(turn);
}

fn note(target: &mut Target, result: Result<u64, String>, now: i64) {
    target.tried_at = now;
    match result {
        Ok(size) => {
            target.done_at = now;
            target.size = size;
            target.error.clear();
            target.failing_since = 0;
            target.told_at = 0;
        }
        Err(err) => {
            target.error = err;
            if target.failing_since == 0 {
                target.failing_since = now;
            }
        }
    }
}

async fn make(
    config: &DaemonConfig,
    state: &AppState,
    key: SealKey,
    now: i64,
) -> Result<(PathBuf, u64), String> {
    let work = archive::work_dir(config)?;
    let profile = crate::accounts::settings_profile(state, &config.profile);
    let env_file = env_file_path(config);
    let config = config.clone();
    let made = off_thread(move || {
        let file = work.join("backup");
        archive::make(&config, &work, &env_file, &profile, &key, now, &file)?;
        let size = std::fs::metadata(&file).map_err(|err| err.to_string())?;
        Ok((file, size.len()))
    });
    made.await?
}

/// Older backups go only after the new one is complete, and only those of this installation.
async fn bring(place: &Place, file: &Path, name: &str, own: &str) -> Result<(), String> {
    place.prepare().await?;
    place.store(file, name).await?;
    let own = format!("nio-mate-{own}-");
    let files = place.list().await?;
    let old = files.iter().filter(|file| file.name.starts_with(&own));
    for file in old.skip(KEEP) {
        // The backup itself worked; the next run tries to clear up again.
        if let Err(err) = place.remove(&file.name).await {
            eprintln!("[auto-backup] {err}");
            break;
        }
    }
    Ok(())
}

/// Whether the backup of today is missing. A failed one is tried again every hour.
fn is_due(target: &Target, now: i64) -> bool {
    let today = start_of_local_day(now, SHANGHAI_OFFSET_MS) + AT_MS;
    let last = if now >= today { today } else { today - DAY_MS };
    target.on && target.done_at < last && now - target.tried_at >= HOUR_MS
}

/// One message when it has not worked for a day, and again every week.
fn tell(config: &DaemonConfig, now: i64) {
    let late = |target: &Target| {
        target.on
            && target.failing_since > 0
            && now - target.failing_since >= DAY_MS
            && now - target.told_at >= 7 * DAY_MS
    };
    let mut saved = read(&config.data_dir);
    let late: Vec<_> = KINDS
        .into_iter()
        .filter(|kind| late(saved.target(kind)))
        .collect();
    if late.is_empty() {
        return;
    }
    let env = crate::change::job_env(&env_file_path(config));
    let mut options = DispatchOptions::from_lookup(|key| env.get(key).cloned());
    if !options.rules.wants("backup") || options.rules.quiet_ms(now) > 0 {
        return;
    }
    let notices = config.data_dir.join("data").join(nio_api::NOTICES_FILE);
    let queue = options.desktop_notify_file.get_or_insert(notices).clone();
    // Remembered first, or a full disk would repeat it every minute.
    let told = change(&config.data_dir, |saved| {
        for kind in &late {
            saved.target(kind).told_at = now;
        }
    });
    if told.is_err() {
        return;
    }
    for kind in late {
        let target = saved.target(kind);
        let place = match kind {
            "folder" => "目录",
            "s3" => "S3",
            _ => "WebDAV",
        };
        let last = match target.done_at {
            0 => "还没有成功过".to_string(),
            at => format!("上次成功是 {}", local_day_key(at, SHANGHAI_OFFSET_MS)),
        };
        let title = format!("自动备份到{place}没有成功");
        let body = format!(
            "{}。{last}，打开「设置 → 同步与设置 → 备份与导出」查看。",
            target.error
        );
        let (title, body) = (options.rules.say(&title), options.rules.say(&body));
        enqueue_desktop_notification(&queue, &title, &body, "backup", None, now);
        let message = (title.as_str(), body.as_str(), "backup");
        crate::push::post(&options.push, &options.rules, None, message, now, || ());
    }
}

pub(crate) async fn run(config: DaemonConfig, state: Arc<AppState>) {
    loop {
        let now = current_timestamp();
        let mut saved = read(&config.data_dir);
        let due: Vec<_> = KINDS
            .into_iter()
            .filter(|kind| is_due(saved.target(kind), now))
            .collect();
        if !due.is_empty() {
            if let Ok(turn) = Turn::take(&config.data_dir, "backup") {
                back_up(&config, &state, &due, turn).await;
            }
        }
        tell(&config, now);
        tokio::time::sleep(TICK).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_without_a_backup_is_made_up_for_and_failures_wait_an_hour() {
        let day = 20_000 * DAY_MS - SHANGHAI_OFFSET_MS;
        let at = |hour: i64| day + hour * HOUR_MS;
        let target = |done_at, tried_at| Target {
            on: true,
            done_at,
            tried_at,
            ..Default::default()
        };
        assert!(is_due(&target(0, 0), at(1)), "the first one at once");
        let yesterday = at(4) - DAY_MS + 60_000;
        assert!(!is_due(&target(yesterday, yesterday), at(3)));
        assert!(is_due(&target(yesterday, yesterday), at(4)));
        // The Mac was asleep at four.
        assert!(is_due(&target(yesterday, yesterday), at(11)));
        assert!(!is_due(&target(at(11), at(11)), at(23)));
        assert!(!is_due(&target(yesterday, at(4)), at(4) + 60_000));
        assert!(is_due(&target(yesterday, at(4)), at(5)));
    }

    #[test]
    fn the_name_of_a_backup_says_when_it_was_made() {
        let now = 20_000 * DAY_MS + 4 * HOUR_MS + 5 * 60_000 + 6_000;
        let name = name_of("a1b2c3", now);
        assert!(is_backup(&name), "{name}");
        assert_eq!(time_of(&name), Some(now));
    }
}
