//! Calls every operation of the frozen OpenAPI document on the daemon's workspace.

use nio_api::{StoreWorkspace, WorkspaceHandler, WorkspaceRequest, WorkspaceScope};
use nio_mated::workspace::DaemonWorkspace;
use nio_store::Store;
use serde_json::{json, Value};
use std::sync::Arc;

#[tokio::test]
async fn every_documented_operation_is_implemented() {
    let root = std::env::temp_dir().join(format!("nio-routes-{}", nio_auth::random_uuid()));
    let db = root.join("data");
    std::fs::create_dir_all(&db).unwrap();
    let ws = DaemonWorkspace::new_with_data_dir(
        Arc::new(StoreWorkspace::new(
            Store::open_data_dir(&db).unwrap(),
            "p1",
            "v1",
        )),
        root.join("config.env"),
        root.join("card-layout.json"),
        db,
    );
    let send = |method: &str, path: String, body: Value| {
        ws.serve(WorkspaceRequest {
            method: method.to_uppercase(),
            path,
            query: String::new(),
            headers: vec![],
            body: match body {
                Value::Null => b"not json".to_vec(),
                body => serde_json::to_vec(&body).unwrap(),
            },
            scope: Some(WorkspaceScope {
                profile: "p1".into(),
                vehicle_id: Some("v1".into()),
                cars: vec![],
                login: None,
                ..Default::default()
            }),
        })
    };
    let fence = json!({"name": "家", "lat": 31.2, "lng": 121.5, "radiusM": 100, "costPerKwh": 0.5, "notes": "a"});
    let created = send("post", "/api/geofences".into(), fence).await;
    let created: Value = serde_json::from_slice(&created.body).unwrap();
    let id = created["geofence"]["id"].as_str().unwrap().to_string();

    let document: Value = serde_json::from_str(include_str!(
        "../../../docs/contracts/http-api.openapi.json"
    ))
    .unwrap();
    let mut missing = Vec::new();
    for (path, item) in document["paths"].as_object().unwrap() {
        for method in ["get", "put", "post", "delete"] {
            // Fetch triggers and the stock check start real jobs; their own tests cover them.
            // `/health` belongs to the HTTP server, not to the workspace.
            if item[method].is_null()
                || path == "/health"
                || path.contains("trigger")
                || path.contains("/fetch-")
                || path.ends_with("/check")
            {
                continue;
            }
            let target = path
                .replace("{section}", "tray")
                .replace("{angle}", "front")
                .replace("/geofences/{id}", &format!("/geofences/{id}"));
            let res = send(method, target, Value::Null).await;
            let body: Value = serde_json::from_slice(&res.body).unwrap_or_default();
            // Reading a record that does not exist is a 404 as well.
            let no_record = method == "get" && path.contains('{');
            let unknown = res.status == 404 && body["error"] == "not_found" && !no_record;
            if res.status == 405 || unknown {
                missing.push(format!("{method} {path}"));
            }
        }
    }
    std::fs::remove_dir_all(root).unwrap();
    assert_eq!(missing, Vec::<String>::new());
}
