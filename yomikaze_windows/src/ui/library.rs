use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use egui::{RichText, Ui};
use poll_promise::Promise;
use crate::icons as icon;

use super::{grid, page, widgets};
use crate::app::{LibrarySection, Shared, Tab, spawn};
use crate::model::{MangaSummary, SavedManga};
use crate::net;
use crate::store::{FilterGroup, LibraryFilter, LibraryView, catalog};
use crate::theme::{self, Palette};
use crate::i18n::{t, tf};

#[derive(Default)]
pub struct LibraryState {
    // empty means all
    selected_category: String,
    category_editor: Option<super::categories::Editor>,
    search: String,
    // unread chapters of each series, from the saved chapter lists
    unread: HashMap<String, usize>,
    unread_at: Option<(Instant, usize)>,
    // a name being typed for a new filter group
    new_group: Option<String>,
    // files picked for importing, and the series name typed for them
    import: Option<(Vec<PathBuf>, String)>,
    importing: Option<Promise<crate::local::ImportResult>>,
}

struct DownloadGroup {
    id: String,
    title: String,
    count: usize,
}

pub fn show(ui: &mut Ui, state: &mut LibraryState, shared: &mut Shared) {
    let palette = Palette::of(ui.ctx());
    page(ui, "library", |ui| {
        ui.horizontal(|ui| {
            widgets::page_title(ui, t("Library"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if shared.router.library_section == LibrarySection::Saved {
                    toolbar(ui, state, shared);
                }
            });
        });

        ui.horizontal(|ui| {
            for (section, label, glyph) in [
                (LibrarySection::Saved, t("Saved"), icon::BOOKMARK_SIMPLE),
                (LibrarySection::Downloads, t("Downloads"), icon::DOWNLOAD_SIMPLE),
            ] {
                if widgets::pill(ui, label, Some(glyph), shared.router.library_section == section, 150.0).clicked() {
                    shared.router.library_section = section;
                }
            }
        });
        ui.add_space(14.0);

        if !net::is_online() {
            widgets::offline_banner(ui, t("You're offline. Downloaded chapters are still readable."));
            ui.add_space(14.0);
        }

        match shared.router.library_section {
            LibrarySection::Saved => saved(ui, state, shared, &palette),
            LibrarySection::Downloads => downloads(ui, shared, &palette),
        }
    });
    import_dialog(ui, state, shared, &palette);
    group_dialog(ui, state, shared, &palette);
    poll_import(state, shared);
}

fn toolbar(ui: &mut Ui, state: &mut LibraryState, shared: &mut Shared) {
    let palette = Palette::of(ui.ctx());
    let empty = shared.store.library().is_empty();
    // laid out right to left
    if !empty {
        sort_menu(ui, shared);
        view_menu(ui, shared);
        filter_menu(ui, state, shared);
    }
    let import = ui.button(RichText::new(format!("{}  {}", icon::FILE_ZIP, t("Import"))).size(14.5));
    if import.on_hover_text(t("Import CBZ or ZIP files")).clicked() {
        pick_files(state);
    }
    if empty {
        return;
    }
    let width = (ui.available_width() - 20.0).clamp(140.0, 260.0);
    widgets::search_bar(ui, &mut state.search, icon::MAGNIFYING_GLASS, t("Find in library"), width, 38.0);
    let _ = palette;
}

fn filter_menu(ui: &mut Ui, state: &mut LibraryState, shared: &mut Shared) {
    let active = shared.store.settings.library_filters.len();
    let label = if active > 0 { format!("{}  {} · {active}", icon::FUNNEL, t("Filter")) } else { format!("{}  {}", icon::FUNNEL, t("Filter")) };
    ui.menu_button(RichText::new(label).size(14.5), |ui| {
        ui.set_min_width(220.0);
        let mut changed = false;
        for filter in LibraryFilter::ALL {
            let mut on = shared.store.settings.library_filters.contains(&filter);
            if ui.checkbox(&mut on, filter.title()).changed() {
                let filters = &mut shared.store.settings.library_filters;
                filters.retain(|f| *f != filter);
                if on {
                    filters.push(filter);
                    // started and not started can't both be on
                    let opposite = match filter {
                        LibraryFilter::Started => Some(LibraryFilter::NotStarted),
                        LibraryFilter::NotStarted => Some(LibraryFilter::Started),
                        _ => None,
                    };
                    if let Some(opposite) = opposite {
                        filters.retain(|f| *f != opposite);
                    }
                }
                changed = true;
            }
        }
        ui.separator();
        let has_filters = !shared.store.settings.library_filters.is_empty() || !state.selected_category.is_empty();
        if ui.add_enabled(has_filters, egui::Button::new(format!("{}  {}", icon::BOOKMARK_SIMPLE, t("Save as filter group…")))).clicked() {
            state.new_group = Some(String::new());
            ui.close();
        }
        if ui.add_enabled(!shared.store.settings.library_filters.is_empty(), egui::Button::new(format!("{}  {}", icon::X, t("Clear filters")))).clicked() {
            shared.store.settings.library_filters.clear();
            changed = true;
            ui.close();
        }
        if changed {
            shared.store.settings_changed();
        }
    });
}

fn view_menu(ui: &mut Ui, shared: &mut Shared) {
    let settings = &mut shared.store.settings;
    let glyph = if settings.library_view == LibraryView::Grid { icon::SQUARES_FOUR } else { icon::ROWS };
    let mut changed = false;
    ui.menu_button(RichText::new(format!("{glyph}  {}", t("View"))).size(14.5), |ui| {
        ui.set_min_width(200.0);
        for (view, label, glyph) in [(LibraryView::Grid, t("Grid"), icon::SQUARES_FOUR), (LibraryView::List, t("List"), icon::ROWS)] {
            if ui.selectable_label(settings.library_view == view, format!("{glyph}  {label}")).clicked() {
                settings.library_view = view;
                changed = true;
            }
        }
        if settings.library_view == LibraryView::Grid {
            ui.separator();
            ui.label(RichText::new(t("Columns")).size(12.5).weak());
            ui.horizontal_wrapped(|ui| {
                if ui.selectable_label(settings.library_columns == 0, t("Auto")).clicked() {
                    settings.library_columns = 0;
                    changed = true;
                }
                for columns in 3..=10 {
                    if ui.selectable_label(settings.library_columns == columns, columns.to_string()).clicked() {
                        settings.library_columns = columns;
                        changed = true;
                    }
                }
            });
        }
    });
    if changed {
        shared.store.settings_changed();
    }
}

// unread chapters per series, worked out again when reading progress changes or now and then
fn refresh_unread(state: &mut LibraryState, shared: &Shared, library: &[SavedManga]) {
    let progress = shared.store.progress.len();
    let fresh = state.unread_at.is_some_and(|(at, count)| count == progress && at.elapsed().as_secs() < 20);
    if fresh {
        return;
    }
    state.unread = library
        .iter()
        .map(|m| {
            let unread = catalog::chapters(&m.manga_id)
                .iter()
                .filter(|c| !shared.store.progress.get(&c.id).is_some_and(|p| p.completed))
                .count();
            (m.manga_id.clone(), unread)
        })
        .collect();
    state.unread_at = Some((Instant::now(), progress));
}

fn matches(manga: &SavedManga, filter: LibraryFilter, state: &LibraryState, shared: &Shared) -> bool {
    match filter {
        LibraryFilter::Unread => state.unread.get(&manga.manga_id).copied().unwrap_or(0) > 0,
        LibraryFilter::Started => manga.has_history,
        LibraryFilter::NotStarted => !manga.has_history,
        LibraryFilter::Completed => {
            let status = manga.status.to_lowercase();
            status.contains("complete") || status.contains("finished") || status.contains("ended")
        }
        LibraryFilter::Downloaded => {
            crate::local::is_local(&manga.manga_id) || shared.store.downloads.values().any(|d| d.manga_id == manga.manga_id)
        }
    }
}

fn pick_files(state: &mut LibraryState) {
    let files = rfd::FileDialog::new()
        .set_title(t("Import CBZ or ZIP files"))
        .add_filter(t("Comic archives"), &["cbz", "zip"])
        .pick_files();
    if let Some(files) = files.filter(|f| !f.is_empty()) {
        state.import = Some((files, String::new()));
    }
}

fn import_dialog(ui: &mut Ui, state: &mut LibraryState, shared: &mut Shared, palette: &Palette) {
    let Some((files, title)) = &mut state.import else { return };
    let mut start = false;
    let mut cancel = false;
    let guess = crate::local::guess(&files[0].file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    let modal = egui::Modal::new(egui::Id::new("import-files")).frame(theme::modal_frame(palette)).show(ui.ctx(), |ui| {
        ui.set_width(440.0);
        ui.label(RichText::new(t("Import files")).font(theme::bold_font(20.0)));
        let count = files.len();
        let line = if count == 1 { t("1 file. Each file becomes a chapter.").to_string() } else { tf("{n} files. Each file becomes a chapter.", &[("n", &count)]) };
        ui.label(RichText::new(line).color(palette.secondary));
        ui.add_space(8.0);
        egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
            for file in files.iter() {
                let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                ui.label(RichText::new(format!("{}  {name}", icon::FILE_ZIP)).size(13.0));
            }
        });
        ui.add_space(10.0);
        ui.label(RichText::new(t("Series name")).font(theme::bold_font(14.0)));
        ui.add(egui::TextEdit::singleline(title).hint_text(&guess.series).desired_width(f32::INFINITY));
        ui.label(RichText::new(t("Leave it empty to take the name from each file.")).size(12.0).color(palette.tertiary));
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if widgets::glass_button(ui, t("Cancel"), None, Some(120.0)).clicked() {
                cancel = true;
            }
            if widgets::primary_button(ui, t("Import"), Some(icon::DOWNLOAD_SIMPLE), Some(140.0), true).clicked() {
                start = true;
            }
        });
    });
    if modal.should_close() {
        cancel = true;
    }
    if start {
        if let Some((files, title)) = state.import.take() {
            let title = (!title.trim().is_empty()).then(|| title.trim().to_string());
            state.importing = Some(spawn(ui.ctx(), move || crate::local::import(files, title)));
            shared.router.toast(t("Importing…"));
        }
    } else if cancel {
        state.import = None;
    }
}

fn poll_import(state: &mut LibraryState, shared: &mut Shared) {
    let done = state.importing.as_ref().is_some_and(|p| p.ready().is_some());
    if !done {
        return;
    }
    let Some(promise) = state.importing.take() else { return };
    let result = promise.block_and_take();
    let mut chapters = 0;
    for series in &result.series {
        chapters += series.chapters;
        let entry = shared.store.upsert(&series.manga_id, &series.title);
        if !entry.in_library {
            entry.in_library = true;
            entry.date_added = crate::model::now();
        }
        entry.title = series.title.clone();
        entry.kind = "Local".to_string();
        if let Ok(list) = crate::local::chapters(&series.manga_id) {
            catalog::save(&catalog::chapters_name(&series.manga_id), &list);
        }
        // the cover may be new
        shared.images.forget(&crate::local::cover_url(&series.manga_id));
    }
    shared.store.mark_dirty();
    state.unread_at = None;
    if result.failed.is_empty() {
        let text = if chapters == 1 { t("Imported 1 chapter").to_string() } else { tf("Imported {n} chapters", &[("n", &chapters)]) };
        shared.router.toast(text);
    } else {
        let (name, error) = &result.failed[0];
        let text = tf("{n} files couldn't be imported. {file}: {error}", &[("n", &result.failed.len()), ("file", name), ("error", &crate::i18n::t(error))]);
        shared.router.toast_warning(text);
    }
}

fn group_dialog(ui: &mut Ui, state: &mut LibraryState, shared: &mut Shared, palette: &Palette) {
    let Some(name) = &mut state.new_group else { return };
    let mut close = false;
    let mut save = false;
    let modal = egui::Modal::new(egui::Id::new("new-filter-group")).frame(theme::modal_frame(palette)).show(ui.ctx(), |ui| {
        ui.set_width(340.0);
        ui.label(RichText::new(t("New filter group")).font(theme::bold_font(20.0)));
        ui.label(RichText::new(t("Saves the filters and the category that are on now.")).color(palette.secondary));
        ui.add_space(8.0);
        let edit = ui.add(egui::TextEdit::singleline(name).hint_text(t("Name")).desired_width(f32::INFINITY));
        edit.request_focus();
        save = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if widgets::glass_button(ui, t("Cancel"), None, Some(120.0)).clicked() {
                close = true;
            }
            if widgets::primary_button(ui, t("Save"), None, Some(120.0), !name.trim().is_empty()).clicked() {
                save = true;
            }
        });
    });
    if modal.should_close() {
        close = true;
    }
    if save && !name.trim().is_empty() {
        let group = FilterGroup {
            name: name.trim().to_string(),
            filters: shared.store.settings.library_filters.clone(),
            category: state.selected_category.clone(),
        };
        let groups = &mut shared.store.settings.filter_groups;
        groups.retain(|g| !g.name.eq_ignore_ascii_case(&group.name));
        groups.push(group);
        shared.store.settings_changed();
        close = true;
    }
    if close {
        state.new_group = None;
    }
}

fn sort_menu(ui: &mut Ui, shared: &mut Shared) {
    let current = shared.store.settings.library_sort.clone();
    ui.menu_button(RichText::new(format!("{}  {}", icon::SORT_ASCENDING, t("Sort"))).size(14.5), |ui| {
        for (key, label) in [("recentlyAdded", t("Recently added")), ("lastRead", t("Last read")), ("title", t("Title"))] {
            if ui.selectable_label(current == key, label).clicked() {
                shared.store.settings.library_sort = key.to_string();
                shared.store.settings_changed();
                ui.close();
            }
        }
    });
}

fn saved(ui: &mut Ui, state: &mut LibraryState, shared: &mut Shared, palette: &Palette) {
    let library: Vec<_> = shared.store.library().into_iter().cloned().collect();
    if library.is_empty() {
        widgets::empty_state(
            ui,
            icon::BOOKS,
            t("Your library is empty"),
            t("Click the bookmark on any series to keep it here. Everything is stored on this PC."),
        );
        ui.vertical_centered(|ui| {
            if widgets::primary_button(ui, t("Browse manga"), Some(icon::COMPASS), None, true).clicked() {
                shared.router.select(Tab::Browse);
            }
        });
        return;
    }

    category_bar(ui, state, shared, &library, palette);
    group_bar(ui, state, shared, palette);
    ui.add_space(16.0);

    let filters = shared.store.settings.library_filters.clone();
    let view = shared.store.settings.library_view;
    if filters.contains(&LibraryFilter::Unread) || view == LibraryView::List {
        refresh_unread(state, shared, &library);
    }
    let needle = state.search.trim().to_lowercase();
    let items: Vec<_> = library
        .iter()
        .filter(|m| state.selected_category.is_empty() || m.category == state.selected_category)
        .filter(|m| needle.is_empty() || m.title.to_lowercase().contains(&needle) || m.author.to_lowercase().contains(&needle))
        .filter(|m| filters.iter().all(|f| matches(m, *f, state, shared)))
        .cloned()
        .collect();
    if items.is_empty() {
        if !needle.is_empty() || !filters.is_empty() {
            widgets::empty_state(ui, icon::FUNNEL, t("Nothing matches"), t("Try another name or turn some filters off."));
            ui.vertical_centered(|ui| {
                if widgets::glass_button(ui, t("Clear search and filters"), None, None).clicked() {
                    state.search.clear();
                    shared.store.settings.library_filters.clear();
                    shared.store.settings_changed();
                }
            });
        } else {
            widgets::empty_state(
                ui,
                icon::FOLDER,
                &tf("Nothing in {category}", &[("category", &state.selected_category)]),
                t("Right-click a series and choose Move to category."),
            );
        }
        return;
    }

    let categories = shared.store.settings.categories.clone();
    let columns = shared.store.settings.library_columns;
    let spacing = 18.0;
    let min_width = if columns == 0 {
        150.0
    } else {
        ((ui.available_width() - spacing * (columns as f32 - 1.0)) / columns as f32 - 0.5).max(60.0)
    };
    let count = items.len();
    let mut cell = |ui: &mut Ui, index: usize, width: Option<f32>| {
        let item = &items[index];
        let unread = state.unread.get(&item.manga_id).copied().unwrap_or(0);
        let response = match width {
            Some(width) => {
                let subtitle = if item.has_history { item.last_chapter_name.clone() } else { t("Not started").to_string() };
                widgets::manga_card(ui, &mut shared.images, &item.summary(), Some(&subtitle), width)
            }
            None => {
                let mut parts = Vec::new();
                parts.push(if item.has_history { item.progress_line() } else { t("Not started").to_string() });
                if unread > 0 {
                    parts.push(if unread == 1 { t("1 unread").to_string() } else { tf("{n} unread", &[("n", &unread)]) });
                }
                let meta = item.summary().meta_line();
                if crate::local::is_local(&item.manga_id) {
                    parts.push(t("Imported").to_string());
                } else if !meta.is_empty() {
                    parts.push(meta);
                }
                let response = widgets::manga_row(ui, &mut shared.images, &item.summary(), Some(&parts.join(" · ")));
                ui.add_space(6.0);
                response
            }
        };
        if response.clicked() {
            shared.router.open(&item.summary());
        }
        response.context_menu(|ui| {
            if item.has_history && ui.button(format!("{}  {}", icon::PLAY, t("Continue reading"))).clicked() {
                shared.router.resume(item);
                ui.close();
            }
            ui.menu_button(format!("{}  {}", icon::FOLDER, t("Move to category")), |ui| {
                if ui.selectable_label(item.category.is_empty(), t("None")).clicked() {
                    if let Some(m) = shared.store.manga.get_mut(&item.manga_id) {
                        m.category.clear();
                    }
                    shared.store.mark_dirty();
                    ui.close();
                }
                for name in &categories {
                    let (glyph, _) = super::categories::style(&shared.store.settings, name);
                    let label = format!("{}  {name}", super::categories::glyph(&glyph));
                    if ui.selectable_label(&item.category == name, label).clicked() {
                        if let Some(m) = shared.store.manga.get_mut(&item.manga_id) {
                            m.category = name.clone();
                        }
                        shared.store.mark_dirty();
                        ui.close();
                    }
                }
                if categories.is_empty() {
                    ui.label(RichText::new(t("Create a category with + first.")).size(12.5));
                }
            });
            ui.separator();
            if ui.button(RichText::new(format!("{}  {}", icon::BOOKMARK_SIMPLE, t("Remove from library"))).color(egui::Color32::from_rgb(255, 99, 99))).clicked() {
                shared.store.remove_from_library(&item.manga_id);
                ui.close();
            }
            if crate::local::is_local(&item.manga_id) {
                ui.menu_button(RichText::new(format!("{}  {}", icon::TRASH, t("Delete imported files"))).color(egui::Color32::from_rgb(255, 99, 99)), |ui| {
                    ui.label(RichText::new(t("The pictures of this series are removed from this PC.")).size(12.5));
                    if ui.button(RichText::new(t("Delete for good")).color(egui::Color32::from_rgb(255, 99, 99))).clicked() {
                        crate::local::delete(&item.manga_id);
                        shared.store.progress.retain(|_, p| p.manga_id != item.manga_id);
                        shared.store.manga.remove(&item.manga_id);
                        shared.store.mark_dirty();
                        ui.close();
                    }
                });
            }
        });
    };
    if view == LibraryView::List {
        for index in 0..count {
            cell(ui, index, None);
        }
    } else {
        grid(ui, count, min_width, spacing, |ui, index, width| cell(ui, index, Some(width)));
    }
}

// saved filter groups, one click turns them on
fn group_bar(ui: &mut Ui, state: &mut LibraryState, shared: &mut Shared, _palette: &Palette) {
    let groups = shared.store.settings.filter_groups.clone();
    if groups.is_empty() {
        return;
    }
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        for group in &groups {
            let active = shared.store.settings.library_filters == group.filters && state.selected_category == group.category;
            let response = widgets::chip_button(ui, &group.name, active);
            if response.clicked() {
                if active {
                    shared.store.settings.library_filters.clear();
                    state.selected_category.clear();
                } else {
                    shared.store.settings.library_filters = group.filters.clone();
                    state.selected_category = group.category.clone();
                }
                shared.store.settings_changed();
            }
            let description: Vec<&str> = group.filters.iter().map(|f| f.title()).collect();
            let mut hint = description.join(", ");
            if !group.category.is_empty() {
                hint = if hint.is_empty() { group.category.clone() } else { format!("{} · {hint}", group.category) };
            }
            let response = response.on_hover_text(hint);
            response.context_menu(|ui| {
                if ui.button(format!("{}  {}", icon::TRASH, t("Delete filter group"))).clicked() {
                    shared.store.settings.filter_groups.retain(|g| g.name != group.name);
                    shared.store.settings_changed();
                    ui.close();
                }
            });
        }
    });
}

fn category_bar(ui: &mut Ui, state: &mut LibraryState, shared: &mut Shared, library: &[crate::model::SavedManga], palette: &Palette) {
    let categories = shared.store.settings.categories.clone();
    ui.horizontal_wrapped(|ui| {
        let label = format!("{}  {}", t("All"), library.len());
        if widgets::pill(ui, &label, Some(icon::SQUARES_FOUR), state.selected_category.is_empty(), 0.0).clicked() {
            state.selected_category.clear();
        }
        for name in &categories {
            let count = library.iter().filter(|m| &m.category == name).count();
            let (glyph, color) = super::categories::style(&shared.store.settings, name);
            let tint = super::categories::color(&color, palette.accent);
            let response = widgets::pill_tinted(
                ui,
                &format!("{name}  {count}"),
                Some(super::categories::glyph(&glyph)),
                &state.selected_category == name,
                0.0,
                Some(tint),
            );
            if response.clicked() {
                state.selected_category = name.clone();
            }
            response.context_menu(|ui| {
                if ui.button(format!("{}  {}", icon::PALETTE, t("Change icon"))).clicked() {
                    state.category_editor = Some(super::categories::Editor::change(&shared.store.settings, name));
                    ui.close();
                }
                if ui.button(format!("{}  {}", icon::TRASH, t("Delete category"))).clicked() {
                    for m in shared.store.manga.values_mut() {
                        if &m.category == name {
                            m.category.clear();
                        }
                    }
                    shared.store.settings.categories.retain(|c| c != name);
                    shared.store.settings.category_icons.remove(name);
                    shared.store.settings_changed();
                    shared.store.mark_dirty();
                    if &state.selected_category == name {
                        state.selected_category.clear();
                    }
                    ui.close();
                }
            });
        }
        if widgets::icon_button(ui, icon::PLUS, 38.0, None).on_hover_text(t("New category")).clicked() {
            state.category_editor = Some(super::categories::Editor::new_category());
        }
    });

    // YOMIKAZE_START=newcategory opens the window once, for screenshots
    static START: std::sync::Once = std::sync::Once::new();
    if std::env::var("YOMIKAZE_START").as_deref() == Ok("newcategory") {
        START.call_once(|| state.category_editor = Some(super::categories::Editor::new_category()));
    }
    let Some(editor) = &mut state.category_editor else {
        return;
    };
    match super::categories::editor(ui, editor, &categories, palette) {
        super::categories::EditorResult::Open => {}
        super::categories::EditorResult::Cancel => state.category_editor = None,
        super::categories::EditorResult::Save => {
            let settings = &mut shared.store.settings;
            let name = match &editor.editing {
                Some(name) => name.clone(),
                None => {
                    let trimmed = editor.name.trim().to_string();
                    settings.categories.push(trimmed.clone());
                    state.selected_category = trimmed.clone();
                    trimmed
                }
            };
            super::categories::set_style(settings, &name, &editor.icon, &editor.color);
            shared.store.settings_changed();
            state.category_editor = None;
        }
    }
}

fn downloads(ui: &mut Ui, shared: &mut Shared, palette: &Palette) {
    let active = shared.downloads.active_count();
    if active > 0 {
        ui.label(RichText::new(format!("{}  {}", icon::DOWNLOAD_SIMPLE, tf("Downloading {n} chapters...", &[("n", &active)]))).color(palette.secondary));
        ui.add_space(10.0);
    }

    let mut list: Vec<_> = shared.store.downloads.values().collect();
    list.sort_by(|a, b| b.downloaded_at.cmp(&a.downloaded_at));
    let mut groups: Vec<DownloadGroup> = Vec::new();
    for item in list {
        if let Some(group) = groups.iter_mut().find(|g| g.id == item.manga_id) {
            group.count += 1;
        } else {
            groups.push(DownloadGroup { id: item.manga_id.clone(), title: item.manga_title.clone(), count: 1 });
        }
    }

    if groups.is_empty() {
        widgets::empty_state(
            ui,
            icon::DOWNLOAD_SIMPLE,
            t("No downloads yet"),
            t("Download chapters from a series page to read them without a connection."),
        );
        return;
    }

    for group in groups {
        let detail = if group.count == 1 { t("1 chapter downloaded").to_string() } else { tf("{n} chapters downloaded", &[("n", &group.count)]) };
        let manga = MangaSummary::new(group.id.clone(), group.title.clone());
        let response = widgets::manga_row(ui, &mut shared.images, &manga, Some(&detail));
        if response.clicked() {
            shared.router.open(&manga);
        }
        response.context_menu(|ui| {
            if ui.button(format!("{}  {}", icon::TRASH, t("Delete downloads"))).clicked() {
                delete_series_downloads(shared, &group.id);
                ui.close();
            }
        });
        ui.add_space(6.0);
    }
}

pub fn delete_series_downloads(shared: &mut Shared, manga_id: &str) {
    shared.downloads.cancel_series(manga_id);
    let urls: Vec<String> = shared
        .store
        .downloads
        .values()
        .filter(|d| d.manga_id == manga_id)
        .flat_map(|d| d.page_urls.clone())
        .collect();
    shared.store.downloads.retain(|_, d| d.manga_id != manga_id);
    shared.store.mark_dirty();
    std::thread::spawn(move || crate::images::disk::remove_downloads(&urls));
}
