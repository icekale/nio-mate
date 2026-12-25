fn main() {
    // Declare every app command so tauri-build autogenerates allow-*/deny-* permissions.
    // Remote origins (the loopback main window) are gated by the app ACL manifest, so the
    // commands must be listed here and referenced from capabilities via permissions/default.toml.
    // Login windows (login-a / login-b) are never listed in any capability.
    let attributes = tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&[
        "ping",
        "report_origin_test",
        "get_status",
        "login_start",
        "login_cancel",
        "inject_token",
        "clear_store",
    ]));
    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}
