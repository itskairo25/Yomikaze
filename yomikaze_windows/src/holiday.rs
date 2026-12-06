// the christmas look: falling snow, a festive glow, a red accent and a window icon with a santa hat.
// it turns itself on the first time the app opens in the season and back off after it

use std::time::Duration;

use chrono::{Datelike, Local};
use egui::{Color32, Context, Painter, Rect, pos2};

use crate::store::Settings;

pub const ACCENT_ID: &str = "christmas";
pub const RED: Color32 = Color32::from_rgb(230, 51, 69);
pub const GREEN: Color32 = Color32::from_rgb(34, 140, 87);

// december and the first week of january
pub fn in_season() -> bool {
    let today = Local::now();
    today.month() == 12 || (today.month() == 1 && today.day() <= 6)
}

// "2026" for december 2026 and january 2027 alike
fn season_id() -> String {
    let today = Local::now();
    let year = if today.month() == 1 { today.year() - 1 } else { today.year() };
    year.to_string()
}

// at launch: on for a new season, off once it's over. true when something changed
pub fn apply_season(settings: &mut Settings) -> bool {
    if in_season() {
        let id = season_id();
        if settings.holiday_season != id {
            settings.holiday_season = id;
            set_theme(settings, true);
            settings.holiday_icon = true;
            return true;
        }
    } else if settings.holiday_theme || settings.holiday_icon {
        set_theme(settings, false);
        settings.holiday_icon = false;
        return true;
    }
    false
}

// the snow and the red accent together; turning it off brings the old accent back
pub fn set_theme(settings: &mut Settings, on: bool) {
    if on {
        if settings.accent != ACCENT_ID {
            settings.holiday_previous_accent = settings.accent.clone();
        }
        settings.accent = ACCENT_ID.to_string();
    } else if settings.accent == ACCENT_ID {
        settings.accent = if settings.holiday_previous_accent.is_empty() {
            "yoru".to_string()
        } else {
            settings.holiday_previous_accent.clone()
        };
    }
    settings.holiday_theme = on;
}

// whether the window opens with the christmas icon, read before the app itself loads the settings
pub fn icon_at_start() -> bool {
    #[derive(serde::Deserialize, Default)]
    #[serde(default)]
    struct Partial {
        holiday_icon: bool,
        holiday_season: String,
    }
    if !in_season() {
        return false;
    }
    let path = crate::store::data_dir().join("settings.json");
    let partial: Partial = std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    // a new season turns the icon on as the app starts
    partial.holiday_icon || partial.holiday_season != season_id()
}

pub fn window_icon(christmas: bool) -> Option<egui::IconData> {
    // the christmas file is already 256 pixels
    let bytes: &[u8] = if christmas {
        include_bytes!("../assets/icon_christmas.png")
    } else {
        include_bytes!("../assets/icon.png")
    };
    let image = image::load_from_memory(bytes).ok()?.resize(256, 256, image::imageops::FilterType::Lanczos3).to_rgba8();
    let (width, height) = image.dimensions();
    Some(egui::IconData { rgba: image.into_raw(), width, height })
}

// red light from the top and a green glow rising from the bottom, in place of the accent glow
pub fn backdrop(painter: &Painter, rect: Rect, dark: bool) {
    let alpha = if dark { 0.26 } else { 0.16 };
    let top = Rect::from_min_size(rect.min, egui::vec2(rect.width(), 420.0));
    crate::theme::vertical_gradient(painter, top, RED.gamma_multiply(alpha), Color32::TRANSPARENT);
    let bottom = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 360.0), rect.max);
    crate::theme::vertical_gradient(painter, bottom, Color32::TRANSPARENT, GREEN.gamma_multiply(alpha * 0.85));
    crate::theme::radial_glow(painter, pos2(rect.right() - 160.0, rect.top() + 30.0), 420.0, Color32::from_rgb(255, 200, 120).gamma_multiply(alpha * 0.35));
}

// cheap hash so every flake keeps its own place, size and speed
fn noise(i: u32, salt: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65535.0
}

// snow drifting down behind the content. it only keeps moving while the window has focus
pub fn snow(ctx: &Context, painter: &Painter, rect: Rect, dark: bool) {
    let time = ctx.input(|i| i.time) as f32;
    let count = ((rect.width() * rect.height()) / 14_000.0).clamp(40.0, 140.0) as u32;
    let base = if dark { Color32::WHITE } else { Color32::from_rgb(160, 178, 214) };
    let height = rect.height() + 24.0;
    for i in 0..count {
        let size = 1.4 + noise(i, 1) * 2.6;
        // the bigger ones are closer, so they fall faster
        let speed = 18.0 + size * 9.0 + noise(i, 2) * 10.0;
        let y = (noise(i, 3) * height + time * speed) % height - 12.0;
        let sway = (time * (0.35 + noise(i, 4) * 0.5) + noise(i, 5) * 6.28).sin() * (8.0 + size * 4.0);
        let x = rect.left() + noise(i, 6) * rect.width() + sway;
        let alpha = 0.35 + noise(i, 7) * 0.45;
        painter.circle_filled(pos2(x, rect.top() + y), size, base.gamma_multiply(alpha));
    }
    if ctx.input(|i| i.viewport().focused.unwrap_or(true)) {
        ctx.request_repaint_after(Duration::from_millis(33));
    }
}
