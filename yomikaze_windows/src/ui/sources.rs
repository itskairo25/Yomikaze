// sources from source lists: managing them in settings, and a source's own page in browse

use std::collections::HashMap;

use egui::{Align2, CornerRadius, RichText, Sense, Ui, vec2};
use poll_promise::Promise;

use super::{page, widgets};
use crate::app::{Shared, spawn};
use crate::ext::{self, Available, Installed, Repo};
use crate::i18n::{t, tf};
use crate::icons as icon;
use crate::model::{MangaSummary, ResultPage};
use crate::theme::{self, Palette};

const RED: egui::Color32 = egui::Color32::from_rgb(255, 69, 58);
const GREEN: egui::Color32 = egui::Color32::from_rgb(52, 199, 89);

// yomikaze's own list, one tap away in settings
pub const YOMIKAZE_LIST: &str = ext::YOMIKAZE_LIST;

// settings

#[derive(Default)]
pub struct SourcesState {
    address: String,
    adding: Option<Promise<Result<(Repo, Vec<Available>), String>>>,
    loading: Option<Promise<(Vec<Available>, Vec<String>)>>,
    available: Option<(Vec<Available>, Vec<String>)>,
    working: HashMap<String, Promise<Result<Installed, String>>>,
    message: Option<Result<String, String>>,
    filter: String,
    language: Option<String>,
    confirm_remove: Option<String>,
}

impl SourcesState {
    fn reload(&mut self, ui: &Ui) {
        if self.loading.is_none() {
            self.loading = Some(spawn(ui.ctx(), ext::available));
        }
    }

    fn poll(&mut self, ui: &Ui) {
        if let Some(result) = self.adding.as_ref().and_then(|p| p.ready()).cloned() {
            self.adding = None;
            match result {
                Ok((repo, _)) => {
                    self.address.clear();
                    self.message = Some(Ok(tf("Added {name}.", &[("name", &repo.name)])));
                    self.available = None;
                    self.reload(ui);
                }
                Err(error) => self.message = Some(Err(error)),
            }
        }
        if let Some(result) = self.loading.as_ref().and_then(|p| p.ready()).cloned() {
            self.loading = None;
            self.available = Some(result);
        }
        let finished: Vec<String> = self.working.iter().filter(|(_, p)| p.ready().is_some()).map(|(k, _)| k.clone()).collect();
        for id in finished {
            if let Some(promise) = self.working.remove(&id) {
                match promise.block_and_take() {
                    Ok(source) => self.message = Some(Ok(tf("{name} is ready, find it in Browse.", &[("name", &source.name)]))),
                    Err(error) => self.message = Some(Err(error)),
                }
            }
        }
    }
}

pub(super) fn source_icon(ui: &mut Ui, shared: &mut Shared, url: Option<String>, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    match url {
        Some(url) => widgets::paint_thumbnail(ui, &mut shared.images, &url, rect, 9),
        None => {
            let palette = Palette::of(ui.ctx());
            ui.painter().rect_filled(rect, CornerRadius::same(9), palette.quaternary);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon::PUZZLE_PIECE, theme::icon_font(size * 0.5), palette.secondary);
        }
    }
}

pub fn installed_icon(id: &str) -> Option<String> {
    let path = ext::icon_path(id);
    path.exists().then(|| format!("file:{}", path.display()))
}

fn languages_text(languages: &[String]) -> String {
    let shown: Vec<String> = languages.iter().take(4).map(|l| l.to_uppercase()).collect();
    if languages.len() > 4 { format!("{} +{}", shown.join(" "), languages.len() - 4) } else { shown.join(" ") }
}

pub fn settings(ui: &mut Ui, state: &mut SourcesState, shared: &mut Shared, palette: &Palette) {
    use super::settings::section;
    state.poll(ui);
    let repos = ext::repos();
    if !repos.is_empty() && state.available.is_none() {
        state.reload(ui);
    }
    let installed = ext::installed();

    // the lists
    section(ui, palette, t("Source lists"), Some(t("A source list is a web address with sources to pick from. Add Yomikaze's own list with one click, or paste the address of another list, like a raw GitHub link to its index.json.")), |ui| {
        for repo in &repos {
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::LIST_BULLETS).font(theme::icon_font(18.0)).color(palette.accent));
                ui.vertical(|ui| {
                    ui.label(RichText::new(&repo.name).font(theme::bold_font(14.5)));
                    ui.add(egui::Label::new(RichText::new(&repo.url).size(12.0).color(palette.secondary)).truncate());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::icon_button(ui, icon::TRASH, 32.0, Some(RED)).on_hover_text(t("Remove list")).clicked() {
                        ext::remove_repo(&repo.url);
                        state.available = None;
                        state.reload(ui);
                    }
                });
            });
            ui.add_space(8.0);
        }
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 120.0).max(160.0);
            let response = widgets::search_bar(ui, &mut state.address, icon::LINK, t("Address of a source list"), width, 40.0);
            let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let busy = state.adding.is_some();
            if (widgets::primary_button(ui, t("Add"), Some(icon::PLUS), Some(100.0), !busy && !state.address.trim().is_empty()).clicked() || enter)
                && !busy
                && !state.address.trim().is_empty()
            {
                let address = state.address.trim().to_string();
                state.message = None;
                state.adding = Some(spawn(ui.ctx(), move || ext::add_repo(&address)));
            }
        });
        if state.adding.is_some() {
            widgets::spinner(ui);
        }
        if !repos.iter().any(|r| r.url == YOMIKAZE_LIST) && state.adding.is_none() {
            ui.add_space(6.0);
            if widgets::primary_button(ui, t("Add Yomikaze's source list"), Some(icon::LIST_BULLETS), None, true).clicked() {
                state.message = None;
                state.adding = Some(spawn(ui.ctx(), || ext::add_repo(YOMIKAZE_LIST)));
            }
        }
        if let Some(message) = &state.message {
            ui.add_space(6.0);
            let (text, color) = match message {
                Ok(text) => (format!("{}  {text}", icon::CHECK_CIRCLE), GREEN),
                Err(text) => (format!("{}  {text}", icon::WARNING_CIRCLE), RED),
            };
            ui.label(RichText::new(text).size(13.0).color(color));
        }
    });

    let newest: HashMap<String, Available> = state
        .available
        .as_ref()
        .map(|(list, _)| list.iter().map(|a| (a.id.clone(), a.clone())).collect())
        .unwrap_or_default();

    // what's installed
    if !installed.is_empty() {
        section(ui, palette, t("Installed sources"), None, |ui| {
            for source in &installed {
                ui.horizontal(|ui| {
                    source_icon(ui, shared, installed_icon(&source.id), 36.0);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&source.name).font(theme::bold_font(14.5)));
                        ui.label(RichText::new(format!("v{} · {}", source.version, languages_text(&source.languages))).size(12.0).color(palette.secondary));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if state.confirm_remove.as_deref() == Some(source.id.as_str()) {
                            if widgets::primary_button(ui, t("Remove"), Some(icon::TRASH), None, true).clicked() {
                                ext::uninstall(&source.id);
                                state.confirm_remove = None;
                            }
                            if widgets::glass_button(ui, t("Cancel"), None, None).clicked() {
                                state.confirm_remove = None;
                            }
                        } else if widgets::icon_button(ui, icon::TRASH, 32.0, Some(RED)).on_hover_text(t("Remove")).clicked() {
                            state.confirm_remove = Some(source.id.clone());
                        }
                        if let Some(update) = newest.get(&source.id).filter(|a| a.version > source.version && !a.legacy) {
                            if state.working.contains_key(&source.id) {
                                ui.spinner();
                            } else if widgets::glass_button(ui, &tf("Update to v{version}", &[("version", &update.version)]), Some(icon::ARROW_CIRCLE_UP), None).clicked() {
                                let update = update.clone();
                                state.working.insert(source.id.clone(), spawn(ui.ctx(), move || ext::install(&update)));
                            }
                        }
                    });
                });
                ui.add_space(8.0);
            }
        });
    }

    // what the lists offer
    if repos.is_empty() {
        return;
    }
    let installed_ids: Vec<&str> = installed.iter().map(|s| s.id.as_str()).collect();
    section(ui, palette, t("Available sources"), Some(t("Some websites need things Yomikaze can't do yet, like solving their bot check. If a source doesn't work, try another one.")), |ui| {
        let Some((list, errors)) = state.available.clone() else {
            widgets::spinner(ui);
            return;
        };
        for error in &errors {
            ui.label(RichText::new(format!("{}  {error}", icon::WARNING_CIRCLE)).size(12.5).color(RED));
        }
        let mut languages: Vec<String> = list.iter().flat_map(|a| a.languages.clone()).collect();
        languages.sort();
        languages.dedup();
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 150.0).max(140.0);
            widgets::search_bar(ui, &mut state.filter, icon::MAGNIFYING_GLASS, t("Find a source"), width, 40.0);
            let current = state.language.clone().map(|l| l.to_uppercase()).unwrap_or_else(|| t("All languages").to_string());
            egui::ComboBox::from_id_salt("source-language").selected_text(current).width(130.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut state.language, None, t("All languages"));
                for language in &languages {
                    ui.selectable_value(&mut state.language, Some(language.clone()), language.to_uppercase());
                }
            });
        });
        ui.add_space(10.0);
        let filter = state.filter.trim().to_lowercase();
        let adult = shared.store.settings.show_adult;
        let shown: Vec<&Available> = list
            .iter()
            .filter(|a| !a.legacy)
            .filter(|a| adult || a.content_rating < 2)
            .filter(|a| state.language.as_ref().is_none_or(|l| a.languages.contains(l)))
            .filter(|a| filter.is_empty() || a.name.to_lowercase().contains(&filter) || a.id.contains(&filter))
            .collect();
        // the recommended source goes first
        let mut shown = shown;
        shown.sort_by_key(|a| a.id != ext::RECOMMENDED);
        if shown.is_empty() {
            ui.label(RichText::new(t("No sources match.")).color(palette.secondary));
        }
        egui::ScrollArea::vertical().id_salt("available-sources").max_height(460.0).auto_shrink([false, true]).show(ui, |ui| {
            for available in shown {
                ui.horizontal(|ui| {
                    source_icon(ui, shared, available.icon.clone(), 36.0);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&available.name).font(theme::bold_font(14.5)));
                            if available.content_rating >= 2 {
                                ui.label(RichText::new("18+").font(theme::bold_font(11.0)).color(RED));
                            }
                            if available.id == ext::RECOMMENDED {
                                ui.label(RichText::new(format!("{} {}", icon::STAR, t("Recommended"))).font(theme::bold_font(11.0)).color(palette.accent));
                            }
                        });
                        let host = available.base_url.as_deref().and_then(|u| url::Url::parse(u).ok()).and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
                        ui.label(RichText::new(format!("v{} · {} · {host}", available.version, languages_text(&available.languages))).size(12.0).color(palette.secondary));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if state.working.contains_key(&available.id) {
                            ui.spinner();
                        } else if installed_ids.contains(&available.id.as_str()) {
                            ui.label(RichText::new(format!("{}  {}", icon::CHECK, t("Installed"))).size(13.0).color(palette.secondary));
                        } else if widgets::glass_button(ui, t("Install"), Some(icon::DOWNLOAD_SIMPLE), None).clicked() {
                            let wanted = available.clone();
                            state.message = None;
                            state.working.insert(available.id.clone(), spawn(ui.ctx(), move || ext::install(&wanted)));
                        }
                    });
                });
                ui.add_space(8.0);
            }
        });
    });
}

// a source's page

#[derive(Clone, Debug, PartialEq)]
pub struct ExtRoute {
    pub source: String,
    // opens the source already searching for this
    pub query: Option<String>,
    // one row or genre from search, shown on its own
    pub pick: Option<ext::discover::Pick>,
    pub title: Option<String>,
}

impl ExtRoute {
    pub fn source(source: &str) -> Self {
        Self { source: source.to_string(), query: None, pick: None, title: None }
    }

    pub fn search(source: &str, query: &str) -> Self {
        Self { query: Some(query.to_string()), ..Self::source(source) }
    }

    pub fn pick(source: &str, pick: ext::discover::Pick, title: &str) -> Self {
        Self { pick: Some(pick), title: Some(title.to_string()), ..Self::source(source) }
    }

    pub fn key(&self) -> String {
        format!("{}|{}|{}", self.source, self.query.clone().unwrap_or_default(), self.title.clone().unwrap_or_default())
    }
}

#[derive(Default)]
pub struct CatalogState {
    // which of the source's rows is shown
    shelf: usize,
    shelves: Option<(Vec<ext::discover::Shelf>, Vec<ext::discover::Genre>)>,
    query: String,
    searched: Option<String>,
    items: Vec<MangaSummary>,
    page: i32,
    has_more: bool,
    // what the request is for, so an old answer is dropped
    request: Option<(String, Promise<Result<ResultPage, String>>)>,
    error: Option<String>,
    key: String,
}

impl CatalogState {
    fn wanted(&self) -> String {
        format!("{}|{}", self.shelf, self.searched.clone().unwrap_or_default())
    }

    fn start(&mut self, ui: &Ui, route: &ExtRoute, more: bool) {
        let key = self.wanted();
        if !more {
            self.items.clear();
            self.page = 0;
            self.has_more = false;
            self.error = None;
        }
        self.key = key.clone();
        let page = self.page + 1;
        let id = route.source.clone();
        let query = self.searched.clone();
        let pick = route.pick.clone().or_else(|| self.shelves.as_ref().and_then(|(s, _)| s.get(self.shelf)).map(|s| s.pick.clone()));
        self.request = Some((
            key,
            spawn(ui.ctx(), move || match (query, pick) {
                (Some(query), _) => ext::search(&id, Some(&query), page),
                (None, Some(pick)) => ext::browse(&id, &pick, page),
                (None, None) => ext::search(&id, None, page),
            }),
        ));
    }

    fn poll(&mut self) {
        let Some(result) = self.request.as_ref().and_then(|(_, p)| p.ready()).cloned() else { return };
        let (key, _) = self.request.take().unwrap();
        if key != self.wanted() {
            return;
        }
        match result {
            Ok(page) => {
                self.page += 1;
                self.has_more = page.has_more && !page.items.is_empty();
                for item in page.items {
                    if !self.items.iter().any(|i| i.id == item.id) {
                        self.items.push(item);
                    }
                }
            }
            Err(error) => self.error = Some(error),
        }
    }
}

fn shelf_title(shelf: &ext::discover::Shelf) -> String {
    if shelf.translate { t(&shelf.title).to_string() } else { shelf.title.clone() }
}

pub fn show(ui: &mut Ui, route: &ExtRoute, state: &mut CatalogState, shared: &mut Shared) {
    let palette = Palette::of(ui.ctx());
    if ui.input(|i| i.key_pressed(egui::Key::Escape) || i.pointer.button_clicked(egui::PointerButton::Extra1)) {
        shared.router.pop();
        return;
    }
    let Some(source) = ext::source(&route.source) else {
        page(ui, "ext-missing", |ui| {
            if widgets::glass_button(ui, t("Back"), Some(icon::CARET_LEFT), None).clicked() {
                shared.router.pop();
            }
            widgets::empty_state(ui, icon::PUZZLE_PIECE, t("This source was removed."), "");
        });
        return;
    };
    if state.shelves.is_none() {
        state.shelves = Some((ext::discover::shelves(&source), ext::discover::genres(&source)));
    }
    state.poll();
    if state.key.is_empty() && state.request.is_none() && state.searched.is_none() {
        if let Some(query) = route.query.clone().filter(|q| !q.trim().is_empty()) {
            state.query = query.clone();
            state.searched = Some(query);
        }
    }
    if state.key != state.wanted() && state.request.is_none() {
        state.start(ui, route, false);
    }
    let (shelves, genres) = state.shelves.clone().unwrap_or_default();

    page(ui, &format!("ext-{}", route.key()), |ui| {
        ui.horizontal(|ui| {
            if widgets::glass_button(ui, t("Back"), Some(icon::CARET_LEFT), None).clicked() {
                shared.router.pop();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::icon_button(ui, icon::ARROWS_CLOCKWISE, 36.0, None).on_hover_text(t("Refresh")).clicked() {
                    state.start(ui, route, false);
                }
            });
        });
        ui.add_space(10.0);
        // the source's picture next to its name
        ui.horizontal(|ui| {
            source_icon(ui, shared, installed_icon(&source.id), 44.0);
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.add_space(2.0);
                match &route.title {
                    Some(title) => {
                        widgets::page_title(ui, title);
                        ui.label(RichText::new(&source.name).color(palette.secondary));
                    }
                    None => {
                        widgets::page_title(ui, &source.name);
                        if let Some(host) = url::Url::parse(&source.url).ok().and_then(|u| u.host_str().map(str::to_string)) {
                            ui.label(RichText::new(format!("{}  {host}", icon::GLOBE)).color(palette.secondary));
                        }
                    }
                }
            });
        });
        ui.add_space(14.0);

        if route.pick.is_none() {
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 130.0).max(160.0);
                let hint = tf("Search {name}", &[("name", &source.name)]);
                let response = widgets::search_bar(ui, &mut state.query, icon::MAGNIFYING_GLASS, &hint, width, 44.0);
                let submit = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if widgets::glass_button(ui, t("Search"), Some(icon::MAGNIFYING_GLASS), None).clicked() || submit {
                    let query = state.query.trim().to_string();
                    state.searched = (!query.is_empty()).then_some(query);
                }
            });
            ui.add_space(12.0);
        }

        if state.searched.is_some() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tf("Results for \"{what}\"", &[("what", &state.searched.clone().unwrap_or_default())])).color(palette.secondary));
                if widgets::link_button(ui, t("Clear")).clicked() {
                    state.searched = None;
                    state.query.clear();
                }
            });
        } else if route.pick.is_none() && (shelves.len() > 1 || !genres.is_empty()) {
            ui.horizontal_wrapped(|ui| {
                for (index, shelf) in shelves.iter().enumerate() {
                    if widgets::pill(ui, &shelf_title(shelf), Some(super::shelves::glyph(shelf.icon)), state.shelf == index, 0.0).clicked() {
                        state.shelf = index;
                    }
                }
                if !genres.is_empty() {
                    let button = widgets::pill(ui, &format!("{}  {}", t("Genres"), icon::CARET_DOWN), Some(icon::SQUARES_FOUR), false, 0.0);
                    egui::Popup::menu(&button).show(|ui| {
                        ui.set_min_width(180.0);
                        for genre in &genres {
                            if ui.button(t(genre.name)).clicked() {
                                shared.router.push(crate::app::Route::Ext(ExtRoute::pick(&source.id, genre.pick.clone(), t(genre.name))));
                            }
                        }
                    });
                }
            });
        }
        ui.add_space(16.0);

        if state.items.is_empty() {
            if state.request.is_some() {
                super::shelves::placeholder_row(ui);
            } else if let Some(error) = state.error.clone() {
                if widgets::error_state(ui, &error) {
                    state.start(ui, route, false);
                }
            } else {
                widgets::empty_state(ui, icon::TRAY, t("Nothing here."), "");
            }
            return;
        }

        let items = state.items.clone();
        // the first page of a row gets the big layout, a search or a single row stays a plain grid
        let featured = state.searched.is_none() && route.pick.is_none() && items.len() >= 8;
        let rest: Vec<MangaSummary> = if featured { items.iter().skip(7).cloned().collect() } else { items.clone() };
        if featured {
            let caption = shelves.get(state.shelf).map(shelf_title).unwrap_or_else(|| t("Popular").to_string()).to_uppercase();
            if super::shelves::hero(ui, shared, &items[0], &caption).clicked() {
                shared.router.open(&items[0]);
            }
            ui.add_space(24.0);
            super::shelves::heading(ui, icon::STAR, t("Top picks"), false);
            if let Some(manga) = super::shelves::ranked(ui, shared, &items[1..7], 2) {
                shared.router.open(&manga);
            }
            ui.add_space(22.0);
            super::shelves::heading(ui, icon::SQUARES_FOUR, t("More to read"), false);
        }

        let spacing = 16.0;
        let (columns, width) = widgets::grid_columns(ui.available_width(), 150.0, spacing);
        let mut reached_end = false;
        let last = items.last().map(|m| m.id.clone()).unwrap_or_default();
        for row in rest.chunks(columns) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = spacing;
                for manga in row {
                    let subtitle = manga.latest_chapter.clone().or_else(|| manga.status.clone());
                    let response = widgets::manga_card(ui, &mut shared.images, manga, subtitle.as_deref(), width);
                    if response.clicked() {
                        shared.router.open(manga);
                    }
                    if manga.id == last && ui.is_rect_visible(response.rect) {
                        reached_end = true;
                    }
                }
            });
            ui.add_space(14.0);
        }
        if featured && rest.is_empty() {
            reached_end = true;
        }
        if reached_end && state.has_more && state.request.is_none() {
            state.start(ui, route, true);
        }
        if state.request.is_some() {
            widgets::spinner(ui);
        } else if let Some(error) = state.error.clone() {
            ui.label(RichText::new(error).color(RED));
        }
    });
}
