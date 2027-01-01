//! Tells the owner about new releases and what to do. Nothing is installed from here: the Mac app
//! has no Apple signature to verify a download with, and a container cannot replace itself.

use crate::client::Client;
use crate::fetch::env_file_path;
use crate::persist::current_timestamp;
use crate::vehicle_alerts::{enqueue_desktop_notification, DispatchOptions};
use crate::DaemonConfig;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Only finished releases: the packages are uploaded before a release appears here, and drafts and
/// pre-releases never do.
pub const LATEST: &str = "https://api.github.com/repos/icekale/nio-mate/releases/latest";
const PAGES: &str = "https://github.com/icekale/nio-mate/releases/";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// Each release has one Mac package for Apple chips and one for Intel.
const PACKAGE: &str = if cfg!(target_arch = "aarch64") {
    "-arm64.dmg"
} else {
    "-intel.dmg"
};
const CHECK_INTERVAL_MS: i64 = 24 * 60 * 60 * 1000;
/// Also how soon a failed check is repeated.
const TICK: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Release {
    version: String,
    published_at: String,
    notes: String,
    page: String,
    /// The Mac package for this chip.
    download: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Saved {
    checked_at: i64,
    release: Release,
    /// The version the owner has been told about.
    told: String,
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("app-update.json")
}

fn read(data_dir: &Path) -> Saved {
    let bytes = std::fs::read(file(data_dir)).unwrap_or_default();
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn write(data_dir: &Path, saved: &Saved) -> Result<(), String> {
    let bytes = serde_json::to_vec(saved).map_err(|err| err.to_string())?;
    nio_auth::write_private_atomic(&file(data_dir), &bytes).map_err(|err| err.to_string())
}

pub(crate) fn on_mac() -> bool {
    std::env::var("NIO_APP_MODE").ok().as_deref() == Some("desktop")
}

/// `false` when the records are part of the container itself, so that they go when it is removed,
/// which every update of the Docker version does.
pub(crate) fn data_mounted(data_dir: &Path) -> bool {
    let marks = ["/.dockerenv", "/run/.containerenv"];
    if !marks.iter().any(|mark| Path::new(mark).exists()) {
        return true;
    }
    let dir = data_dir.canonicalize();
    let dir = dir.unwrap_or_else(|_| data_dir.to_path_buf());
    // Without the list nothing is known, and nobody is alarmed.
    std::fs::read_to_string("/proc/self/mountinfo").map_or(true, |list| is_mounted(&list, &dir))
}

/// The fifth field of each line is where something is mounted; `/` is the container itself.
fn is_mounted(list: &str, dir: &Path) -> bool {
    let mut places = list.lines().filter_map(|line| line.split(' ').nth(4));
    places.any(|place| place != "/" && dir.starts_with(place))
}

fn numbers(version: &str) -> Option<[u64; 3]> {
    let parts: Option<Vec<u64>> = version.split('.').map(|part| part.parse().ok()).collect();
    parts?.try_into().ok()
}

fn is_newer(version: &str) -> bool {
    numbers(version).is_some_and(|version| Some(version) > numbers(CURRENT))
}

fn release_from(body: &Value) -> Option<Release> {
    let text = |value: &Value| value.as_str().unwrap_or("").to_string();
    let version = body["tag_name"].as_str()?.strip_prefix('v')?;
    numbers(version)?;
    let ours = |url: &Value| url.as_str().is_some_and(|url| url.starts_with(PAGES));
    let assets = body["assets"].as_array().into_iter().flatten();
    let package = assets
        .filter(|asset| asset["name"].as_str().is_some_and(|n| n.ends_with(PACKAGE)))
        .map(|asset| &asset["browser_download_url"])
        .find(|url| ours(url));
    Some(Release {
        version: version.to_string(),
        published_at: text(&body["published_at"]),
        notes: text(&body["body"]),
        page: format!("{PAGES}tag/v{version}"),
        download: package.map(text),
    })
}

/// What the page shows; `latest` is null unless it is newer than this program.
pub fn status(data_dir: &Path) -> Value {
    let saved = read(data_dir);
    json!({
        "current": CURRENT,
        "app": if on_mac() { "mac" } else { "docker" },
        "dataMounted": data_mounted(data_dir),
        "checkedAt": saved.checked_at,
        "latest": is_newer(&saved.release.version).then_some(saved.release),
    })
}

/// Asks GitHub for the latest release. With `seen` the owner is looking at the answer.
pub async fn check(data_dir: &Path, source: &str, seen: bool) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .user_agent("NIO-Mate (+https://github.com/icekale/nio-mate)")
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|err| err.to_string())?;
    let response = client.get(source).send().await;
    let response = response.map_err(|_| "无法连接 GitHub，请检查网络后重试")?;
    let response = response
        .error_for_status()
        .map_err(|_| "GitHub 暂时没有回答，请稍后重试")?;
    let body: Value = response.json().await.unwrap_or_default();
    let release = release_from(&body).ok_or("GitHub 的回答无法识别，请到发布页查看")?;
    let mut saved = read(data_dir);
    saved.checked_at = current_timestamp();
    if seen {
        saved.told = release.version.clone();
    }
    saved.release = release;
    write(data_dir, &saved)
}

/// One notification for each version.
pub fn tell(data_dir: &Path, options: &DispatchOptions, now: i64) {
    let mut saved = read(data_dir);
    let version = saved.release.version.clone();
    if !is_newer(&version) || saved.told == version || options.rules.quiet_ms(now) > 0 {
        return;
    }
    saved.told = version.clone();
    // Remembered first, or a full disk would repeat the notification every hour.
    if write(data_dir, &saved).is_err() {
        return;
    }
    // A connected Mac app repeats the alerts of its server, so they say which one is meant.
    let (name, place) = if on_mac() {
        ("NIO Mate ", "")
    } else {
        ("NIO Mate Docker 版", "网页版的")
    };
    let title = format!("{name}有新版本 v{version}");
    let body = format!("打开{place}「设置 → 应用更新」，查看更新内容和步骤。");
    let (title, body) = (options.rules.say(&title), options.rules.say(&body));
    if let Some(queue) = &options.desktop_notify_file {
        enqueue_desktop_notification(queue, &title, &body, "update", None, now);
    }
    let message = (title.as_str(), body.as_str(), "update");
    crate::push::post(&options.push, &options.rules, None, message, now, || ());
}

pub async fn run(config: DaemonConfig, client: Option<Arc<Client>>) {
    loop {
        let env_file = env_file_path(&config);
        let env = crate::change::job_env(&env_file);
        let mut options = DispatchOptions::from_lookup(|key| env.get(key).cloned());
        let notices = config.data_dir.join("data").join(nio_api::NOTICES_FILE);
        options.desktop_notify_file.get_or_insert(notices);
        if options.rules.wants("update") {
            let now = current_timestamp();
            if now - read(&config.data_dir).checked_at >= CHECK_INTERVAL_MS {
                if let Err(err) = check(&config.data_dir, LATEST, false).await {
                    eprintln!("[nio-mated] 检查新版本失败: {err}");
                }
            }
            // Connected, the alert settings on the page are the server's; the sidebar still shows it.
            if !client.as_ref().is_some_and(|client| client.active()) {
                tell(&config.data_dir, &options, now);
            }
        }
        tokio::time::sleep(TICK).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_inside_the_container_are_noticed() {
        let own = "835 254 0:48 / / rw,relatime - overlay overlay rw\n\
                   837 835 0:1897 / /proc rw,nosuid - proc proc rw\n\
                   1584 835 0:47 /keys /keys rw,noatime - ext4 /dev/sda1 rw\n";
        let data = "1578 835 0:47 /volumes/nio-mate-data/_data /data rw - ext4 /dev/sda1 rw\n";
        assert!(!is_mounted(own, Path::new("/data")));
        assert!(is_mounted(&format!("{own}{data}"), Path::new("/data")));
        // Another folder that only begins with the same letters.
        let other = data.replace(" /data ", " /data-old ");
        assert!(!is_mounted(&format!("{own}{other}"), Path::new("/data")));
    }
}
