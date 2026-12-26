//! Drives Chromium for the steps that need a real browser: checking the website session, the
//! website login shown over `/screen`, and device fingerprints.
//!
//! Everything here blocks and expects to run in a short-lived process of its own
//! (`nio-mated browser-visit` / `login-helper`), whose process group the daemon ends afterwards.

mod chromium;
mod fingerprint;
mod page;
mod visit;

pub use fingerprint::{activity_page_url, fingerprint, FingerprintDevice, FingerprintRequest};
pub use visit::{visit, SITE};
