// the people side of anilist: your profile card, a wall of what the people you follow read and
// someone's profile with a follow button. only reachable while anilist is connected, and only
// about manga: there's nothing to write here.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use egui::{Align2, Color32, CornerRadius, Rect, RichText, Sense, Ui, pos2, vec2};
use poll_promise::Promise;

use super::{grid, page, widgets};
use crate::app::{Route, Shared, Tab, spawn};
use crate::i18n::{t, tf};
use crate::icons as icon;
use crate::images::Kind;
use crate::social::{self, Activity, Person, Profile, Reading};
use crate::theme::{self, Palette};

// your own profile, shared by settings and the friends page

static ME: Mutex<Option<(Instant, Profile)>> = Mutex::new(None);
static ME_LOADING: AtomicBool = AtomicBool::new(false);

pub fn my_profile(ctx: &egui::Context, token: &str) -> Option<Profile> {
    let cached = ME.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let stale = cached.as_ref().is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(600));
    if stale && !ME_LOADING.swap(true, Ordering::SeqCst) {
        let token = token.to_string();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if let Ok(profile) = social::profile(&token, None) {
                *ME.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), profile));
            }
            ME_LOADING.store(false, Ordering::SeqCst);
            ctx.request_repaint();
        });
    }
    cached.map(|(_, profile)| profile)
}

// after disconnecting, so the next account doesn't see the old card
pub fn forget_me() {
    *ME.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

// opens a manga someone reads in your own sources, through search
fn open_title(shared: &mut Shared, title: &str) {
    shared.router.search_text = Some(title.to_string());
    shared.router.select(Tab::Search);
}

pub fn avatar(ui: &Ui, shared: &mut Shared, url: Option<&str>, rect: Rect, palette: &Palette) {
    let radius = (rect.width() / 2.0) as u8;
    match url {
        Some(url) => widgets::paint_image(ui, shared.images.get(url, Kind::Cover), rect, radius, Color32::WHITE),
        None => {
            ui.painter().rect_filled(rect, CornerRadius::same(radius), palette.accent.gamma_multiply(0.25));
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon::USER, theme::icon_font(rect.width() * 0.45), palette.accent);
        }
    }
}

// banner, picture, name and a few numbers
pub fn profile_card(ui: &mut Ui, shared: &mut Shared, profile: &Profile, palette: &Palette) -> egui::Response {
    let width = ui.available_width();
    // anilist banners are about 4.75:1, so a wide window gets a taller strip instead of a thin slice
    let banner_height = (width / 5.2).clamp(112.0, 210.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, banner_height + 74.0), Sense::click());
    ui.painter().rect_filled(rect, CornerRadius::same(20), palette.quaternary.gamma_multiply(0.7));
    let banner = Rect::from_min_size(rect.min, vec2(width, banner_height));
    // only the top is rounded, the card goes on under it
    let corners = CornerRadius { nw: 20, ne: 20, sw: 0, se: 0 };
    let loaded = profile.banner.as_ref().map(|url| shared.images.get(url, Kind::Wide));
    match loaded {
        Some(crate::images::State::Ready(image)) => {
            widgets::paint_fill_corners(ui, image.first(), image.tiles[0].1, banner, corners, Color32::WHITE);
        }
        Some(_) => {
            ui.painter().rect_filled(banner, corners, palette.quaternary);
        }
        None => {
            ui.painter().rect_filled(banner, corners, palette.accent.gamma_multiply(0.75));
        }
    }
    // a soft fade into the card so the name sits on a calm background
    let fade = Rect::from_min_max(pos2(banner.left(), banner.bottom() - 36.0), banner.max);
    theme::vertical_gradient(ui.painter(), fade, Color32::TRANSPARENT, Color32::from_black_alpha(70));
    let picture = Rect::from_center_size(pos2(rect.left() + 64.0, banner.bottom()), vec2(84.0, 84.0));
    ui.painter().circle_filled(picture.center(), 46.0, palette.background);
    avatar(ui, shared, profile.avatar.as_deref(), picture, palette);
    let left = picture.right() + 16.0;
    let room = rect.right() - left - 16.0;
    widgets::paint_line(ui.painter(), pos2(left, banner.bottom() + 8.0), &profile.name, theme::heavy_font(21.0), palette.text, room);
    let numbers = tf("{count} manga · {chapters} chapters read", &[("count", &profile.manga_count), ("chapters", &profile.chapters_read)]);
    widgets::paint_line(ui.painter(), pos2(left, banner.bottom() + 38.0), &numbers, theme::font(13.5), palette.secondary, room);
    response
}

// the friends page

#[derive(Default)]
pub struct FriendsState {
    items: Vec<Activity>,
    page: i32,
    has_more: bool,
    request: Option<Promise<Result<(Vec<Activity>, bool), String>>>,
    following: Option<Vec<Person>>,
    following_request: Option<Promise<Result<Vec<Person>, String>>>,
    error: Option<String>,
    loaded_at: Option<Instant>,
}

impl FriendsState {
    fn load(&mut self, ui: &Ui, token: &str, page: i32) {
        let token = token.to_string();
        self.page = page;
        self.request = Some(spawn(ui.ctx(), move || social::feed(&token, page)));
    }

    fn poll(&mut self) {
        if let Some(result) = self.request.as_ref().and_then(|p| p.ready()).cloned() {
            match result {
                Ok((items, more)) => {
                    if self.page <= 1 {
                        self.items = items;
                    } else {
                        let known: std::collections::HashSet<i64> = self.items.iter().map(|a| a.id).collect();
                        self.items.extend(items.into_iter().filter(|a| !known.contains(&a.id)));
                    }
                    self.has_more = more;
                    self.error = None;
                }
                Err(error) => self.error = Some(error),
            }
            self.request = None;
            self.loaded_at = Some(Instant::now());
        }
        if let Some(result) = self.following_request.as_ref().and_then(|p| p.ready()).cloned() {
            self.following = Some(result.unwrap_or_default());
            self.following_request = None;
        }
    }
}

pub fn friends(ui: &mut Ui, state: &mut FriendsState, shared: &mut Shared) {
    let palette = Palette::of(ui.ctx());
    let Some(token) = shared.anilist_token.clone() else {
        page(ui, "friends", |ui| {
            widgets::page_title(ui, t("Friends"));
            widgets::empty_state(ui, icon::USERS_THREE, t("Connect AniList"), t("Connect AniList in Settings to see what the people you follow read."));
        });
        return;
    };
    state.poll();
    let me = my_profile(ui.ctx(), &token);
    let stale = state.loaded_at.is_none_or(|at| at.elapsed() > Duration::from_secs(300));
    if stale && state.request.is_none() && crate::net::is_online() {
        state.load(ui, &token, 1);
    }
    if state.following.is_none() && state.following_request.is_none() {
        if let Some(me) = &me {
            let (token, id) = (token.clone(), me.id);
            state.following_request = Some(spawn(ui.ctx(), move || social::following(&token, id)));
        }
    }

    page(ui, "friends", |ui| {
        ui.horizontal(|ui| {
            widgets::page_title(ui, t("Friends"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::icon_button(ui, icon::ARROWS_CLOCKWISE, 36.0, None).on_hover_text(t("Refresh")).clicked() && state.request.is_none() {
                    state.loaded_at = None;
                    state.following = None;
                }
            });
        });

        if let Some(me) = &me {
            if profile_card(ui, shared, me, &palette).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                shared.router.push(Route::User(me.id));
            }
            ui.add_space(22.0);
        }

        ui.label(RichText::new(t("PEOPLE YOU FOLLOW")).font(theme::bold_font(12.0)).color(palette.secondary));
        ui.add_space(8.0);
        match &state.following {
            None => {
                ui.spinner();
            }
            Some(list) if list.is_empty() => {
                ui.label(RichText::new(t("You don't follow anyone yet. Open someone's profile to follow them.")).size(13.5).color(palette.secondary));
            }
            Some(list) => {
                let list = list.clone();
                egui::ScrollArea::horizontal().id_salt("following").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for person in &list {
                            let (rect, response) = ui.allocate_exact_size(vec2(76.0, 84.0), Sense::click());
                            let picture = Rect::from_center_size(pos2(rect.center().x, rect.top() + 28.0), vec2(54.0, 54.0));
                            avatar(ui, shared, person.avatar.as_deref(), picture, &palette);
                            widgets::paint_line(ui.painter(), pos2(rect.left() + 2.0, rect.top() + 62.0), &person.name, theme::font(12.0), palette.text, 72.0);
                            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                shared.router.push(Route::User(person.id));
                            }
                        }
                    });
                });
            }
        }
        ui.add_space(22.0);

        ui.label(RichText::new(t("WHAT THEY READ")).font(theme::bold_font(12.0)).color(palette.secondary));
        ui.add_space(8.0);
        if let Some(error) = &state.error {
            ui.label(RichText::new(error).color(palette.secondary));
        } else if state.items.is_empty() && state.request.is_some() {
            widgets::spinner(ui);
        } else if state.items.is_empty() {
            ui.label(RichText::new(t("Nothing yet. When the people you follow read manga, it shows up here.")).size(13.5).color(palette.secondary));
        }
        let items = state.items.clone();
        for activity in &items {
            activity_row(ui, shared, activity, &palette);
            ui.add_space(8.0);
        }
        if state.has_more {
            ui.add_space(6.0);
            ui.vertical_centered(|ui| {
                if state.request.is_some() {
                    ui.spinner();
                } else if widgets::glass_button(ui, t("Show more"), None, None).clicked() {
                    let next = state.page + 1;
                    state.load(ui, &token, next);
                }
            });
        }
    });
}

fn activity_row(ui: &mut Ui, shared: &mut Shared, activity: &Activity, palette: &Palette) {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 84.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.12);
    ui.painter().rect_filled(rect, CornerRadius::same(16), palette.quaternary.gamma_multiply(0.45 + 0.3 * hover));

    let picture = Rect::from_min_size(rect.min + vec2(14.0, 22.0), vec2(40.0, 40.0));
    avatar(ui, shared, activity.user.avatar.as_deref(), picture, palette);
    let person = ui.interact(picture.expand(4.0), response.id.with("who"), Sense::click());

    let cover = Rect::from_min_size(pos2(rect.right() - 14.0 - 46.0, rect.top() + 8.0), vec2(46.0, 68.0));
    match &activity.media.cover {
        Some(url) => widgets::paint_thumbnail(ui, &mut shared.images, url, cover, 8),
        None => {
            ui.painter().rect_filled(cover, CornerRadius::same(8), palette.quaternary);
        }
    }
    let left = picture.right() + 14.0;
    let room = cover.left() - left - 12.0;
    let line = format!("{} {}", activity.user.name, social::action(&activity.status, &activity.progress));
    widgets::paint_line(ui.painter(), pos2(left, rect.top() + 16.0), &line, theme::bold_font(14.5), palette.text, room);
    widgets::paint_line(ui.painter(), pos2(left, rect.top() + 38.0), &activity.media.title, theme::font(13.5), palette.accent, room);
    widgets::paint_line(ui.painter(), pos2(left, rect.top() + 58.0), &crate::model::relative_time(activity.created_at), theme::font(12.0), palette.secondary, room);

    if person.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        shared.router.push(Route::User(activity.user.id));
    } else if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t("Find it in your sources")).clicked() {
        open_title(shared, &activity.media.title);
    }
}

// someone's profile

#[derive(Default)]
pub struct UserState {
    profile: Option<Profile>,
    reading: Vec<Reading>,
    request: Option<Promise<Result<(Profile, Vec<Reading>), String>>>,
    follow: Option<Promise<Result<bool, String>>>,
    error: Option<String>,
    loaded: bool,
}

pub fn user(ui: &mut Ui, user_id: i64, state: &mut UserState, shared: &mut Shared) {
    let palette = Palette::of(ui.ctx());
    if ui.input(|i| i.key_pressed(egui::Key::Escape) || i.pointer.button_clicked(egui::PointerButton::Extra1)) {
        shared.router.pop();
        return;
    }
    let Some(token) = shared.anilist_token.clone() else {
        shared.router.pop();
        return;
    };
    if !state.loaded && state.request.is_none() {
        let token = token.clone();
        state.request = Some(spawn(ui.ctx(), move || {
            let profile = social::profile(&token, Some(user_id))?;
            let reading = social::reading(&token, user_id).unwrap_or_default();
            Ok((profile, reading))
        }));
    }
    if let Some(result) = state.request.as_ref().and_then(|p| p.ready()).cloned() {
        match result {
            Ok((profile, reading)) => {
                state.profile = Some(profile);
                state.reading = reading;
                state.error = None;
            }
            Err(error) => state.error = Some(error),
        }
        state.request = None;
        state.loaded = true;
    }
    if let Some(result) = state.follow.as_ref().and_then(|p| p.ready()).cloned() {
        match result {
            Ok(following) => {
                if let Some(profile) = &mut state.profile {
                    profile.is_following = following;
                }
            }
            Err(error) => shared.router.toast_warning(error),
        }
        state.follow = None;
    }
    let me = my_profile(ui.ctx(), &token).map(|p| p.id);

    page(ui, &format!("user-{user_id}"), |ui| {
        ui.horizontal(|ui| {
            if widgets::glass_button(ui, t("Back"), Some(icon::CARET_LEFT), None).clicked() {
                shared.router.pop();
            }
        });
        ui.add_space(12.0);
        let Some(profile) = state.profile.clone() else {
            match &state.error {
                Some(error) => {
                    if widgets::error_state(ui, error) {
                        state.loaded = false;
                    }
                }
                None => widgets::spinner(ui),
            }
            return;
        };
        profile_card(ui, shared, &profile, &palette);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if me != Some(profile.id) {
                if state.follow.is_some() {
                    ui.spinner();
                } else if profile.is_following {
                    if widgets::glass_button(ui, t("Following"), Some(icon::CHECK), None).on_hover_text(t("Click to unfollow")).clicked() {
                        let token = token.clone();
                        state.follow = Some(spawn(ui.ctx(), move || social::toggle_follow(&token, user_id)));
                    }
                } else if widgets::primary_button(ui, t("Follow"), Some(icon::USER_PLUS), None, true).clicked() {
                    let token = token.clone();
                    state.follow = Some(spawn(ui.ctx(), move || social::toggle_follow(&token, user_id)));
                }
                if profile.is_follower {
                    ui.label(RichText::new(t("Follows you")).size(13.0).color(palette.secondary));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::glass_button(ui, t("Open on AniList"), Some(icon::ARROW_SQUARE_OUT), None).clicked() {
                    let _ = open::that(format!("https://anilist.co/user/{}", profile.name));
                }
            });
        });
        ui.add_space(22.0);

        ui.label(RichText::new(t("READING LATELY")).font(theme::bold_font(12.0)).color(palette.secondary));
        ui.add_space(10.0);
        if state.reading.is_empty() {
            ui.label(RichText::new(t("No manga on this list yet.")).size(13.5).color(palette.secondary));
            return;
        }
        let reading = state.reading.clone();
        grid(ui, reading.len(), 130.0, 16.0, |ui, index, width| {
            let entry = &reading[index];
            ui.vertical(|ui| {
                ui.set_width(width);
                let (rect, response) = ui.allocate_exact_size(vec2(width, width * 1.45), Sense::click());
                match &entry.media.cover {
                    Some(url) => widgets::paint_thumbnail(ui, &mut shared.images, url, rect, 12),
                    None => {
                        ui.painter().rect_filled(rect, CornerRadius::same(12), palette.quaternary);
                    }
                }
                ui.add(egui::Label::new(RichText::new(&entry.media.title).font(theme::bold_font(13.0))).truncate());
                let detail = if entry.progress > 0 {
                    tf("Chapter {n}", &[("n", &entry.progress)])
                } else {
                    status_label(&entry.status).to_string()
                };
                ui.label(RichText::new(detail).size(12.0).color(palette.secondary));
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t("Find it in your sources")).clicked() {
                    open_title(shared, &entry.media.title);
                }
            });
        });
    });
}

fn status_label(status: &str) -> &'static str {
    match status {
        "CURRENT" => t("Reading"),
        "PLANNING" => t("Plan to read"),
        "COMPLETED" => t("Completed"),
        "DROPPED" => t("Dropped"),
        "PAUSED" => t("Paused"),
        "REPEATING" => t("Rereading"),
        _ => "",
    }
}
