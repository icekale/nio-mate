//! The account of the person who runs this installation: how it comes to be, also for those who
//! only had `NIO_WEB_PASSWORD`, and who can open the pages.

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use nio_api::*;
use nio_auth::{dash_auth_token, Owner, OWNER_FILE};
use serde_json::{json, Value};
use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use tower::ServiceExt;

const AT_HOME: (&str, &str) = ("192.168.1.10:17861", "192.168.1.5");
const HERE: (&str, &str) = ("localhost:17861", "127.0.0.1");

struct Records(bool);

impl WorkspaceHandler for Records {
    fn has_records(&self) -> bool {
        self.0
    }

    fn serve(
        &self,
        _: WorkspaceRequest,
    ) -> Pin<Box<dyn Future<Output = WorkspaceResponse> + Send>> {
        Box::pin(async { WorkspaceResponse::json(200, json!({})) })
    }
}

struct Nas {
    root: PathBuf,
    app: axum::Router,
}

struct Answer {
    status: StatusCode,
    text: String,
    cookie: Option<String>,
}

impl Nas {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("nio-owner-{}", nio_auth::random_uuid()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("index.html"), "the pages").unwrap();
        let app = axum::Router::new();
        Self { root, app }
    }

    fn start(&mut self, environment: &str, records: bool) {
        let owner = Owner::open(self.root.join(OWNER_FILE), environment);
        let workspace = Arc::new(Records(records));
        let session = SessionCore::memory(None);
        let state = build_state(session, owner, workspace, &self.root, &self.root);
        self.app = router(state);
    }

    async fn send(
        &self,
        (host, from): (&str, &str),
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: String,
    ) -> Answer {
        let mut request = Request::builder().method(method).uri(path);
        request = request.header("host", host);
        if method != "GET" {
            request = request.header("origin", format!("http://{host}"));
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut request = request.body(Body::from(body)).unwrap();
        let from: SocketAddr = format!("{from}:50000").parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(from));
        let response = self.app.clone().oneshot(request).await.unwrap();
        let cookie = response.headers().get("set-cookie");
        let cookie = cookie.map(|value| value.to_str().unwrap().split(';').next().unwrap().into());
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        Answer {
            status,
            text,
            cookie,
        }
    }

    async fn look(&self, from: (&str, &str), path: &str, cookie: &str) -> Answer {
        let headers = [("cookie", cookie)];
        self.send(from, "GET", path, &headers, String::new()).await
    }

    async fn create(&self, from: (&str, &str), headers: &[(&str, &str)]) -> Answer {
        let form = "name=me&password=correct-horse&again=correct-horse";
        self.send(from, "POST", "/auth/create", headers, form.into())
            .await
    }

    /// The way of the pages and of every version of the apps.
    async fn enter(&self, password: &str) -> Option<String> {
        let headers = [("content-type", "application/json")];
        let body = json!({"password": password}).to_string();
        self.send(AT_HOME, "POST", "/auth/login", &headers, body)
            .await
            .cookie
    }

    async fn is_in(&self, cookie: &str) -> bool {
        self.look(AT_HOME, "/api/session", cookie).await.status == StatusCode::OK
    }
}

impl Drop for Nas {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[tokio::test]
async fn the_password_of_an_older_version_becomes_the_account() {
    let mut nas = Nas::new();
    nas.start("from-docker", true);
    let phone = format!("dash_auth={}", dash_auth_token("from-docker"));
    assert!(
        nas.is_in(&phone).await,
        "nobody is signed out by the update"
    );
    let browser = nas.enter("from-docker").await.unwrap();
    let session = nas.look(AT_HOME, "/api/session", &browser).await.text;
    let session: Value = serde_json::from_str(&session).unwrap();
    assert_eq!(session["access"]["owner"], "unnamed");

    let headers = [("cookie", browser.as_str())];
    let change =
        |current: &str| json!({"name": "me", "current": current, "password": "from-the-page"});
    let put = |body: Value| nas.send(AT_HOME, "PUT", "/api/owner", &headers, body.to_string());
    let wrong = put(change("something else")).await;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST);
    assert!(nas.is_in(&phone).await);
    let changed = put(change("from-docker")).await;
    assert_eq!(changed.status, StatusCode::OK);
    let browser = changed.cookie.unwrap();
    assert!(nas.is_in(&browser).await);
    assert!(!nas.is_in(&phone).await, "other devices are asked again");

    // Starting again with what Docker still has does not bring the old password back.
    nas.start("from-docker", true);
    assert!(nas.is_in(&browser).await);
    assert!(nas.enter("from-docker").await.is_none());
    // Another value does: that is the way in after forgetting the password.
    nas.start("another-one", true);
    assert!(!nas.is_in(&browser).await);
    assert!(nas.enter("from-the-page").await.is_none());
    assert!(nas.enter("another-one").await.is_some());
    // Without it the password stays, and the pages stay closed.
    nas.start("", true);
    assert!(nas.enter("another-one").await.is_some());
    assert!(!nas.is_in("").await);
    let saved = std::fs::read_to_string(nas.root.join(OWNER_FILE)).unwrap();
    assert!(!saved.contains("another-one"));
}

#[tokio::test]
async fn a_new_installation_belongs_to_the_first_one_at_home() {
    let mut nas = Nas::new();
    nas.start("", false);
    let page = nas.look(AT_HOME, "/", "").await;
    assert!(page.text.contains("action=\"/auth/create\""));
    let session = nas.look(AT_HOME, "/api/session", "").await;
    assert_eq!(
        session.status,
        StatusCode::FORBIDDEN,
        "nothing else is open yet"
    );

    let domain = ("nio.example.com", "192.168.1.5");
    let outside = ("192.168.1.10:17861", "203.0.113.9");
    for from in [domain, outside] {
        assert_eq!(nas.create(from, &[]).await.status, StatusCode::FORBIDDEN);
    }
    let proxied = [("x-forwarded-for", "203.0.113.9")];
    let through_proxy = nas.create(AT_HOME, &proxied).await;
    assert_eq!(through_proxy.status, StatusCode::FORBIDDEN);
    let short = "name=me&password=short&again=short".to_string();
    let short = nas.send(AT_HOME, "POST", "/auth/create", &[], short).await;
    assert_eq!(short.status, StatusCode::BAD_REQUEST);
    assert!(!nas.root.join(OWNER_FILE).exists());

    let created = nas.create(AT_HOME, &[]).await;
    assert_eq!(created.status, StatusCode::SEE_OTHER);
    let owner = created.cookie.unwrap();
    assert!(nas.is_in(&owner).await);
    assert!(!nas.is_in("").await);
    assert!(nas.enter("correct-horse").await.is_some());
    let again = nas.create(AT_HOME, &[]).await;
    assert!(again.cookie.is_none(), "only once");
    nas.start("", false);
    assert!(nas.is_in(&owner).await, "also after a restart");
}

#[tokio::test]
async fn records_without_an_account_are_claimed_only_on_the_machine_itself() {
    let mut nas = Nas::new();
    nas.start("", true);
    let page = nas.look(AT_HOME, "/", "").await;
    assert_eq!(page.status, StatusCode::FORBIDDEN);
    assert!(page.text.contains("NIO_WEB_PASSWORD"), "says what to do");
    assert_eq!(nas.create(AT_HOME, &[]).await.status, StatusCode::FORBIDDEN);

    // On the machine itself everything goes on as before the update.
    assert_eq!(nas.look(HERE, "/", "").await.text, "the pages");
    let session = nas.look(HERE, "/api/session", "").await;
    assert_eq!(session.status, StatusCode::OK);
    assert!(session.text.contains("\"owner\":\"missing\""));
    let owner = nas.create(HERE, &[]).await.cookie.unwrap();
    assert!(nas.is_in(&owner).await);
    let session = nas.look(HERE, "/api/session", "").await;
    assert_eq!(session.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn saying_localhost_from_elsewhere_opens_nothing() {
    let mut nas = Nas::new();
    nas.start("", true);
    let forged = ("localhost:17861", "203.0.113.9");
    for path in ["/", "/api/session", "/data/vehicle.json"] {
        let answer = nas.look(forged, path, "").await;
        assert_eq!(answer.status, StatusCode::FORBIDDEN, "{path}");
    }
    assert!(nas.create(forged, &[]).await.cookie.is_none());

    // A proxy on this machine, for somebody who may be anywhere.
    let marks = [
        ("x-forwarded-for", "203.0.113.9"),
        ("x-forwarded-proto", "https"),
        ("via", "1.1 Caddy"),
    ];
    for mark in marks {
        let none = String::new();
        let answer = nas.send(HERE, "GET", "/api/session", &[mark], none).await;
        assert_eq!(answer.status, StatusCode::FORBIDDEN, "{mark:?}");
        assert!(nas.create(HERE, &[mark]).await.cookie.is_none());
    }

    assert!(!nas.root.join(OWNER_FILE).exists());
    let session = nas.look(HERE, "/api/session", "").await;
    assert_eq!(session.status, StatusCode::OK);
}

#[test]
fn a_container_knows_the_computer_it_runs_on() {
    let bridge = u32::from_ne_bytes([172, 17, 0, 1]);
    let routes = format!(
        "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\n\
         eth0\t00000000\t{bridge:08X}\t0003\t0\t0\t0\t00000000\n\
         eth0\t000011AC\t00000000\t0001\t0\t0\t0\t0000FFFF\n"
    );
    let routes_v6 = "00000000000000000000000000000000 00 00000000000000000000000000000000 00 \
         fd000000000000000000000000000001 00000400 00000001 00000000 00000003 eth0\n";
    let at = |address: &str| {
        let found = guards::gateway_behind(address.parse().unwrap(), &routes, routes_v6);
        found.unwrap_or_default()
    };
    assert_eq!(
        (at("172.17.0.1"), at("fd00::1")),
        ("eth0".into(), "eth0".into())
    );
    for other in ["172.17.0.3", "192.168.1.5", "fd00::2"] {
        assert_eq!(at(other), "");
    }
    assert_eq!(
        (at("0.0.0.0"), at("::")),
        ("".into(), "".into()),
        "no gateway"
    );

    assert!(guards::is_linked("2\n", "57\n"));
    assert!(!guards::is_linked("2\n", "2\n"), "--network host");
    assert!(!guards::is_linked("", ""), "not Linux");

    assert!(guards::hides_addresses("6.10.14-linuxkit\n"));
    assert!(guards::hides_addresses(
        "5.15.167.4-microsoft-standard-WSL2"
    ));
    assert!(!guards::hides_addresses("6.12.54-Unraid"));
}
