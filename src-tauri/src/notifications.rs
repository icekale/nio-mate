//! Polls the notification queue of `nio-mated` and forwards entries to the system notification center.
//!
//! The daemon runs in a separate process, so stock/vehicle alerts are written to
//! `<data_dir>/desktop-notifications.json` and picked up here. Entries present at startup are
//! treated as already seen so old alerts are not replayed after a restart.

use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

use crate::state::AppState;

#[derive(Debug, Deserialize)]
struct QueueItem {
    id: i64,
    title: String,
    #[serde(default)]
    body: String,
}

fn parse_queue(text: &str) -> Vec<QueueItem> {
    serde_json::from_str::<Vec<QueueItem>>(text).unwrap_or_default()
}

/// Returns items newer than `last_id` and the new high-water mark.
fn newer_items(items: Vec<QueueItem>, last_id: i64) -> (Vec<QueueItem>, i64) {
    let max_id = items.iter().map(|item| item.id).max().unwrap_or(last_id);
    let fresh = items.into_iter().filter(|item| item.id > last_id).collect();
    (fresh, max_id.max(last_id))
}

pub fn spawn_poller(app: AppHandle, state: Arc<AppState>) {
    std::thread::spawn(move || {
        let path = state.data_dir().join("desktop-notifications.json");
        let mut last_id: Option<i64> = None;
        loop {
            if state.is_quitting() {
                break;
            }
            if let Ok(text) = std::fs::read_to_string(&path) {
                let items = parse_queue(&text);
                let max_id = items.iter().map(|item| item.id).max().unwrap_or(0);
                match last_id {
                    None => last_id = Some(max_id),
                    Some(last) => {
                        let (fresh, next) = newer_items(items, last);
                        for item in fresh {
                            let _ = app
                                .notification()
                                .builder()
                                .title(&item.title)
                                .body(&item.body)
                                .show();
                        }
                        last_id = Some(next);
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i64) -> QueueItem {
        QueueItem {
            id,
            title: format!("t{id}"),
            body: String::new(),
        }
    }

    #[test]
    fn newer_items_returns_only_entries_after_watermark() {
        let (fresh, next) = newer_items(vec![item(1), item(2), item(3)], 1);
        assert_eq!(fresh.iter().map(|i| i.id).collect::<Vec<_>>(), vec![2, 3]);
        assert_eq!(next, 3);
        let (none, next) = newer_items(vec![item(1), item(2)], 5);
        assert!(none.is_empty());
        assert_eq!(next, 5);
    }

    #[test]
    fn malformed_queue_is_ignored() {
        assert!(parse_queue("not json").is_empty());
        assert_eq!(
            parse_queue(r#"[{"id":1,"title":"ok","extra":true}]"#).len(),
            1
        );
    }
}
