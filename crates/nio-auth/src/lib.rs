pub mod account;
pub mod crypto;
pub mod owner;
pub mod reader;
pub mod sealed;
pub mod session;
pub mod session_machine;
pub mod store;
pub mod visitors;
pub mod web_auth;

pub use account::{checked, next_visit, signed_in, AccountResult, SavedAccount, SiteLogin};
pub use crypto::{
    decrypt_docker_raw, decrypt_electron, encrypt_docker_raw, encrypt_docker_raw_with_iv,
    encrypt_electron, encrypt_electron_with_iv, load_or_create_docker_key,
    load_or_create_electron_key, random_bytes, write_private_atomic, AuthError, AuthResult,
    ElectronEnvelope, KEY_LEN,
};
pub use owner::{check_password, new_salt, Owner, OWNER_FILE};
pub use reader::{Key, Reader, HOME_FILE, READER_FILE};
pub use session::{
    connect_login, decode_uri_component, derive_profile, image_version, is_account_profile,
    parse_web_login, random_device_id, random_uuid, sha256_hex, vehicle_key, Brand, NioCar,
    SavedLogin, WebLogin,
};
pub use session_machine::{AccountStatus, SessionMachine, BACKOFF_MS, CHECK_MS, LEAD_MS};
pub use store::{
    DockerAccountStore, ElectronSessionStore, SavedAccounts, ELECTRON_SESSION_FILE,
    SESSION_KEY_FILE,
};
pub use visitors::{password_key, Level, Rights, Visitor, Visitors};
pub use web_auth::{dash_auth_set_cookie, dash_auth_token};
