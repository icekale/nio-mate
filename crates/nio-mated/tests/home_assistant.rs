//! What Home Assistant gets to know about the cars, from files and records as the app keeps them.

use nio_api::WorkspaceScope;
use nio_auth::{vehicle_key, NioCar};
use nio_mated::home_assistant::cars;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[test]
fn every_car_that_was_read_is_there_and_says_why_it_stopped() {
    let root = std::env::temp_dir().join(format!("nio-home-{}", nio_auth::random_uuid()));
    let db_dir = root.join("data");
    let store = nio_store::Store::open_data_dir(&db_dir).unwrap();
    let now = nio_mated::persist::current_timestamp();
    let car = |id: &str| NioCar {
        id: id.into(),
        name: format!("我的 {id}"),
        model: Some("ES9".into()),
        image: None,
    };
    for id in ["read", "paused", "ended", "unbound"] {
        let vehicle = json!({"result_code": "success", "data": {"vehicle_id": id, "status": {
            "vehicle_id": id,
            "soc_status": {"soc": 78, "remaining_range": 466, "remaining_actual_range": 371, "sample_time": now},
            "exterior_status": {"mileage": 10289, "vehicle_state": 2},
            "position_status": {"latitude": 31.2, "longitude": 121.5, "sample_time": now},
            "tyre_status": {"front_left_wheel_press_bar": 2.4, "front_left_wheel_temp": 8},
        }}});
        let dir = root.join("profiles").join("me").join(id);
        nio_mated::persist::persist_vehicle(&store, &dir, "me", id, &vehicle, "status", now)
            .unwrap();
    }
    let ids = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
    let garage = ["read", "paused", "ended", "unbound", "never"];
    let scope = WorkspaceScope {
        garage: garage.map(|id| ("me".into(), car(id))).to_vec(),
        ended: ids(&["ended", "unbound"]),
        unbound: ids(&["unbound"]),
        ..Default::default()
    };
    let env = BTreeMap::from([("NIO_PAUSED_CARS".to_string(), "paused".to_string())]);

    let all = cars(&db_dir, &env, &scope, true, now).unwrap();
    let about: Vec<_> = all
        .iter()
        .map(|car| (car["car_id"].clone(), car["stopped"].clone()))
        .collect();
    let id = |name: &str| json!(vehicle_key("me", name));
    assert_eq!(
        about,
        [
            (id("read"), Value::Null),
            (id("paused"), json!("paused")),
            (id("ended"), json!("login")),
        ]
    );
    let first = &all[0];
    assert_eq!(
        (&first["soc"], &first["state"]),
        (&json!(78), &json!("parked"))
    );
    assert_eq!(first["range_achieved_percent"], 79.6);
    assert_eq!(first["tyre_bar"]["front_left"], 2.4);
    assert!(first["latitude"].is_f64());
    let text = format!("{all:?}");
    assert!(
        !text.contains("\"me\"") && !text.contains("\"read\""),
        "{text}"
    );

    let hidden = cars(&db_dir, &env, &scope, false, now).unwrap();
    for field in ["latitude", "longitude", "position_at", "geofence"] {
        assert_eq!(hidden[0][field], Value::Null, "{field}");
    }
    assert_eq!(hidden[0]["soc"], 78);
    std::fs::remove_dir_all(root).unwrap();
}
