//! Asks NIO what it calls the software versions of the cars and when it released them. The
//! request names the car and the version, but carries no login. The release notes it links to are
//! only served to clients with a certificate of NIO's; `announcements` finds the public ones.

use nio_fetch::{signed_public_get, HttpRequest, Transport};
use nio_store::releases::Package;
use nio_store::Store;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use url::Url;

const RELEASE_URL: &str = "https://icar.nio.com/api/1/package/releasenote";
const PAUSE: Duration = Duration::from_secs(1);

/// Asks once for every version that has no name yet, one per second. Stops at the first failure;
/// the rest is tried again the next time.
pub(crate) async fn name_releases(
    transport: &impl Transport,
    store: &Store,
    profile: &str,
    cars: &[String],
    cancel: &AtomicBool,
    now: i64,
) {
    let mut asked = false;
    for car in cars {
        let Ok(profile) = &store.keeper(profile, car) else {
            continue;
        };
        for package in store
            .unknown_releases(profile, car, now)
            .unwrap_or_default()
        {
            if asked {
                tokio::time::sleep(PAUSE).await;
            }
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            asked = true;
            let Ok(found) = ask(transport, car, &package, now).await else {
                return;
            };
            let _ = store.save_release(profile, car, &package.version, found, now);
        }
    }
}

async fn ask(
    transport: &impl Transport,
    car: &str,
    package: &Package,
    now: i64,
) -> Result<Option<(String, Option<i64>)>, String> {
    let query = [
        ("vehicle_id", car),
        ("package_part_no", &package.part_no),
        ("package_global_version", &package.version),
    ];
    let url = Url::parse_with_params(RELEASE_URL, query).map_err(|err| err.to_string())?;
    let headers = [
        ("Accept", "application/json"),
        (
            "User-Agent",
            "NIO-Mate (+https://github.com/icekale/nio-mate)",
        ),
    ];
    let response = transport
        .send(HttpRequest {
            url: signed_public_get(url.as_str(), now)?,
            method: "GET".to_string(),
            headers: BTreeMap::from(headers.map(|(key, value)| (key.into(), value.into()))),
            body: None,
        })
        .await?;
    let body = response.json().ok_or("not JSON")?;
    if response.status != 200 {
        return Err("refused".to_string());
    }
    Ok(release(&body))
}

/// `Cedar 2.0.0 CN` is shown as `Cedar 2.0.0`. `None` when NIO does not know the version.
fn release(body: &Value) -> Option<(String, Option<i64>)> {
    let data = (body["result_code"] == "success").then(|| &body["data"])?;
    let name = data["pretty_package_version"].as_str()?.trim();
    let name = name.strip_suffix(" CN").unwrap_or(name).trim();
    let released = data["package_release_date"].as_f64();
    let released = released.filter(|seconds| *seconds > 0.0);
    (!name.is_empty()).then(|| {
        let at = released.map(|seconds| (seconds * 1000.0) as i64);
        (name.to_string(), at)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Nio(std::sync::Mutex<Vec<HttpRequest>>);

    impl Transport for Nio {
        async fn send(&self, request: HttpRequest) -> Result<nio_fetch::HttpResponse, String> {
            let newer = request.url.query().unwrap_or("").contains("2.0.0");
            self.0.lock().unwrap().push(request);
            let body = match newer {
                true => json!({"result_code": "success", "data": {
                    "pretty_package_version": "Cedar 2.0.0 CN", "package_release_date": 1_797_235_843,
                }}),
                false => json!({"result_code": "invalid_param"}),
            };
            Ok(nio_fetch::HttpResponse {
                status: 200,
                body: body.to_string().into_bytes(),
            })
        }
    }

    #[tokio::test]
    async fn every_version_is_asked_once_and_without_the_login() {
        let dir = std::env::temp_dir().join(format!("nio-releases-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let status = json!({"data": {"status": {"fota_status": {
            "current_version": "Draco.x*2.0.0", "current_part_no": "V1 CK",
            "last_version": "Draco.x*1.6.1", "last_part_no": "V1 CG",
        }}}});
        store
            .record_vehicle_snapshot(Some("p"), Some("a"), 1, None, None, None, Some(&status))
            .unwrap();
        let nio = Nio(Default::default());
        let cancel = AtomicBool::new(false);
        let cars = ["a".to_string()];
        name_releases(&nio, &store, "p", &cars, &cancel, 5).await;
        name_releases(&nio, &store, "p", &cars, &cancel, 6).await;

        let requests = nio.0.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(!requests[0].headers.contains_key("Authorization"));
        let query: BTreeMap<_, _> = requests[0].url.query_pairs().into_owned().collect();
        assert_eq!(query["package_part_no"], "V1 CK");
        assert_eq!(query["package_global_version"], "Draco.x*2.0.0");
        assert_eq!(query["sign"].len(), 32);
        let earlier = store.software_history("p", "a").unwrap().earlier;
        assert_eq!(
            earlier.len(),
            1,
            "the version NIO does not know has no name"
        );
        let release = &earlier[0].release;
        assert_eq!(release.name.as_deref(), Some("Cedar 2.0.0"));
        assert_eq!(release.released_at, Some(1_797_235_843_000));
        let _ = std::fs::remove_dir_all(dir);
    }
}
