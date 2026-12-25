//! Account partition rules and token redaction (pure, unit-tested).

use serde::{Deserialize, Serialize};

use crate::parse_web_login::WebLogin;

#[allow(dead_code)] // unit-tested; wired into account rotation in the next phase
/// Electron: `const partition = previous && !previous.partition ? 1 : 0;`
/// - no previous login -> partition 0
/// - previous partition 0 or legacy `undefined` -> partition 1
/// - previous partition 1 -> partition 0
pub fn next_partition(has_previous: bool, previous_partition: Option<u8>) -> u8 {
    if !has_previous {
        0
    } else if previous_partition.unwrap_or(0) == 0 {
        1
    } else {
        0
    }
}

#[allow(dead_code)]
/// Renewal store selection: `partitions[prior.partition ?? 0]`.
pub fn renewal_partition(prior_partition: Option<u8>) -> u8 {
    prior_partition.unwrap_or(0)
}

/// Redact a token for UI/evidence: keep only a 4-char prefix and the length.
pub fn redact_token(token: &str) -> String {
    let chars: Vec<char> = token.chars().collect();
    if chars.len() <= 8 {
        return format!("[redacted:{} chars]", chars.len());
    }
    let prefix: String = chars[..4].iter().collect();
    format!("{prefix}…[redacted:{} chars]", chars.len())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RedactedLogin {
    pub token_redacted: String,
    pub token_len: usize,
    pub expires_at: Option<f64>,
    pub user_id: String,
}

impl From<&WebLogin> for RedactedLogin {
    fn from(l: &WebLogin) -> Self {
        RedactedLogin {
            token_redacted: redact_token(&l.token),
            token_len: l.token.len(),
            expires_at: l.expires_at,
            user_id: l.user_id.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partition_selection_matches_r10() {
        // no previous login -> store 0
        assert_eq!(next_partition(false, None), 0);
        // previous partition 0 -> next login store 1; renewal uses store 0
        assert_eq!(next_partition(true, Some(0)), 1);
        assert_eq!(renewal_partition(Some(0)), 0);
        // previous partition 1 -> next login store 0; renewal uses store 1
        assert_eq!(next_partition(true, Some(1)), 0);
        assert_eq!(renewal_partition(Some(1)), 1);
        // legacy previous without partition -> renew store 0, next login store 1
        assert_eq!(renewal_partition(None), 0);
        assert_eq!(next_partition(true, None), 1);
    }

    #[test]
    fn token_redaction_never_leaks_full_token() {
        let t = "vector-token-0123456789";
        let r = redact_token(t);
        assert!(!r.contains(t));
        assert!(r.starts_with("vect"));
        assert!(r.contains("23 chars"));
        assert_eq!(redact_token("short"), "[redacted:5 chars]");
        let login = WebLogin {
            token: t.into(),
            expires_at: Some(1900000000000.0),
            user_id: "user-1".into(),
        };
        let red = RedactedLogin::from(&login);
        assert_eq!(red.user_id, "user-1");
        assert!(!format!("{red:?}").contains(t));
    }
}
