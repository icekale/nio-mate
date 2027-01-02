//! What to say when a server gave no answer. The words of the network library are English and the
//! same for every cause, so the pages get a sentence that names the server and the log gets the cause.

use std::collections::BTreeMap;
use std::error::Error;
use std::sync::Mutex;
use url::Url;

const OFFLINE: &str = "，请检查运行 NIO Mate 的设备能否上网";
const TOO_LATE: &str = " 没有及时回应，请检查网络或稍后再试";
const BROKEN_OFF: &str = " 的连接中断，请检查网络或稍后再试";

/// The last cause written to the log, by server. An outage lasts for many requests.
static LOGGED: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

/// Only the server is named: the rest of the address can hold keys and the number of the car.
pub fn unreached(url: &Url, error: &reqwest::Error) -> String {
    let host = url.host_str().unwrap_or_default();
    let cause = cause_of(error);
    if is_news(host, &cause) {
        eprintln!("[network] {host}: {cause}");
    }
    if error.is_timeout() {
        format!("{host}{TOO_LATE}")
    } else if error.is_connect() {
        format!("连不上 {host}{OFFLINE}")
    } else {
        format!("和 {host}{BROKEN_OFF}")
    }
}

/// The next failure is a new one, also when its cause is the same.
pub fn reached(url: &Url) {
    if let Ok(mut logged) = LOGGED.lock() {
        logged.remove(url.host_str().unwrap_or_default());
    }
}

/// Whether a message is one of the above.
pub fn is_unreached(message: &str) -> bool {
    [OFFLINE, TOO_LATE, BROKEN_OFF]
        .iter()
        .any(|words| message.contains(words))
}

fn is_news(host: &str, cause: &str) -> bool {
    let Ok(mut logged) = LOGGED.lock() else {
        return true;
    };
    logged.insert(host.into(), cause.into()).as_deref() != Some(cause)
}

/// The error itself only says that sending failed; what it wraps tells DNS from a refused connection.
fn cause_of(error: &reqwest::Error) -> String {
    let mut causes = Vec::new();
    let mut next = error.source();
    while let Some(cause) = next {
        causes.push(cause.to_string());
        next = cause.source();
    }
    causes.join(": ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cause_is_logged_once_until_the_server_answers() {
        let url = Url::parse("https://logged.test/path").unwrap();
        assert!(is_news("logged.test", "dns error"));
        assert!(!is_news("logged.test", "dns error"));
        assert!(is_news("logged.test", "Connection refused"));
        reached(&url);
        assert!(is_news("logged.test", "Connection refused"));
    }
}
