// yomikaze's own set of category icons and colors. the ids are the same in the ios app,
// so a backup brings the icons along to the other device.

use egui::{Align2, Color32, CornerRadius, RichText, Sense, Stroke, StrokeKind, Ui, vec2};

use super::widgets;
use crate::i18n::t;
use crate::icons as icon;
use crate::store::Settings;
use crate::theme::{self, Palette};

pub const FALLBACK: &str = "folder";

pub const GROUPS: &[(&str, &[(&str, &str)])] = &[
    (
        "Reading",
        &[
            ("folder", icon::FOLDER),
            ("book", icon::BOOK_OPEN),
            ("books", icon::BOOKS),
            ("bookmark", icon::BOOKMARK_SIMPLE),
            ("clock", icon::CLOCK),
            ("hourglass", icon::HOURGLASS),
            ("pause", icon::PAUSE_CIRCLE),
            ("check", icon::SEAL_CHECK),
            ("lock", icon::LOCK_KEY),
            ("gift", icon::GIFT),
        ],
    ),
    (
        "Mood",
        &[
            ("star", icon::STAR),
            ("heart", icon::HEART),
            ("flame", icon::FIRE),
            ("bolt", icon::LIGHTNING),
            ("sparkles", icon::SPARKLE),
            ("crown", icon::CROWN),
            ("trophy", icon::TROPHY),
            ("diamond", icon::DIAMOND),
            ("smile", icon::SMILEY),
            ("mask", icon::MASK_HAPPY),
        ],
    ),
    (
        "Stories",
        &[
            ("fist", icon::HAND_FIST),
            ("shield", icon::SHIELD),
            ("wand", icon::MAGIC_WAND),
            ("eye", icon::EYE),
            ("brain", icon::BRAIN),
            ("atom", icon::ATOM),
            ("globe", icon::GLOBE_HEMISPHERE_EAST),
            ("map", icon::MAP_TRIFOLD),
            ("school", icon::GRADUATION_CAP),
            ("temple", icon::BANK),
            ("run", icon::PERSON_SIMPLE_RUN),
            ("game", icon::GAME_CONTROLLER),
            ("music", icon::MUSIC_NOTES),
            ("palette", icon::PALETTE),
            ("coffee", icon::COFFEE),
            ("plane", icon::AIRPLANE),
        ],
    ),
    (
        "Nature",
        &[
            ("moon", icon::MOON_STARS),
            ("sun", icon::SUN),
            ("rain", icon::CLOUD_RAIN),
            ("snow", icon::SNOWFLAKE),
            ("drop", icon::DROP),
            ("leaf", icon::LEAF),
            ("tree", icon::TREE),
            ("paw", icon::PAW_PRINT),
            ("cat", icon::CAT),
            ("dog", icon::DOG),
            ("fish", icon::FISH),
            ("bird", icon::BIRD),
        ],
    ),
];

// "accent" follows the app's accent color
pub const COLORS: &[(&str, Option<[u8; 3]>)] = &[
    ("accent", None),
    ("red", Some([255, 69, 58])),
    ("orange", Some([255, 148, 0])),
    ("yellow", Some([255, 204, 0])),
    ("green", Some([52, 199, 89])),
    ("teal", Some([48, 176, 199])),
    ("blue", Some([10, 132, 255])),
    ("purple", Some([175, 82, 222])),
    ("pink", Some([255, 56, 94])),
    ("gray", Some([142, 142, 147])),
];

pub fn glyph(id: &str) -> &'static str {
    GROUPS
        .iter()
        .flat_map(|(_, icons)| icons.iter())
        .find(|(key, _)| *key == id)
        .map(|(_, g)| *g)
        .unwrap_or(icon::FOLDER)
}

pub fn color(id: &str, accent: Color32) -> Color32 {
    match COLORS.iter().find(|(key, _)| *key == id) {
        Some((_, Some([r, g, b]))) => Color32::from_rgb(*r, *g, *b),
        _ => accent,
    }
}

// the icon and color ids of a category, "folder"/"accent" when none was picked
pub fn style(settings: &Settings, name: &str) -> (String, String) {
    let packed = settings.category_icons.get(name).map(String::as_str).unwrap_or("");
    let mut parts = packed.splitn(2, '|');
    let icon = parts.next().filter(|s| !s.is_empty()).unwrap_or(FALLBACK).to_string();
    let color = parts.next().filter(|s| !s.is_empty()).unwrap_or("accent").to_string();
    (icon, color)
}

pub fn set_style(settings: &mut Settings, name: &str, icon: &str, color: &str) {
    settings.category_icons.insert(name.to_string(), format!("{icon}|{color}"));
}

// the new category window, also used to change the icon of one
pub struct Editor {
    // none makes a new category
    pub editing: Option<String>,
    pub name: String,
    pub icon: String,
    pub color: String,
}

impl Editor {
    pub fn new_category() -> Self {
        Self { editing: None, name: String::new(), icon: FALLBACK.to_string(), color: "accent".to_string() }
    }

    pub fn change(settings: &Settings, name: &str) -> Self {
        let (icon, color) = style(settings, name);
        Self { editing: Some(name.to_string()), name: name.to_string(), icon, color }
    }
}

pub enum EditorResult {
    Open,
    Cancel,
    Save,
}

pub fn editor(ui: &mut Ui, editor: &mut Editor, taken: &[String], palette: &Palette) -> EditorResult {
    let mut result = EditorResult::Open;
    let trimmed = editor.name.trim().to_string();
    let name_taken = editor.editing.is_none() && taken.iter().any(|c| c.eq_ignore_ascii_case(&trimmed));
    let tint = color(&editor.color, palette.accent);

    let modal = egui::Modal::new(egui::Id::new("category-editor")).frame(theme::modal_frame(palette)).show(ui.ctx(), |ui| {
        ui.set_width(512.0);
        let title = if editor.editing.is_none() { t("New category") } else { t("Category icon") };
        ui.label(RichText::new(title).font(theme::bold_font(20.0)));
        ui.add_space(10.0);

        // preview: the tile and the pill as the library shows it
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
            theme::soft_shadow(ui.painter(), rect, 18, 4.0, 14.0, tint.gamma_multiply(0.35));
            theme::rounded_gradient(ui.painter(), rect, 18.0, theme::mix(tint, Color32::WHITE, 0.18), tint);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph(&editor.icon), theme::icon_font(30.0), Color32::WHITE);
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.add_space(12.0);
                let shown = match &editor.editing {
                    Some(name) => name.clone(),
                    None if trimmed.is_empty() => t("Name").to_string(),
                    None => trimmed.clone(),
                };
                widgets::pill_tinted(ui, &shown, Some(glyph(&editor.icon)), false, 0.0, Some(tint));
            });
        });
        ui.add_space(12.0);

        let mut enter = false;
        if editor.editing.is_none() {
            let edit = ui.add(egui::TextEdit::singleline(&mut editor.name).hint_text(t("Name")).desired_width(f32::INFINITY));
            if ui.memory(|m| m.focused().is_none()) {
                edit.request_focus();
            }
            enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let hint = if name_taken { t("You already have a category with this name.") } else { t("For example Reading, Finished or Later.") };
            let hint_color = if name_taken { Color32::from_rgb(255, 99, 99) } else { palette.secondary };
            ui.label(RichText::new(hint).size(12.5).color(hint_color));
            ui.add_space(10.0);
        }

        ui.label(RichText::new(t("Color")).font(theme::bold_font(15.0)));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for (id, _) in COLORS {
                let swatch = color(id, palette.accent);
                let (rect, response) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
                let selected = editor.color == *id;
                ui.painter().circle_filled(rect.center(), 13.0, swatch);
                if selected {
                    ui.painter().circle_stroke(rect.center(), 15.5, Stroke::new(2.0, swatch));
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon::CHECK, theme::icon_font(14.0), theme::readable_on(swatch));
                } else if response.hovered() {
                    ui.painter().circle_stroke(rect.center(), 15.5, Stroke::new(1.5, swatch.gamma_multiply(0.5)));
                }
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t(&capitalize(id))).clicked() {
                    editor.color = id.to_string();
                }
            }
        });
        ui.add_space(10.0);

        egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
            for (group, icons) in GROUPS {
                ui.label(RichText::new(t(group)).font(theme::bold_font(15.0)));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for (id, g) in *icons {
                        let selected = editor.icon == *id;
                        let (rect, response) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::click());
                        let hover = response.hovered() && !selected;
                        let fill = if selected {
                            tint
                        } else {
                            tint.gamma_multiply(if hover { 0.28 } else { 0.14 })
                        };
                        ui.painter().rect_filled(rect, CornerRadius::same(12), fill);
                        if selected {
                            ui.painter().rect_stroke(rect, CornerRadius::same(12), Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.25)), StrokeKind::Inside);
                        }
                        let fg = if selected { theme::readable_on(tint) } else { tint };
                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, *g, theme::icon_font(21.0), fg);
                        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            editor.icon = id.to_string();
                        }
                    }
                });
                ui.add_space(10.0);
            }
        });

        ui.add_space(8.0);
        let can_save = editor.editing.is_some() || (!trimmed.is_empty() && !name_taken);
        ui.horizontal(|ui| {
            if widgets::glass_button(ui, t("Cancel"), None, Some(120.0)).clicked() {
                result = EditorResult::Cancel;
            }
            let label = if editor.editing.is_none() { t("Add") } else { t("Save") };
            if widgets::primary_button(ui, label, None, Some(120.0), can_save).clicked() || (enter && can_save) {
                result = EditorResult::Save;
            }
        });
    });
    if modal.should_close() {
        if let EditorResult::Open = result {
            result = EditorResult::Cancel;
        }
    }
    result
}

fn capitalize(id: &str) -> String {
    let mut chars = id.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}
