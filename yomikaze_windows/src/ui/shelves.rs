// the pieces the search page and a source's page are built from: a big featured card,
// a ranked strip, a row of covers with a heading, and the loading placeholders.

use egui::{Align2, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::widgets;
use crate::app::Shared;
use crate::i18n::t;
use crate::icons as icon;
use crate::model::MangaSummary;
use crate::theme::{self, Palette};

// a heading with an icon, "See all" on the right when there's more; true when that was clicked
pub fn heading(ui: &mut Ui, glyph: &str, title: &str, see_all: bool) -> bool {
    let palette = Palette::of(ui.ctx());
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(glyph).font(theme::icon_font(18.0)).color(palette.accent));
        ui.add_space(2.0);
        ui.label(egui::RichText::new(title).font(theme::bold_font(20.0)).color(palette.text));
        if see_all {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                clicked = widgets::link_button(ui, t("See all")).clicked();
            });
        }
    });
    ui.add_space(8.0);
    clicked
}

// the first series of a list, big
pub fn hero(ui: &mut Ui, shared: &mut Shared, manga: &MangaSummary, caption: &str) -> egui::Response {
    let palette = Palette::of(ui.ctx());
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 230.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id.with("h"), response.hovered(), 0.18);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(26), palette.quaternary);
    widgets::paint_blurred_cover(ui, &mut shared.images, &manga.id, rect, 26, 1.0);
    painter.rect_filled(rect, CornerRadius::same(26), Color32::from_black_alpha((105.0 - 25.0 * hover) as u8));

    let cover = Rect::from_min_size(rect.min + vec2(22.0, 20.0 - 3.0 * hover), vec2(127.0, 190.0));
    theme::soft_shadow(&painter, cover, 12, 6.0, 18.0, Color32::from_black_alpha(90));
    widgets::paint_cover(ui, &mut shared.images, &manga.id, cover, 12, false);

    let left = cover.right() + 24.0;
    let room = (rect.right() - left - 24.0).max(40.0);
    let mut y = rect.top() + 34.0;
    painter.text(pos2(left, y), Align2::LEFT_TOP, caption, theme::bold_font(11.5), Color32::from_white_alpha(195));
    y += 22.0;
    let title = painter.layout(manga.title.clone(), theme::heavy_font(26.0), Color32::WHITE, room);
    let rows = title.rows.len().min(2);
    let title_height: f32 = title.rows.iter().take(rows).map(|r| r.rect().height()).sum();
    if title.rows.len() > 2 {
        widgets::paint_line(&painter, pos2(left, y), &manga.title, theme::heavy_font(26.0), Color32::WHITE, room);
        y += 34.0;
    } else {
        painter.galley(pos2(left, y), title, Color32::WHITE);
        y += title_height + 6.0;
    }
    let line = manga.latest_chapter.clone().or_else(|| manga.status.clone()).unwrap_or_default();
    if !line.is_empty() {
        widgets::paint_line(&painter, pos2(left, y), &line, theme::font(14.0), Color32::from_white_alpha(205), room);
    }
    let open = painter.layout_no_wrap(format!("{}  {}", icon::BOOK_OPEN, t("Open")), theme::bold_font(14.0), Color32::WHITE);
    let pill = Rect::from_min_size(pos2(left, cover.bottom() - 38.0), open.size() + vec2(30.0, 16.0));
    painter.rect_filled(pill, CornerRadius::same(255), Color32::from_white_alpha((40.0 + 30.0 * hover) as u8));
    painter.rect_stroke(pill, CornerRadius::same(255), Stroke::new(1.0, Color32::from_white_alpha(70)), StrokeKind::Inside);
    painter.galley(pill.center() - open.size() / 2.0, open, Color32::WHITE);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

// places 2 to 7 with their number in front, returns the one clicked
pub fn ranked(ui: &mut Ui, shared: &mut Shared, items: &[MangaSummary], first_rank: usize) -> Option<MangaSummary> {
    let palette = Palette::of(ui.ctx());
    let mut opened = None;
    let gap = 18.0;
    let cell = 176.0;
    let fits = ((ui.available_width() + gap) / (cell + gap)).floor().max(1.0) as usize;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (index, manga) in items.iter().take(fits).enumerate() {
            let (rect, response) = ui.allocate_exact_size(vec2(cell, 196.0), Sense::click());
            let hover = ui.ctx().animate_bool_with_time(response.id.with("h"), response.hovered(), 0.15);
            let number = (first_rank + index).to_string();
            ui.painter().text(
                pos2(rect.left(), rect.bottom() - 40.0),
                Align2::LEFT_BOTTOM,
                number,
                theme::heavy_font(66.0),
                palette.accent.gamma_multiply(0.85),
            );
            let cover = Rect::from_min_size(pos2(rect.right() - 112.0, rect.top() - 3.0 * hover), vec2(112.0, 156.0));
            widgets::paint_cover(ui, &mut shared.images, &manga.id, cover, 12, false);
            widgets::paint_line(ui.painter(), pos2(cover.left(), cover.bottom() + 8.0), &manga.title, theme::bold_font(13.0), palette.text, 112.0);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&manga.title).clicked() {
                opened = Some(manga.clone());
            }
        }
    });
    opened
}

// as many covers as fit in one line, returns the one clicked
pub fn row(ui: &mut Ui, shared: &mut Shared, items: &[MangaSummary]) -> Option<MangaSummary> {
    let mut opened = None;
    let gap = 16.0;
    let fits = ((ui.available_width() + gap) / (138.0 + gap)).floor().max(1.0) as usize;
    let width = ((ui.available_width() - gap * (fits as f32 - 1.0)) / fits as f32).min(170.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for manga in items.iter().take(fits) {
            let subtitle = manga.latest_chapter.clone().or_else(|| manga.status.clone());
            if widgets::manga_card(ui, &mut shared.images, manga, subtitle.as_deref(), width).clicked() {
                opened = Some(manga.clone());
            }
        }
    });
    opened
}

// grey covers while a row loads
pub fn placeholder_row(ui: &mut Ui) {
    let palette = Palette::of(ui.ctx());
    let gap = 16.0;
    let fits = ((ui.available_width() + gap) / (138.0 + gap)).floor().max(1.0) as usize;
    let width = ((ui.available_width() - gap * (fits as f32 - 1.0)) / fits as f32).min(170.0);
    let pulse = (ui.input(|i| i.time) * 2.4).sin() as f32 * 0.5 + 0.5;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for _ in 0..fits {
            let (rect, _) = ui.allocate_exact_size(vec2(width, width * 1.5 + 26.0), Sense::hover());
            let cover = Rect::from_min_size(rect.min, vec2(width, width * 1.5));
            ui.painter().rect_filled(cover, CornerRadius::same(14), palette.quaternary.gamma_multiply(0.5 + 0.35 * pulse));
            let line = Rect::from_min_size(pos2(rect.left(), cover.bottom() + 8.0), vec2(width * 0.7, 10.0));
            ui.painter().rect_filled(line, CornerRadius::same(5), palette.quaternary.gamma_multiply(0.5));
        }
    });
    ui.ctx().request_repaint();
}

// the icon a row of a source gets
pub fn glyph(name: &str) -> &'static str {
    match name {
        "star" => icon::STAR,
        "clock" => icon::CLOCK,
        "sparkle" => icon::SPARKLE,
        "trophy" => icon::TROPHY,
        _ => icon::FIRE,
    }
}
