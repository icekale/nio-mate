//! macOS application menu with Electron-parity page shortcuts and command dispatch.

use serde_json::json;
use tauri::menu::{
    AboutMetadata, CheckMenuItemBuilder, Menu, MenuBuilder, MenuEvent, MenuItemBuilder,
    MenuItemKind, SubmenuBuilder,
};
use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// Sidebar order. The number is the ⌘ shortcut; pages added later have none, so the
/// established ones stay.
const PAGES: &[(&str, &str, Option<u8>)] = &[
    ("home", "车辆概览", Some(1)),
    ("details", "车辆详情", Some(2)),
    ("trips", "行程地图", Some(3)),
    ("drives", "行程记录", None),
    ("timeline", "记录时间线", Some(4)),
    ("places", "地点与足迹", None),
    ("journeys", "旅途", None),
    ("stats", "统计总览", Some(9)),
    ("battery", "电池与续航", None),
    ("achievements", "成就与海报", None),
    ("trends", "历史趋势", Some(5)),
    ("orders", "服务订单", Some(6)),
    ("geofences", "地理围栏", None),
    ("checkin", "积分签到", Some(7)),
    ("tasks", "自动任务", Some(8)),
];

pub fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let settings = MenuItemBuilder::with_id("menu:sync", "设置…")
        .accelerator("CmdOrCtrl+,")
        .build(app)?;
    let sidebar = MenuItemBuilder::with_id("menu:sidebar", "切换边栏")
        .accelerator("CmdOrCtrl+Alt+S")
        .build(app)?;
    let refresh = MenuItemBuilder::with_id("menu:refresh", "刷新")
        .accelerator("CmdOrCtrl+R")
        .build(app)?;
    let autostart = CheckMenuItemBuilder::with_id("menu:autostart", "登录时打开")
        .checked(crate::autostart::is_enabled())
        .build(app)?;

    let app_menu = SubmenuBuilder::new(app, "NIO Mate")
        .about(Some(AboutMetadata {
            name: Some("NIO Mate".into()),
            version: Some(env!("CARGO_PKG_VERSION").into()),
            ..Default::default()
        }))
        .separator()
        .item(&settings)
        .item(&autostart)
        .separator()
        .services()
        .separator()
        .hide()
        .hide_others()
        .separator()
        .quit()
        .build()?;

    let edit_menu = SubmenuBuilder::new(app, "编辑")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;

    let mut view = SubmenuBuilder::new(app, "显示")
        .item(&sidebar)
        .item(&refresh)
        .separator();
    for (id, label, shortcut) in PAGES {
        let mut item = MenuItemBuilder::with_id(format!("menu:{id}"), *label);
        if let Some(number) = shortcut {
            item = item.accelerator(format!("CmdOrCtrl+{number}"));
        }
        view = view.item(&item.build(app)?);
    }
    let view_menu = view.separator().fullscreen().build()?;

    let window_menu = SubmenuBuilder::new(app, "窗口")
        .minimize()
        .maximize()
        .separator()
        .close_window()
        .build()?;

    MenuBuilder::new(app)
        .item(&app_menu)
        .item(&edit_menu)
        .item(&view_menu)
        .item(&window_menu)
        .build()
}

pub fn handle_menu_event(app: &AppHandle, event: MenuEvent) {
    let id = event.id().as_ref();
    if id == "menu:autostart" {
        let next = !crate::autostart::is_enabled();
        match crate::autostart::set_enabled(next) {
            Ok(value) => {
                if let Some(menu) = app.menu() {
                    if let Some(MenuItemKind::Check(item)) = menu.get("menu:autostart") {
                        let _ = item.set_checked(value);
                    }
                }
            }
            Err(err) => eprintln!("[desktop] autostart toggle failed: {err}"),
        }
        return;
    }
    let Some(command) = id.strip_prefix("menu:") else {
        return;
    };
    let Some(state) = app.try_state::<std::sync::Arc<AppState>>() else {
        return;
    };
    let command = command.to_string();
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.show();
        let _ = main.unminimize();
        let _ = main.set_focus();
    }
    state.push_main_event(json!({
        "type": "command",
        "payload": { "command": command }
    }));
}
