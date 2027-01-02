//! The language of the menus and messages of the app itself. It follows macOS; the pages have a
//! choice of their own (`apps/web/i18n.js`).

use std::sync::OnceLock;

use objc2_foundation::NSLocale;

pub fn in_english() -> bool {
    static ENGLISH: OnceLock<bool> = OnceLock::new();
    *ENGLISH.get_or_init(|| {
        let first = NSLocale::preferredLanguages().firstObject();
        first.is_some_and(|name| !name.to_string().to_lowercase().starts_with("zh"))
    })
}

/// A text in the language of the system. Names and what has no translation stay as they are.
pub fn say(text: &str) -> String {
    match in_english() {
        true => nio_core::words::english(text),
        false => without_note(text).to_string(),
    }
}

/// `显示‖菜单`: the note tells two meanings of a word apart for the translation and is never shown.
fn without_note(text: &str) -> &str {
    text.split_once('‖').map_or(text, |(shown, _)| shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_for_the_translation_are_not_shown() {
        assert_eq!(without_note("显示‖菜单"), "显示");
        assert_eq!(without_note("退出 NIO Mate"), "退出 NIO Mate");
    }
}
