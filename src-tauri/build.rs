fn main() {
    let attributes =
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&[
            "app_info",
            "account_status",
            "account_login",
            "account_refresh",
            "account_vehicles",
            "account_select",
            "account_logout",
            "account_rename",
            "account_send_code",
            "account_native_login",
            "tray_invoke",
            "radio_shown",
            "smoke_report",
        ]));
    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}
