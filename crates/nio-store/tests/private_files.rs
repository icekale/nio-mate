#![cfg(unix)]

use nio_store::Store;
use std::os::unix::fs::PermissionsExt;

#[test]
fn other_users_cannot_read_the_database() {
    let dir = std::env::temp_dir().join(format!("nio-private-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mode = |name: &str| {
        let meta = std::fs::metadata(dir.join(name)).unwrap();
        meta.permissions().mode() & 0o777
    };
    let store = Store::open_data_dir(&dir).unwrap();
    assert_eq!(
        (mode("nio-mate.db"), mode("nio-mate.db-wal")),
        (0o600, 0o600)
    );

    // One made by an older version.
    for name in ["nio-mate.db", "nio-mate.db-wal"] {
        let open = std::fs::Permissions::from_mode(0o644);
        std::fs::set_permissions(dir.join(name), open).unwrap();
    }
    let again = Store::open_data_dir(&dir).unwrap();
    assert_eq!(
        (mode("nio-mate.db"), mode("nio-mate.db-wal")),
        (0o600, 0o600)
    );
    drop((store, again));
    std::fs::remove_dir_all(dir).unwrap();
}
