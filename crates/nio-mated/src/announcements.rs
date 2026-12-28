//! Finds what NIO announced about the software versions of the cars. NIO's team publishes an
//! article for most versions in the community of its app. Listing the articles of an author needs
//! the login; the articles themselves are public and are read without it.

use nio_auth::{SavedLogin, SessionMachine};
use nio_fetch::{HttpRequest, SessionClient, Transport};
use nio_store::releases::ReleaseNote;
use nio_store::Store;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use url::Url;

use crate::fetch::NoRenewer;

/// The posts of 护林员木乔, certified by NIO as the author of its system updates.
const POSTS_URL: &str = "https://gateway-front-external.nio.com/moat/2001244/app/bs/mix/in/user/homepage/posts?account_id=448845749";
const ARTICLE_URL: &str =
    "https://gateway-front-external.nio.com/moat/10086/n/c/csd/content/detail?type=article";
const PAGE_URL: &str =
    "https://app.nio.com/app/community_content_h5/module_10050/content?type=article&is_nav_show=false";
const USER_AGENT: &str = "NIO-Mate (+https://github.com/icekale/nio-mate)";
const PAUSE: Duration = Duration::from_secs(1);
/// About 17 posts each; the author needed nine for six years.
const MAX_PAGES: usize = 15;
const MAX_TEXT: usize = 20_000;

/// Looks once for every version without an announcement. Stops at the first failure; the rest is
/// tried again the next time.
pub(crate) async fn find_announcements(
    transport: &impl Transport,
    store: &Store,
    login: SavedLogin,
    cars: &[String],
    cancel: &AtomicBool,
    now: i64,
) {
    let wanted = store
        .unannounced_releases(&login.profile, cars, now)
        .unwrap_or_default();
    if wanted.is_empty() {
        return;
    }
    let Ok(posts) = list_posts(transport, login, &wanted, cancel, now).await else {
        return;
    };
    for name in wanted {
        let Ok(found) = read_first(transport, &posts, &name, cancel).await else {
            return;
        };
        let _ = store.save_announcement(&name, found, now);
    }
}

struct Post {
    id: String,
    title: String,
}

/// Newest first, until every wanted version has its announcement.
async fn list_posts(
    transport: &impl Transport,
    login: SavedLogin,
    wanted: &[String],
    cancel: &AtomicBool,
    now: i64,
) -> Result<Vec<Post>, String> {
    let mut machine = SessionMachine::new();
    machine.restore(Some(login), now);
    let mut client = SessionClient {
        machine: &mut machine,
        transport,
        now_ms: now,
    };
    let mut posts: Vec<Post> = Vec::new();
    let mut last = String::new();
    for page in 0..MAX_PAGES {
        if page > 0 {
            tokio::time::sleep(PAUSE).await;
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".to_string());
        }
        let mut url = Url::parse(POSTS_URL).map_err(|err| err.to_string())?;
        if !last.is_empty() {
            url.query_pairs_mut().append_pair("last_id", &last);
        }
        let (_, body) = client
            .fetch(url.as_str(), "GET", &headers(), None, &mut NoRenewer)
            .await
            .map_err(|err| err.message)?;
        let data = data(body)?;
        let blocks = data["blocks"].as_array().ok_or("no posts")?;
        posts.extend(blocks.iter().filter_map(|block| {
            Some(Post {
                id: plain(&block["id"])?,
                title: block["detail"]["title"].as_str()?.to_string(),
            })
        }));
        let announced = |name: &String| {
            let mut titles = posts.iter().map(|post| &post.title);
            titles.any(|title| title.contains("发行公告") && is_about(title, name))
        };
        let next = plain(&data["last_id"]).unwrap_or_default();
        if data["has_more"] != true
            || next.is_empty()
            || next == last
            || wanted.iter().all(announced)
        {
            break;
        }
        last = next;
    }
    Ok(posts)
}

/// The announcement is preferred to the longer manual. Some consist of pictures only: then the
/// next one is read, and if none has text the link has to do.
async fn read_first(
    transport: &impl Transport,
    posts: &[Post],
    name: &str,
    cancel: &AtomicBool,
) -> Result<Option<ReleaseNote>, String> {
    let mut about: Vec<_> = posts
        .iter()
        .filter(|post| is_about(&post.title, name))
        .collect();
    about.sort_by_key(|post| !post.title.contains("发行公告"));
    let mut pictures = None;
    for post in about {
        tokio::time::sleep(PAUSE).await;
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".to_string());
        }
        let with_id = |base: &str| Url::parse_with_params(base, [("id", post.id.as_str())]);
        let url = with_id(ARTICLE_URL).map_err(|err| err.to_string())?;
        let link = with_id(PAGE_URL).map_err(|err| err.to_string())?;
        let response = transport
            .send(HttpRequest {
                url,
                method: "GET".to_string(),
                headers: headers(),
                body: None,
            })
            .await?;
        let article = data(response.json())?;
        let parts = article["content"]["content"].as_array();
        let html: String = parts
            .into_iter()
            .flatten()
            .filter_map(|part| part["attrs"]["html"].as_str())
            .collect();
        let note = ReleaseNote {
            text: article_text(&html).chars().take(MAX_TEXT).collect(),
            link: link.to_string(),
        };
        if !note.text.is_empty() {
            return Ok(Some(note));
        }
        pictures = pictures.or(Some(note));
    }
    Ok(pictures)
}

fn headers() -> BTreeMap<String, String> {
    let headers = [("Accept", "application/json"), ("User-Agent", USER_AGENT)];
    BTreeMap::from(headers.map(|(key, value)| (key.to_string(), value.to_string())))
}

fn data(body: Option<Value>) -> Result<Value, String> {
    let mut body = body.ok_or("not JSON")?;
    if body["result_code"] != "success" {
        return Err("refused".to_string());
    }
    Ok(body["data"].take())
}

fn plain(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// `系统更新｜Cedar S 雪松 2.0.0 发行公告` is about `Cedar S 2.0.0`, not about `Cedar 2.0.0`.
fn is_about(title: &str, name: &str) -> bool {
    let Some((kind, title)) = title.split_once(['｜', '|', '丨']) else {
        return false;
    };
    let update = matches!(kind.trim(), "系统更新" | "软件更新");
    update && system(name).is_some_and(|wanted| system(title) == Some(wanted))
}

/// The Latin letters before the first version number, and that number.
fn system(text: &str) -> Option<(String, String)> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let (name, rest) = text.split_at(start);
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(rest.len());
    let letters = name.chars().filter(char::is_ascii_alphabetic);
    let version = rest[..end].trim_end_matches('.').to_string();
    Some((letters.collect::<String>().to_lowercase(), version))
}

struct Element {
    tag: String,
    size: Option<f32>,
    /// Numbered, to tell the centred boxes apart; `Some(None)` is any other alignment.
    centred: Option<Option<usize>>,
}

struct Line {
    text: String,
    /// 1 to 3 for headings, 0 for the rest.
    level: usize,
    item: bool,
    centred: Option<usize>,
}

/// The text of an article, one paragraph per line: headings start with `#` to `###`, list items
/// with `•`. The page turns these into headings and lists.
fn article_text(html: &str) -> String {
    let mut open: Vec<Element> = Vec::new();
    let mut lines: Vec<Line> = Vec::new();
    let mut line = String::new();
    let mut bold = false;
    let mut boxes = 0;
    let mut rest = html;
    while !rest.is_empty() {
        let Some(tag) = rest.strip_prefix('<') else {
            let end = rest.find('<').unwrap_or(rest.len());
            let text = unescape(&rest[..end]);
            bold |= !text.trim().is_empty() && open.iter().any(|el| is(&el.tag, &["strong", "b"]));
            line.push_str(&text);
            rest = &rest[end..];
            continue;
        };
        let mut quote = None;
        let end = tag.find(|c: char| match quote {
            Some(mark) => {
                if c == mark {
                    quote = None;
                }
                false
            }
            None => {
                if matches!(c, '"' | '\'') {
                    quote = Some(c);
                }
                c == '>'
            }
        });
        let Some(end) = end else { break };
        let inside = &tag[..end];
        rest = &tag[end + 1..];
        let closing = inside.starts_with('/');
        let name = inside.trim_start_matches('/');
        let name = name.split(|c: char| !c.is_ascii_alphanumeric()).next();
        let name = name.unwrap_or("").to_ascii_lowercase();
        if !is(
            &name,
            &["span", "strong", "b", "a", "em", "i", "u", "img", ""],
        ) {
            end_line(&mut lines, &mut line, &mut bold, &open);
        }
        if closing {
            if let Some(at) = open.iter().rposition(|el| el.tag == name) {
                open.truncate(at);
            }
        } else if is(&name, &["style", "script"]) {
            let end = rest.find(&format!("</{name}")).unwrap_or(rest.len());
            rest = &rest[end..];
        } else if !name.is_empty() && !is(&name, &["br", "img", "hr", "input"]) {
            let style = |key: &str| Some(inside.split_once(key)?.1.trim_start());
            let centred = style("text-align:").map(|align| {
                align.starts_with("center").then(|| {
                    boxes += 1;
                    boxes
                })
            });
            let size = style("font-size:").and_then(|size| size.split_once("px")?.0.parse().ok());
            open.push(Element {
                tag: name,
                size,
                centred,
            });
        }
    }
    end_line(&mut lines, &mut line, &mut bold, &open);
    let lines = lines.into_iter().map(|line| match (line.level, line.item) {
        (0, false) => line.text,
        (0, true) => format!("• {}", line.text),
        (level, _) => format!("{} {}", "#".repeat(level), line.text),
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn is(tag: &str, tags: &[&str]) -> bool {
    tags.contains(&tag)
}

fn end_line(lines: &mut Vec<Line>, line: &mut String, bold: &mut bool, open: &[Element]) {
    let text = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let bold = std::mem::take(bold);
    line.clear();
    // Chapter numbers, and what is only of use beside the pictures.
    let number = text.chars().all(|c| c.is_ascii_digit());
    if number || text.contains("滑动查看") || text.starts_with("*图片") {
        return;
    }
    let item = open.iter().any(|el| el.tag == "li");
    let size = open.iter().rev().find_map(|el| el.size).unwrap_or(16.0);
    let mut level = match size {
        _ if item || text.chars().count() > 30 => 0,
        size if size >= 24.0 => 1,
        size if size >= 18.0 => 2,
        _ if bold => 3,
        _ => 0,
    };
    let centred = open.iter().rev().find_map(|el| el.centred).flatten();
    if let Some(before) = lines.last_mut() {
        if !item && centred.is_some() && before.centred == centred {
            // The line below a heading, or a sentence set in several short lines.
            if before.level == 0 {
                before.text.push(' ');
                before.text.push_str(&text);
                return;
            }
            level = 0;
        }
    }
    lines.push(Line {
        text,
        level,
        item,
        centred,
    });
}

fn unescape(text: &str) -> String {
    let text = text.replace(['\u{200b}', '\u{feff}'], "");
    let names = [
        ("&nbsp;", " "),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&amp;", "&"),
    ];
    names
        .iter()
        .fold(text, |text, (name, sign)| text.replace(name, sign))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Nio(std::sync::Mutex<Vec<HttpRequest>>);

    impl Transport for Nio {
        async fn send(&self, request: HttpRequest) -> Result<nio_fetch::HttpResponse, String> {
            let query: BTreeMap<_, _> = request.url.query_pairs().into_owned().collect();
            let post = |id: &str, title: &str| json!({"id": id, "detail": {"title": title}});
            let data = match (query.get("id").map(String::as_str), query.get("last_id")) {
                (None, None) => json!({"has_more": true, "last_id": "9", "blocks": [
                    post("1", "系统更新｜Cedar S 雪松 2.0.0 发行公告"),
                    post("2", "系统更新｜Cedar 雪松 2.0.0 版本说明书"),
                    post("3", "系统更新｜Cedar 雪松 2.0.0 发行公告"),
                ]}),
                (None, _) => json!({"has_more": false, "blocks": [
                    post("4", "学霸笔记｜Cedar 雪松 1.6.1 亮点"),
                ]}),
                (Some("3"), _) => json!({"content": {"content": [{"attrs": {"html":
                    "<style>p > a {}</style><section style=\"font-size: 24px; text-align: center\"><p>智能座舱</p><p>全维度智能</p></section>\
                     <p><strong>新增</strong></p><ul><li><p>A &amp; B</p></li></ul>\
                     <section style=\"text-align: center\"><p>更聪明</p><p>更好用</p></section>"
                }}]}}),
                _ => return Err("unexpected".to_string()),
            };
            self.0.lock().unwrap().push(request);
            Ok(nio_fetch::HttpResponse {
                status: 200,
                body: json!({"result_code": "success", "data": data})
                    .to_string()
                    .into_bytes(),
            })
        }
    }

    #[tokio::test]
    async fn the_announcement_of_the_right_system_fills_the_note() {
        let dir = std::env::temp_dir().join(format!("nio-announced-{}", nio_auth::random_uuid()));
        let store = Store::open_data_dir(&dir).unwrap();
        let day = nio_core::DAY_MS;
        for (version, name) in [("x*2.0.0", "Cedar 2.0.0"), ("x*1.6.1", "Cedar 1.6.1")] {
            let found = Some((name.to_string(), Some(day)));
            store.save_release("p", "a", version, found, 1).unwrap();
        }
        let login: SavedLogin = serde_json::from_value(json!({
            "token": "secret", "userId": "u", "deviceId": "d", "profile": "p", "cars": [],
        }))
        .unwrap();
        let nio = Nio(Default::default());
        let cancel = AtomicBool::new(false);
        let cars = ["a".to_string()];
        for now in [2 * day, 2 * day + 1] {
            find_announcements(&nio, &store, login.clone(), &cars, &cancel, now).await;
        }

        let requests = nio.0.lock().unwrap();
        assert_eq!(requests.len(), 3, "two lists and one article, once");
        assert!(requests[0].headers.contains_key("Authorization"));
        assert!(!requests[2].headers.contains_key("Authorization"));
        let earlier = store.software_history("p", "a").unwrap().earlier;
        let release = |version: &str| {
            let mut entries = earlier.iter();
            &entries
                .find(|entry| entry.version == version)
                .unwrap()
                .release
        };
        let note = release("x*2.0.0").note.as_ref().unwrap();
        assert_eq!(
            note.text,
            "# 智能座舱\n全维度智能\n### 新增\n• A & B\n更聪明 更好用"
        );
        assert!(note.link.ends_with("id=3"));
        assert!(release("x*2.0.0").note_by_nio);
        assert_eq!(release("x*1.6.1").note, None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
