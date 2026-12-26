//! Publishes to a minimal broker that understands just enough MQTT to write down what it gets.

use nio_mated::mqtt::{discovery, run, Settings};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Topic, whether it is retained, payload.
type Log = Arc<Mutex<Vec<(String, bool, String)>>>;

fn text(bytes: &[u8]) -> (String, &[u8]) {
    let length = u16::from_be_bytes([bytes[0], bytes[1]]) as usize;
    let text = String::from_utf8(bytes[2..2 + length].to_vec()).unwrap();
    (text, &bytes[2 + length..])
}

fn serve(mut stream: TcpStream, log: Log) -> std::io::Result<()> {
    loop {
        let mut byte = [0u8; 1];
        stream.read_exact(&mut byte)?;
        let kind = byte[0];
        let (mut length, mut shift) = (0usize, 0);
        loop {
            stream.read_exact(&mut byte)?;
            length |= ((byte[0] & 0x7f) as usize) << shift;
            shift += 7;
            if byte[0] & 0x80 == 0 {
                break;
            }
        }
        let mut body = vec![0u8; length];
        stream.read_exact(&mut body)?;
        match kind >> 4 {
            1 => {
                // Protocol name, version, flags and keep-alive, then client id and last will.
                let (_, rest) = text(&body);
                let (_, rest) = text(&rest[4..]);
                let (topic, rest) = text(rest);
                let (will, _) = text(rest);
                log.lock()
                    .unwrap()
                    .push((format!("will:{topic}"), true, will));
                stream.write_all(&[0x20, 2, 0, 0])?;
            }
            3 => {
                let (topic, rest) = text(&body);
                let payload = String::from_utf8(rest[2..].to_vec()).unwrap();
                log.lock().unwrap().push((topic, kind & 1 == 1, payload));
                stream.write_all(&[0x40, 2, rest[0], rest[1]])?;
            }
            12 => stream.write_all(&[0xd0, 0])?,
            _ => {}
        }
    }
}

fn settings(extra: &[(&str, &str)]) -> Option<Settings> {
    let base = [("NIO_MQTT_ENABLED", "1"), ("NIO_MQTT_URL", "broker.lan")];
    let find = |key: &str, list: &[(&str, &str)]| {
        let found = list.iter().find(|(name, _)| *name == key);
        found.map(|(_, value)| value.to_string())
    };
    Settings::from_lookup(|key| find(key, extra).or_else(|| find(key, &base)))
}

#[test]
fn home_assistant_gets_the_documented_entities() {
    let file = include_str!("../../../fixtures/mqtt/discovery-example.json");
    let example: Value = serde_json::from_str(file).unwrap();
    let car = nio_auth::NioCar {
        id: "raw-id".into(),
        name: "NIO Mate ET5".into(),
        model: Some("ET5".into()),
        image: None,
    };
    let id = example["car_id"].as_str().unwrap();
    let sent = discovery(&settings(&[]).unwrap(), &car, id, &json!("2.4.0"));
    let sent: serde_json::Map<String, Value> = sent.into_iter().collect();
    assert_eq!(Value::Object(sent), example["topics"]);
    let quiet = settings(&[("NIO_MQTT_DISCOVERY_PREFIX", "")]).unwrap();
    assert!(discovery(&quiet, &car, id, &Value::Null).is_empty());
    assert!(settings(&[("NIO_MQTT_ENABLED", "true")]).is_none());
    assert!(settings(&[("NIO_MQTT_URL", "http://broker.lan")]).is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn cars_and_trips_reach_the_broker_until_it_is_switched_off() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = Log::default();
    let written = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let log = written.clone();
            std::thread::spawn(move || serve(stream, log));
        }
    });

    let root = std::env::temp_dir().join(format!("nio-mqtt-{}", nio_auth::random_uuid()));
    let vectors = include_str!("../../../fixtures/session/vectors.json");
    let vectors: Value = serde_json::from_str(vectors).unwrap();
    let account = vectors["shapes"]["savedAccount"].clone();
    let account: nio_auth::SavedAccount = serde_json::from_value(account).unwrap();
    let profile = account.login.profile.clone();
    let data = root.join("data");
    let own = data.join("profiles").join(&profile);
    std::fs::create_dir_all(&own).unwrap();
    let configure = |enabled: &str| {
        let text = format!(
            "NIO_MQTT_ENABLED={enabled}\nNIO_MQTT_URL=mqtt://127.0.0.1:{port}\nNIO_MQTT_PUBLISH_SEC=10\n"
        );
        std::fs::write(own.join("config.env"), text).unwrap();
    };
    configure("1");
    let store = nio_store::Store::open_data_dir(&data.join("data")).unwrap();
    let start = nio_mated::persist::current_timestamp() - 600_000;
    let record = |minute: i64, state: i64| {
        let ts = start + minute * 60_000;
        let vehicle = json!({"result_code": "success", "data": {"vehicle_id": "vehicle-1", "status": {
            "vehicle_id": "vehicle-1",
            "soc_status": {"soc": 80 - minute, "remaining_range": 400, "sample_time": ts},
            "exterior_status": {"mileage": 1000 + minute, "vehicle_state": state},
            "position_status": {"latitude": 31.2 + minute as f64 / 100.0, "longitude": 121.5},
            "door_status": {"vehicle_lock_status": 0}
        }}});
        let dir = own.join("vehicle-1");
        nio_mated::persist::persist_vehicle(
            &store,
            &dir,
            &profile,
            "vehicle-1",
            &vehicle,
            "widget",
            ts,
        )
        .unwrap();
    };
    record(0, 2);
    let state = nio_api::build_state(
        nio_api::SessionCore::memory(Some(account)),
        "",
        Arc::new(nio_api::NoWorkspace),
        &root,
        &root,
    );
    let publisher = tokio::spawn(run(state, data.clone()));
    let car = nio_auth::vehicle_key(&profile, "vehicle-1");
    let wait = |topic: String, needle: &'static str| {
        let log = log.clone();
        async move {
            for _ in 0..250 {
                let found = log
                    .lock()
                    .unwrap()
                    .iter()
                    .rev()
                    .find_map(|(at, retained, body)| {
                        let hit = *at == topic && body.contains(needle);
                        hit.then(|| (*retained, body.clone()))
                    });
                if let Some(found) = found {
                    return found;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let topics = log.lock().unwrap();
            let topics: Vec<_> = topics.iter().map(|(at, ..)| at).collect();
            panic!("{topic} with {needle} never came: {topics:?}");
        }
    };
    let (retained, sent) = wait(format!("nio_mate/cars/{car}/state"), "parked").await;
    let sent: Value = serde_json::from_str(&sent).unwrap();
    assert!(retained);
    assert_eq!((&sent["soc"], &sent["locked"]), (&json!(80), &json!(false)));
    let example = include_str!("../../../fixtures/mqtt/state-example.json");
    let example: Value = serde_json::from_str(example).unwrap();
    let keys = |value: &Value| {
        value
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(&sent), keys(&example));

    for minute in 1..=4 {
        record(minute, 1);
    }
    record(5, 2);
    let (retained, trip) = wait(format!("nio_mate/cars/{car}/events/drive"), "\"ended\"").await;
    let trip: Value = serde_json::from_str(&trip).unwrap();
    assert!(!retained);
    assert_eq!(
        (&trip["start_soc"], &trip["end_soc"]),
        (&json!(79.0), &json!(76.0))
    );

    configure("0");
    wait("nio_mate/service/availability".into(), "offline").await;
    let log = log.lock().unwrap().clone();
    assert_eq!(log[0].0, "will:nio_mate/service/availability");
    let everything = format!("{log:?}");
    assert!(!everything.contains("vehicle-1") && !everything.contains(&profile));
    let soc = format!("homeassistant/sensor/nio_mate_{car}_soc/config");
    let last = log.iter().rev().find(|(topic, ..)| *topic == soc).unwrap();
    assert_eq!(last.2, "", "the entity is removed again");
    publisher.abort();
    std::fs::remove_dir_all(root).unwrap();
}
