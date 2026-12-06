use std::collections::HashMap;
use std::time::{Duration, Instant};

use egui::{Align2, Color32, CornerRadius, Rect, RichText, Sense, Ui, vec2};
use crate::icons as icon;
use poll_promise::Promise;

use super::{page, widgets};
use crate::app::{Route, Shared, spawn};
use crate::ext::{self, Installed};
use crate::model::{MangaSummary, ResultPage};
use crate::net;
use crate::theme::{self, Palette};
use crate::i18n::t;

const GENRES: [(&str, &str); 22] = [
    ("Action", icon::FIRE),
    ("Adventure", icon::MAP_TRIFOLD),
    ("Comedy", icon::SMILEY),
    ("Drama", icon::MASK_SAD),
    ("Fantasy", icon::MAGIC_WAND),
    ("Historical", icon::BANK),
    ("Horror", icon::GHOST),
    ("Isekai", icon::GLOBE_HEMISPHERE_EAST),
    ("Martial Arts", icon::HAND_FIST),
    ("Mecha", icon::ROBOT),
    ("Mystery", icon::MAGNIFYING_GLASS),
    ("Psychological", icon::BRAIN),
    ("Romance", icon::HEART),
    ("School Life", icon::GRADUATION_CAP),
    ("Sci-fi", icon::ATOM),
    ("Seinen", icon::USER),
    ("Shoujo", icon::SPARKLE),
    ("Shounen", icon::LIGHTNING),
    ("Slice of Life", icon::COFFEE),
    ("Sports", icon::PERSON_SIMPLE_RUN),
    ("Supernatural", icon::EYE),
    ("Tragedy", icon::CLOUD_RAIN),
];

// search looks through every installed source at once, results grouped by source
struct Group {
    source: Installed,
    items: Vec<MangaSummary>,
    error: Option<String>,
    request: Option<Promise<Result<ResultPage, String>>>,
}

// the rows and genres of one source, shown while nothing is typed
#[derive(Default)]
struct Discover {
    source: String,
    chosen: Option<String>,
    shelves: Vec<ext::discover::Shelf>,
    genres: Vec<ext::discover::Genre>,
    rows: HashMap<ext::discover::Pick, Result<Vec<MangaSummary>, String>>,
    requests: HashMap<ext::discover::Pick, Promise<Result<ResultPage, String>>>,
}

impl Discover {
    fn update(&mut self, ui: &Ui, sources: &[Installed]) {
        let Some(source) = sources.iter().find(|s| Some(&s.id) == self.chosen.as_ref()).or(sources.first()) else { return };
        if self.source != source.id {
            *self = Discover { chosen: self.chosen.clone(), source: source.id.clone(), ..Default::default() };
            self.shelves = ext::discover::shelves(source);
            self.genres = ext::discover::genres(source);
        }
        for (pick, request) in &self.requests {
            if let Some(result) = request.ready() {
                self.rows.insert(pick.clone(), result.clone().map(|page| page.items));
            }
        }
        self.requests.retain(|pick, _| !self.rows.contains_key(pick));
        if !net::is_online() {
            return;
        }
        for shelf in &self.shelves {
            if !self.rows.contains_key(&shelf.pick) && !self.requests.contains_key(&shelf.pick) {
                let id = source.id.clone();
                let pick = shelf.pick.clone();
                self.requests.insert(shelf.pick.clone(), spawn(ui.ctx(), move || ext::browse(&id, &pick, 1)));
            }
        }
    }
}

#[derive(Default)]
pub struct SearchState {
    discover: Discover,
    query: String,
    // what the groups were searched for
    key: String,
    // for the typing pause before searching
    changed_at: Option<Instant>,
    groups: Vec<Group>,
}

impl SearchState {
    fn trimmed(&self) -> String {
        self.query.trim().to_string()
    }

    fn wanted_key(&self, sources: &[Installed]) -> String {
        let ids: Vec<&str> = sources.iter().map(|s| s.id.as_str()).collect();
        format!("{}|{}", self.trimmed(), ids.join(","))
    }

    fn start(&mut self, ui: &Ui, sources: &[Installed]) {
        self.key = self.wanted_key(sources);
        let text = self.trimmed();
        self.groups = sources
            .iter()
            .map(|source| {
                let id = source.id.clone();
                let text = text.clone();
                Group {
                    source: source.clone(),
                    items: Vec::new(),
                    error: None,
                    request: Some(spawn(ui.ctx(), move || ext::search(&id, Some(&text), 1))),
                }
            })
            .collect();
    }

    fn poll(&mut self) {
        for group in &mut self.groups {
            let Some(result) = group.request.as_ref().and_then(|p| p.ready()).cloned() else { continue };
            match result {
                Ok(page) => group.items = page.items,
                Err(error) => group.error = Some(error),
            }
            group.request = None;
        }
    }
}

pub fn show(ui: &mut Ui, state: &mut SearchState, shared: &mut Shared) {
    let palette = Palette::of(ui.ctx());
    if let Some(text) = shared.router.search_text.take() {
        state.query = text;
    }
    let sources = ext::installed();
    state.poll();

    if !state.trimmed().is_empty() && net::is_online() && state.key != state.wanted_key(&sources) {
        let waited = state.changed_at.map(|t| t.elapsed() >= Duration::from_millis(500)).unwrap_or(true);
        if waited {
            state.start(ui, &sources);
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(120));
        }
    }

    page(ui, "search", |ui| {
        widgets::page_title(ui, t("Search"));
        if sources.is_empty() {
            super::browse::no_sources(ui, shared);
            return;
        }

        search_field(ui, state, shared, &palette);
        ui.add_space(18.0);

        if state.trimmed().is_empty() {
            discover(ui, state, shared, &sources);
        } else {
            results(ui, state, shared, &palette);
        }
    });
}

fn search_field(ui: &mut Ui, state: &mut SearchState, shared: &mut Shared, palette: &Palette) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 52.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(255), palette.glass_strong.gamma_multiply(0.85));
    ui.painter().rect_stroke(rect, CornerRadius::same(255), egui::Stroke::new(1.0, palette.glass_stroke), egui::StrokeKind::Inside);
    ui.painter().text(rect.left_center() + vec2(22.0, 0.0), Align2::LEFT_CENTER, icon::MAGNIFYING_GLASS, theme::icon_font(20.0), palette.secondary);

    let edit_rect = Rect::from_min_max(rect.min + vec2(52.0, 8.0), rect.max - vec2(52.0, 8.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(edit_rect));
    let response = child.add(
        egui::TextEdit::singleline(&mut state.query)
            .hint_text(t("Titles, authors..."))
            .frame(egui::Frame::NONE)
            .font(theme::font(17.0))
            .desired_width(edit_rect.width())
            .vertical_align(egui::Align::Center)
            .min_size(vec2(edit_rect.width(), edit_rect.height())),
    );
    if response.changed() {
        state.changed_at = Some(Instant::now());
    }
    if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        shared.store.remember_search(&state.query);
        state.changed_at = None;
    }
    if ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) {
        response.request_focus();
    }

    if !state.query.is_empty() {
        let clear = Rect::from_center_size(rect.right_center() - vec2(28.0, 0.0), vec2(30.0, 30.0));
        let clear_response = ui.interact(clear, ui.id().with("clear-search"), Sense::click());
        ui.painter().text(clear.center(), Align2::CENTER_CENTER, icon::X_CIRCLE, theme::icon_font(20.0), palette.secondary);
        if clear_response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            state.query.clear();
            response.request_focus();
        }
    }
}

fn results(ui: &mut Ui, state: &mut SearchState, shared: &mut Shared, palette: &Palette) {
    if !net::is_online() {
        widgets::empty_state(ui, icon::WIFI_SLASH, t("You're offline"), t("Search needs a connection."));
        return;
    }
    if state.groups.is_empty() {
        widgets::spinner(ui);
        return;
    }
    // sources with results first
    let mut order: Vec<usize> = (0..state.groups.len()).collect();
    order.sort_by_key(|&i| state.groups[i].items.is_empty());
    let query = state.trimmed();
    for index in order {
        let group = &state.groups[index];
        ui.horizontal(|ui| {
            super::sources::source_icon(ui, shared, super::sources::installed_icon(&group.source.id), 26.0);
            ui.add_space(4.0);
            ui.label(RichText::new(&group.source.name).font(theme::bold_font(17.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if group.request.is_some() {
                    ui.spinner();
                } else if !group.items.is_empty() && widgets::link_button(ui, t("See all")).clicked() {
                    shared.store.remember_search(&state.query);
                    shared.router.push(Route::Ext(super::sources::ExtRoute::search(&group.source.id, &query)));
                }
            });
        });
        ui.add_space(6.0);
        if let Some(error) = &group.error {
            ui.label(RichText::new(error).size(13.0).color(palette.secondary));
        } else if group.request.is_none() && group.items.is_empty() {
            ui.label(RichText::new(t("No results")).size(13.0).color(palette.secondary));
        } else if !group.items.is_empty() {
            // as many as fit in one row
            let gap = 16.0;
            let fits = ((ui.available_width() + gap) / (140.0 + gap)).floor().clamp(1.0, group.items.len() as f32) as usize;
            let width = ((ui.available_width() - gap * (fits as f32 - 1.0)) / fits as f32).min(170.0);
            let items: Vec<MangaSummary> = group.items.iter().take(fits).cloned().collect();
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for manga in &items {
                    if widgets::manga_card(ui, &mut shared.images, manga, None, width).clicked() {
                        shared.store.remember_search(&state.query);
                        shared.router.open(manga);
                    }
                }
            });
        }
        ui.add_space(22.0);
    }
}

fn discover(ui: &mut Ui, state: &mut SearchState, shared: &mut Shared, sources: &[Installed]) {
    if !net::is_online() {
        widgets::offline_banner(ui, t("You're offline. Search needs a connection."));
        ui.add_space(18.0);
    }

    let recent = shared.store.settings.recent_searches.clone();
    if !recent.is_empty() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(t("Recent")).font(theme::bold_font(20.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::link_button(ui, t("Clear")).clicked() {
                    shared.store.settings.recent_searches.clear();
                    shared.store.settings_changed();
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            for term in &recent {
                if widgets::pill(ui, term, Some(icon::CLOCK_COUNTER_CLOCKWISE), false, 0.0).clicked() {
                    state.query = term.clone();
                    state.changed_at = None;
                }
            }
        });
        ui.add_space(24.0);
    }

    // which source the rows come from, when there are several
    if sources.len() > 1 {
        ui.horizontal_wrapped(|ui| {
            for source in sources {
                let selected = source.id == state.discover.source;
                if widgets::pill(ui, &source.name, Some(icon::PUZZLE_PIECE), selected, 0.0).clicked() {
                    state.discover.chosen = Some(source.id.clone());
                }
            }
        });
        ui.add_space(20.0);
    }
    state.discover.update(ui, sources);
    let source = state.discover.source.clone();
    let shelves = state.discover.shelves.clone();
    let shelf_title = |shelf: &ext::discover::Shelf| if shelf.translate { t(&shelf.title).to_string() } else { shelf.title.clone() };

    // the first of the first row, big
    if let Some(Ok(items)) = shelves.first().and_then(|s| state.discover.rows.get(&s.pick)) {
        if let Some(first) = items.first().cloned() {
            let caption = shelf_title(&shelves[0]).to_uppercase();
            if super::shelves::hero(ui, shared, &first, &caption).clicked() {
                shared.router.open(&first);
            }
            ui.add_space(26.0);
        }
    }

    for (index, shelf) in shelves.iter().enumerate() {
        let row = state.discover.rows.get(&shelf.pick).cloned();
        let items: Option<Vec<MangaSummary>> = match row {
            Some(Ok(items)) => Some(items.into_iter().skip(if index == 0 { 1 } else { 0 }).collect()),
            Some(Err(_)) => continue,
            None => None,
        };
        if items.as_ref().is_some_and(|i| i.is_empty()) {
            continue;
        }
        let title = shelf_title(shelf);
        if super::shelves::heading(ui, super::shelves::glyph(shelf.icon), &title, items.is_some()) {
            shared.router.push(Route::Ext(super::sources::ExtRoute::pick(&source, shelf.pick.clone(), &title)));
        }
        match items {
            Some(items) => {
                if let Some(manga) = super::shelves::row(ui, shared, &items) {
                    shared.router.open(&manga);
                }
            }
            None => super::shelves::placeholder_row(ui),
        }
        ui.add_space(24.0);
    }

    let genres = state.discover.genres.clone();
    if !genres.is_empty() {
        super::shelves::heading(ui, icon::SQUARES_FOUR, t("Genres"), false);
        let count = genres.len();
        super::grid(ui, count, 200.0, 12.0, |ui, index, width| {
            let genre = &genres[index];
            let glyph = GENRES.iter().find(|(name, _)| *name == genre.name).map(|(_, g)| *g).unwrap_or(icon::SPARKLE);
            if genre_tile(ui, t(genre.name), glyph, index as f32 / count as f32, width).clicked() {
                shared.router.push(Route::Ext(super::sources::ExtRoute::pick(&source, genre.pick.clone(), t(genre.name))));
            }
        });
    }
}

fn genre_tile(ui: &mut Ui, name: &str, glyph: &str, hue: f32, width: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 92.0), Sense::click());
    // HsvaGamma values match what is on screen, plain Hsva is linear and washes out
    let top = egui::ecolor::HsvaGamma { h: hue, s: 0.62, v: 0.80, a: 1.0 };
    let bottom = egui::ecolor::HsvaGamma { h: (hue + 0.06) % 1.0, s: 0.72, v: 0.52, a: 1.0 };
    let hover = ui.ctx().animate_bool_with_time(response.id.with("h"), response.hovered(), 0.15);
    let painter = ui.painter_at(rect);
    theme::rounded_gradient(&painter, rect, 18.0, top.into(), bottom.into());
    if hover > 0.0 {
        painter.rect_filled(rect, CornerRadius::same(18), Color32::from_white_alpha((22.0 * hover) as u8));
    }
    painter.text(rect.right_top() + vec2(-14.0, 6.0), Align2::RIGHT_TOP, glyph, theme::icon_font(54.0), Color32::from_white_alpha(70));
    painter.text(rect.left_bottom() + vec2(16.0, -16.0), Align2::LEFT_BOTTOM, format!("{glyph}  {name}"), theme::bold_font(16.5), Color32::WHITE);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
