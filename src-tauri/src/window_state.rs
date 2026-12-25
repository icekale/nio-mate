//! Port of `src/lib/window-state.ts`: save/restore the main window bounds with a
//! work-area clamp so a display change never opens the window off-screen.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WorkArea {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowPlacement {
    pub width: i32,
    pub height: i32,
    pub x: Option<i32>,
    pub y: Option<i32>,
}

pub const DEFAULT_WIDTH: i32 = 1180;
pub const DEFAULT_HEIGHT: i32 = 790;
pub const MIN_WIDTH: i32 = 960;
pub const MIN_HEIGHT: i32 = 640;

fn finite(value: &serde_json::Value) -> Option<f64> {
    value.as_f64().filter(|v| v.is_finite())
}

pub fn parse_window_bounds(raw: &serde_json::Value) -> Option<WindowBounds> {
    let obj = raw.as_object()?;
    let x = finite(obj.get("x")?)?;
    let y = finite(obj.get("y")?)?;
    let width = finite(obj.get("width")?)?;
    let height = finite(obj.get("height")?)?;
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    Some(WindowBounds {
        x: x.round() as i32,
        y: y.round() as i32,
        width: width.round() as i32,
        height: height.round() as i32,
    })
}

fn overlap(a: WindowBounds, b: WorkArea) -> (i32, i32) {
    let w = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let h = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    (w.max(0), h.max(0))
}

fn clamp(value: i32, min: i32, max: i32) -> i32 {
    if max < min {
        min
    } else {
        value.min(max).max(min)
    }
}

pub fn clamp_window_bounds(saved: Option<WindowBounds>, areas: &[WorkArea]) -> WindowPlacement {
    let valid: Vec<WorkArea> = areas
        .iter()
        .copied()
        .filter(|a| a.width > 0 && a.height > 0)
        .collect();
    let width = saved
        .map(|s| s.width)
        .unwrap_or(DEFAULT_WIDTH)
        .max(MIN_WIDTH);
    let height = saved
        .map(|s| s.height)
        .unwrap_or(DEFAULT_HEIGHT)
        .max(MIN_HEIGHT);

    if valid.is_empty() {
        return match saved {
            Some(s) => WindowPlacement {
                x: Some(s.x),
                y: Some(s.y),
                width,
                height,
            },
            None => WindowPlacement {
                x: None,
                y: None,
                width,
                height,
            },
        };
    }

    let mut best: Option<(WorkArea, i64)> = None;
    if let Some(s) = saved {
        let candidate = WindowBounds { width, height, ..s };
        for area in &valid {
            let (w, h) = overlap(candidate, *area);
            if w >= 80 && h >= 40 {
                let score = i64::from(w) * i64::from(h);
                if best.as_ref().is_none_or(|(_, top)| score > *top) {
                    best = Some((*area, score));
                }
            }
        }
    }

    let Some((area, _)) = best else {
        let primary = valid[0];
        return WindowPlacement {
            x: None,
            y: None,
            width: width.min(primary.width),
            height: height.min(primary.height),
        };
    };
    let fit_width = width.min(area.width);
    let fit_height = height.min(area.height);
    let Some(saved) = saved else {
        return WindowPlacement {
            x: None,
            y: None,
            width: fit_width,
            height: fit_height,
        };
    };
    WindowPlacement {
        width: fit_width,
        height: fit_height,
        x: Some(clamp(saved.x, area.x, area.x + area.width - fit_width)),
        y: Some(clamp(saved.y, area.y, area.y + area.height - fit_height)),
    }
}

pub fn load_window_state(file: &std::path::Path) -> Option<WindowBounds> {
    let text = std::fs::read_to_string(file).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    parse_window_bounds(&value)
}

pub fn save_window_state(file: &std::path::Path, bounds: WindowBounds) -> std::io::Result<()> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let payload = serde_json::to_vec(&bounds).unwrap_or_default();
    nio_auth::write_private_atomic(file, &payload)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, format!("{e:?}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRIMARY: WorkArea = WorkArea {
        x: 0,
        y: 25,
        width: 1440,
        height: 875,
    };
    const SECONDARY: WorkArea = WorkArea {
        x: 1440,
        y: 0,
        width: 1920,
        height: 1080,
    };

    #[test]
    fn parse_rejects_incomplete_or_invalid_bounds() {
        assert_eq!(
            parse_window_bounds(
                &serde_json::json!({"x": 10, "y": 20, "width": 1180.4, "height": 790.6})
            ),
            Some(WindowBounds {
                x: 10,
                y: 20,
                width: 1180,
                height: 791
            })
        );
        assert!(parse_window_bounds(&serde_json::json!(null)).is_none());
        assert!(parse_window_bounds(
            &serde_json::json!({"x": 0, "y": 0, "width": 0, "height": 100})
        )
        .is_none());
        assert!(parse_window_bounds(&serde_json::json!({"x": 0, "y": 0, "width": 100})).is_none());
        assert!(parse_window_bounds(
            &serde_json::json!({"x": "0", "y": 0, "width": 100, "height": 100})
        )
        .is_none());
    }

    #[test]
    fn missing_or_offscreen_state_falls_back_to_centered_default_size() {
        let fresh = clamp_window_bounds(None, &[PRIMARY]);
        assert_eq!(
            (fresh.width, fresh.height, fresh.x, fresh.y),
            (1180, 790, None, None)
        );

        let offscreen = clamp_window_bounds(
            Some(WindowBounds {
                x: -5000,
                y: -5000,
                width: 1180,
                height: 790,
            }),
            &[PRIMARY, SECONDARY],
        );
        assert_eq!(
            (offscreen.width, offscreen.height, offscreen.x, offscreen.y),
            (1180, 790, None, None)
        );
    }

    #[test]
    fn valid_state_is_clamped_to_its_monitor() {
        let saved = WindowBounds {
            x: 1360,
            y: 10,
            width: 1180,
            height: 790,
        };
        let placed = clamp_window_bounds(Some(saved), &[PRIMARY, SECONDARY]);
        assert_eq!(placed.width, 1180);
        assert_eq!(placed.height, 790);
        assert_eq!(placed.x, Some(1440)); // overlap is on the secondary monitor; clamp keeps x at its left edge
        assert_eq!(placed.y, Some(10));

        let oversized = clamp_window_bounds(
            Some(WindowBounds {
                x: 0,
                y: 0,
                width: 5000,
                height: 5000,
            }),
            &[PRIMARY],
        );
        assert_eq!(oversized.width, 1440);
        assert_eq!(oversized.height, 875);
        assert_eq!(oversized.x, Some(0));
        assert_eq!(oversized.y, Some(25));
    }
}
