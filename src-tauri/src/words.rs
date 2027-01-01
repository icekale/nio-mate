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
        false => text.to_string(),
    }
}
