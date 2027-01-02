//! NIO's picture of each car in the account, showing its real color and wheels. Each picture is
//! downloaded once, cut out of its white background and kept with the car's data.

use image::{imageops, DynamicImage, ImageFormat, ImageReader, Limits, RgbaImage};
use nio_api::{WorkspaceRequest, WorkspaceResponse, WorkspaceScope};
use serde_json::json;
use std::collections::VecDeque;
use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

const ROUTE: &str = "/api/car-images/";
const MAX_BYTES: usize = 12 * 1024 * 1024;
const LARGE: u32 = 1200;
const SMALL: u32 = 240;
const FAINT: u8 = 10;

fn err(status: u16, error: &str) -> WorkspaceResponse {
    WorkspaceResponse::json(status, json!({"ok": false, "error": error}))
}

/// Serves `/api/car-images/<car key>`; `None` leaves other paths alone. The key names the car, so
/// the list can show cars other than the selected one.
pub async fn handle(request: &WorkspaceRequest, base: &Path) -> Option<WorkspaceResponse> {
    let key = request.path.strip_prefix(ROUTE)?;
    if request.method != "GET" {
        return Some(err(405, "method_not_allowed"));
    }
    let found = request.scope.as_ref().and_then(|scope| {
        let mut cars = scope.cars.iter();
        let car = cars.find(|car| nio_auth::vehicle_key(&scope.profile, &car.id) == key)?;
        Some((scope, car, car.image.as_deref()?))
    });
    let Some((scope, car, source)) = found else {
        return Some(err(404, "not_found"));
    };
    let scope = WorkspaceScope {
        vehicle_id: Some(car.id.clone()),
        ..scope.clone()
    };
    let dir = crate::vehicle_extra::resolve_vehicle_data_dir(base, Some(&scope));
    let small = url::form_urlencoded::parse(request.query.as_bytes())
        .any(|(name, value)| name == "size" && value == "small");
    Some(match picture(&dir, source, small).await {
        Ok(body) => WorkspaceResponse {
            status: 200,
            content_type: "image/webp".into(),
            body,
        },
        Err(message) => {
            eprintln!("[nio-mated] 车辆图片读取失败: {message}");
            err(502, "car_image_failed")
        }
    })
}

pub(crate) async fn picture(dir: &Path, source: &str, small: bool) -> Result<Vec<u8>, String> {
    // A page asks for several pictures at once; the first request fetches for all of them.
    static DOWNLOAD: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let version = nio_auth::image_version(source);
    let names = [
        format!("car-image-{version}.webp"),
        format!("car-image-{version}-small.webp"),
    ];
    let wanted = dir.join(&names[usize::from(small)]);
    if let Ok(saved) = std::fs::read(&wanted) {
        return Ok(saved);
    }
    let _turn = DOWNLOAD.lock().await;
    if let Ok(saved) = std::fs::read(&wanted) {
        return Ok(saved);
    }
    let raw = download(source).await?;
    let made = tokio::task::spawn_blocking(move || prepare(&raw))
        .await
        .map_err(|e| e.to_string())??;
    for (name, bytes) in names.iter().zip(&made) {
        nio_auth::write_private_atomic(&dir.join(name), bytes).map_err(|e| e.to_string())?;
    }
    for old in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = old.file_name().to_string_lossy().into_owned();
        if name.starts_with("car-image-") && !names.contains(&name) {
            let _ = std::fs::remove_file(old.path());
        }
    }
    let [large, little] = made;
    Ok(if small { little } else { large })
}

async fn download(source: &str) -> Result<Vec<u8>, String> {
    let url = url::Url::parse(source).map_err(|e| e.to_string())?;
    let read = async {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()?;
        let mut answer = client.get(url.clone()).send().await?.error_for_status()?;
        let mut body = Vec::new();
        while let Some(chunk) = answer.chunk().await? {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_BYTES {
                break;
            }
        }
        Ok::<_, reqwest::Error>(body)
    };
    let body = read.await.map_err(|e| match e.status() {
        Some(status) => format!("HTTP {}", status.as_u16()),
        None => nio_fetch::unreached(&url, &e),
    })?;
    nio_fetch::reached(&url);
    if body.len() > MAX_BYTES {
        return Err("图片超过 12 MB".into());
    }
    Ok(body)
}

/// The large and the small picture, both cut out and trimmed to the car.
fn prepare(raw: &[u8]) -> Result<[Vec<u8>; 2], String> {
    let mut reader = ImageReader::new(Cursor::new(raw))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(6000);
    limits.max_image_height = Some(6000);
    reader.limits(limits);
    let mut picture = reader.decode().map_err(|e| e.to_string())?.into_rgba8();
    if picture.pixels().all(|p| p.0[3] == 255) {
        remove_white_background(&mut picture);
    }
    // The faint end of the shadow is much wider than the car; fade it out before trimming.
    for p in picture.pixels_mut() {
        p.0[3] = (u16::from(p.0[3].saturating_sub(FAINT)) * 255 / u16::from(255 - FAINT)) as u8;
    }
    let car = trim(picture)?;
    Ok([encode(&car, LARGE)?, encode(&car, SMALL)?])
}

/// Follows the white background inwards. The shadow under the car darkens gradually and becomes
/// transparent black; the car's outline is a sudden change, which keeps silver and white paint.
fn remove_white_background(picture: &mut RgbaImage) {
    let (width, height) = picture.dimensions();
    let level = |p: &image::Rgba<u8>| p.0[0].min(p.0[1]).min(p.0[2]);
    let gray = |p: &image::Rgba<u8>| p.0[0].max(p.0[1]).max(p.0[2]) - level(p) <= 5;
    let mut background = vec![false; width as usize * height as usize];
    let at = |x: u32, y: u32| y as usize * width as usize + x as usize;
    let mut queue = VecDeque::new();
    let top_and_bottom = (0..width).flat_map(|x| [(x, 0), (x, height - 1)]);
    let sides = (0..height).flat_map(|y| [(0, y), (width - 1, y)]);
    for (x, y) in top_and_bottom.chain(sides) {
        if level(picture.get_pixel(x, y)) >= 250 && !background[at(x, y)] {
            background[at(x, y)] = true;
            queue.push_back((x, y));
        }
    }
    let mut outline = Vec::new();
    while let Some((x, y)) = queue.pop_front() {
        let here = level(picture.get_pixel(x, y));
        let near = [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ];
        for (x, y) in near.into_iter().filter(|(x, y)| *x < width && *y < height) {
            let next = picture.get_pixel(x, y);
            let shade = level(next);
            if background[at(x, y)] {
                continue;
            }
            if gray(next) && shade >= 30 && (shade >= 250 || shade.abs_diff(here) <= 8) {
                background[at(x, y)] = true;
                queue.push_back((x, y));
            } else {
                outline.push((x, y));
            }
        }
    }
    // The outermost pixels are mixed with white, which would show as a bright line on dark pages.
    for (x, y) in outline {
        background[at(x, y)] = true;
    }
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        if background[at(x, y)] {
            pixel.0 = [0, 0, 0, 255 - level(pixel)];
        }
    }
}

fn trim(picture: RgbaImage) -> Result<RgbaImage, String> {
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, _) in picture.enumerate_pixels().filter(|(.., p)| p.0[3] > 0) {
        (left, right) = (left.min(x), right.max(x));
        (top, bottom) = (top.min(y), bottom.max(y));
    }
    if left > right {
        return Err("图片是空白的".into());
    }
    let (width, height) = (right - left + 1, bottom - top + 1);
    Ok(imageops::crop_imm(&picture, left, top, width, height).to_image())
}

fn encode(car: &RgbaImage, max_width: u32) -> Result<Vec<u8>, String> {
    let mut car = car.clone();
    if car.width() > max_width {
        // Transparent pixels have a color too; weigh it by alpha or it bleeds into the outline.
        for p in car.pixels_mut() {
            let alpha = u16::from(p.0[3]);
            for c in &mut p.0[..3] {
                *c = (u16::from(*c) * alpha / 255) as u8;
            }
        }
        let height = (car.height() * max_width / car.width()).max(1);
        car = imageops::resize(&car, max_width, height, imageops::FilterType::Triangle);
        for p in car.pixels_mut() {
            let alpha = u16::from(p.0[3]).max(1);
            for c in &mut p.0[..3] {
                *c = (u16::from(*c) * 255 / alpha).min(255) as u8;
            }
        }
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(car)
        .write_to(&mut out, ImageFormat::WebP)
        .map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    #[test]
    fn a_silver_car_keeps_its_color_when_the_white_background_goes() {
        let silver = Rgb([214, 212, 206]);
        let mut photo = RgbImage::from_pixel(400, 200, Rgb([255, 255, 255]));
        for (x, y, p) in photo.enumerate_pixels_mut() {
            if (100..300).contains(&x) && (50..120).contains(&y) {
                *p = silver;
            } else if (100..300).contains(&x) && (120..160).contains(&y) {
                let shade = 60 + ((y - 120) * 5) as u8;
                *p = Rgb([shade; 3]);
            }
        }
        let mut raw = Cursor::new(Vec::new());
        photo.write_to(&mut raw, ImageFormat::Png).unwrap();
        let [large, small] = prepare(raw.get_ref()).unwrap();
        let large = image::load_from_memory(&large).unwrap().into_rgba8();
        let small = image::load_from_memory(&small).unwrap();

        assert_eq!(
            large.get_pixel(large.width() / 2, 30).0,
            [214, 212, 206, 255]
        );
        assert!(
            large.width() < 210 && large.height() < 120,
            "trimmed to the car"
        );
        assert!(small.width() <= SMALL);
        assert!(prepare(b"not a picture").is_err());
    }
}
