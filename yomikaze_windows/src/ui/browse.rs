// browse lists the sources installed from source lists and your own servers.
// nothing is built in: with no source yet it points to where sources are added.

use egui::{Align2, Color32, CornerRadius, Rect, Sense, Ui, pos2, vec2, RichText};

use super::{grid, page, widgets};
use crate::app::{Route, Shared};
use crate::i18n::t;
use crate::icons as icon;
use crate::images::Kind;
use crate::model::MangaSummary;
use crate::theme::{self, Palette};

#[derive(Default)]
pub struct BrowseState {
    // your own servers, read again every few seconds
    servers: Option<(std::time::Instant, Vec<crate::opds::Server>)>,
}

pub fn show(ui: &mut Ui, state: &mut BrowseState, shared: &mut Shared) {
    let palette = Palette::of(ui.ctx());
    if state.servers.as_ref().is_none_or(|(at, _)| at.elapsed().as_secs() >= 3) {
        state.servers = Some((std::time::Instant::now(), crate::opds::servers()));
    }
    let servers = state.servers.as_ref().map(|(_, list)| list.clone()).unwrap_or_default();
    let sources = crate::ext::installed();

    page(ui, "browse", |ui| {
        ui.horizontal(|ui| {
            widgets::page_title(ui, t("Browse"));
            if !sources.is_empty() || !servers.is_empty() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let button = widgets::glass_button(ui, t("Manage sources"), Some(icon::SLIDERS_HORIZONTAL), None);
                    super::tour::mark(ui.ctx(), "sources-button", button.rect);
                    if button.clicked() {
                        shared.router.open_sources();
                    }
                });
            }
        });
        ui.add_space(12.0);

        if sources.is_empty() && servers.is_empty() {
            no_sources(ui, shared);
            return;
        }

        if !sources.is_empty() {
            ui.label(RichText::new(t("YOUR SOURCES")).font(theme::bold_font(12.0)).color(palette.secondary));
            ui.add_space(8.0);
            grid(ui, sources.len(), 240.0, 14.0, |ui, index, width| {
                let source = &sources[index];
                let languages: Vec<String> = source.languages.iter().take(4).map(|l| l.to_uppercase()).collect();
                let icon_url = super::sources::installed_icon(&source.id);
                if tile(ui, shared, icon_url, icon::PUZZLE_PIECE, &source.name, &languages.join(" "), width, &palette).clicked() {
                    shared.router.push(Route::Ext(super::sources::ExtRoute::source(&source.id)));
                }
            });
            ui.add_space(22.0);
        }

        if !servers.is_empty() {
            ui.label(RichText::new(t("Your own servers").to_uppercase()).font(theme::bold_font(12.0)).color(palette.secondary));
            ui.add_space(8.0);
            grid(ui, servers.len(), 240.0, 14.0, |ui, index, width| {
                let server = &servers[index];
                let host = server.url.split("://").nth(1).unwrap_or(&server.url).split('/').next().unwrap_or_default().to_string();
                if tile(ui, shared, None, icon::HARD_DRIVES, &server.name, &host, width, &palette).clicked() {
                    shared.router.push(Route::Opds(super::opds::OpdsRoute::root(server)));
                }
            });
        }
    });
}

// shown in browse and search while no source is installed
// installing the recommended source from the empty screen, shared by browse and search
type Recommend = (Option<poll_promise::Promise<Result<crate::ext::Installed, String>>>, Option<String>);
static RECOMMEND: std::sync::Mutex<Recommend> = std::sync::Mutex::new((None, None));

pub fn no_sources(ui: &mut Ui, shared: &mut Shared) {
    let palette = Palette::of(ui.ctx());
    widgets::empty_state(
        ui,
        icon::PUZZLE_PIECE,
        t("No sources installed"),
        t("Yomikaze doesn't come with sources. Add Yomikaze's source list and install the sources you want to read from."),
    );
    ui.vertical_centered(|ui| {
        let button = widgets::primary_button(ui, t("Add sources"), Some(icon::PLUS), Some(190.0), true);
        super::tour::mark(ui.ctx(), "sources-button", button.rect);
        if button.clicked() {
            shared.router.open_sources();
        }
    });
    ui.add_space(28.0);
    recommended(ui, shared, &palette);
}

// a card suggesting one good source to start with
fn recommended(ui: &mut Ui, shared: &mut Shared, palette: &Palette) {
    let mut guard = RECOMMEND.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(result) = guard.0.as_ref().and_then(|p| p.ready()).cloned() {
        guard.0 = None;
        guard.1 = result.err();
    }
    let width = ui.available_width().min(440.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(t("RECOMMENDED")).font(theme::bold_font(12.0)).color(palette.secondary));
        ui.add_space(8.0);
        let (rect, _) = ui.allocate_exact_size(vec2(width, 76.0), Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::same(18), palette.quaternary.gamma_multiply(0.8));
        let icon_rect = Rect::from_min_size(rect.min + vec2(14.0, 14.0), vec2(48.0, 48.0));
        widgets::paint_thumbnail(ui, &mut shared.images, crate::ext::RECOMMENDED_ICON, icon_rect, 11);
        let left = icon_rect.right() + 14.0;
        let text_width = rect.right() - left - 140.0;
        widgets::paint_line(ui.painter(), pos2(left, rect.top() + 17.0), crate::ext::RECOMMENDED_NAME, theme::bold_font(15.0), palette.text, text_width);
        widgets::paint_line(ui.painter(), pos2(left, rect.top() + 41.0), t("A big English manga library"), theme::font(12.5), palette.secondary, text_width);
        let button_rect = Rect::from_min_max(pos2(rect.right() - 128.0, rect.top()), rect.max).shrink2(vec2(0.0, 20.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(button_rect).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            ui.add_space(14.0);
            if guard.0.is_some() {
                ui.spinner();
            } else if widgets::glass_button(ui, t("Install"), Some(icon::DOWNLOAD_SIMPLE), None).clicked() {
                guard.1 = None;
                guard.0 = Some(crate::app::spawn(ui.ctx(), crate::ext::install_recommended));
            }
        });
        if let Some(error) = &guard.1 {
            ui.add_space(8.0);
            ui.label(RichText::new(error).size(12.5).color(palette.secondary));
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn tile(ui: &mut Ui, shared: &mut Shared, icon_url: Option<String>, glyph: &str, title: &str, subtitle: &str, width: f32, palette: &Palette) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 76.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id.with("h"), response.hovered(), 0.15);
    ui.painter().rect_filled(rect, CornerRadius::same(18), palette.quaternary.gamma_multiply(0.55 + 0.45 * hover));
    let icon_rect = Rect::from_min_size(rect.min + vec2(14.0, 14.0), vec2(48.0, 48.0));
    match icon_url {
        Some(url) => widgets::paint_thumbnail(ui, &mut shared.images, &url, icon_rect, 11),
        None => {
            ui.painter().rect_filled(icon_rect, CornerRadius::same(11), palette.accent.gamma_multiply(0.18));
            ui.painter().text(icon_rect.center(), Align2::CENTER_CENTER, glyph, theme::icon_font(22.0), palette.accent);
        }
    }
    let left = icon_rect.right() + 14.0;
    let text_width = rect.right() - left - 14.0;
    widgets::paint_line(ui.painter(), pos2(left, rect.top() + 17.0), title, theme::bold_font(15.0), palette.text, text_width);
    widgets::paint_line(ui.painter(), pos2(left, rect.top() + 41.0), subtitle, theme::font(12.5), palette.secondary, text_width);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[allow(dead_code)]
fn browse_card(ui: &mut Ui, shared: &mut Shared, manga: &MangaSummary, width: f32, palette: &Palette) -> egui::Response {
    let response = widgets::manga_card(
        ui,
        &mut shared.images,
        manga,
        manga
            .status
            .clone()
            .or_else(|| manga.updated_at.map(crate::model::relative_time))
            .as_deref(),
        width,
    );
    let badge = manga
        .latest_chapter
        .as_ref()
        .map(|c| c.replace("Chapter", "Ch.").replace("Episode", "Ep."))
        .or_else(|| manga.kind.clone());
    if let Some(badge) = badge {
        let cover = Rect::from_min_size(response.rect.min, vec2(width, width * 1.5));
        let galley = ui.painter().layout_no_wrap(badge, theme::bold_font(11.5), Color32::WHITE);
        let pill = Rect::from_min_size(
            pos2(cover.left() + 8.0, cover.bottom() - galley.size().y - 18.0),
            galley.size() + vec2(16.0, 8.0),
        );
        ui.painter().rect_filled(pill, CornerRadius::same(255), Color32::from_black_alpha(165));
        ui.painter().galley(pill.min + vec2(8.0, 4.0), galley, Color32::WHITE);
    }
    let _ = (palette, Kind::Cover);
    response
}
