//! The settings, one `NAME=value` a line: `config.env` on the Mac, `settings.env` in Docker. People edit
//! it by hand as well, so a change touches nothing but its own line.

use serde_json::{Map, Value};
use std::path::Path;
use std::sync::Mutex;

/// The file as text, empty without one. A byte that is not UTF-8, for example from another editor,
/// spoils only its own line.
pub(crate) fn env_text(file: &Path) -> String {
    let bytes = std::fs::read(file).unwrap_or_default();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The name and the value of a line, or nothing for a comment, a blank line and anything else.
fn setting(line: &str) -> Option<(&str, &str)> {
    let (name, value) = line.trim().split_once('=')?;
    let counts = !name.is_empty() && !name.starts_with('#');
    counts.then(|| (name.trim(), value.trim()))
}

/// A value may stand in double quotes, where `\"`, `\\` and `\n` mean something else, or in single
/// quotes, where nothing does.
fn read_value(written: &str) -> String {
    let inside = |quote: char| written.strip_prefix(quote)?.strip_suffix(quote);
    let Some(quoted) = inside('"') else {
        return inside('\'').unwrap_or(written).into();
    };
    let mut value = String::with_capacity(quoted.len());
    let mut rest = quoted.chars();
    while let Some(ch) = rest.next() {
        let meant = match rest.clone().next() {
            Some('n') if ch == '\\' => '\n',
            Some(next @ ('"' | '\\')) if ch == '\\' => next,
            _ => {
                value.push(ch);
                continue;
            }
        };
        value.push(meant);
        rest.next();
    }
    value
}

/// Quoted only where it has to be, so that the file stays easy to read.
fn write_value(value: &str) -> String {
    let value = value.replace(['\r', '\n'], " ");
    let special = |ch: char| ch.is_whitespace() || matches!(ch, '#' | '"' | '\'' | ',');
    if !value.contains(special) && !value.starts_with('{') {
        return value;
    }
    format!("\"{}\"", value.replace('\\', r"\\").replace('"', r#"\""#))
}

pub(crate) fn parse_env_file(text: &str) -> Map<String, Value> {
    let settings = text.lines().filter_map(setting);
    settings
        .map(|(name, value)| (name.into(), read_value(value).into()))
        .collect()
}

/// Changes these settings. A file that cannot be read stays as it is, because writing it again would
/// drop all other settings.
pub(crate) fn update_env_file(file: &Path, updates: &Map<String, Value>) -> Result<(), String> {
    static SAVING: Mutex<()> = Mutex::new(());
    let _turn = SAVING.lock().unwrap_or_else(|err| err.into_inner());
    let content = match std::fs::read(file) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
            eprintln!("[nio-mated] 读取配置文件失败: {err}");
            return Err("读不出配置文件，为了不丢失其他设置，这次没有保存".into());
        }
        content => content.unwrap_or_default(),
    };
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    nio_auth::write_private_atomic(file, &with_changes(&content, updates))
        .map_err(|_| "保存配置失败")?;
    crate::workspace::triggers().wake();
    Ok(())
}

/// Every other line stays byte for byte as it was. New settings go to the end.
fn with_changes(content: &[u8], updates: &Map<String, Value>) -> Vec<u8> {
    let mut new: Vec<(&str, &str)> = updates
        .iter()
        .filter_map(|(name, value)| Some((name.as_str(), value.as_str()?)))
        .collect();
    let given = new.clone();
    let change = |bytes: &[u8]| {
        let line = String::from_utf8_lossy(bytes);
        let (name, _) = setting(&line)?;
        let (_, value) = given.iter().find(|(given, _)| *given == name)?;
        new.retain(|(new, _)| *new != name);
        let indent = &line[..line.len() - line.trim_start().len()];
        Some(format!("{indent}{name}={}", write_value(value)).into_bytes())
    };
    let mut change = change;
    let lines = content.split(|byte| *byte == b'\n');
    let lines: Vec<Vec<u8>> = lines
        .map(|line| change(line).unwrap_or_else(|| line.to_vec()))
        .collect();
    let mut content = lines.join(&b'\n');
    for (name, value) in new {
        if !content.is_empty() && !content.ends_with(b"\n") {
            content.push(b'\n');
        }
        content.extend(format!("{name}={}\n", write_value(value)).bytes());
    }
    content
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn change(text: &str, updates: Value) -> String {
        let text = with_changes(text.as_bytes(), updates.as_object().unwrap());
        String::from_utf8(text).unwrap()
    }

    #[test]
    fn what_is_written_is_read_back() {
        for value in [
            "",
            "1",
            "a b",
            "a,b",
            "#1",
            "{\"a\":1}",
            "'x'",
            "\"x\"",
            r"C:\new",
            "a=b",
            "中文",
        ] {
            let text = change("", json!({"NAME": value}));
            assert_eq!(parse_env_file(&text)["NAME"], value, "{text}");
        }
        // One setting, one line.
        assert_eq!(change("", json!({"A": "1\n2"})), "A=\"1 2\"\n");
    }

    #[test]
    fn everything_written_by_hand_stays() {
        let text = "# my notes, A=old\r\n\n  A = old  \nB='x y'\nnonsense\nC=3";
        let changed = change(text, json!({"A": "new", "D": "4", "B2": null}));
        assert_eq!(
            changed,
            "# my notes, A=old\r\n\n  A=new\nB='x y'\nnonsense\nC=3\nD=4\n"
        );
        let settings = parse_env_file(&changed);
        assert_eq!(
            Value::Object(settings),
            json!({"A": "new", "B": "x y", "C": "3", "D": "4"})
        );
    }
}
