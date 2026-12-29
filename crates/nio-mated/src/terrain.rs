//! How high the land is, from the Copernicus elevation model on Amazon's public data store. It comes
//! in squares of one degree, about 100 km wide: the request names the square and nothing else. The
//! squares are kept, so each is asked for once.

use nio_fetch::{HttpRequest, Transport};
use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read};
use std::path::PathBuf;
use url::Url;

const BASE_URL: &str = "https://copernicus-dem-90m.s3.amazonaws.com/";
/// The smaller pictures come first in the file; the one of 600 rows ends well before this.
const RANGE: &str = "bytes=0-2097151";
const ROWS: usize = 600;
/// A small dot is the average of 2 × 2, so its middle lies a quarter dot further.
const MIDDLE: f64 = 0.25;

pub(crate) struct Terrain<'a, T: Transport> {
    transport: &'a T,
    dir: PathBuf,
    squares: HashMap<(i32, i32), Vec<i16>>,
}

impl<'a, T: Transport> Terrain<'a, T> {
    pub(crate) fn new(transport: &'a T, dir: PathBuf) -> Self {
        Self {
            transport,
            dir,
            squares: HashMap::new(),
        }
    }

    /// Metres above the sea at a WGS-84 position.
    pub(crate) async fn height(&mut self, lat: f64, lng: f64) -> Result<f64, String> {
        let (south, west) = (lat.floor(), lng.floor());
        let key = (south as i32, west as i32);
        if !self.squares.contains_key(&key) {
            let square = self.load(key).await?;
            self.squares.insert(key, square);
        }
        let square = &self.squares[&key];
        // There is no file for a square of open sea.
        if square.is_empty() {
            return Ok(0.0);
        }
        let columns = square.len() / ROWS;
        let place = |share: f64, count: usize| {
            let at = (share * count as f64 - MIDDLE).clamp(0.0, (count - 1) as f64);
            let first = (at as usize).min(count - 2);
            (first, at - first as f64)
        };
        let (row, down) = place(south + 1.0 - lat, ROWS);
        let (column, right) = place(lng - west, columns);
        let at = |row: usize, column: usize| f64::from(square[row * columns + column]);
        let along = |row: usize| at(row, column) * (1.0 - right) + at(row, column + 1) * right;
        Ok((along(row) * (1.0 - down) + along(row + 1) * down) / 10.0)
    }

    async fn load(&self, (south, west): (i32, i32)) -> Result<Vec<i16>, String> {
        let name = format!(
            "{}{:02}_00_{}{:03}_00",
            if south < 0 { 'S' } else { 'N' },
            south.abs(),
            if west < 0 { 'W' } else { 'E' },
            west.abs()
        );
        let path = self.dir.join(format!("{name}.bin"));
        if let Ok(saved) = std::fs::read(&path) {
            if saved.len() % (ROWS * 2) == 0 {
                let (pairs, _) = saved.as_chunks();
                return Ok(pairs.iter().map(|pair| i16::from_le_bytes(*pair)).collect());
            }
        }
        let file = format!("Copernicus_DSM_COG_30_{name}_DEM");
        let response = self
            .transport
            .send(HttpRequest {
                url: Url::parse(&format!("{BASE_URL}{file}/{file}.tif"))
                    .map_err(|err| err.to_string())?,
                method: "GET".to_string(),
                headers: BTreeMap::from([("Range".to_string(), RANGE.to_string())]),
                body: None,
            })
            .await?;
        let square = match response.status {
            200 | 206 => decode(&response.body).ok_or("地形数据格式不符")?,
            404 => Vec::new(),
            status => return Err(format!("HTTP {status}")),
        };
        std::fs::create_dir_all(&self.dir).map_err(|err| err.to_string())?;
        let bytes: Vec<u8> = square.iter().flat_map(|dm| dm.to_le_bytes()).collect();
        nio_auth::write_private_atomic(&path, &bytes).map_err(|err| err.to_string())?;
        Ok(square)
    }
}

/// The second picture of the TIFF in decimetres, row by row from the north-west corner. Only the
/// layout of these files is understood: one compressed block of 32-bit numbers.
fn decode(file: &[u8]) -> Option<Vec<i16>> {
    let short = |at: usize| Some(u16::from_le_bytes(file.get(at..at + 2)?.try_into().ok()?));
    let long = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
    if file.get(..4)? != b"II*\0" {
        return None;
    }
    let first = long(4)? as usize;
    let second = long(first + 2 + usize::from(short(first)?) * 12)? as usize;
    let mut tags = HashMap::new();
    for index in 0..usize::from(short(second)?) {
        let at = second + 2 + index * 12;
        let value = match short(at + 2)? {
            3 => u32::from(short(at + 8)?),
            _ => long(at + 8)?,
        };
        tags.insert(short(at)?, value as usize);
    }
    let tag = |number: u16| tags.get(&number).copied();
    let (columns, rows, width) = (tag(256)?, tag(257)?, tag(322)?);
    let known = tag(258)? == 32 && tag(259)? == 8 && tag(317)? == 3;
    if !known || rows != ROWS || tag(323)? < rows || !(2..=width).contains(&columns) {
        return None;
    }
    let (start, length) = (tag(324)?, tag(325)?);
    let block = file.get(start..start.checked_add(length)?)?;
    let mut block = flate2::read::ZlibDecoder::new(Cursor::new(block));
    let mut line = vec![0u8; width.checked_mul(4).filter(|size| *size <= 1 << 16)?];
    let mut out = Vec::with_capacity(rows * columns);
    for _ in 0..rows {
        block.read_exact(&mut line).ok()?;
        // Each byte is kept as the difference to the one before, the highest bytes of all first.
        for index in 1..line.len() {
            line[index] = line[index].wrapping_add(line[index - 1]);
        }
        for column in 0..columns {
            let byte = |plane: usize| line[plane * width + column];
            let metres = f32::from_be_bytes([byte(0), byte(1), byte(2), byte(3)]);
            out.push((metres * 10.0).round() as i16);
        }
    }
    Some(out)
}
