//! Vehicle photo storage, mirroring `scripts/vehicle-photos.ts`.

use nio_api::{WorkspaceRequest, WorkspaceResponse, WorkspaceScope};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub const PHOTO_ANGLES: [&str; 5] = ["side", "front45", "rear45", "front", "rear"];
const MAX_BYTES: usize = 12 * 1024 * 1024;
const TYPES: [(&str, &str); 3] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("webp", "image/webp"),
];

fn err(status: u16, error: &str) -> WorkspaceResponse {
    WorkspaceResponse::json(status, json!({"ok": false, "error": error}))
}

fn ok(dir: &Path) -> WorkspaceResponse {
    WorkspaceResponse::json(200, json!({"ok": true, "photos": photos_json(dir)}))
}

/// Same scope rules as `scripts/scope.ts` `resolveVehicleDataDir`.
pub fn resolve_photo_data_dir(base: &Path, scope: Option<&WorkspaceScope>) -> PathBuf {
    let Some(scope) = scope else {
        return base.to_path_buf();
    };
    let profile = nio_core::canonical_profile(Some(scope.profile.as_str()));
    let dir = base
        .parent()
        .unwrap_or(Path::new("/"))
        .join("profiles")
        .join(profile);
    if let Some(vehicle) = scope.vehicle_id.as_deref().filter(|v| !v.is_empty()) {
        return dir.join(vehicle);
    }
    let canonical = dir.join(nio_core::DEFAULT_VEHICLE);
    let legacy = dir.join(nio_core::scope::LEGACY_VEHICLE_DIR);
    if !canonical.exists() && legacy.exists() {
        legacy
    } else {
        canonical
    }
}

fn sniff_type(buf: &[u8]) -> Option<&'static str> {
    if buf.len() > 8 && buf[..4] == [0x89, 0x50, 0x4e, 0x47] {
        return Some("png");
    }
    if buf.len() > 3 && buf[..3] == [0xff, 0xd8, 0xff] {
        return Some("jpg");
    }
    if buf.len() > 12 && &buf[..4] == b"RIFF" && &buf[8..12] == b"WEBP" {
        return Some("webp");
    }
    None
}

fn find_photo(dir: &Path, angle: &str) -> Option<(PathBuf, &'static str)> {
    TYPES.iter().find_map(|(ext, mime)| {
        let file = dir.join(format!("{angle}.{ext}"));
        file.exists().then_some((file, *mime))
    })
}

fn mtime_ms(path: &Path) -> Option<i64> {
    let d = std::fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    let ms = d.as_millis() as i64;
    Some(ms + i64::from(d.subsec_nanos() % 1_000_000 >= 500_000))
}

fn photos_json(dir: &Path) -> Value {
    let mut photos = Map::new();
    for angle in PHOTO_ANGLES {
        let at = find_photo(dir, angle).and_then(|(file, _)| mtime_ms(&file));
        photos.insert(angle.into(), at.map(Value::from).unwrap_or(Value::Null));
    }
    Value::Object(photos)
}

fn content_length(request: &WorkspaceRequest) -> Option<u64> {
    request
        .headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<u64>().ok())
}

fn upload(request: &WorkspaceRequest, dir: &Path, angle: &str) -> WorkspaceResponse {
    if content_length(request).is_some_and(|len| len > MAX_BYTES as u64)
        || request.body.len() > MAX_BYTES
    {
        return err(413, "图片超过 12 MB");
    }
    let Some(ext) = sniff_type(&request.body) else {
        return err(400, "只支持 PNG / JPG / WebP");
    };
    if std::fs::create_dir_all(dir).is_err() {
        return err(500, "保存失败");
    }
    if let Some((old, _)) = find_photo(dir, angle) {
        let _ = std::fs::remove_file(old);
    }
    let file = dir.join(format!("{angle}.{ext}"));
    if nio_auth::write_private_atomic(&file, &request.body).is_err() {
        return err(500, "保存失败");
    }
    ok(dir)
}

/// Handles `/api/vehicle-photos` and `/api/vehicle-photos/<angle>`; `None` leaves other paths alone.
pub fn handle(request: &WorkspaceRequest, data_dir: &Path) -> Option<WorkspaceResponse> {
    let dir = data_dir.join("vehicle-photos");
    if request.path == "/api/vehicle-photos" {
        return (request.method == "GET").then(|| ok(&dir));
    }
    let angle = request.path.strip_prefix("/api/vehicle-photos/")?;
    if angle.is_empty()
        || !angle
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    {
        return None;
    }
    if !PHOTO_ANGLES.contains(&angle) {
        return Some(err(404, "unknown_angle"));
    }
    match request.method.as_str() {
        "GET" => Some(
            find_photo(&dir, angle)
                .and_then(|(file, mime)| std::fs::read(file).ok().map(|body| (body, mime)))
                .map(|(body, mime)| WorkspaceResponse {
                    status: 200,
                    content_type: mime.into(),
                    body,
                })
                .unwrap_or_else(|| err(404, "not_found")),
        ),
        "PUT" => Some(upload(request, &dir, angle)),
        "DELETE" => {
            if let Some((old, _)) = find_photo(&dir, angle) {
                let _ = std::fs::remove_file(old);
            }
            Some(ok(&dir))
        }
        _ => Some(err(405, "method_not_allowed")),
    }
}
