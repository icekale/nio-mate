use nio_auth::{random_uuid, Reader, HOME_FILE};

#[test]
fn the_last_use_is_exact_and_written_down_once_an_hour() {
    let dir = std::env::temp_dir().join(format!("nio-auth-reader-{}", random_uuid()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(HOME_FILE);
    let last = |reader: &Reader| reader.key().unwrap().used_at;
    let on_disk = || last(&Reader::open(file.clone()));
    let (start, minute) = (1_000_000, 60_000);

    let mut reader = Reader::open(file.clone());
    let key = reader.turn_on(true).unwrap();
    assert_eq!((last(&reader), on_disk()), (None, None));

    assert!(reader.with_key(&key, start).unwrap().places);
    assert_eq!((last(&reader), on_disk()), (Some(start), Some(start)));
    for minutes in [1, 30, 59] {
        let now = start + minutes * minute;
        reader.with_key(&key, now).unwrap();
        assert_eq!((last(&reader), on_disk()), (Some(now), Some(start)));
    }
    assert!(reader.with_key("nm_wrong", start + 59 * minute).is_none());
    let hour = start + 60 * minute;
    reader.with_key(&key, hour).unwrap();
    assert_eq!((last(&reader), on_disk()), (Some(hour), Some(hour)));

    // A new settings writes down what is known.
    reader.with_key(&key, hour + minute).unwrap();
    reader.allow_places(false).unwrap();
    assert_eq!(on_disk(), Some(hour + minute));
    std::fs::remove_dir_all(&dir).unwrap();
}
