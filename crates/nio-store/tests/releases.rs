use nio_core::VehicleLogPosition;
use nio_store::releases::ReleaseNote;
use nio_store::Store;

const DAY: i64 = 86_400_000;

fn note(text: &str, link: &str) -> ReleaseNote {
    ReleaseNote {
        text: text.to_string(),
        link: link.to_string(),
    }
}

#[test]
fn cars_on_one_release_share_its_note() {
    let dir = std::env::temp_dir().join(format!("nio-releases-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    for (car, version) in [("a", "ET7.x*3.5.5"), ("b", "Orion.x*3.5.5")] {
        store
            .record_vehicle_log(&VehicleLogPosition {
                profile: Some("p".to_string()),
                vehicle_id: car.to_string(),
                ts: 10 * DAY,
                lat: None,
                lng: None,
                soc: None,
                range_km: None,
                actual_range_km: None,
                mileage: None,
                vehicle_state: None,
                charge_state: None,
                charging_power_w: None,
                inside_temp: None,
                outside_temp: None,
                software_version: Some(version.to_string()),
            })
            .unwrap();
    }
    let save = |car, version, note| store.save_release_note("p", car, version, note, 1);
    let shown = |car| store.software_history("p", car).unwrap().updates.remove(0);
    let named = |car, version, name: &str, day| {
        let found = Some((name.to_string(), Some(day * DAY)));
        store.save_release("p", car, version, found, 1).unwrap()
    };

    // Written before NIO told the name.
    save("a", "ET7.x*3.5.5", note(" 优化领航 \n", "")).unwrap();
    assert_eq!(shown("a").release.note, Some(note("优化领航", "")));
    named("a", "ET7.x*3.5.5", "Banyan 3.5.5", 5);
    named("a", "ET7.x*3.5.0", "Banyan 3.5.0", 2);
    named("b", "Orion.x*3.5.5", "Banyan 3.5.5", 5);
    assert_eq!(shown("a").release.note, Some(note("优化领航", "")));
    assert_eq!(shown("b").release.note, None);

    let link = "https://www.nio.cn/news/1";
    save("a", "ET7.x*3.5.5", note("优化领航\n修复问题", link)).unwrap();
    assert_eq!(
        shown("b").release.note,
        Some(note("优化领航\n修复问题", link))
    );
    assert_eq!(shown("b").release.released_at, Some(5 * DAY));
    let earlier = store.software_history("p", "a").unwrap().earlier;
    assert_eq!(earlier.len(), 1, "the version from before the records");
    assert_eq!(earlier[0].release.name.as_deref(), Some("Banyan 3.5.0"));

    assert!(save("b", "ET7.x*3.5.5", note("别的车的版本", "")).is_err());
    assert!(save("a", "ET7.x*3.5.5", note("", "javascript:alert(1)")).is_err());
    // The other settings still load with the notes beside them.
    store.read_global_settings().unwrap();
    save("b", "Orion.x*3.5.5", note("", "")).unwrap();
    assert_eq!(shown("a").release.note, None);

    // What NIO announced shows until the owner writes something, and again when that is deleted.
    let by_nio = note("官方公告", "https://app.nio.com/1");
    let announced = Some(by_nio.clone());
    store
        .save_announcement("Banyan 3.5.5", announced, 1)
        .unwrap();
    assert_eq!(shown("a").release.note, Some(by_nio.clone()));
    assert!(shown("a").release.note_by_nio);
    save("a", "ET7.x*3.5.5", note("我的笔记", "")).unwrap();
    assert_eq!(shown("b").release.note, Some(note("我的笔记", "")));
    assert!(!shown("b").release.note_by_nio);
    save("a", "ET7.x*3.5.5", note("", "")).unwrap();
    assert_eq!(shown("b").release.note, Some(by_nio));
    let _ = std::fs::remove_dir_all(&dir);
}
