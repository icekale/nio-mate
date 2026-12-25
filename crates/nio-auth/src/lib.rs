pub mod account;
pub mod crypto;
pub mod session;
pub mod session_machine;
pub mod store;
pub mod web_auth;

pub use account::{checked, next_visit, signed_in, AccountResult, SavedAccount, SiteLogin};
pub use crypto::{
    decrypt_docker_raw, decrypt_electron, encrypt_docker_raw, encrypt_docker_raw_with_iv,
    encrypt_electron, encrypt_electron_with_iv, load_or_create_docker_key,
    load_or_create_electron_key, random_bytes, write_private_atomic, AuthError, AuthResult,
    ElectronEnvelope, KEY_LEN,
};
pub use session::{
    connect_login, decode_uri_component, derive_profile, parse_web_login, random_device_id,
    random_uuid, sha256_hex, vehicle_key, NioCar, SavedLogin, WebLogin,
};
pub use session_machine::{AccountStatus, SessionMachine, BACKOFF_MS, CHECK_MS, LEAD_MS};
pub use store::{
    DockerAccountStore, ElectronSessionStore, ELECTRON_SESSION_FILE, SESSION_KEY_FILE,
};
pub use web_auth::{
    dash_auth_set_cookie, dash_auth_token, dash_view_set_cookie, is_valid_dash_view_owner,
    may_view, new_dash_view_owner, verify_dash_auth,
};
