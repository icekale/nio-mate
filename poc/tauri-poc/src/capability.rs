//! Compile-time capability configuration, parsed at runtime for evidence/status.
//!
//! `tauri-build` reads `capabilities/*.json` at build time and embeds them into the app ACL.
//! The same files are embedded here with `include_str!` so that evidence and status report the
//! actual configured windows / remote patterns instead of hardcoded strings. The runtime ACL
//! behaviour itself is exercised separately by real `invoke()` calls (origin-http, tray, login
//! probes); this module only describes what the capability files declare.

use serde_json::{json, Value};

pub const APP_JSON: &str = include_str!("../capabilities/app.json");
pub const LOCAL_CUSTOM_JSON: &str = include_str!("../capabilities/local-custom.json");

pub fn parse_embedded(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

pub fn app_capability() -> Value {
    parse_embedded(APP_JSON)
}

pub fn local_custom_capability() -> Value {
    parse_embedded(LOCAL_CUSTOM_JSON)
}

pub fn identifier(cap: &Value) -> Option<String> {
    cap.get("identifier").and_then(Value::as_str).map(str::to_string)
}

pub fn windows(cap: &Value) -> Vec<String> {
    cap.get("windows")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default()
}

pub fn local_flag(cap: &Value) -> Option<bool> {
    cap.get("local").and_then(Value::as_bool)
}

pub fn remote_urls(cap: &Value) -> Vec<String> {
    cap.get("remote")
        .and_then(|r| r.get("urls"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default()
}

/// Minimal URL-pattern glob used for the capability `remote.urls` entries (supports `*` matching
/// any sequence, anchored at both ends). `http://127.0.0.1:*` therefore matches
/// `http://127.0.0.1:<port>` for any port string and nothing else.
pub fn url_pattern_matches(pattern: &str, url: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == url;
    }
    let mut rest = url;
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            if !rest.starts_with(part) {
                return false;
            }
            rest = &rest[part.len()..];
        } else if i == parts.len() - 1 {
            if !part.is_empty() {
                if !rest.ends_with(part) {
                    return false;
                }
            }
        } else if !part.is_empty() {
            match rest.find(part) {
                Some(idx) => rest = &rest[idx + part.len()..],
                None => return false,
            }
        }
    }
    true
}

pub fn any_remote_url_matches(cap: &Value, url: &str) -> bool {
    remote_urls(cap).iter().any(|p| url_pattern_matches(p, url))
}

/// True if any capability file lists a login window label (`login-a` / `login-b`).
pub fn login_windows_in_capabilities() -> bool {
    [app_capability(), local_custom_capability()]
        .iter()
        .flat_map(windows)
        .any(|w| w == "login-a" || w == "login-b")
}

/// Human-readable summary of each embedded capability, derived from the parsed files.
pub fn summary_lines() -> Vec<String> {
    let mut out = Vec::new();
    for cap in [app_capability(), local_custom_capability()] {
        let id = identifier(&cap).unwrap_or_else(|| "(no identifier)".to_string());
        let wins = windows(&cap);
        let local = local_flag(&cap)
            .map(|b| b.to_string())
            .unwrap_or_else(|| "(unset)".to_string());
        let remotes = remote_urls(&cap);
        let mut parts = vec![
            format!("windows: {}", wins.join(",")),
            format!("local:{local}"),
        ];
        if !remotes.is_empty() {
            parts.push(format!("remote {}", remotes.join(",")));
        }
        out.push(format!("{id} ({})", parts.join("; ")));
    }
    out
}

/// Config-derived description of the `local-http-main-panel` capability for evidence.
pub fn app_capability_json() -> Value {
    let cap = app_capability();
    json!({
        "file": "capabilities/app.json",
        "identifier": identifier(&cap),
        "windows": windows(&cap),
        "local": local_flag(&cap),
        "remote_urls": remote_urls(&cap),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_app_capability_has_loopback_wildcard_and_no_login_windows() {
        let cap = app_capability();
        let wins = windows(&cap);
        assert_eq!(wins, vec!["main".to_string(), "panel".to_string()]);
        assert_eq!(local_flag(&cap), Some(false));
        assert_eq!(remote_urls(&cap), vec!["http://127.0.0.1:*".to_string()]);
        assert!(!wins.iter().any(|w| w == "login-a" || w == "login-b"));
        assert!(!login_windows_in_capabilities());
        let summary = summary_lines();
        assert!(summary[0].contains("local-http-main-panel"));
        assert!(summary[0].contains("remote http://127.0.0.1:*"));
        assert!(summary[1].contains("local-custom-protocol"));
    }

    #[test]
    fn url_pattern_matches_loopback_ports() {
        let p = "http://127.0.0.1:*";
        assert!(url_pattern_matches(p, "http://127.0.0.1:17659"));
        assert!(url_pattern_matches(p, "http://127.0.0.1:54759"));
        assert!(!url_pattern_matches(p, "https://127.0.0.1:17659"));
        assert!(!url_pattern_matches(p, "http://127.0.0.1.evil.com:17659"));
        assert!(!url_pattern_matches(p, "http://127.0.0.10:17659"));
        assert!(url_pattern_matches("http://127.0.0.1:17659", "http://127.0.0.1:17659"));
        assert!(!url_pattern_matches("http://127.0.0.1:17659", "http://127.0.0.1:17660"));
        assert!(url_pattern_matches("http://127.0.0.1:*/panel*", "http://127.0.0.1:5555/panel.html"));
        let cap = app_capability();
        assert!(any_remote_url_matches(&cap, "http://127.0.0.1:40000"));
    }
}
