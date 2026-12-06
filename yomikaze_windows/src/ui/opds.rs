// your own servers: a catalog page in browse, and the server list in settings

use egui::{Align2, CornerRadius, Rect, RichText, Sense, Ui, pos2, vec2};
use poll_promise::Promise;

use super::{page, widgets};
use crate::app::{Route, Shared, spawn};
use crate::i18n::{t, tf};
use crate::icons as icon;
use crate::model::MangaSummary;
use crate::opds::{self, Entry, Feed, Server};
use crate::theme::{self, Palette};

#[derive(Clone, Debug)]
pub struct OpdsRoute {
    pub server: Server,
    pub url: String,
    pub title: String,
    // the entry that led here, its cover and summary describe the series
    pub info: Option<Entry>,
}

impl OpdsRoute {
    pub fn root(server: &Server) -> Self {
        Self { server: server.clone(), url: server.url.trim().to_string(), title: server.name.clone(), info: None }
    }

    pub fn key(&self) -> String {
        format!("{}|{}", self.server.id, self.url)
    }
}

#[derive(Default)]
pub struct CatalogState {
    feed: Option<Feed>,
    error: Option<String>,
    request: Option<Promise<Result<Feed, String>>>,
    more: Option<Promise<Result<Feed, String>>>,
    query: String,
    search: Option<Promise<Option<String>>>,
    series: Option<MangaSummary>,
}

fn load(ui: &Ui, route: &OpdsRoute, state: &mut CatalogState) {
    if state.request.is_some() {
        return;
    }
    let url = route.url.clone();
    state.error = None;
    state.request = Some(spawn(ui.ctx(), move || opds::feed(&url, None)));
}

fn poll(route: &OpdsRoute, state: &mut CatalogState, shared: &mut Shared) {
    if let Some(result) = state.request.as_ref().and_then(|p| p.ready()).cloned() {
        state.request = None;
        match result {
            Ok(feed) => {
                if !feed.books().is_empty() {
                    let series = opds::register(&feed, &route.url, &route.server, route.info.as_ref());
                    // a page of books is a series: show it like one, back returns here
                    if feed.folders() == 0 && state.feed.is_none() {
                        shared.router.pop();
                        shared.router.open(&series);
                    }
                    state.series = Some(series);
                }
                state.feed = Some(feed);
            }
            Err(error) => state.error = Some(error),
        }
    }
    if let Some(result) = state.more.as_ref().and_then(|p| p.ready()).cloned() {
        state.more = None;
        if let (Ok(page), Some(feed)) = (result, state.feed.as_mut()) {
            feed.entries.extend(page.entries);
            feed.links.retain(|l| l.rel != "next");
            feed.links.extend(page.links.into_iter().filter(|l| l.rel == "next"));
            if !feed.books().is_empty() {
                state.series = Some(opds::register(feed, &route.url, &route.server, route.info.as_ref()));
            }
        }
    }
    if let Some(result) = state.search.as_ref().and_then(|p| p.ready()).cloned() {
        state.search = None;
        match result {
            Some(url) => shared.router.push(Route::Opds(OpdsRoute {
                server: route.server.clone(),
                url,
                title: state.query.trim().to_string(),
                info: None,
            })),
            None => shared.router.toast(t("This server can't search.")),
        }
    }
}

pub fn show(ui: &mut Ui, route: &OpdsRoute, state: &mut CatalogState, shared: &mut Shared) {
    let palette = Palette::of(ui.ctx());
    if ui.input(|i| i.key_pressed(egui::Key::Escape) || i.pointer.button_clicked(egui::PointerButton::Extra1)) {
        shared.router.pop();
        return;
    }
    poll(route, state, shared);
    if state.feed.is_none() && state.error.is_none() {
        load(ui, route, state);
    }

    page(ui, &format!("opds-{}", route.key()), |ui| {
        ui.horizontal(|ui| {
            if widgets::glass_button(ui, t("Back"), Some(icon::CARET_LEFT), None).clicked() {
                shared.router.pop();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::icon_button(ui, icon::ARROWS_CLOCKWISE, 36.0, None).on_hover_text(t("Refresh")).clicked() {
                    load(ui, route, state);
                }
            });
        });
        ui.add_space(10.0);
        let title = state.feed.as_ref().map(|f| f.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| route.title.clone());
        widgets::page_title(ui, &title);
        ui.label(RichText::new(format!("{}  {}", icon::HARD_DRIVES, route.server.name)).color(palette.secondary));
        ui.add_space(14.0);

        let Some(feed) = state.feed.clone() else {
            if let Some(error) = state.error.clone() {
                if widgets::error_state(ui, &error) {
                    load(ui, route, state);
                }
            } else {
                widgets::spinner(ui);
            }
            return;
        };

        if feed.has_search() {
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 130.0).max(160.0);
                let hint = tf("Search {name}", &[("name", &route.server.name)]);
                let response = widgets::search_bar(ui, &mut state.query, icon::MAGNIFYING_GLASS, &hint, width, 44.0);
                let submit = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let clicked = widgets::glass_button(ui, t("Search"), Some(icon::MAGNIFYING_GLASS), None).clicked();
                if (submit || clicked) && !state.query.trim().is_empty() && state.search.is_none() {
                    let query = state.query.trim().to_string();
                    let current = feed.clone();
                    state.search = Some(spawn(ui.ctx(), move || opds::search_url(&current, &query)));
                }
            });
            ui.add_space(14.0);
        }

        if let Some(series) = state.series.clone() {
            if widgets::primary_button(ui, t("Open as series"), Some(icon::BOOKS), Some(220.0), true).clicked() {
                shared.router.open(&series);
            }
            ui.add_space(12.0);
        }

        if feed.entries.is_empty() {
            widgets::empty_state(ui, icon::TRAY, t("Nothing here."), "");
            return;
        }

        let width = ui.available_width();
        let mut reached_end = false;
        let count = feed.entries.len();
        for (index, entry) in feed.entries.iter().enumerate() {
            let response = row(ui, shared, entry, width, &palette);
            if response.clicked() {
                if entry.is_book() {
                    read(route, state, shared, &feed, entry);
                } else if let Some(link) = entry.navigation() {
                    shared.router.push(Route::Opds(OpdsRoute {
                        server: route.server.clone(),
                        url: link.href.clone(),
                        title: entry.title.clone(),
                        info: Some(entry.clone()),
                    }));
                }
            }
            if index + 1 == count && ui.is_rect_visible(response.rect) {
                reached_end = true;
            }
            ui.add_space(6.0);
        }
        if let Some(next) = feed.next() {
            if reached_end && state.more.is_none() {
                state.more = Some(spawn(ui.ctx(), move || opds::feed(&next, None)));
            }
            widgets::spinner(ui);
        }
    });
}

fn row(ui: &mut Ui, shared: &mut Shared, entry: &Entry, width: f32, palette: &Palette) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 76.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id.with("h"), response.hovered(), 0.12);
    ui.painter().rect_filled(rect, CornerRadius::same(14), palette.glass.gamma_multiply(0.6 + 0.4 * hover));
    let thumb = Rect::from_min_size(rect.min + vec2(10.0, 8.0), vec2(40.0, 60.0));
    match entry.thumbnail() {
        Some(url) => widgets::paint_thumbnail(ui, &mut shared.images, &url, thumb, 6),
        None => {
            let glyph = if entry.is_book() { icon::BOOK_OPEN } else { icon::FOLDER };
            ui.painter().text(thumb.center(), Align2::CENTER_CENTER, glyph, theme::icon_font(24.0), palette.accent);
        }
    }
    let left = thumb.right() + 14.0;
    let room = rect.right() - left - 50.0;
    let painter = ui.painter();
    widgets::paint_line(painter, pos2(left, rect.top() + 16.0), &entry.title, theme::bold_font(14.5), palette.text, room);
    let detail = if entry.authors.is_empty() { entry.summary.replace('\n', " ") } else { entry.authors.join(", ") };
    if !detail.is_empty() {
        widgets::paint_line(painter, pos2(left, rect.top() + 40.0), &detail, theme::font(12.5), palette.secondary, room);
    }
    let glyph = if entry.is_book() { icon::PLAY } else { icon::CARET_RIGHT };
    painter.text(pos2(rect.right() - 22.0, rect.center().y), Align2::CENTER_CENTER, glyph, theme::icon_font(16.0), palette.accent);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

// opens the book in the reader, the other books of the page are its chapters
fn read(route: &OpdsRoute, state: &mut CatalogState, shared: &mut Shared, feed: &Feed, entry: &Entry) {
    let series = state.series.clone().unwrap_or_else(|| opds::register(feed, &route.url, &route.server, route.info.as_ref()));
    state.series = Some(series.clone());
    let chapters = opds::chapters_of(feed, &route.server.id);
    let target = opds::book_id(&route.server.id, entry);
    if let Some(chapter) = chapters.iter().find(|c| c.id == target) {
        shared.router.open_reader(chapter, &chapters, &series.id, &series.title);
    }
}

// settings

#[derive(Default)]
pub struct SourcesState {
    form: Option<Form>,
    test: Option<Promise<Result<String, String>>>,
    result: Option<Result<String, String>>,
    confirm_remove: bool,
}

#[derive(Default, Clone)]
struct Form {
    original: Option<Server>,
    name: String,
    url: String,
    username: String,
    password: String,
}

fn valid(url: &str) -> bool {
    url::Url::parse(url.trim()).is_ok_and(|u| (u.scheme() == "http" || u.scheme() == "https") && u.host_str().is_some())
}

pub fn sources(ui: &mut Ui, state: &mut SourcesState, palette: &Palette) {
    if let Some(result) = state.test.as_ref().and_then(|p| p.ready()).cloned() {
        state.test = None;
        state.result = Some(result);
    }

    let servers = opds::servers();
    if servers.is_empty() && state.form.is_none() {
        ui.label(RichText::new(t("No servers yet.")).color(palette.secondary));
        ui.add_space(6.0);
    }
    for server in &servers {
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon::HARD_DRIVES).font(theme::icon_font(18.0)).color(palette.accent));
            ui.vertical(|ui| {
                ui.label(RichText::new(&server.name).font(theme::bold_font(14.5)));
                ui.label(RichText::new(server.host()).size(12.5).color(palette.secondary));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::glass_button(ui, t("Edit"), Some(icon::PENCIL), None).clicked() {
                    state.form = Some(Form {
                        original: Some(server.clone()),
                        name: server.name.clone(),
                        url: server.url.clone(),
                        username: server.username.clone(),
                        password: opds::password(server),
                    });
                    state.result = None;
                    state.confirm_remove = false;
                }
            });
        });
        ui.add_space(6.0);
    }

    let Some(form) = state.form.as_mut() else {
        if widgets::glass_button(ui, t("Add a server"), Some(icon::PLUS), None).clicked() {
            state.form = Some(Form::default());
            state.result = None;
        }
        return;
    };

    ui.separator();
    ui.add_space(6.0);
    ui.label(RichText::new(if form.original.is_some() { t("Edit server") } else { t("Add a server") }).font(theme::bold_font(15.0)));
    ui.add_space(6.0);
    let field_width = ui.available_width().min(520.0);
    egui::Grid::new("opds-form").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
        ui.label(t("Name"));
        ui.add(egui::TextEdit::singleline(&mut form.name).desired_width(field_width));
        ui.end_row();
        ui.label(t("Address"));
        ui.add(egui::TextEdit::singleline(&mut form.url).hint_text("http://192.168.1.10:25600/opds/v1.2/catalog").desired_width(field_width));
        ui.end_row();
        ui.label(t("Username"));
        ui.add(egui::TextEdit::singleline(&mut form.username).desired_width(field_width));
        ui.end_row();
        ui.label(t("Password"));
        ui.add(egui::TextEdit::singleline(&mut form.password).password(true).desired_width(field_width));
        ui.end_row();
    });
    ui.add_space(4.0);
    ui.label(
        RichText::new(t("The address of the OPDS catalog. Komga: …/opds/v1.2/catalog, Kavita: …/api/opds/your-api-key, Calibre-Web: …/opds, Suwayomi: …/api/opds/v1.2"))
            .size(12.0)
            .color(palette.tertiary),
    );
    ui.add_space(8.0);

    let ok = valid(&form.url);
    let mut close = false;
    ui.horizontal_wrapped(|ui| {
        if widgets::primary_button(ui, t("Save"), Some(icon::CHECK), None, ok).clicked() && ok {
            let url = form.url.trim().to_string();
            let name = Some(form.name.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| {
                url::Url::parse(&url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| "OPDS".to_string())
            });
            let mut server = form.original.clone().unwrap_or_else(|| Server::new(&name, &url, ""));
            server.name = name;
            server.url = url;
            server.username = form.username.trim().to_string();
            opds::save(server, Some(&form.password));
            close = true;
        }
        if widgets::glass_button(ui, t("Test connection"), Some(icon::PLUGS_CONNECTED), None).clicked() && ok && state.test.is_none() {
            let url = form.url.trim().to_string();
            let auth = opds::basic(form.username.trim(), &form.password).unwrap_or_default();
            state.result = None;
            state.test = Some(spawn(ui.ctx(), move || {
                opds::feed(&url, Some(&auth)).map(|feed| if feed.title.is_empty() { url.clone() } else { feed.title })
            }));
        }
        if widgets::glass_button(ui, t("Cancel"), None, None).clicked() {
            close = true;
        }
        if let Some(original) = form.original.clone() {
            if state.confirm_remove {
                if widgets::glass_button(ui, t("Remove server"), Some(icon::TRASH), None).clicked() {
                    opds::remove(&original.id);
                    close = true;
                }
            } else if widgets::link_button(ui, t("Remove server")).clicked() {
                state.confirm_remove = true;
            }
        }
    });
    if state.test.is_some() {
        widgets::spinner(ui);
    }
    match &state.result {
        Some(Ok(title)) => {
            ui.label(RichText::new(format!("{}  {}", icon::CHECK_CIRCLE, tf("Connected: {title}", &[("title", title)]))).color(egui::Color32::from_rgb(52, 199, 89)));
        }
        Some(Err(error)) => {
            ui.label(RichText::new(format!("{}  {error}", icon::WARNING_CIRCLE)).color(egui::Color32::from_rgb(255, 69, 58)));
        }
        None => {}
    }
    if state.confirm_remove {
        ui.label(RichText::new(t("Series from it stay in your library, but can't be opened until the server is added again.")).size(12.0).color(palette.secondary));
    }
    if close {
        state.form = None;
        state.result = None;
        state.confirm_remove = false;
    }
}
