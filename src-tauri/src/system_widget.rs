//! The widgets in the system's own gallery (`apps/mac-widget`). They run in a sandbox of their own
//! and read one folder, `<data_dir>/system-widget`: `cars.json` and a picture of each car. The
//! menu-bar panel sends what they show, so the wording is decided in one place
//! (`src/lib/tray-panel.ts`).

use std::ffi::{c_char, c_int, c_void, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::{json, Value};

use crate::bridge;
use crate::state::AppState;

extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}
const RTLD_NOW: c_int = 2;

/// A name for the file of a picture, which the address of the picture decides.
fn file_name(address: &str) -> String {
    let plain = |c: char| if c.is_ascii_alphanumeric() { c } else { '-' };
    format!("{}.webp", address.chars().map(plain).collect::<String>())
}

/// What can be seen of the cars. When they were read is left out: it changes every few minutes, and
/// macOS lets an app renew its widgets only so many times a day. They look for themselves as well.
fn visible(board: &Value) -> Value {
    let mut board = board.clone();
    for car in board["cars"].as_array_mut().into_iter().flatten() {
        car["at"] = Value::Null;
    }
    board
}

async fn picture(state: &AppState, dir: &Path, addresses: &Value) -> Option<String> {
    for address in addresses.as_array()?.iter().filter_map(Value::as_str) {
        let name = file_name(address);
        let file = dir.join(&name);
        if file.is_file() {
            return Some(name);
        }
        if let Ok(bytes) = bridge::get_bytes(state, address).await {
            if nio_auth::write_private_atomic(&file, &bytes).is_ok() {
                return Some(name);
            }
        }
    }
    None
}

/// Keeps what the panel sent for the widgets and has them show it when it looks different.
pub async fn update(state: &AppState, mut board: Value) -> Result<(), String> {
    // One after another, or an older board could be written last.
    let mut shown = state.system_widget.lock().await;
    let dir = state.data_dir().join("system-widget");
    let mut kept = Vec::new();
    for car in board["cars"].as_array_mut().into_iter().flatten() {
        let name = picture(state, &dir, &car["pictures"]).await;
        if let Some(car) = car.as_object_mut() {
            car.remove("pictures");
            car.insert("picture".into(), json!(name));
        }
        kept.extend(name);
    }
    let bytes = serde_json::to_vec(&board).map_err(|e| e.to_string())?;
    nio_auth::write_private_atomic(&dir.join("cars.json"), &bytes).map_err(|e| e.to_string())?;
    let look = visible(&board);
    if shown.as_ref() == Some(&look) {
        return Ok(());
    }
    for old in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = old.file_name().to_string_lossy().into_owned();
        if name.ends_with(".webp") && !kept.contains(&name) {
            let _ = std::fs::remove_file(old.path());
        }
    }
    *shown = Some(look);
    if let Some(reload) = reloader() {
        reload();
    }
    Ok(())
}

/// `None` when the app was not bundled, and so has no widgets.
fn reloader() -> Option<extern "C" fn()> {
    static RELOAD: OnceLock<Option<extern "C" fn()>> = OnceLock::new();
    *RELOAD.get_or_init(|| {
        let program = std::env::current_exe().ok()?;
        let library: PathBuf = program
            .parent()?
            .parent()?
            .join("Frameworks/libReloadWidgets.dylib");
        let path = CString::new(library.as_os_str().as_bytes()).ok()?;
        // The library is part of this app and its one function takes nothing (Reload.swift).
        unsafe {
            let handle = dlopen(path.as_ptr(), RTLD_NOW);
            if handle.is_null() {
                return None;
            }
            let found = dlsym(handle, c"nio_reload_widgets".as_ptr());
            (!found.is_null()).then(|| std::mem::transmute::<*mut c_void, extern "C" fn()>(found))
        }
    })
}

/// The car a widget was clicked on, from `nio-mate://car/<id>`.
pub fn clicked_car(url: &tauri::Url) -> Option<String> {
    let id = (url.scheme() == "nio-mate" && url.host_str() == Some("car"))
        .then(|| url.path().trim_start_matches('/'))?;
    let id = percent_decode(id);
    (!id.is_empty()).then_some(id)
}

fn percent_decode(text: &str) -> String {
    let form = format!("id={}", text.replace('+', "%2B"));
    let url = tauri::Url::parse(&format!("x:?{form}"));
    url.ok()
        .and_then(|url| url.query_pairs().next().map(|(_, id)| id.into_owned()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_different_look_renews_the_widgets() {
        let board = |soc: u32, at: u64| json!({ "current": "a", "cars": [{ "id": "a", "soc": soc, "at": at }] });
        assert_eq!(visible(&board(72, 1)), visible(&board(72, 2)));
        assert_ne!(visible(&board(72, 1)), visible(&board(71, 2)));
    }

    #[test]
    fn pictures_stay_inside_their_folder() {
        let name = file_name("/api/car-images/../../k1?v=2");
        assert_eq!(name, "-api-car-images-------k1-v-2.webp");
        assert_ne!(name, file_name("/api/car-images/../../k1?v=3"));
    }

    #[test]
    fn a_click_names_the_car() {
        let car = |url: &str| clicked_car(&tauri::Url::parse(url).unwrap());
        assert_eq!(car("nio-mate://car/ab%2D1").as_deref(), Some("ab-1"));
        assert_eq!(car("nio-mate://car/"), None);
        assert_eq!(car("nio-mate://other/ab1"), None);
    }
}
