//! English for the sentences the service writes itself: notifications, entity names, errors. The
//! sources stay Chinese and are replaced where they leave the service, with the same table the web
//! pages use (`fromServer` in `apps/web/i18n.js` works the same way, see `fixtures/lang/cases.json`).

use std::collections::BTreeMap;
use std::sync::OnceLock;

struct Words {
    whole: BTreeMap<String, String>,
    /// The fixed parts around the values of a sentence, the longest sentence first.
    patterns: Vec<(Vec<String>, String)>,
}

fn words() -> &'static Words {
    static WORDS: OnceLock<Words> = OnceLock::new();
    WORDS.get_or_init(|| {
        let file = include_str!("../../../apps/web/lang/en.js");
        let table = |name: &str| -> BTreeMap<String, String> {
            let found = file.split_once(&format!("window.{name} = "));
            let found = found.and_then(|(_, rest)| rest.split_once(";\n"));
            found.map_or_else(BTreeMap::new, |(json, _)| {
                serde_json::from_str(json).unwrap_or_default()
            })
        };
        let (mut whole, server) = (table("nioWords"), table("nioServerWords"));
        let mut patterns: Vec<_> = server
            .iter()
            .filter(|(source, _)| source.contains("{0}"))
            .collect();
        patterns.sort_by_key(|(source, _)| std::cmp::Reverse(source.chars().count()));
        let patterns = patterns.into_iter().map(|(source, text)| {
            let mut parts = vec![source.clone()];
            for n in 0.. {
                let last = parts.pop().unwrap_or_default();
                let Some((before, after)) = last.split_once(&format!("{{{n}}}")) else {
                    parts.push(last);
                    break;
                };
                parts.extend([before.to_string(), after.to_string()]);
            }
            (parts, text.clone())
        });
        let patterns = patterns.collect();
        whole.extend(server);
        Words { whole, patterns }
    })
}

fn is_chinese(text: &str) -> bool {
    text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
}

/// The values between `parts`, each at least one character. `plain` ones stay within a clause.
fn values<'a>(parts: &[String], text: &'a str, plain: bool) -> Option<Vec<&'a str>> {
    let (first, rest) = parts.split_first()?;
    let mut left = text.strip_prefix(first.as_str())?;
    let mut found = Vec::new();
    for (i, part) in rest.iter().enumerate() {
        let skip = left.chars().next()?.len_utf8();
        let end = match i + 1 == rest.len() {
            true => left.strip_suffix(part.as_str())?.len(),
            false => skip + left[skip..].find(part.as_str())?,
        };
        if end < skip || plain && left[..end].contains(['，', '；', '。']) {
            return None;
        }
        found.push(&left[..end]);
        left = &left[end + part.len()..];
    }
    Some(found)
}

/// `{0}`, `{0#trip|trips}` or `{0:wan}`, as described in `apps/web/i18n.js`.
fn fill(text: &str, values: &[String]) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let Some((slot, next)) = after.split_once('}') else {
            rest = after;
            break;
        };
        let digits = slot.len() - slot.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let value = slot[..digits].parse::<usize>().ok();
        let value = value.and_then(|n| values.get(n)).map_or("", String::as_str);
        match slot[digits..].split_at_checked(1) {
            Some(("#", forms)) => {
                let (one, many) = forms.split_once('|').unwrap_or((forms, forms));
                out.push_str(if value == "1" { one } else { many });
            }
            Some((":", "wan")) => match value.parse::<u64>() {
                Ok(n) => out.push_str(&format!("{n}0,000")),
                Err(_) => out.push_str(value),
            },
            _ => out.push_str(value),
        }
        rest = next;
    }
    out + rest
}

/// What has no translation stays as it is: names, places and the texts of NIO.
pub fn english(text: &str) -> String {
    if !is_chinese(text) {
        return text.to_string();
    }
    if text.contains('\n') {
        return text.split('\n').map(english).collect::<Vec<_>>().join("\n");
    }
    let words = words();
    if let Some(found) = words.whole.get(text) {
        return found.clone();
    }
    // A note behind it tells two meanings of a word apart and is never shown.
    if let Some((text, _)) = text.split_once('‖') {
        return english(text);
    }
    for plain in [true, false] {
        // Several phrases side by side: only when every one of them is known.
        if !plain && text.contains('，') {
            let parts: Vec<_> = text.split('，').map(english).collect();
            if !parts.iter().any(|part| is_chinese(part)) {
                return parts.join(", ");
            }
        }
        for (parts, found) in &words.patterns {
            if let Some(values) = values(parts, text, plain) {
                let values: Vec<_> = values.into_iter().map(english).collect();
                return fill(found, &values);
            }
        }
    }
    const MARKS: [(&str, &str); 7] = [
        ("；", ". "),
        (" · ", " · "),
        ("：", ": "),
        (": ", ": "),
        ("。", ". "),
        ("，", ", "),
        ("、", ", "),
    ];
    let mark = MARKS.iter().find(|(mark, _)| text.contains(mark));
    mark.map_or_else(
        || text.to_string(),
        |(mark, shown)| {
            let parts: Vec<_> = text.split(mark).map(english).collect();
            parts.join(shown).trim().to_string()
        },
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn sentences_of_the_service_are_put_into_english() {
        let cases = include_str!("../../../fixtures/lang/cases.json");
        let cases: Vec<(String, String)> = serde_json::from_str(cases).unwrap();
        assert!(cases.len() > 20);
        for (source, expected) in cases {
            assert_eq!(super::english(&source), expected, "{source}");
        }
    }
}
