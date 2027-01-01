//! Everything that is kept about the cars, in one ZIP file: tables for a spreadsheet, the ways as
//! GPX, and a text that says what each column means. Nothing in it needs this app.

use std::fmt::Write as _;
use std::io::Write as _;

use flate2::{write::DeflateEncoder, Compression, Crc};
use nio_core::words::english;
use nio_store::export::{clock, Cell, Table, Way, TABLES};
use nio_store::Store;

/// What the names and words in it are written in.
#[derive(Clone, Copy)]
pub struct Tongue {
    pub english: bool,
}

impl Tongue {
    pub fn say(self, text: &str) -> String {
        match self.english {
            true => english(text),
            false => text.to_string(),
        }
    }
}

struct Packed {
    name: String,
    crc: u32,
    size: u32,
    data: Vec<u8>,
}

fn pack(name: String, text: &str) -> Packed {
    let mut crc = Crc::new();
    crc.update(text.as_bytes());
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    // Writing to memory does not fail.
    let _ = encoder.write_all(text.as_bytes());
    Packed {
        name,
        crc: crc.sum(),
        size: crc.amount(),
        data: encoder.finish().unwrap_or_default(),
    }
}

/// The files of one car. Its folder gets a name once all cars are known.
pub struct Folder(Vec<Packed>);

/// Read from a second connection: with many trips it takes seconds.
pub fn folder(
    store: &Store,
    (profile, vehicle): (&str, &str),
    now: i64,
    until: Option<i64>,
    tongue: Tongue,
) -> nio_store::Result<Folder> {
    let mut files = Vec::new();
    for kind in &TABLES {
        let table = store.export_table(profile, vehicle, kind.name, now, until)?;
        if let Some(table) = table.filter(|table| !table.rows.is_empty()) {
            let name = format!("{}.csv", tongue.say(kind.name));
            files.push(pack(name, &csv(&table, tongue)));
        }
    }
    let mut month = (String::new(), String::new());
    let mut keep = |done: &mut (String, String)| {
        let (month, tracks) = std::mem::take(done);
        if !tracks.is_empty() {
            let name = format!("{}/{month}.gpx", tongue.say("轨迹"));
            files.push(pack(name, &format!("{GPX}{tracks}</gpx>\n")));
        }
    };
    store.export_ways(profile, vehicle, |way| {
        let started = clock(way.start_at);
        if started[..7] != month.0 {
            keep(&mut month);
            month.0 = started[..7].to_string();
        }
        track(&mut month.1, &started[..16], &way);
    })?;
    keep(&mut month);
    Ok(Folder(files))
}

const GPX: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<gpx version=\"1.1\" creator=\"NIO Mate\" xmlns=\"http://www.topografix.com/GPX/1/1\">\n";

fn xml(text: &str) -> String {
    let allowed = text
        .chars()
        .filter(|c| !c.is_control() && !['\u{fffe}', '\u{ffff}'].contains(c));
    let mut out = String::new();
    for c in allowed {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out
}

fn track(out: &mut String, started: &str, way: &Way) {
    let ends = [&way.from, &way.to].map(|end| end.as_deref().unwrap_or("?"));
    let places = match (&way.from, &way.to) {
        (None, None) => String::new(),
        _ => format!(" {} → {}", ends[0], ends[1]),
    };
    let _ = write!(
        out,
        "<trk><name>{}</name><trkseg>",
        xml(&format!("{started}{places}"))
    );
    for point in &way.points {
        let _ = write!(out, "<trkpt lat=\"{}\" lon=\"{}\">", point.lat, point.lng);
        if let Some(height) = point.height {
            let _ = write!(out, "<ele>{height}</ele>");
        }
        let utc = clock(point.sampled_at - nio_core::SHANGHAI_OFFSET_MS).replace(' ', "T");
        let _ = write!(out, "<time>{utc}Z</time></trkpt>");
    }
    out.push_str("</trkseg></trk>\n");
}

/// A spreadsheet runs what begins with these, so such a text gets a quote in front.
const FORMULA: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];

fn csv(table: &Table, tongue: Tongue) -> String {
    // Without the mark at the beginning a spreadsheet does not read it as UTF-8.
    let mut out = String::from("\u{feff}");
    let columns: Vec<_> = (0..table.kind.columns.len()).collect();
    csv_rows(&mut out, table, &columns, tongue, "\r\n");
    out
}

/// The names of these columns and what is in them, each line with this end.
pub fn csv_rows(out: &mut String, table: &Table, columns: &[usize], tongue: Tongue, end: &str) {
    let text = |text: &str| {
        let guard = if text.starts_with(FORMULA) { "'" } else { "" };
        match text.contains(['"', ',', '\r', '\n']) {
            true => format!("\"{guard}{}\"", text.replace('"', "\"\"")),
            false => format!("{guard}{text}"),
        }
    };
    let names = columns.iter().map(|index| table.kind.columns[*index].0);
    let names = names.map(|name| text(&tongue.say(name)));
    out.push_str(&names.collect::<Vec<_>>().join(","));
    out.push_str(end);
    for row in &table.rows {
        for (place, index) in columns.iter().enumerate() {
            if place > 0 {
                out.push(',');
            }
            let cell = &row[*index];
            let _ = match cell {
                Cell::Empty => Ok(()),
                Cell::Text(value) => write!(out, "{}", text(value)),
                Cell::Word(word) => write!(out, "{}", text(&tongue.say(word))),
                Cell::Number(number) => write!(out, "{number}"),
                Cell::Time(at) => write!(out, "{}", clock(*at)),
            };
        }
        out.push_str(end);
    }
}

/// What is in the file, and what each column means.
fn guide(cars: &[(String, Folder)], now: i64, tongue: Tongue) -> String {
    let say = |text: &str| tongue.say(text);
    let mut out = format!(
        "NIO Mate {}\n{} {}\n\n",
        env!("CARGO_PKG_VERSION"),
        say("导出时间"),
        clock(now)
    );
    for line in [
        "每辆车一个文件夹。表格是 CSV，用 Excel、Numbers 或 WPS 打开；轨迹是 GPX，每月一个文件，可以导入地图软件。",
        "时间都是北京时间，坐标是 WGS-84。空着的格子表示不知道，和 0 不一样。没有内容的表不会出现。",
        "文件里有准确的位置和时间，发给别人之前请留意。没有登录信息、车架号和车牌号。",
    ] {
        out.push_str(&say(line));
        out.push('\n');
    }
    let _ = writeln!(out, "\n{}", say("文件夹"));
    for (name, folder) in cars {
        let _ = writeln!(out, "  {name} ({})", folder.0.len());
    }
    for kind in &TABLES {
        let _ = writeln!(out, "\n{}.csv  {}", say(kind.name), say(kind.about));
        for (name, about) in kind.columns {
            let _ = match about.is_empty() {
                true => writeln!(out, "  {}", say(name)),
                false => writeln!(out, "  {}: {}", say(name), say(about)),
            };
        }
    }
    match tongue.english {
        true => out,
        false => out.replace(": ", "："),
    }
}

/// A name that every system takes for a folder, different from the ones before.
fn folder_name(name: &str, taken: &[(String, Folder)]) -> String {
    let allowed = |c: char| {
        if c.is_control() || "/\\:*?\"<>|".contains(c) {
            ' '
        } else {
            c
        }
    };
    let name: String = name.chars().map(allowed).take(60).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = name.trim_matches('.').trim();
    let name = if name.is_empty() { "NIO" } else { name };
    numbered(name, |name| {
        taken
            .iter()
            .any(|(other, _)| other.eq_ignore_ascii_case(name))
    })
}

/// This name, with a number when another one has it already.
pub fn numbered(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let others = (2..).map(|n| format!("{name} {n}"));
    let mut names = std::iter::once(name.to_string()).chain(others);
    names.find(|name| !taken(name)).unwrap_or_default()
}

/// The whole file, from the cars with their names.
pub fn file(cars: Vec<(String, Folder)>, now: i64, tongue: Tongue) -> Vec<u8> {
    let mut named: Vec<(String, Folder)> = Vec::new();
    for (name, folder) in cars.into_iter().filter(|(_, folder)| !folder.0.is_empty()) {
        named.push((folder_name(&name, &named), folder));
    }
    let guide = pack(
        format!("{}.txt", tongue.say("说明")),
        &guide(&named, now, tongue),
    );
    let mut zip = Zip::new(now);
    zip.add("", &guide);
    for (name, folder) in &named {
        for file in &folder.0 {
            zip.add(&format!("{name}/"), file);
        }
    }
    zip.finish()
}

/// The plain ZIP format: no file is near 4 GB, and there are a few hundred at most.
struct Zip {
    out: Vec<u8>,
    list: Vec<u8>,
    count: u16,
    /// As the format has it: seconds in pairs, and years since 1980.
    time: u16,
    day: u16,
}

impl Zip {
    fn new(now: i64) -> Self {
        let text = clock(now);
        let part = |from: usize, to: usize| text[from..to].parse::<u16>().unwrap_or(0);
        Self {
            out: Vec::new(),
            list: Vec::new(),
            count: 0,
            time: (part(11, 13) << 11) | (part(14, 16) << 5) | (part(17, 19) / 2),
            day: (part(0, 4).saturating_sub(1980) << 9) | (part(5, 7) << 5) | part(8, 10),
        }
    }

    fn add(&mut self, folder: &str, file: &Packed) {
        let name = format!("{folder}{}", file.name);
        let at = self.out.len() as u32;
        let mut head = Vec::new();
        // Version 2.0, the name is UTF-8, deflated.
        for field in [20u16, 0x0800, 8, self.time, self.day] {
            head.extend(field.to_le_bytes());
        }
        for field in [file.crc, file.data.len() as u32, file.size] {
            head.extend(field.to_le_bytes());
        }
        head.extend((name.len() as u16).to_le_bytes());
        head.extend(0u16.to_le_bytes());
        self.out.extend(b"PK\x03\x04");
        self.out.extend(&head);
        self.out.extend(name.as_bytes());
        self.out.extend(&file.data);

        self.list.extend(b"PK\x01\x02");
        self.list.extend(20u16.to_le_bytes());
        self.list.extend(&head);
        // No remark, one disk, no attributes.
        self.list.extend([0; 10]);
        self.list.extend(at.to_le_bytes());
        self.list.extend(name.as_bytes());
        self.count += 1;
    }

    fn finish(mut self) -> Vec<u8> {
        let (at, size) = (self.out.len() as u32, self.list.len() as u32);
        self.out.append(&mut self.list);
        self.out.extend(b"PK\x05\x06");
        self.out.extend([0; 4]);
        self.out.extend(self.count.to_le_bytes());
        self.out.extend(self.count.to_le_bytes());
        self.out.extend(size.to_le_bytes());
        self.out.extend(at.to_le_bytes());
        self.out.extend([0; 2]);
        self.out
    }
}
