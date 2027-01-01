//! Where messages go besides the notifications of the Mac app: a webhook and a Telegram chat.

use crate::alert_rules::AlertRules;
use crate::persist::current_timestamp;
use crate::vehicle_alerts::notification_payload;
use nio_core::{DAY_MS, SHANGHAI_OFFSET_MS};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

const TELEGRAM: &str = "https://api.telegram.org";
/// Longer messages are refused by Telegram.
const TELEGRAM_CHARS: usize = 4096;

#[derive(Debug, Clone, PartialEq)]
pub enum Channel {
    Webhook(String),
    Telegram {
        origin: String,
        token: String,
        chat: String,
    },
}

/// Everything the owner has filled in. Telegram needs both the bot and the chat.
pub fn channels(get: impl Fn(&str) -> Option<String>) -> Vec<Channel> {
    let value = |key: &str| {
        let text = get(key)?.trim().to_string();
        (!text.is_empty()).then_some(text)
    };
    let webhook = value("NIO_NOTIFY_WEBHOOK").map(Channel::Webhook);
    let bot = value("NIO_TELEGRAM_BOT_TOKEN").zip(value("NIO_TELEGRAM_CHAT_ID"));
    let telegram = bot.map(|(token, chat)| Channel::Telegram {
        origin: value("NIO_TELEGRAM_API_ORIGIN").unwrap_or_else(|| TELEGRAM.to_string()),
        token,
        chat,
    });
    webhook.into_iter().chain(telegram).collect()
}

/// `123456:letters`; anything else would end up in the path of the request.
fn is_bot_token(token: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    token.split_once(':').is_some_and(|(id, secret)| {
        !id.is_empty()
            && id.chars().all(|c| c.is_ascii_digit())
            && !secret.is_empty()
            && secret.chars().all(plain)
    })
}

impl Channel {
    pub fn name(&self) -> &'static str {
        let Self::Webhook(url) = self else {
            return "Telegram";
        };
        let url = url.to_ascii_lowercase();
        if url.contains("open.feishu.cn") || url.contains("open.larksuite.cn") {
            "飞书"
        } else if url.contains("qyapi.weixin.qq.com") {
            "企业微信"
        } else if url.contains("oapi.dingtalk.com") {
            "钉钉"
        } else {
            "Webhook"
        }
    }

    /// The error is for the owner and never holds the address, which is a secret in all of them.
    pub async fn send(&self, title: &str, body: &str, tag: &str, now: i64) -> Result<(), String> {
        let (url, payload) = match self {
            Self::Webhook(url) => (
                url.clone(),
                notification_payload(url, title, body, tag, now),
            ),
            Self::Telegram {
                origin,
                token,
                chat,
            } => {
                if !is_bot_token(token) {
                    return Err("Bot Token 格式不对，应该是“数字:字母”".to_string());
                }
                let text = [title, body].join("\n");
                let text: String = text.trim().chars().take(TELEGRAM_CHARS).collect();
                let url = format!("{}/bot{token}/sendMessage", origin.trim_end_matches('/'));
                (url, json!({ "chat_id": chat, "text": text }))
            }
        };
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| "无法发起网络请求")?;
        let response = client.post(url).json(&payload).send().await;
        let response = response.map_err(|_| match self {
            Self::Webhook(_) => "连不上填写的地址",
            Self::Telegram { .. } => "连不上 Telegram，请确认这台设备的网络能访问它",
        })?;
        let status = response.status();
        // The chat apps answer 200 with an error inside; other addresses may answer anything.
        let answer = match self.name() {
            "Webhook" => Value::Null,
            _ => response.json().await.unwrap_or_default(),
        };
        refusal(&answer).map_or(Ok(()), Err)?;
        if status.is_success() {
            Ok(())
        } else {
            Err(format!("对方没有接受（HTTP {}）", status.as_u16()))
        }
    }
}

/// Why a chat app did not take the message.
fn refusal(answer: &Value) -> Option<String> {
    if answer["ok"] == json!(false) {
        let reason = answer["description"].as_str().unwrap_or("");
        let known = match answer["error_code"].as_i64() {
            Some(401 | 404) => Some("Bot Token 不对，请核对后重新填写"),
            Some(403) => Some("机器人还不能给你发消息，请先在 Telegram 里给它发一条消息"),
            _ if reason.contains("chat not found") => {
                Some("找不到这个聊天。请先给机器人发一条消息，再核对 Chat ID")
            }
            _ => None,
        };
        return Some(known.map_or_else(|| format!("Telegram 没有接受：{reason}"), String::from));
    }
    let code = ["code", "errcode"]
        .iter()
        .find_map(|key| answer[*key].as_i64());
    let reason = ["msg", "errmsg"]
        .iter()
        .find_map(|key| answer[*key].as_str());
    code.filter(|code| *code != 0)
        .map(|code| format!("对方没有接受：{}（{code}）", reason.unwrap_or("原因不明")))
}

/// Pauses before the channels that did not take a message are tried again.
const PAUSES: [Duration; 4] = [
    Duration::from_secs(60),
    Duration::from_secs(5 * 60),
    Duration::from_secs(15 * 60),
    Duration::from_secs(60 * 60),
];

/// Sends to every channel on a thread of its own, because polls run inside a short-lived runtime
/// that would cancel the request. Waits for the end of the quiet hours in `rules`. Failures go to
/// the fetch log in `log_dir`. `taken` is called once, when the first channel took the message.
pub(crate) fn post(
    channels: &[Channel],
    rules: &AlertRules,
    log_dir: Option<&Path>,
    (title, body, tag): (&str, &str, &str),
    now: i64,
    taken: impl FnOnce() + Send + 'static,
) {
    if channels.is_empty() {
        return;
    }
    let (channels, rules) = (channels.to_vec(), rules.clone());
    let log_dir = log_dir.map(Path::to_path_buf);
    let message = [rules.say(title), rules.say(body), tag.to_string()];
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        if let Ok(runtime) = runtime {
            let log_dir = log_dir.as_deref();
            runtime.block_on(deliver(
                channels, &rules, log_dir, message, now, &PAUSES, taken,
            ));
        }
    });
}

async fn deliver(
    mut channels: Vec<Channel>,
    rules: &AlertRules,
    log_dir: Option<&Path>,
    [title, mut body, tag]: [String; 3],
    now: i64,
    pauses: &[Duration],
    taken: impl FnOnce(),
) {
    let began = current_timestamp();
    let mut taken = Some(taken);
    let log = |level: &str, message: String| {
        eprintln!("[push] {message}");
        let slot = match tag.as_str() {
            "checkin" | "welfare" => tag.as_str(),
            _ => "vehicle",
        };
        if let Some(dir) = log_dir {
            crate::fetch_log::append(dir, slot, level, &message, None);
        }
    };
    let mut pauses = pauses.iter();
    let mut first = true;
    loop {
        // Asked again after waking up, because timers stand still while a Mac sleeps.
        loop {
            let quiet = rules.quiet_ms(now + current_timestamp() - began);
            if quiet <= 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(quiet as u64)).await;
        }
        let mut failed = Vec::new();
        for channel in channels {
            match channel.send(&title, &body, &tag, now).await {
                Ok(()) => {
                    if let Some(taken) = taken.take() {
                        taken();
                    }
                    if !first {
                        log("info", format!("“{title}”已补发到{}", channel.name()));
                    }
                }
                Err(err) => failed.push((channel, err)),
            }
        }
        let pause = pauses.next().filter(|_| !failed.is_empty());
        if first || pause.is_none() {
            let next = pause.map_or("不再重试", |_| "稍后重试");
            for (channel, err) in &failed {
                let name = channel.name();
                log("error", format!("“{title}”没有发到{name}：{err}，{next}"));
            }
        }
        let Some(pause) = pause else {
            return;
        };
        if first {
            // What was true then may have changed by the time this arrives.
            let minute = (now + SHANGHAI_OFFSET_MS).rem_euclid(DAY_MS) / 60_000;
            let (hour, minute) = (minute / 60, minute % 60);
            let late = format!("（{hour:02}:{minute:02} 的消息，当时没有发出去）");
            body.push_str(&format!("\n{}", rules.say(&late)));
        }
        first = false;
        channels = failed.into_iter().map(|(channel, _)| channel).collect();
        tokio::time::sleep(*pause).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// Answers every request with `body` and hands over what was asked for.
    fn server(body: &'static str) -> (String, std::sync::mpsc::Receiver<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let (seen, requests) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 4096];
                let mut text = String::new();
                while !text.contains("}") {
                    let n = stream.read(&mut buf).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    text.push_str(&String::from_utf8_lossy(&buf[..n]));
                }
                let _ = seen.send(text);
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
                let _ = stream.write_all((head + body).as_bytes());
            }
        });
        (origin, requests)
    }

    fn filled(pairs: &[(&str, &str)]) -> Vec<Channel> {
        channels(|key| {
            let found = pairs.iter().find(|(name, _)| *name == key);
            found.map(|(_, value)| value.to_string())
        })
    }

    #[test]
    fn a_message_goes_to_the_webhook_and_to_telegram() {
        let (origin, requests) = server(r#"{"ok":true}"#);
        let hook = format!("{origin}/hook");
        let channels = filled(&[
            ("NIO_NOTIFY_WEBHOOK", &hook),
            ("NIO_TELEGRAM_BOT_TOKEN", " 123:abc_D-e "),
            ("NIO_TELEGRAM_CHAT_ID", "-100200"),
            ("NIO_TELEGRAM_API_ORIGIN", &origin),
        ]);
        let (done, finished) = std::sync::mpsc::channel();
        let message = ("T", "B", "vehicle");
        post(
            &channels,
            &AlertRules::default(),
            None,
            message,
            1,
            move || {
                done.send(()).unwrap();
            },
        );
        finished.recv_timeout(Duration::from_secs(8)).unwrap();
        let first = requests.recv().unwrap();
        assert!(first.starts_with("POST /hook ") && first.contains(r#""title":"T""#));
        let second = requests.recv().unwrap();
        assert!(second.starts_with("POST /bot123:abc_D-e/sendMessage "));
        assert!(second.contains(r#""chat_id":"-100200""#) && second.contains(r#""text":"T\nB""#));
        let english = AlertRules::from_lookup(|key| (key == "NIO_LANG").then(|| "en".into()));
        let message = ("家人 · 车辆未上锁", "当前电量 18%", "vehicle");
        post(&channels[..1], &english, None, message, 1, || ());
        let third = requests.recv_timeout(Duration::from_secs(8)).unwrap();
        assert!(
            third.contains(r#""title":"家人 · Car not locked""#),
            "{third}"
        );
        assert!(third.contains("Battery at 18%"), "{third}");
        // Half of the two fields is not a chat to send to.
        assert_eq!(filled(&[("NIO_TELEGRAM_BOT_TOKEN", "123:abc")]), []);
    }

    #[tokio::test]
    async fn a_message_that_was_not_taken_is_sent_again_and_noted_in_the_log() {
        let dir = std::env::temp_dir().join(format!("nio-push-{}", nio_auth::random_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        let (origin, requests) = server("{}");
        // Nothing listens on this port until the second attempt.
        let later = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = later.local_addr().unwrap();
        drop(later);
        let channels = vec![
            Channel::Webhook(format!("{origin}/works")),
            Channel::Webhook(format!("http://{address}/down")),
        ];
        let returned = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            let (mut stream, _) = std::net::TcpListener::bind(address)
                .unwrap()
                .accept()
                .unwrap();
            let mut buf = [0u8; 4096];
            let mut text = String::new();
            while !text.contains('}') {
                let n = stream.read(&mut buf).unwrap();
                text.push_str(&String::from_utf8_lossy(&buf[..n]));
            }
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
            text
        });
        let taken = std::cell::Cell::new(0);
        let message = ["低电量", "剩 15%", "vehicle"].map(str::to_string);
        // 07:05 in Shanghai.
        let now = 1_772_294_400_000 + (7 * 60 + 5) * 60_000;
        let pauses = [Duration::from_millis(900); 2];
        let rules = AlertRules::default();
        let log = Some(dir.as_path());
        let count = || taken.set(taken.get() + 1);
        deliver(channels, &rules, log, message, now, &pauses, count).await;

        let late = returned.join().unwrap();
        assert!(late.contains("剩 15%\\n（07:05 的消息，当时没有发出去）"));
        assert_eq!(requests.try_iter().count(), 1, "not twice to the other one");
        assert_eq!(taken.get(), 1);
        let logged = crate::fetch_log::snapshot(&dir, Value::Null, Value::Null, false);
        let line = |i: usize| logged["logs"][i]["message"].as_str().unwrap().to_string();
        assert!(line(1).starts_with("“低电量”没有发到Webhook：") && line(1).ends_with("稍后重试"));
        assert_eq!(line(0), "“低电量”已补发到Webhook");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_refusal_says_what_to_correct_and_never_shows_the_token() {
        let (origin, _requests) =
            server(r#"{"ok":false,"error_code":400,"description":"Bad Request: chat not found"}"#);
        let telegram = |origin: &str, token: &str| Channel::Telegram {
            origin: origin.to_string(),
            token: token.to_string(),
            chat: "1".to_string(),
        };
        let refused = telegram(&origin, "123:abc").send("T", "B", "x", 1).await;
        assert!(refused.unwrap_err().contains("先给机器人发一条消息"));
        let unreachable = telegram("http://127.0.0.1:1", "123:abc");
        let error = unreachable.send("T", "B", "x", 1).await.unwrap_err();
        assert!(error.contains("连不上 Telegram") && !error.contains("abc"));
        let error = telegram(&origin, "123:a/../b").send("T", "B", "x", 1).await;
        assert!(error.unwrap_err().contains("格式不对"));
        let ding = json!({"errcode": 310000, "errmsg": "keywords not in content"});
        assert!(refusal(&ding).unwrap().contains("keywords not in content"));
        assert_eq!(refusal(&json!({"code": 0, "msg": "success"})), None);
    }
}
