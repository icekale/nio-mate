//! macOS application menu with Electron-parity page shortcuts and command dispatch.

use serde_json::json;
use tauri::menu::{
    AboutMetadata, CheckMenuItemBuilder, Menu, MenuBuilder, MenuEvent, MenuItemBuilder,
    MenuItemKind, SubmenuBuilder,
};
use tauri::{AppHandle, Manager};

use crate::state::AppState;
use crate::widget::Kind;

type Page = (&'static str, &'static str, Option<u8>);

/// Same groups and labels as `apps/web/nav.js`; 设置 lives in the app menu. The number is the ⌘
/// shortcut, which stays with its page.
const GROUPS: &[(&str, &[Page])] = &[
    (
        "概览",
        &[
            ("home", "车辆概览", Some(1)),
            ("dispatch", "车辆调度", None),
            ("details", "车辆详情", Some(2)),
            ("updates", "软件更新", None),
        ],
    ),
    (
        "行程",
        &[
            ("drives", "行程记录", None),
            ("trips", "行程地图", Some(3)),
            ("timeline", "记录时间线", Some(4)),
            ("places", "地点与足迹", None),
            ("geofences", "地理围栏", None),
            ("journeys", "旅途", None),
        ],
    ),
    (
        "补能",
        &[
            ("orders", "服务订单", Some(6)),
            ("swaps", "换电档案", None),
            ("energy", "能源", None),
            ("battery", "电池与续航", None),
        ],
    ),
    (
        "统计",
        &[
            ("stats", "统计总览", Some(9)),
            ("trends", "历史趋势", Some(5)),
            ("achievements", "成就与海报", None),
        ],
    ),
    (
        "福利",
        &[
            ("checkin", "积分签到", Some(7)),
            ("tasks", "自动任务", Some(8)),
            ("stock", "库存提醒", None),
        ],
    ),
];

pub fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let settings = MenuItemBuilder::with_id("menu:sync", "设置…")
        .accelerator("CmdOrCtrl+,")
        .build(app)?;
    let update = MenuItemBuilder::with_id("menu:app", "检查更新…").build(app)?;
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
        .item(&update)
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
        .item(&crate::widget::menu_item(app, Kind::Cars)?)
        .item(&crate::widget::menu_item(app, Kind::Radio)?)
        .separator();
    for (group, pages) in GROUPS {
        let mut submenu = SubmenuBuilder::new(app, *group);
        for (id, label, shortcut) in *pages {
            let mut item = MenuItemBuilder::with_id(format!("menu:{id}"), *label);
            if let Some(number) = shortcut {
                item = item.accelerator(format!("CmdOrCtrl+{number}"));
            }
            submenu = submenu.item(&item.build(app)?);
        }
        view = view.item(&submenu.build()?);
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
    if let Some((label, command)) = id.split_once(':') {
        if let Some(kind) = Kind::of(label) {
            crate::widget::handle_menu(app, kind, command);
            return;
        }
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
