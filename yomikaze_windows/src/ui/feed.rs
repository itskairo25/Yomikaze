// the updates tab: new chapters of the library, newest first, grouped by day

use egui::{Align2, CornerRadius, Rect, RichText, Sense, Ui, pos2, vec2};

use super::{page, widgets};
use crate::app::{Shared, Tab};
use crate::feed::FeedEntry;
use crate::icons as icon;
use crate::i18n::{t, tf};
use crate::model::{MangaSummary, relative_time};
use crate::store::catalog;
use crate::theme::{self, Palette};

#[derive(Default)]
pub struct FeedState {
    // entries found after this get the "new" dot, it's fixed when the tab opens
    highlight_after: Option<i64>,
}

fn day_label(timestamp: i64) -> String {
    use chrono::{Datelike, Local, TimeZone};
    let Some(date) = Local.timestamp_opt(timestamp, 0).single() else { return String::new() };
    let today = Local::now().date_naive();
    let day = date.date_naive();
    if day == today {
        t("Today").to_string()
    } else if today.pred_opt() == Some(day) {
        t("Yesterday").to_string()
    } else if day.year() == today.year() {
        crate::model::short_date(timestamp).rsplit_once(',').map(|(d, _)| d.to_string()).unwrap_or_default()
    } else {
        crate::model::short_date(timestamp)
    }
}

pub fn show(ui: &mut Ui, state: &mut FeedState, shared: &mut Shared) {
    let palette = Palette::of(ui.ctx());
    if state.highlight_after.is_none() {
        state.highlight_after = Some(shared.feed.seen_at());
    }
    shared.feed.mark_seen();
    let ctx = ui.ctx().clone();

    page(ui, "feed", |ui| {
        ui.horizontal(|ui| {
            widgets::page_title(ui, t("Updates"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some((done, total)) = shared.feed.checking() {
                    ui.label(RichText::new(tf("Checking {done} of {total}…", &[("done", &done), ("total", &total)])).color(palette.secondary));
                    ui.add(egui::Spinner::new().size(18.0).color(palette.accent));
                    ctx.request_repaint_after(std::time::Duration::from_millis(300));
                } else {
                    let online = crate::net::is_online();
                    let button = widgets::glass_button(ui, t("Check now"), Some(icon::ARROWS_CLOCKWISE), None);
                    if button.clicked() {
                        if online {
                            state.highlight_after = Some(shared.feed.seen_at());
                            shared.check_for_new_chapters(&ctx);
                        } else {
                            shared.router.toast_offline();
                        }
                    }
                    if !shared.feed.entries().is_empty() {
                        ui.menu_button(RichText::new(icon::DOTS_THREE).size(18.0), |ui| {
                            if ui.button(format!("{}  {}", icon::TRASH, t("Clear updates"))).clicked() {
                                shared.feed.clear();
                                ui.close();
                            }
                        });
                    }
                }
            });
        });
        let checked = shared.store.settings.feed_checked_at;
        let line = if checked > 0 {
            tf("New chapters of your library. Last checked {time}.", &[("time", &relative_time(checked))])
        } else {
            t("New chapters of your library show up here.").to_string()
        };
        ui.label(RichText::new(line).color(palette.secondary));
        ui.add_space(16.0);

        // newest chapter first, by when the site added it
        let mut entries: Vec<FeedEntry> = shared.feed.entries().to_vec();
        entries.sort_by_key(|e| std::cmp::Reverse(when(e)));
        if entries.is_empty() {
            let (title, message) = if shared.store.library().is_empty() {
                (t("No updates yet"), t("Add series to your library and their new chapters will be listed here."))
            } else {
                (t("No updates yet"), t("Yomikaze looks for new chapters every few hours while it's open. The first check only notes where each series is."))
            };
            widgets::empty_state(ui, icon::BELL, title, message);
            if shared.store.library().is_empty() {
                ui.vertical_centered(|ui| {
                    if widgets::primary_button(ui, t("Browse manga"), Some(icon::COMPASS), None, true).clicked() {
                        shared.router.select(Tab::Browse);
                    }
                });
            }
            return;
        }

        let highlight = state.highlight_after.unwrap_or(i64::MAX);
        let mut last_day = String::new();
        for entry in &entries {
            let day = day_label(when(entry));
            if day != last_day {
                if !last_day.is_empty() {
                    ui.add_space(12.0);
                }
                ui.label(RichText::new(day.to_uppercase()).font(theme::bold_font(11.5)).color(palette.tertiary));
                ui.add_space(6.0);
                last_day = day;
            }
            row(ui, entry, entry.found_at > highlight, shared, &palette);
            ui.add_space(4.0);
        }
    });
}

fn row(ui: &mut Ui, entry: &FeedEntry, new: bool, shared: &mut Shared, palette: &Palette) {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 72.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.15);
    if hover > 0.0 {
        ui.painter().rect_filled(rect, CornerRadius::same(14), palette.quaternary.gamma_multiply(hover));
    }
    let read = shared.store.progress.get(&entry.chapter.id).is_some_and(|p| p.completed);
    let cover = Rect::from_min_size(rect.min + vec2(8.0, 6.0), vec2(40.0, 60.0));
    widgets::paint_cover(ui, &mut shared.images, &entry.manga_id, cover, 8, true);

    let text_x = cover.right() + 14.0;
    let room = (rect.right() - text_x - 150.0).max(40.0);
    let title_color = if read { palette.tertiary } else { palette.text };
    widgets::paint_line(ui.painter(), pos2(text_x, rect.top() + 15.0), &entry.title, theme::bold_font(15.0), title_color, room);
    let chapter_color = if read { palette.tertiary } else { palette.secondary };
    widgets::paint_line(ui.painter(), pos2(text_x, rect.top() + 38.0), &entry.chapter.name, theme::font(13.0), chapter_color, room);

    let right = rect.right() - 16.0;
    ui.painter().text(pos2(right - 26.0, rect.center().y), Align2::RIGHT_CENTER, relative_time(when(entry)), theme::font(12.0), palette.tertiary);
    let mark = pos2(right - 6.0, rect.center().y);
    if read {
        ui.painter().text(mark, Align2::CENTER_CENTER, icon::CHECK, theme::icon_font(15.0), palette.tertiary);
    } else if new {
        ui.painter().circle_filled(mark, 5.0, palette.accent);
    } else if shared.downloads.is_busy(&entry.chapter.id) {
        ui.painter().text(mark, Align2::CENTER_CENTER, icon::DOWNLOAD_SIMPLE, theme::icon_font(15.0), palette.accent);
    }

    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        open(entry, shared);
    }
    response.context_menu(|ui| {
        if ui.button(format!("{}  {}", icon::PLAY, t("Read"))).clicked() {
            open(entry, shared);
            ui.close();
        }
        if ui.button(format!("{}  {}", icon::BOOK_OPEN, t("Open series"))).clicked() {
            shared.router.open(&MangaSummary::new(entry.manga_id.clone(), entry.title.clone()));
            ui.close();
        }
        let label = if read { t("Mark as unread") } else { t("Mark as read") };
        if ui.button(format!("{}  {}", icon::CHECK, label)).clicked() {
            shared.store.set_read(&entry.manga_id, &entry.chapter, !read);
            ui.close();
        }
        let downloaded = shared.store.downloads.contains_key(&entry.chapter.id);
        if !downloaded && !shared.downloads.is_busy(&entry.chapter.id) && ui.button(format!("{}  {}", icon::DOWNLOAD_SIMPLE, t("Download"))).clicked() {
            shared.downloads.download(std::slice::from_ref(&entry.chapter), &entry.manga_id, &entry.title);
            ui.close();
        }
    });
}

// when the chapter came out, or when the app noticed it if the site gave no date
fn when(entry: &FeedEntry) -> i64 {
    entry.chapter.date.unwrap_or(entry.found_at)
}

fn open(entry: &FeedEntry, shared: &mut Shared) {
    let chapters = catalog::chapters(&entry.manga_id);
    shared.router.open_reader(&entry.chapter, &chapters, &entry.manga_id, &entry.title);
}
