// the short tour of the basics, shown once on the first launch and again from Settings, About.
// it dims the app and puts a spotlight on the real buttons, with a bubble explaining each one.

use egui::{Align2, Color32, Context, CornerRadius, Id, Mesh, Order, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};

use super::widgets;
use crate::app::{Router, Tab};
use crate::i18n::{t, tf};
use crate::icons as icon;
use crate::theme::{self, Palette};

struct Step {
    glyph: &'static str,
    color: [u8; 3],
    title: &'static str,
    text: &'static str,
    // what the spotlight is on, see mark(); none puts the bubble in the middle
    target: Option<&'static str>,
    // the page shown behind the step
    tab: Tab,
    tips: &'static [(&'static str, &'static str)],
}

const STEPS: [Step; 9] = [
    Step {
        glyph: icon::BOOKS,
        color: [175, 82, 222],
        title: "Welcome to Yomikaze",
        text: "A manga reader that keeps your library, your progress and your downloads on your PC. Here's a quick look around.",
        target: None,
        tab: Tab::Library,
        tips: &[],
    },
    Step {
        glyph: icon::COMPASS,
        color: [255, 149, 0],
        title: "Browse",
        text: "Browse lists the sources you installed. Yomikaze doesn't come with any, so this is where you start.",
        target: Some("tab-browse"),
        tab: Tab::Browse,
        tips: &[],
    },
    Step {
        glyph: icon::PUZZLE_PIECE,
        color: [255, 149, 0],
        title: "Add sources",
        text: "Install sources from here. Weeb Central is a good first one, many more are in Yomikaze's source list.",
        target: Some("sources-button"),
        tab: Tab::Browse,
        tips: &[],
    },
    Step {
        glyph: icon::MAGNIFYING_GLASS,
        color: [90, 200, 250],
        title: "Search",
        text: "Search looks for a title in all your sources at once.",
        target: Some("tab-search"),
        tab: Tab::Search,
        tips: &[],
    },
    Step {
        glyph: icon::BOOKMARK_SIMPLE,
        color: [255, 45, 85],
        title: "Your library",
        text: "Open a series and save it to your Library. You can import your own CBZ and ZIP files here too.",
        target: Some("tab-library"),
        tab: Tab::Library,
        tips: &[],
    },
    Step {
        glyph: icon::BELL,
        color: [255, 204, 0],
        title: "Updates",
        text: "New chapters of the series you saved show up here.",
        target: Some("tab-updates"),
        tab: Tab::Updates,
        tips: &[],
    },
    Step {
        glyph: icon::BOOK_OPEN,
        color: [0, 122, 255],
        title: "Reading",
        text: "Turn pages with the arrow keys, the mouse wheel or a click on the left or right side.",
        target: None,
        tab: Tab::Library,
        tips: &[
            (icon::DOTS_THREE, "The small button in the corner, or Tab, shows the controls"),
            (icon::LIST, "C opens the chapter list, T switches to two pages"),
            (icon::PUZZLE_PIECE, "With more sources, pick where a series is read from on its page"),
        ],
    },
    Step {
        glyph: icon::CLOCK_COUNTER_CLOCKWISE,
        color: [52, 199, 89],
        title: "Pick up where you left off",
        text: "History remembers the page you're on in every chapter. Double-click it in the sidebar to jump straight back in.",
        target: Some("tab-history"),
        tab: Tab::History,
        tips: &[],
    },
    Step {
        glyph: icon::GEAR_SIX,
        color: [88, 86, 214],
        title: "Make it yours",
        text: "Accent colour, background, language, backups and AniList are in Settings. You can see this tour again in Settings, About.",
        target: Some("tab-settings"),
        tab: Tab::Settings,
        tips: &[],
    },
];

const BUBBLE_WIDTH: f32 = 360.0;

// remembers where a button the tour points at was drawn this frame
pub fn mark(ctx: &Context, key: &'static str, rect: Rect) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(Id::new(("tour-target", key)), (rect, pass)));
}

fn target(ctx: &Context, key: &str) -> Option<Rect> {
    let (rect, pass) = ctx.data(|d| d.get_temp::<(Rect, u64)>(Id::new(("tour-target", key))))?;
    (ctx.cumulative_pass_nr().saturating_sub(pass) <= 2).then_some(rect)
}

// test switch, opens the tour at a given step
pub fn start_at(ctx: &Context, step: usize) {
    ctx.data_mut(|d| d.insert_temp(Id::new("tour-step"), step));
}

// returns true once the tour is finished or skipped
pub fn show(ctx: &Context, palette: &Palette, router: &mut Router) -> bool {
    let step_id = Id::new("tour-step");
    let mut index = ctx.data(|d| d.get_temp::<usize>(step_id)).unwrap_or(0).min(STEPS.len() - 1);
    let mut done = false;
    let last = index == STEPS.len() - 1;
    let step = &STEPS[index];
    router.tab = step.tab;

    let (next, back, skip) = ctx.input(|i| {
        (
            i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::ArrowLeft),
            i.key_pressed(egui::Key::Escape),
        )
    });

    let screen = ctx.content_rect();
    let wanted = step.target.and_then(|key| target(ctx, key)).map(|r| r.expand(6.0));
    // the spotlight glides to the next button, and shrinks away when there is none
    let goal = wanted.unwrap_or_else(|| Rect::from_center_size(screen.center(), Vec2::ZERO));
    let glide = |name: &str, value: f32| ctx.animate_value_with_time(Id::new(("tour-hole", name)), value, 0.35);
    let hole = Rect::from_min_max(
        pos2(glide("l", goal.left()), glide("t", goal.top())),
        pos2(glide("r", goal.right()), glide("b", goal.bottom())),
    );

    // dims everything but the spotlight and keeps clicks away from the app
    egui::Area::new(Id::new("tour-dim"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.allocate_rect(screen, Sense::click_and_drag());
            paint_dim(ui.painter(), screen, hole, Color32::from_black_alpha(if palette.dark { 175 } else { 140 }));
            if hole.width() > 2.0 {
                let radius = (hole.height().min(hole.width()) / 2.0).min(14.0);
                let pulse = ((ctx.input(|i| i.time) * 2.4).sin() as f32 + 1.0) / 2.0;
                ui.painter().rect_stroke(hole, CornerRadius::same(radius as u8), Stroke::new(2.0, palette.accent), StrokeKind::Outside);
                ui.painter().rect_stroke(
                    hole.expand(3.0 + 5.0 * pulse),
                    CornerRadius::same((radius + 4.0) as u8),
                    Stroke::new(2.0, palette.accent.gamma_multiply(0.45 * (1.0 - pulse))),
                    StrokeKind::Outside,
                );
                ctx.request_repaint();
            }
        });

    // the bubble sits next to the spotlight, or in the middle without one
    let bubble_id = Id::new("tour-bubble");
    let size = ctx.memory(|m| m.area_rect(bubble_id)).map(|r| r.size()).unwrap_or(vec2(BUBBLE_WIDTH + 44.0, 260.0));
    let spot = wanted.unwrap_or(Rect::NOTHING);
    let mut place = if wanted.is_none() {
        screen.center() - size / 2.0
    } else if spot.right() + 22.0 + size.x <= screen.right() - 16.0 && spot.width() < screen.width() / 3.0 {
        pos2(spot.right() + 22.0, spot.center().y - size.y / 2.0)
    } else if spot.bottom() + 16.0 + size.y <= screen.bottom() - 16.0 {
        pos2(spot.center().x - size.x / 2.0, spot.bottom() + 16.0)
    } else {
        pos2(spot.center().x - size.x / 2.0, spot.top() - 16.0 - size.y)
    };
    place.x = place.x.clamp(screen.left() + 16.0, (screen.right() - 16.0 - size.x).max(screen.left() + 16.0));
    place.y = place.y.clamp(screen.top() + 16.0, (screen.bottom() - 16.0 - size.y).max(screen.top() + 16.0));
    let place = pos2(
        ctx.animate_value_with_time(Id::new("tour-bubble-x"), place.x, 0.3),
        ctx.animate_value_with_time(Id::new("tour-bubble-y"), place.y, 0.3),
    );

    let mut go_next = next;
    let mut go_back = back;
    egui::Area::new(bubble_id).order(Order::Tooltip).fixed_pos(place).show(ctx, |ui| {
        theme::modal_frame(palette).show(ui, |ui| {
            ui.set_width(BUBBLE_WIDTH);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                let [r, g, b] = step.color;
                let color = Color32::from_rgb(r, g, b);
                theme::rounded_gradient(ui.painter(), rect, 12.0, theme::mix(color, Color32::WHITE, 0.25), color);
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, step.glyph, theme::icon_font(20.0), Color32::WHITE);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(tf("{n} of {total}", &[("n", &(index + 1)), ("total", &STEPS.len())]))
                            .size(12.0)
                            .color(palette.secondary),
                    );
                    ui.label(RichText::new(t(step.title)).font(theme::heavy_font(19.0)));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    if !last && widgets::link_button(ui, t("Skip")).clicked() {
                        done = true;
                    }
                });
            });
            ui.add_space(8.0);
            ui.label(RichText::new(t(step.text)).size(14.5).color(palette.secondary));
            for (glyph, tip) in step.tips {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(*glyph).font(theme::icon_font(17.0)).color(palette.accent));
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(t(tip)).size(13.5)).wrap());
                });
            }
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                dots(ui, index, palette);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if last { t("Start reading") } else { t("Next") };
                    if widgets::primary_button(ui, label, Some(if last { icon::CHECK } else { icon::CARET_RIGHT }), Some(140.0), true).clicked() {
                        go_next = true;
                    }
                    if index > 0 && widgets::icon_button(ui, icon::CARET_LEFT, 38.0, None).on_hover_text(t("Back")).clicked() {
                        go_back = true;
                    }
                });
            });
        });
    });

    if skip {
        done = true;
    } else if go_next {
        if last {
            done = true;
        } else {
            index += 1;
        }
    } else if go_back && index > 0 {
        index -= 1;
    }
    if done {
        router.tab = Tab::Library;
    }
    ctx.data_mut(|d| d.insert_temp(step_id, if done { 0 } else { index }));
    done
}

// where you are in the tour
fn dots(ui: &mut egui::Ui, index: usize, palette: &Palette) {
    let width = STEPS.len() as f32 * 11.0 + 12.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 7.0), Sense::hover());
    let mut x = rect.left();
    for dot in 0..STEPS.len() {
        let size = if dot == index { 18.0 } else { 6.0 };
        let fill = if dot == index { palette.accent } else { palette.quaternary };
        ui.painter().rect_filled(Rect::from_min_size(pos2(x, rect.top()), vec2(size, 6.0)), CornerRadius::same(3), fill);
        x += size + 5.0;
    }
}

// a dark cover over the screen with a rounded hole in it
fn paint_dim(painter: &egui::Painter, screen: Rect, hole: Rect, dim: Color32) {
    if hole.width() <= 0.5 || hole.height() <= 0.5 {
        painter.rect_filled(screen, 0.0, dim);
        return;
    }
    let hole = hole.intersect(screen);
    painter.rect_filled(Rect::from_min_max(screen.min, pos2(screen.right(), hole.top())), 0.0, dim);
    painter.rect_filled(Rect::from_min_max(pos2(screen.left(), hole.bottom()), screen.max), 0.0, dim);
    painter.rect_filled(Rect::from_min_max(pos2(screen.left(), hole.top()), pos2(hole.left(), hole.bottom())), 0.0, dim);
    painter.rect_filled(Rect::from_min_max(pos2(hole.right(), hole.top()), pos2(screen.right(), hole.bottom())), 0.0, dim);

    // fill the hole's corners outside the rounding
    let radius = (hole.height().min(hole.width()) / 2.0).min(14.0);
    let corners: [(Pos2, Pos2, f32); 4] = [
        (hole.left_top(), hole.left_top() + vec2(radius, radius), 180.0),
        (hole.right_top(), hole.right_top() + vec2(-radius, radius), 270.0),
        (hole.right_bottom(), hole.right_bottom() + vec2(-radius, -radius), 0.0),
        (hole.left_bottom(), hole.left_bottom() + vec2(radius, -radius), 90.0),
    ];
    let mut mesh = Mesh::default();
    for (corner, center, start) in corners {
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(corner, dim);
        let segments = 8;
        for i in 0..=segments {
            let angle = (start + 90.0 * i as f32 / segments as f32).to_radians();
            mesh.colored_vertex(center + vec2(angle.cos(), angle.sin()) * radius, dim);
        }
        for i in 0..segments {
            mesh.add_triangle(base, base + 1 + i, base + 2 + i);
        }
    }
    painter.add(Shape::mesh(mesh));
}
