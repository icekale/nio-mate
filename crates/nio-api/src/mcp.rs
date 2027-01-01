//! The records for an AI assistant that speaks the Model Context Protocol, over HTTP and read only.
//! Since revision 2026-07-28 a client names the version with every request; older ones shake hands
//! first. Both are served, and nothing is remembered between two requests.

use axum::http::HeaderMap;
use nio_core::{day_bounds_from_key, DAY_MS, SHANGHAI_OFFSET_MS};
use nio_store::export::{
    clock, Cell, Kind, Period, Summed, Table, ENERGY, EVERY_CAR, JOURNEYS, PLACES, SUMS, TABLES,
    TRIPS,
};
use nio_store::Store;
use serde_json::{json, Value};

use crate::export::{csv_rows, Tongue};
use crate::server::WorkspaceScope;

const MODERN: &str = "2026-07-28";
/// Newest first.
const WITH_HANDSHAKE: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER_KEY: &str = "io.modelcontextprotocol/serverInfo";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const HEADER_MISMATCH: i64 = -32020;
const UNSUPPORTED_VERSION: i64 = -32022;

/// The tools stay the same until the program is updated.
const FRESH_MS: i64 = DAY_MS / 24;
const ROWS: usize = 100;
const MOST_ROWS: usize = 1000;

/// Columns that say where the car was, or that lead to a person.
const PERSONAL: [&str; 12] = [
    "起点",
    "终点",
    "地点",
    "门店",
    "纬度",
    "经度",
    "起点纬度",
    "起点经度",
    "终点纬度",
    "终点经度",
    "备注",
    "订单号",
];
const PERSONAL_TABLES: [&str; 2] = [PLACES, JOURNEYS];
/// The columns with the day a row is about, and those with the day until which it lasts.
const SINCE: [&str; 6] = ["开始时间", "时间", "日期", "月份", "下单时间", "从哪天起"];
const UNTIL: [&str; 2] = ["结束时间", "到哪天"];

const INSTRUCTIONS: &str = "NIO Mate 保存的用车记录，只能读。先用 list_cars 看有哪些车。问一段时间的合计（里程、电耗、次数、花费、换电和油费省下多少、急加速急减速、辅助驾驶里程）用 sum_up，不要自己把 read_table 的行加起来；问所有车时不写车名，一次就有每辆车和合计。现在的车况是「车况采样」最新的一行。空的格子表示不知道，和 0 不一样。时间都是北京时间。";

/// What a program with a key sent.
pub struct Asked {
    pub headers: HeaderMap,
    pub body: Vec<u8>,
    pub tongue: Tongue,
    /// Whether the key may read the `PERSONAL` columns.
    pub places: bool,
    /// The same cars as on the pages of the administrator; `None` without a login.
    pub scope: Option<WorkspaceScope>,
    pub now: i64,
}

/// A status and the answer; a notification has none.
pub type Answered = (u16, Option<Value>);

/// One car of the accounts, or one that has left them.
pub struct Car {
    pub name: String,
    pub model: Option<String>,
    pub former: bool,
    pub profile: String,
    pub id: String,
    /// The last record of a car that has left.
    pub until: Option<i64>,
    /// Whether the owner has it counted among all cars.
    pub counted: bool,
}

/// Opened only for a question that needs them.
pub type Records = nio_store::Result<(Store, Vec<Car>)>;

fn refusal(status: u16, id: &Value, code: i64, message: &str) -> Answered {
    let error = json!({"code": code, "message": message});
    let answer = json!({"jsonrpc": "2.0", "id": id, "error": error});
    (status, Some(answer))
}

fn versions() -> Vec<&'static str> {
    std::iter::once(MODERN).chain(WITH_HANDSHAKE).collect()
}

fn unsupported(id: &Value, version: &str) -> Answered {
    let message = "Unsupported protocol version";
    let (status, answer) = refusal(400, id, UNSUPPORTED_VERSION, message);
    let answer = answer.map(|mut answer| {
        answer["error"]["data"] = json!({"supported": versions(), "requested": version});
        answer
    });
    (status, answer)
}

/// A name that does not fit into a header comes as `=?base64?…?=`.
fn plain(header: &str) -> Option<String> {
    let inner = header.strip_prefix("=?base64?");
    match inner.and_then(|inner| inner.strip_suffix("?=")) {
        Some(inner) => String::from_utf8(nio_auth::crypto::from_base64(inner)?).ok(),
        None => Some(header.to_owned()),
    }
}

/// What the headers and the message say about the version. `Ok(true)` for the revision without a
/// handshake.
fn is_modern(asked: &Asked, id: &Value, method: &str, params: &Value) -> Result<bool, Answered> {
    let header = |name: &str| {
        asked
            .headers
            .get(name)
            .and_then(|value| value.to_str().ok())
    };
    let (meta, listed) = (&params["_meta"], header("mcp-protocol-version"));
    if meta.get(VERSION_KEY).is_none() && listed != Some(MODERN) {
        // The clients of 2025-03-26 do not name it after the handshake.
        return match listed.filter(|version| !WITH_HANDSHAKE.contains(version)) {
            Some(version) => Err(unsupported(id, version)),
            None => Ok(false),
        };
    }
    let missing = |key: &str| {
        let message = format!("Missing _meta[\"{key}\"]");
        Err(refusal(400, id, INVALID_PARAMS, &message))
    };
    let Some(version) = meta[VERSION_KEY].as_str() else {
        return missing(VERSION_KEY);
    };
    let name = params["name"].as_str();
    let expected = [
        ("MCP-Protocol-Version", Some(version)),
        ("Mcp-Method", Some(method)),
        ("Mcp-Name", name.filter(|_| method == "tools/call")),
    ];
    for (name, expected) in expected {
        if expected.is_some() && header(name).and_then(plain).as_deref() != expected {
            let message = format!("Header mismatch: {name} does not match the message");
            return Err(refusal(400, id, HEADER_MISMATCH, &message));
        }
    }
    if version != MODERN {
        return Err(unsupported(id, version));
    }
    match meta[CAPABILITIES_KEY].is_object() {
        true => Ok(true),
        false => missing(CAPABILITIES_KEY),
    }
}

pub fn answer(asked: &Asked, records: impl FnOnce() -> Records) -> Answered {
    let Ok(message) = serde_json::from_slice::<Value>(&asked.body) else {
        return refusal(400, &Value::Null, PARSE_ERROR, "Parse error");
    };
    let (id, params) = (&message["id"], &message["params"]);
    let Some(method) = message["method"].as_str() else {
        return refusal(400, &Value::Null, INVALID_REQUEST, "Invalid request");
    };
    if id.is_null() {
        return (202, None);
    }
    let modern = match is_modern(asked, id, method, params) {
        Ok(modern) => modern,
        Err(refused) => return refused,
    };
    let server = json!({
        "name": "nio-mate", "title": "NIO Mate", "version": env!("CARGO_PKG_VERSION"),
    });
    let about = json!({
        "capabilities": {"tools": {}}, "instructions": asked.tongue.say(INSTRUCTIONS),
    });
    let mut result = match method {
        "server/discover" if modern => {
            let mut result = about;
            result["supportedVersions"] = json!(versions());
            result
        }
        "initialize" if !modern => {
            let wanted = params["protocolVersion"].as_str();
            let mut known = WITH_HANDSHAKE.iter();
            let known = known.find(|version| Some(**version) == wanted);
            let mut result = about;
            result["protocolVersion"] = json!(known.unwrap_or(&WITH_HANDSHAKE[0]));
            result["serverInfo"] = server.clone();
            result
        }
        "ping" if !modern => json!({}),
        "tools/list" => json!({"tools": tools(asked)}),
        "tools/call" => match call(asked, records, params) {
            Some(result) => result,
            None => {
                let status = if modern { 400 } else { 200 };
                return refusal(status, id, INVALID_PARAMS, "Unknown tool");
            }
        },
        _ => {
            let status = if modern { 404 } else { 200 };
            return refusal(status, id, METHOD_NOT_FOUND, "Method not found");
        }
    };
    if modern {
        result["resultType"] = json!("complete");
        result["_meta"] = json!({ SERVER_KEY: server });
        if method != "tools/call" {
            result["ttlMs"] = json!(FRESH_MS);
            result["cacheScope"] = json!("private");
        }
    }
    let answer = json!({"jsonrpc": "2.0", "id": id, "result": result});
    (200, Some(answer))
}

fn allowed(places: bool) -> impl Iterator<Item = &'static Kind> {
    let tables = TABLES.iter();
    tables.filter(move |kind| places || !PERSONAL_TABLES.contains(&kind.name))
}

fn tools(asked: &Asked) -> Value {
    let say = |text: &str| asked.tongue.say(text);
    let text = |about: &str| json!({"type": "string", "description": say(about)});
    let car = text("车名，照 list_cars 给的写；只有一辆车时可以不写");
    let cars = text("车名，照 list_cars 给的写；不写就是每辆车都算，再加所有车的合计");
    let from = text("从哪天起，YYYY-MM-DD，不写就是从头");
    let to = text("到哪天为止，YYYY-MM-DD，含当天，不写就是到现在");
    let by = json!({
        "type": "string", "enum": ["all", "year", "month"],
        "description": say("合成一行、每年一行或每月一行，不写就是合成一行"),
    });
    let names: Vec<_> = allowed(asked.places).map(|kind| say(kind.name)).collect();
    let lines =
        allowed(asked.places).map(|kind| format!("{}: {}", say(kind.name), say(kind.about)));
    let lines = lines.collect::<Vec<_>>().join("\n");
    let limit = json!({
        "type": "integer", "minimum": 1, "maximum": MOST_ROWS,
        "description": say("最多几行，不写就是 100，最多 1000"),
    });
    let oldest = json!({
        "type": "boolean", "description": say("从最早的开始给，不写就是最新的在前"),
    });
    let tool = |name: &str, title: &str, about: String, properties: Value, required: Value| {
        json!({
            "name": name, "title": say(title), "description": about,
            "inputSchema": {
                "type": "object", "properties": properties, "required": required,
                "additionalProperties": false,
            },
            "annotations": {
                "readOnlyHint": true, "idempotentHint": true, "openWorldHint": false,
            },
        })
    };
    json!([
        tool(
            "list_cars",
            "有哪些车",
            say("列出每辆车的名字、车型和有记录的日期，包括已经不在账号里的老伙伴"),
            json!({}),
            json!([]),
        ),
        tool(
            "sum_up",
            "算合计",
            say("算一段时间的合计：行程、里程、电耗、换电、充电、各项花费、换电和油费省下多少、急加速急减速和辅助驾驶里程。可以每月或每年一行，也可以一次算所有车"),
            json!({"car": cars, "from": from, "to": to, "by": by}),
            json!([]),
        ),
        tool(
            "read_table",
            "看一张表",
            format!("{}\n{lines}", say("读一辆车的一张表，给出 CSV 和每一列的意思。有这些表：")),
            json!({
                "car": car, "table": {"type": "string", "enum": names}, "from": from, "to": to,
                "limit": limit, "oldest_first": oldest,
            }),
            json!(["table"]),
        ),
    ])
}

/// What went wrong comes as a result as well, so that the assistant can ask again. `None` when there
/// is no such tool.
fn call(asked: &Asked, records: impl FnOnce() -> Records, params: &Value) -> Option<Value> {
    let (tool, arguments) = (params["name"].as_str(), &params["arguments"]);
    let tool: fn(&Question) -> Result<String, Failure> = match tool? {
        "list_cars" => list_cars,
        "sum_up" => sum_up,
        "read_table" => read_table,
        _ => return None,
    };
    let found = records().map_err(Failure::Store).and_then(|(store, cars)| {
        tool(&Question {
            asked,
            arguments,
            store: &store,
            cars: &cars,
        })
    });
    let (text, failed) = match found {
        Ok(text) => (text, false),
        Err(Failure::Asked(text)) => (text, true),
        Err(Failure::Store(err)) => {
            eprintln!("[mcp] 读取记录失败: {err}");
            (asked.tongue.say("读取数据库失败"), true)
        }
    };
    Some(json!({"content": [{"type": "text", "text": text}], "isError": failed}))
}

enum Failure {
    Asked(String),
    Store(nio_store::StoreError),
}

impl From<nio_store::StoreError> for Failure {
    fn from(err: nio_store::StoreError) -> Self {
        Self::Store(err)
    }
}

struct Question<'a> {
    asked: &'a Asked,
    arguments: &'a Value,
    store: &'a Store,
    cars: &'a [Car],
}

impl Question<'_> {
    fn say(&self, text: &str) -> String {
        self.asked.tongue.say(text)
    }

    fn text(&self, key: &str) -> &str {
        self.arguments[key].as_str().unwrap_or_default().trim()
    }

    /// Asked wrongly, with what would be right.
    fn wrong(&self, why: &str, right: &[String]) -> Failure {
        let right = right.join(", ");
        Failure::Asked(format!("{}: {right}", self.say(why)))
    }

    fn car(&self) -> Result<&Car, Failure> {
        let name = self.text("car");
        let named = |car: &&Car| car.name.eq_ignore_ascii_case(name);
        match self.cars {
            [] => Err(Failure::Asked(self.say("还没有登录，没有可以看的车"))),
            [only] if name.is_empty() => Ok(only),
            cars => cars.iter().find(named).ok_or_else(|| {
                let names: Vec<_> = cars.iter().map(|car| car.name.clone()).collect();
                self.wrong("请写明是哪辆车", &names)
            }),
        }
    }

    /// The first and last day that were asked for.
    fn span(&self) -> Result<[Option<&str>; 2], Failure> {
        let mut span = [None; 2];
        for (day, key) in span.iter_mut().zip(["from", "to"]) {
            let text = self.text(key);
            let valid = text.len() == 10 && day_bounds_from_key(text, SHANGHAI_OFFSET_MS).is_some();
            if !text.is_empty() && !valid {
                return Err(self.wrong("日期要写成 YYYY-MM-DD", &[key.to_owned()]));
            }
            *day = valid.then_some(text);
        }
        Ok(span)
    }
}

fn list_cars(question: &Question) -> Result<String, Failure> {
    let (asked, store) = (question.asked, question.store);
    let mut rows = Vec::new();
    for car in question.cars {
        let now = car.until.unwrap_or(asked.now);
        let days = store.vehicle_statistics(&car.profile, &car.id, now)?.days;
        rows.push(json!({
            "car": car.name, "model": car.model, "former": car.former,
            "first_day": days.first().map(|day| &day.day),
            "last_day": days.last().map(|day| &day.day),
        }));
    }
    let today = &clock(asked.now)[..10];
    Ok(json!({"today": today, "cars": rows}).to_string())
}

fn sum_up(question: &Question) -> Result<String, Failure> {
    let name = question.text("car");
    let every = [EVERY_CAR.to_string(), question.say(EVERY_CAR)];
    let every = name.is_empty() || every.iter().any(|every| every.eq_ignore_ascii_case(name));
    let cars = match question.cars {
        cars if every && !cars.is_empty() => cars,
        _ => std::slice::from_ref(question.car()?),
    };
    let [from, to] = question.span()?;
    let period = Period {
        from,
        to,
        digits: match question.text("by") {
            "month" => 7,
            "year" => 4,
            _ => 0,
        },
        now: question.asked.now,
    };
    let summed: Vec<_> = cars
        .iter()
        .map(|car| Summed {
            profile: &car.profile,
            vehicle: &car.id,
            name: &car.name,
            model: car.model.as_deref(),
            until: car.until,
            counted: car.counted,
        })
        .collect();
    let (sums, remarks) = question.store.sums(&summed, &period)?;
    if sums.rows.is_empty() {
        return Ok(question.say("这段时间没有记录"));
    }
    let heading = match cars {
        [car] => car.name.clone(),
        _ => question.say(EVERY_CAR),
    };
    let mut title = format!("{heading} · {}", question.say(SUMS.name));
    for (car, remark) in cars.iter().zip(remarks) {
        let mut line = |text: String| title.push_str(&format!("\n{} · {text}", car.name));
        if let Some(since) = remark.charges_since {
            let less = "这天以前的充电没有记录，充电的次数、度数和花费会偏少";
            line(format!("{}: {since}", question.say(less)));
        }
        if let Some((petrol, liters)) = remark.petrol {
            let petrol = question.say(petrol.unwrap_or("车主填的油耗"));
            let compared = question.say("油费对比的油车，每百公里几升");
            line(format!("{compared}: {petrol}, {liters}"));
        }
        if cars.len() > 1 && !car.counted {
            line(question.say("车主选了不计入所有车的合计"));
        }
    }
    Ok(shown(question.asked, &sums, &title))
}

/// The first and last day of a row, as far as it has any. A trip or a refill belongs to the day it
/// began, as in the sums.
fn days_of(table: &Table, row: &[Cell]) -> Option<(String, Option<String>)> {
    let columns = table.kind.columns;
    let place = |names: &[&str]| columns.iter().position(|(name, _)| names.contains(name));
    let day = |place: usize| match &row[place] {
        Cell::Time(at) => Some(clock(*at)[..10].to_owned()),
        Cell::Text(day) => Some(day.clone()),
        _ => None,
    };
    let since = day(place(&SINCE)?)?;
    let begins = [TRIPS, ENERGY].contains(&table.kind.name);
    let until = match place(&UNTIL).filter(|_| !begins) {
        Some(place) => day(place),
        None => Some(since.clone()),
    };
    Some((since, until))
}

fn read_table(question: &Question) -> Result<String, Failure> {
    let asked = question.asked;
    let (car, [from, to]) = (question.car()?, question.span()?);
    let wanted = question.text("table");
    let mut kinds = allowed(asked.places);
    let Some(kind) = kinds.find(|kind| wanted == kind.name || wanted == question.say(kind.name))
    else {
        let names = allowed(asked.places).map(|kind| question.say(kind.name));
        let names: Vec<_> = names.collect();
        return Err(question.wrong("没有这张表，或者没有允许读取。可以读的有", &names));
    };
    let table = question.store;
    let table = table.export_table(&car.profile, &car.id, kind.name, asked.now, car.until)?;
    let mut table = table.unwrap_or(Table {
        kind,
        rows: Vec::new(),
    });
    let mut rows = std::mem::take(&mut table.rows);
    if from.is_some() || to.is_some() {
        rows.retain(|row| {
            let Some((since, until)) = days_of(&table, row) else {
                return false;
            };
            // A month also counts when only some of its days were asked for.
            let reaches = |from: &str| {
                let until = until.as_deref();
                until.is_none_or(|until| until >= from || from.starts_with(until))
            };
            to.is_none_or(|to| since.as_str() <= to) && from.is_none_or(reaches)
        });
    }
    if question.arguments["oldest_first"] != true {
        rows.reverse();
    }
    let all = rows.len();
    let most = question.arguments["limit"].as_u64();
    rows.truncate(most.map_or(ROWS, |most| most as usize).clamp(1, MOST_ROWS));
    table.rows = rows;
    let mut title = format!("{} · {}", car.name, question.say(kind.name));
    title.push_str(&format!(
        " ({}): {}/{all}",
        question.say(kind.about),
        table.rows.len()
    ));
    if table.rows.len() < all {
        let more = "其余的没有给出，可以缩小日期范围，或把 limit 写大";
        title.push_str(&format!("\n{}", question.say(more)));
    }
    Ok(shown(asked, &table, &title))
}

/// A heading, what the columns mean, and the rows as CSV, which takes far fewer words than JSON.
fn shown(asked: &Asked, table: &Table, title: &str) -> String {
    let columns = table.kind.columns;
    let given = |index: &usize| asked.places || !PERSONAL.contains(&columns[*index].0);
    let given: Vec<_> = (0..columns.len()).filter(given).collect();
    let mut out = format!("{title}\n");
    for (name, about) in given.iter().map(|index| columns[*index]) {
        if !about.is_empty() {
            let (name, about) = (asked.tongue.say(name), asked.tongue.say(about));
            out.push_str(&format!("# {name}: {about}\n"));
        }
    }
    out.push('\n');
    csv_rows(&mut out, table, &given, asked.tongue, "\n");
    out
}
