//! One backup: everything that cannot be fetched again, sealed with the owner's password. It is put
//! back while the service starts, before anything is opened.

use crate::DaemonConfig;
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use nio_auth::sealed::{SealHead, SealKey, SealReader, SealWriter};
use nio_store::Store;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};

const DATABASE: &str = "data/nio-mate.db";
const KEY: &str = "session.key";
const MANIFEST: &str = "manifest.json";
/// Both are inside the data directory: `/tmp` of the container is too small, and what is ready has
/// to be on the same disk to be moved into place.
const WORK: &str = "backup-work";
const READY: &str = "restore";
/// What was there before the last restore.
pub const BEFORE: &str = "before-restore";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Manifest {
    pub format: u32,
    pub version: String,
    pub at: i64,
    /// The account that was added first; versions before `settings.env` have the settings with it.
    pub profile: String,
    /// Where the shared settings are in this backup: Docker and the Mac app keep them apart.
    pub settings: Option<String>,
}

const FORMAT: u32 = 1;

fn text(err: std::io::Error) -> String {
    match err.kind() {
        std::io::ErrorKind::StorageFull => "磁盘空间不足".to_string(),
        std::io::ErrorKind::InvalidData => err.to_string(),
        _ => format!("读写备份失败：{err}"),
    }
}

/// Whether a backup has this file of the data directory. Left out are what is downloaded or read
/// again when it is missing, what belongs to this machine only, and the databases, of which a
/// snapshot is taken.
fn kept(path: &Path) -> bool {
    let parts: Vec<_> = path
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    let first = parts.first().map(|part| part.as_ref()).unwrap_or("");
    let name = parts.last().map(|part| part.as_ref()).unwrap_or("");
    let own = matches!(
        first,
        WORK | READY
            | BEFORE
            | "terrain"
            | "lost+found"
            | "app-update.json"
            | "server.json"
            | "desktop-notifications.json"
            | "window-state.json"
            | "widget.json"
            | "panel.json"
            | ".tauri-migration.json"
            | super::FILE
            | nio_auth::OWNER_FILE
            | nio_auth::READER_FILE
            | nio_auth::HOME_FILE
            | KEY
    );
    let passing = [
        ".db",
        ".db-wal",
        ".db-shm",
        ".db-journal",
        ".sock",
        ".tmp",
        ".DS_Store",
    ];
    !own && !passing.iter().any(|end| name.ends_with(end))
}

/// The files below `dir` that a backup has, relative to it. Links are not followed.
fn files(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut open = vec![PathBuf::new()];
    while let Some(inside) = open.pop() {
        for entry in fs::read_dir(dir.join(&inside))? {
            let entry = entry?;
            let path = inside.join(entry.file_name());
            let kind = entry.file_type()?;
            if !kept(&path) {
                continue;
            }
            if kind.is_dir() {
                open.push(path);
            } else if kind.is_file() {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

fn private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

fn fresh(dir: PathBuf) -> Result<PathBuf, String> {
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(text)?;
    }
    private_dir(&dir).map_err(text)?;
    Ok(dir)
}

pub fn work_dir(config: &DaemonConfig) -> Result<PathBuf, String> {
    fresh(config.data_dir.join(WORK))
}

pub fn clear_work(config: &DaemonConfig) {
    let _ = fs::remove_dir_all(config.data_dir.join(WORK));
}

/// Writes a sealed backup of everything to `to`. `env_file` holds the settings in use.
pub fn make(
    config: &DaemonConfig,
    work: &Path,
    env_file: &Path,
    profile: &str,
    key: &SealKey,
    now: i64,
    to: &Path,
) -> Result<(), String> {
    let snapshot = work.join("snapshot.db");
    Store::open_data_dir(&config.data_dir.join("data"))
        .and_then(|store| store.snapshot(&snapshot))
        .and_then(|()| nio_store::snapshot::check_snapshot(&snapshot))
        .map_err(|err| format!("数据库没有备份成功：{err}"))?;

    let settings = match env_file.strip_prefix(&config.data_dir) {
        Ok(inside) => inside.to_string_lossy().into_owned(),
        Err(_) => "config.env".to_string(),
    };
    let has_settings = env_file.is_file();
    let manifest = Manifest {
        format: FORMAT,
        version: env!("CARGO_PKG_VERSION").to_string(),
        at: now,
        profile: profile.to_string(),
        settings: has_settings.then(|| settings.clone()),
    };

    let out = BufWriter::new(fs::File::create(to).map_err(text)?);
    let sealed = SealWriter::new(out, key).map_err(text)?;
    let mut tar = tar::Builder::new(GzEncoder::new(sealed, Compression::default()));
    let mut add = |name: &str, size: u64, from: &mut dyn Read| {
        let mut header = tar::Header::new_gnu();
        header.set_size(size);
        header.set_mode(0o600);
        header.set_mtime(now as u64 / 1000);
        tar.append_data(&mut header, name, from).map_err(text)
    };
    let bytes = serde_json::to_vec(&manifest).map_err(|err| err.to_string())?;
    add(MANIFEST, bytes.len() as u64, &mut bytes.as_slice())?;
    let mut add_file = |name: &str, path: &Path| {
        // Read at once, so that a file replaced meanwhile is either the old or the new one.
        match fs::read(path) {
            Ok(bytes) => add(name, bytes.len() as u64, &mut bytes.as_slice()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(text(err)),
        }
    };
    // First the login, then its key: a key is never replaced while there is a login.
    let mut inside = files(&config.data_dir).map_err(text)?;
    inside.retain(|path| !has_settings || *path != Path::new(&settings));
    for path in inside {
        let name = path.to_str().ok_or("数据目录里有无法识别的文件名")?;
        add_file(&format!("files/{name}"), &config.data_dir.join(&path))?;
    }
    if has_settings {
        add_file(&format!("files/{settings}"), env_file)?;
    }
    add_file(KEY, &config.keys_dir.join(KEY))?;
    let mut database = fs::File::open(&snapshot).map_err(text)?;
    let size = database.metadata().map_err(text)?.len();
    add(&format!("files/{DATABASE}"), size, &mut database)?;
    let sealed = tar.into_inner().and_then(|gzip| gzip.finish());
    let out = sealed.and_then(|sealed| sealed.finish()).map_err(text)?;
    let file = out.into_inner().map_err(|err| text(err.into_error()))?;
    file.sync_all().map_err(text)?;
    let _ = fs::remove_file(snapshot);
    Ok(())
}

/// Opens a backup and puts its files where the next start finds them. Nothing in use changes, so
/// a wrong password or a damaged file does no harm.
pub fn unpack(
    config: &DaemonConfig,
    file: &Path,
    saved: Option<&SealKey>,
    password: &str,
) -> Result<(Manifest, SealKey), String> {
    let mut input = BufReader::new(fs::File::open(file).map_err(text)?);
    let head = SealHead::read(&mut input).map_err(text)?;
    let key = match password {
        "" => saved
            .filter(|key| key.opens(&head))
            .cloned()
            .ok_or("请输入这份备份的密码")?,
        password => SealKey::of(&head, password).ok_or("备份密码不对")?,
    };
    let plain = SealReader::new(input, &head, &key).map_err(text)?;
    let ready = fresh(config.data_dir.join(READY))?;
    let result = unpack_into(&ready, plain).inspect_err(|_| {
        let _ = fs::remove_dir_all(&ready);
    });
    Ok((result?, key))
}

fn unpack_into(ready: &Path, plain: impl Read) -> Result<Manifest, String> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut tar = tar::Archive::new(GzDecoder::new(plain));
    let mut manifest = None;
    for entry in tar.entries().map_err(text)? {
        let mut entry = entry.map_err(text)?;
        let path = entry.path().map_err(text)?.into_owned();
        let simple = path
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
        if !simple || !entry.header().entry_type().is_file() {
            return Err("备份里有不该有的内容，没有恢复".to_string());
        }
        if path == Path::new(MANIFEST) {
            let read: Manifest = serde_json::from_reader(&mut entry)
                .map_err(|_| "备份文件不完整或已损坏".to_string())?;
            if read.format > FORMAT {
                return Err("这份备份来自更新的版本，请先更新 NIO Mate".to_string());
            }
            manifest = Some(read);
            continue;
        }
        let known = match path.strip_prefix("files") {
            Ok(inside) => kept(inside) || inside == Path::new(DATABASE),
            Err(_) => path == Path::new(KEY),
        };
        if !known {
            continue;
        }
        let to = ready.join(&path);
        private_dir(to.parent().unwrap_or(ready)).map_err(text)?;
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        let mut out = options.open(&to).map_err(text)?;
        std::io::copy(&mut entry, &mut out).map_err(text)?;
        out.sync_all().map_err(text)?;
    }
    // To the end, where a file that was cut off shows.
    std::io::copy(&mut tar.into_inner(), &mut std::io::sink()).map_err(text)?;
    let manifest = manifest.ok_or("备份文件不完整或已损坏")?;
    let database = ready.join("files").join(DATABASE);
    nio_store::snapshot::check_snapshot(&database).map_err(|err| err.to_string())?;
    let bytes = serde_json::to_vec(&manifest).map_err(|err| err.to_string())?;
    // Last, because it says that everything before it is complete.
    nio_auth::write_private_atomic(&ready.join(MANIFEST), &bytes).map_err(|err| err.to_string())?;
    Ok(manifest)
}

fn move_into(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        private_dir(parent)?;
    }
    fs::rename(from, to)
}

/// Puts an unpacked backup into place. Runs before anything is opened, and again from where it
/// stopped when the machine went down in between. `Ok(None)` without one.
pub fn finish_restore(config: &DaemonConfig) -> Result<Option<Manifest>, String> {
    clear_work(config);
    let ready = config.data_dir.join(READY);
    let Ok(bytes) = fs::read(ready.join(MANIFEST)) else {
        // Not complete, so nothing has been changed.
        let _ = fs::remove_dir_all(&ready);
        return Ok(None);
    };
    let manifest: Manifest = serde_json::from_slice(&bytes).map_err(|err| err.to_string())?;
    let before = config.data_dir.join(BEFORE);
    let env_file = crate::fetch::env_file_path(config);
    let key_file = config.keys_dir.join(KEY);

    let (begun, cleared) = (ready.join("begun"), ready.join("cleared"));
    if !begun.exists() {
        let started = fresh(before.clone()).and_then(|_| fs::write(&begun, b"").map_err(text));
        if let Err(err) = started {
            // Nothing has been moved yet, so go on with the data that is there.
            eprintln!("[auto-backup] 没有恢复备份，继续使用原来的数据: {err}");
            let _ = fs::remove_file(ready.join(MANIFEST));
            let _ = fs::remove_dir_all(&ready);
            return Ok(None);
        }
    }
    if !cleared.exists() {
        let mut old = files(&config.data_dir).map_err(text)?;
        old.extend(["", "-wal", "-shm"].map(|end| PathBuf::from(format!("{DATABASE}{end}"))));
        for path in old {
            let from = config.data_dir.join(&path);
            if from.exists() {
                move_into(&from, &before.join("files").join(&path)).map_err(text)?;
            }
        }
        // These may be on other disks.
        for (from, name) in [(&key_file, KEY), (&env_file, "config.env")] {
            if from.exists() {
                fs::copy(from, before.join(name)).map_err(text)?;
            }
        }
        fs::write(&cleared, b"").map_err(text)?;
    }

    let staged = ready.join("files");
    if let Ok(key) = fs::read(ready.join(KEY)) {
        nio_auth::write_private_atomic(&key_file, &key).map_err(|err| err.to_string())?;
    }
    // Those of a version that kept them with an account go back there, and the start that follows
    // takes them over, see `adopt_settings`.
    let settings = manifest.settings.as_ref();
    let own = |settings: &&String| {
        crate::accounts::fixed_file().is_some() || !settings.starts_with("profiles/")
    };
    if let Some(settings) = settings.filter(own) {
        let from = staged.join(settings);
        if let Ok(bytes) = fs::read(&from) {
            nio_auth::write_private_atomic(&env_file, &bytes).map_err(|err| err.to_string())?;
            fs::remove_file(&from).map_err(text)?;
        }
    }
    let mut new = files(&staged).map_err(text)?;
    new.push(PathBuf::from(DATABASE));
    for path in new {
        let from = staged.join(&path);
        if from.exists() {
            move_into(&from, &config.data_dir.join(&path)).map_err(text)?;
        }
    }
    // First, or a stop in the middle of clearing up would look like a restore to begin.
    fs::remove_file(ready.join(MANIFEST)).map_err(text)?;
    let _ = fs::remove_dir_all(&ready);
    Ok(Some(manifest))
}

/// Starts this program again in the same process, so that neither Docker nor the Mac app has to
/// do it. Only returns when that failed.
pub fn start_again() -> String {
    use std::os::unix::process::CommandExt;
    let _ = std::io::stdout().flush();
    match std::env::current_exe() {
        Ok(program) => std::process::Command::new(program)
            .args(std::env::args_os().skip(1))
            .exec()
            .to_string(),
        Err(err) => err.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restore_that_was_interrupted_goes_on_at_the_next_start() {
        let root = std::env::temp_dir().join(format!("nio-restore-{}", nio_auth::random_uuid()));
        let mut config = DaemonConfig::from_env();
        config.data_dir = root.join("data");
        config.keys_dir = root.join("keys");
        let data = config.data_dir.clone();
        let work = work_dir(&config).unwrap();
        drop(Store::open_data_dir(&data.join("data")).unwrap());
        let env_file = data.join("profiles/p/config.env");
        let states = [
            data.join("session.enc"),
            config.keys_dir.join(KEY),
            env_file,
        ];
        let fill = |text: &str| {
            for file in &states {
                private_dir(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
            }
        };
        let (key, file) = (SealKey::new("password"), work.join("backup"));
        fill("from the backup");
        make(&config, &work, &states[2], "p", &key, 1, &file).unwrap();
        fill("newer");
        unpack(&config, &file, Some(&key), "").unwrap();

        // The machine went down after the login had been moved away.
        let ready = data.join(READY);
        private_dir(&data.join(BEFORE).join("files")).unwrap();
        fs::write(ready.join("begun"), b"").unwrap();
        fs::rename(&states[0], data.join(BEFORE).join("files/session.enc")).unwrap();

        assert_eq!(finish_restore(&config).unwrap().unwrap().at, 1);
        for file in &states {
            assert_eq!(fs::read_to_string(file).unwrap(), "from the backup");
        }
        let before = |name: &str| fs::read_to_string(data.join(BEFORE).join(name)).unwrap();
        assert_eq!(before("files/session.enc"), "newer");
        assert_eq!(before(KEY), "newer");
        assert!(!ready.exists());
        assert!(finish_restore(&config).unwrap().is_none());
        fs::remove_dir_all(root).unwrap();
    }
}
