//! macOS login autostart via a per-user LaunchAgent plist.
//!
//! The plist lives in `~/Library/LaunchAgents`; launchd loads it at the next login.
//! Enabling does not launch the app immediately, and disabling boots the agent out
//! best-effort so a removed plist cannot linger until logout.

use std::path::{Path, PathBuf};
use std::process::Command;

pub const LABEL: &str = "local.niomate.app";

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn plist_contents(exe: &Path) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n\
  <key>Label</key>\n\
  <string>{LABEL}</string>\n\
  <key>ProgramArguments</key>\n\
  <array>\n\
    <string>{}</string>\n\
    <string>--hidden</string>\n\
  </array>\n\
  <key>RunAtLoad</key>\n\
  <true/>\n\
  <key>LimitLoadToSessionType</key>\n\
  <string>Aqua</string>\n\
</dict>\n\
</plist>\n",
        xml_escape(&exe.to_string_lossy())
    )
}

pub fn launch_agents_dir() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp"))
        .join("Library/LaunchAgents")
}

pub fn plist_path_in(dir: &Path) -> PathBuf {
    dir.join(format!("{LABEL}.plist"))
}

pub fn plist_path() -> PathBuf {
    plist_path_in(&launch_agents_dir())
}

pub fn is_enabled_at(path: &Path) -> bool {
    path.is_file()
}

pub fn is_enabled() -> bool {
    is_enabled_at(&plist_path())
}

/// Enable or disable login autostart for the current executable.
pub fn set_enabled(enabled: bool) -> Result<bool, String> {
    let path = plist_path();
    let exe = std::env::current_exe().map_err(|e| format!("无法确定应用路径：{e}"))?;
    set_enabled_at(&path, &exe, enabled)?;
    run_launchctl(enabled);
    Ok(enabled)
}

pub fn set_enabled_at(path: &Path, exe: &Path, enabled: bool) -> Result<(), String> {
    if enabled {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("无法创建登录项目录：{e}"))?;
        }
        let contents = plist_contents(exe);
        let tmp = path.with_extension("plist.tmp");
        std::fs::write(&tmp, contents).map_err(|e| format!("无法写入登录项：{e}"))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("无法启用登录时打开：{e}"))?;
    } else {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("无法关闭登录时打开：{err}")),
        }
    }
    Ok(())
}

fn run_launchctl(enabled: bool) {
    let uid = Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "501".to_string());
    let domain = format!("gui/{uid}");
    if enabled {
        // Clear a previous `launchctl disable` override; the plist itself is loaded at next login.
        let _ = Command::new("launchctl")
            .args(["enable", &format!("{domain}/{LABEL}")])
            .status();
    } else {
        let _ = Command::new("launchctl")
            .args(["bootout", &format!("{domain}/{LABEL}")])
            .status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_contains_label_hidden_flag_and_escaped_path() {
        let plist = plist_contents(Path::new(
            "/Applications/NIO & Mate.app/Contents/MacOS/NIO Mate",
        ));
        assert!(plist.contains("<string>local.niomate.app</string>"));
        assert!(plist.contains("/Applications/NIO &amp; Mate.app/Contents/MacOS/NIO Mate"));
        assert!(plist.contains("<string>--hidden</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>"));
        assert!(plist.contains("<string>Aqua</string>"));
    }

    #[test]
    fn enable_and_disable_manage_plist_idempotently() {
        let dir = std::env::temp_dir().join(format!("nio-autostart-{}", nio_auth::random_uuid()));
        let path = plist_path_in(&dir);
        assert!(!is_enabled_at(&path));
        set_enabled_at(&path, Path::new("/tmp/NIO Mate"), true).unwrap();
        assert!(is_enabled_at(&path));
        assert!(std::fs::read_to_string(&path)
            .unwrap()
            .contains("/tmp/NIO Mate"));
        set_enabled_at(&path, Path::new("/tmp/NIO Mate"), true).unwrap();
        set_enabled_at(&path, Path::new("/tmp/NIO Mate"), false).unwrap();
        assert!(!is_enabled_at(&path));
        set_enabled_at(&path, Path::new("/tmp/NIO Mate"), false).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}
