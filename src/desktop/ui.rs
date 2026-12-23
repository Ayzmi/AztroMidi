use super::*;
use crate::appearance::*;
use crate::settings::{DropAction, Humanize, Layout, LibrarySort, OutOfRange, Sustain};
use egui::{
    Align, Align2, Color32, FontData, FontFamily, FontId, Frame, Margin, Pos2, Rect, RichText,
    Sense, Stroke, StrokeKind, Ui, Vec2,
};
use std::time::{Duration, Instant};

pub(super) fn setup(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    for (kind, font) in [
        (egui::TextStyle::Heading, FontId::proportional(22.0)),
        (egui::TextStyle::Body, FontId::proportional(15.0)),
        (egui::TextStyle::Button, FontId::proportional(14.0)),
        (egui::TextStyle::Small, FontId::proportional(12.0)),
        (egui::TextStyle::Monospace, FontId::monospace(13.0)),
    ] {
        style.text_styles.insert(kind, font);
    }
    style.animation_time = 0.12;
    style.visuals = egui::Visuals::dark();
    let visuals = &mut style.visuals;
    visuals.window_corner_radius = 7.into();
    visuals.menu_corner_radius = 6.into();
    visuals.panel_fill = BASE;
    visuals.window_fill = LIBRARY;
    visuals.window_stroke = Stroke::new(1.0_f32, OUTLINE);
    visuals.window_shadow = egui::Shadow::NONE;
    visuals.popup_shadow = egui::Shadow::NONE;
    visuals.extreme_bg_color = SURFACE;
    visuals.faint_bg_color = NAVIGATION;
    visuals.selection.bg_fill = SELECTION;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.52 };
    visuals.slider_trailing_fill = true;
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.bg_fill = CONTROL;
        widget.weak_bg_fill = CONTROL;
        widget.bg_stroke = Stroke::new(1.0_f32, OUTLINE);
        widget.fg_stroke = Stroke::new(1.0_f32, TEXT);
        widget.corner_radius = 5.into();
        widget.expansion = 0.0;
    }
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, SEPARATOR);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.inactive.bg_fill = OUTLINE;
    visuals.widgets.hovered.weak_bg_fill = HOVER;
    visuals.widgets.hovered.bg_fill = HOVER;
    visuals.widgets.active.bg_fill = SELECTION;
    visuals.widgets.active.weak_bg_fill = SELECTION;
    visuals.widgets.active.bg_stroke.color = ACCENT;
    visuals.widgets.open.bg_stroke.color = ACCENT;
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(11.0, 6.0);
    style.spacing.interact_size = egui::vec2(36.0, 30.0);
    style.spacing.slider_width = 160.0;
    style.spacing.slider_rail_height = 4.0;
    ctx.set_style(style);

    if let Some(windows) = std::env::var_os("WINDIR") {
        let fonts = PathBuf::from(windows).join("Fonts");
        if let Ok(data) = std::fs::read(fonts.join("SegUIVar.ttf"))
            .or_else(|_| std::fs::read(fonts.join("segoeui.ttf")))
        {
            let mut definitions = egui::FontDefinitions::default();
            definitions
                .font_data
                .insert("Segoe UI".into(), Arc::new(FontData::from_owned(data)));
            definitions
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "Segoe UI".into());
            ctx.set_fonts(definitions);
        }
    }
}

fn panel(color: Color32, margin: i8) -> Frame {
    Frame::new().fill(color).inner_margin(Margin::same(margin))
}

fn card(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    panel(SURFACE, 14)
        .corner_radius(7)
        .stroke(Stroke::new(1.0_f32, SEPARATOR))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            contents(ui);
        });
}

fn mix(from: Color32, to: Color32, amount: f32) -> Color32 {
    let amount = amount.clamp(0.0, 1.0);
    let blend = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount) as u8;
    Color32::from_rgb(
        blend(from.r(), to.r()),
        blend(from.g(), to.g()),
        blend(from.b(), to.b()),
    )
}

fn with_alpha(color: Color32, alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        color.r(),
        color.g(),
        color.b(),
        (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

impl ToastKind {
    fn color(self) -> Color32 {
        match self {
            Self::Info => TEXT,
            Self::Good => ACCENT,
            Self::Warn => WARNING,
        }
    }
}

fn chip(ui: &mut Ui, text: &str, color: Color32) -> egui::Response {
    Frame::new()
        .fill(CONTROL)
        .corner_radius(4)
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| ui.label(RichText::new(text).small().color(color)))
        .response
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transport {
    Toggle,
    Stop,
    Previous,
    Next,
    Random,
}

fn transport_button(
    ui: &mut Ui,
    icon: Transport,
    tooltip: &str,
    enabled: bool,
    primary: bool,
    morph: f32,
) -> egui::Response {
    let size = if primary {
        Vec2::new(46.0, 36.0)
    } else {
        Vec2::new(34.0, 32.0)
    };
    let (rect, response) = ui.allocate_exact_size(
        size,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let response = response.on_hover_text(tooltip);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, tooltip));
    if ui.is_rect_visible(rect) {
        let hover = if enabled {
            ui.ctx()
                .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.10)
        } else {
            0.0
        };
        let pressed = if enabled && response.is_pointer_button_down_on() {
            1.0
        } else {
            0.0
        };
        let fill = if primary {
            mix(mix(BRAND, ACCENT, hover * 0.4), BASE, pressed * 0.16)
        } else {
            mix(mix(CONTROL, HOVER, hover), BASE, pressed * 0.2)
        };
        let fill = if enabled { fill } else { CONTROL };
        let stroke = if primary {
            Stroke::NONE
        } else {
            Stroke::new(1.0_f32, if enabled { OUTLINE } else { SEPARATOR })
        };
        ui.painter().rect(rect, 6, fill, stroke, StrokeKind::Inside);
        let color = if primary {
            if enabled { BASE } else { MUTED }
        } else if enabled {
            TEXT
        } else {
            MUTED
        };
        paint_transport(ui.painter(), rect, icon, color, morph);
    }
    response
}

fn paint_transport(
    painter: &egui::Painter,
    rect: Rect,
    icon: Transport,
    color: Color32,
    morph: f32,
) {
    let center = rect.center();
    match icon {
        Transport::Toggle => {
            let morph = morph.clamp(0.0, 1.0);
            if morph < 1.0 {
                let points = vec![
                    Pos2::new(center.x - 4.5, center.y - 7.0),
                    Pos2::new(center.x - 4.5, center.y + 7.0),
                    Pos2::new(center.x + 7.0, center.y),
                ];
                painter.add(egui::Shape::convex_polygon(
                    points,
                    with_alpha(color, 1.0 - morph),
                    Stroke::NONE,
                ));
            }
            if morph > 0.0 {
                for offset in [-3.0, 3.0] {
                    let bar = Rect::from_center_size(
                        Pos2::new(center.x + offset, center.y),
                        Vec2::new(3.5, 14.0),
                    );
                    painter.rect_filled(bar, 1.0, with_alpha(color, morph));
                }
            }
        }
        Transport::Stop => {
            let square = Rect::from_center_size(center, Vec2::splat(11.0));
            painter.rect_filled(square, 2.0, color);
        }
        Transport::Previous | Transport::Next => {
            let direction = if icon == Transport::Previous {
                -1.0
            } else {
                1.0
            };
            let bar_x = center.x + direction * 7.0;
            painter.rect_filled(
                Rect::from_center_size(Pos2::new(bar_x, center.y), Vec2::new(2.5, 13.0)),
                1.0,
                color,
            );
            let points = vec![
                Pos2::new(center.x - direction * 6.0, center.y - 6.5),
                Pos2::new(center.x - direction * 6.0, center.y + 6.5),
                Pos2::new(center.x + direction * 3.0, center.y),
            ];
            painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
        }
        Transport::Random => {
            let dice = Rect::from_center_size(center, Vec2::splat(13.0));
            painter.rect_stroke(dice, 3.0, Stroke::new(1.5_f32, color), StrokeKind::Inside);
            for offset in [Vec2::new(-3.0, -3.0), Vec2::ZERO, Vec2::new(3.0, 3.0)] {
                painter.circle_filled(center + offset, 1.2, color);
            }
        }
    }
}

fn paint_nav_icon(painter: &egui::Painter, center: Pos2, page: Page, color: Color32) {
    match page {
        Page::Player => {
            let triangle = vec![
                Pos2::new(center.x - 3.5, center.y - 5.5),
                Pos2::new(center.x - 3.5, center.y + 5.5),
                Pos2::new(center.x + 5.5, center.y),
            ];
            painter.add(egui::Shape::convex_polygon(triangle, color, Stroke::NONE));
        }
        Page::Finder => {
            painter.circle_stroke(
                Pos2::new(center.x - 1.5, center.y - 1.5),
                4.4,
                Stroke::new(1.5_f32, color),
            );
            painter.line_segment(
                [
                    Pos2::new(center.x + 1.7, center.y + 1.7),
                    Pos2::new(center.x + 5.4, center.y + 5.4),
                ],
                Stroke::new(1.7_f32, color),
            );
        }
        Page::Humanize => {
            for (dy, knob) in [(-4.5_f32, -2.5_f32), (0.0, 2.5), (4.5, -0.8)] {
                let y = center.y + dy;
                painter.line_segment(
                    [Pos2::new(center.x - 6.0, y), Pos2::new(center.x + 6.0, y)],
                    Stroke::new(1.3_f32, color),
                );
                painter.circle_filled(Pos2::new(center.x + knob, y), 1.8, color);
            }
        }
        Page::Settings => {
            painter.circle_stroke(center, 4.0, Stroke::new(1.5_f32, color));
            painter.circle_filled(center, 1.4, color);
            for index in 0..8 {
                let angle = index as f32 * std::f32::consts::TAU / 8.0;
                let direction = Vec2::new(angle.cos(), angle.sin());
                painter.line_segment(
                    [center + direction * 4.4, center + direction * 6.2],
                    Stroke::new(1.6_f32, color),
                );
            }
        }
    }
}

fn seek_bar(
    ui: &mut Ui,
    position: &mut f64,
    duration: f64,
    density: &[f32],
    markers: (Option<f64>, Option<f64>),
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), 34.0),
        Sense::click_and_drag(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Slider,
            duration > 0.0,
            "Playback position",
        )
    });
    let left = rect.left() + 5.0;
    let width = (rect.width() - 10.0).max(1.0);
    if let Some(pointer) = response.interact_pointer_pos() {
        let fraction = ((pointer.x - left) / width).clamp(0.0, 1.0);
        *position = f64::from(fraction) * duration;
    }
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter_at(rect);
    let (marker_a, marker_b) = markers;
    if let Some((start, end)) = marker_a.zip(marker_b)
        && duration > 0.0
    {
        let a = (start.min(end) / duration).clamp(0.0, 1.0) as f32;
        let b = (start.max(end) / duration).clamp(0.0, 1.0) as f32;
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(left + width * a, rect.top() + 12.0),
                Pos2::new(left + width * b, rect.bottom() - 3.0),
            ),
            2.0,
            with_alpha(ACCENT, 0.16),
        );
    }
    let rail = Rect::from_min_max(
        Pos2::new(left, rect.bottom() - 7.0),
        Pos2::new(left + width, rect.bottom() - 4.0),
    );
    painter.rect_filled(rail, 1.5, CONTROL);
    let fraction = if duration > 0.0 {
        (*position / duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    if !density.is_empty() {
        let step = width / density.len() as f32;
        let bar_width = (step - 1.0).max(1.0);
        for (index, value) in density.iter().enumerate() {
            let x = left + index as f32 * step;
            let height = 2.0 + value * 13.0;
            let bar = Rect::from_min_max(
                Pos2::new(x, rail.top() - height),
                Pos2::new(x + bar_width, rail.top()),
            );
            let played = index as f32 / density.len() as f32 <= fraction;
            painter.rect_filled(
                bar,
                1.0,
                if played {
                    with_alpha(BRAND, 0.42)
                } else {
                    with_alpha(OUTLINE, 0.28)
                },
            );
        }
    }
    let x = left + width * fraction;
    let played = Rect::from_min_max(rail.min, Pos2::new(x, rail.max.y));
    painter.rect_filled(played, 2.0, BRAND);
    for (marker, label) in [(marker_a, "A"), (marker_b, "B")] {
        if let Some(time) = marker
            && duration > 0.0
        {
            let marker_x = left + width * (time / duration).clamp(0.0, 1.0) as f32;
            painter.line_segment(
                [
                    Pos2::new(marker_x, rect.top() + 11.0),
                    Pos2::new(marker_x, rect.bottom() - 3.0),
                ],
                Stroke::new(1.5_f32, ACCENT),
            );
            let badge = Rect::from_center_size(
                Pos2::new(
                    marker_x.clamp(left + 7.0, left + width - 7.0),
                    rect.top() + 6.0,
                ),
                Vec2::new(14.0, 11.0),
            );
            painter.rect_filled(badge, 2.5, ACCENT);
            painter.text(
                badge.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(9.0),
                BASE,
            );
        }
    }
    if duration > 0.0 {
        let radius = if response.hovered() { 4.5 } else { 4.0 };
        painter.circle_filled(Pos2::new(x, rail.center().y), radius, ACCENT);
    }
    if let Some(pointer) = response.hover_pos()
        && duration > 0.0
    {
        let hover = ((pointer.x - left) / width).clamp(0.0, 1.0);
        let hover_x = left + width * hover;
        painter.line_segment(
            [
                Pos2::new(hover_x, rect.top() + 13.0),
                Pos2::new(hover_x, rect.bottom() - 2.0),
            ],
            Stroke::new(1.0_f32, with_alpha(TEXT, 0.6)),
        );
        let time = format_time(f64::from(hover) * duration);
        let pill_width = time.chars().count() as f32 * 5.8 + 12.0;
        let center_x = hover_x.clamp(left + pill_width / 2.0, left + width - pill_width / 2.0);
        let pill = Rect::from_center_size(
            Pos2::new(center_x, rect.top() + 6.5),
            Vec2::new(pill_width, 13.0),
        );
        painter.rect_filled(pill, 3.0, SURFACE);
        painter.rect_stroke(
            pill,
            3.0,
            Stroke::new(1.0_f32, SEPARATOR),
            StrokeKind::Inside,
        );
        painter.text(
            pill.center(),
            Align2::CENTER_CENTER,
            time,
            FontId::proportional(9.5),
            TEXT,
        );
    }
    response
}

fn progress_line(ui: &mut Ui, value: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, height / 2.0, CONTROL);
    let filled = Rect::from_min_max(
        rect.min,
        Pos2::new(
            rect.left() + rect.width() * value.clamp(0.0, 1.0),
            rect.max.y,
        ),
    );
    painter.rect_filled(filled, height / 2.0, BRAND);
}

fn primary(ui: &mut Ui, title: &str) -> egui::Response {
    let fill = if ui.is_enabled() { BRAND } else { CONTROL };
    ui.add(
        egui::Button::new(
            RichText::new(title)
                .color(if ui.is_enabled() { BASE } else { MUTED })
                .strong(),
        )
        .fill(fill)
        .min_size(egui::vec2(84.0, 34.0)),
    )
}

const OUTPUTS: [(Output, &str); 3] = [
    (Output::Keyboard, "Roblox"),
    (Output::Preview, "Preview on this PC"),
    (Output::Voice, "Voice Chat Piano"),
];

fn choice<T: PartialEq + Copy>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    choices: &[(T, &str)],
    width: f32,
) -> egui::Response {
    let selected = choices
        .iter()
        .find(|(item, _)| item == value)
        .map_or("", |(_, name)| *name);
    egui::ComboBox::from_id_salt(label)
        .width(width)
        .truncate()
        .selected_text(selected)
        .show_ui(ui, |ui| {
            for (item, title) in choices {
                ui.selectable_value(value, *item, *title);
            }
        })
        .response
}

fn quick_choice<T: PartialEq + Copy>(
    ui: &mut Ui,
    title: &str,
    value: &mut T,
    values: &[(T, &str)],
    width: f32,
) {
    ui.horizontal(|ui| {
        let label = ui.label(RichText::new(title).color(MUTED));
        choice(ui, title, value, values, width).labelled_by(label.id);
    });
}

fn setting_row(ui: &mut Ui, title: &str, control: impl FnOnce(&mut Ui) -> egui::Response) {
    ui.push_id(title, |ui| {
        let width = ui.available_width();
        let control_width = (width * 0.52).min(264.0);
        let label_width = (width - control_width - ui.spacing().item_spacing.x).max(0.0);
        ui.horizontal(|ui| {
            let label = ui.allocate_ui_with_layout(
                egui::vec2(label_width, 30.0),
                egui::Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(label_width);
                    ui.add(egui::Label::new(title).truncate())
                        .on_hover_text(title)
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(control_width, 30.0),
                egui::Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_width(control_width);
                    ui.spacing_mut().slider_width = (control_width - 88.0).max(32.0);
                    control(ui).labelled_by(label.inner.id);
                },
            );
        });
    });
}

fn setting_choice<T: PartialEq + Copy>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    choices: &[(T, &str)],
) -> egui::Response {
    let width = ui.available_width();
    choice(ui, label, value, choices, width)
}

fn setting_switch(ui: &mut Ui, title: &str, value: &mut bool) {
    setting_row(ui, title, |ui| {
        let text = if *value { "On" } else { "Off" };
        ui.checkbox(value, text)
    });
}

fn add_slider(ui: &mut Ui, slider: egui::Slider<'_>) -> egui::Response {
    ui.scope(|ui| {
        ui.visuals_mut().selection.bg_fill = BRAND;
        ui.add(slider)
    })
    .inner
}

fn settings_card(ui: &mut Ui, title: &str, contents: impl FnOnce(&mut Ui)) {
    card(ui, |ui| {
        ui.label(RichText::new(title).size(16.0).strong());
        ui.separator();
        ui.spacing_mut().item_spacing.y = 4.0;
        contents(ui);
    });
}

fn step_heading(ui: &mut Ui, number: u8, title: &str) {
    ui.horizontal(|ui| {
        let (dot, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
        ui.painter().circle_filled(dot.center(), 11.0, SELECTION);
        ui.painter().text(
            dot.center(),
            Align2::CENTER_CENTER,
            number.to_string(),
            FontId::proportional(12.0),
            ACCENT,
        );
        ui.label(RichText::new(title).size(16.0).strong());
    });
}

impl Desktop {
    pub(super) fn render(&mut self, ctx: &egui::Context, snapshot: Snapshot) {
        let previous_mode = self.settings.output;
        let previous_output = output_settings(&self.settings);
        let previous_fit = (self.settings.layout, self.settings.skip_drums);
        let previous_schedule = schedule_settings(&self.settings);
        let previous_hotkeys = self.settings.hotkeys.clone();
        let previous_top = self.settings.always_on_top;
        let dt = ctx.input(|input| input.stable_dt).clamp(0.0, 0.1);
        if self.settings.animations {
            if self.page_fade < 1.0 {
                self.page_fade = (self.page_fade + dt * 9.0).min(1.0);
                ctx.request_repaint();
            }
        } else {
            self.page_fade = 1.0;
        }
        self.status_bar(ctx, snapshot);
        self.navigation(ctx);
        if self.page == Page::Player {
            self.library_panel(ctx);
        }
        egui::CentralPanel::default()
            .frame(panel(BASE, 18))
            .show(ctx, |ui| {
                if self.page == Page::Settings {
                    ui.set_width(ui.available_width().min(880.0));
                    settings_header(ui, &mut self.settings_tab);
                }
                let section = (self.page == Page::Settings).then(|| self.settings_tab.title());
                ui.set_opacity(self.page_fade);
                egui::ScrollArea::vertical()
                    .id_salt((self.page.title(), section))
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.page {
                        Page::Player => self.player(ui, snapshot),
                        Page::Finder => self.finder(ui),
                        Page::Humanize => self.humanize(ui),
                        Page::Settings => self.preferences(ui, snapshot),
                    });
            });
        self.toast_overlay(ctx);
        if output_settings(&self.settings) != previous_output {
            self.configure();
        }
        if self.settings.hotkeys != previous_hotkeys {
            self.register_hotkeys();
        }
        if self.settings.always_on_top != previous_top {
            self.update_window_level();
        }
        // A new keyboard layout or drum filter changes which notes fit, so an
        // automatic transpose should follow it just like it does on load.
        if (self.settings.layout, self.settings.skip_drums) != previous_fit
            && self.settings.auto_transpose
            && let Some(song) = &mut self.song
        {
            song.transpose = auto_transpose(song, &self.settings);
        }
        if previous_mode != self.settings.output
            && (previous_mode == Output::Voice || self.settings.output == Output::Voice)
        {
            self.finished = 0;
            self.rebuild(false);
            if self.song.is_some() {
                self.set_loaded_hint();
            }
        } else if schedule_settings(&self.settings) != previous_schedule {
            self.defer_rebuild();
        }
        if ctx.output(|o| o.cursor_icon) == egui::CursorIcon::PointingHand {
            ctx.set_cursor_icon(egui::CursorIcon::Default);
        }
    }

    fn status_bar(&mut self, ctx: &egui::Context, snapshot: Snapshot) {
        egui::TopBottomPanel::bottom("status")
            .frame(panel(NAVIGATION, 8))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let playing = snapshot.playing() && !snapshot.waiting;
                    let color = if snapshot.waiting
                        || snapshot.output_error.is_some()
                        || snapshot.monitor_unavailable
                    {
                        WARNING
                    } else if playing || snapshot.live {
                        ACCENT
                    } else {
                        MUTED
                    };
                    let pulse = if playing && self.settings.animations {
                        let time = ui.input(|input| input.time);
                        ((time * 3.2).sin() * 0.5 + 0.5) as f32
                    } else {
                        1.0
                    };
                    let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    ui.painter().circle_filled(
                        dot.center(),
                        3.5,
                        with_alpha(color, 0.35 + 0.65 * pulse),
                    );
                    if playing && self.settings.animations {
                        ui.ctx().request_repaint_after(Duration::from_millis(80));
                    }
                    ui.label(RichText::new(snapshot.status()).color(color).strong());
                    if snapshot.mic_live {
                        ui.separator();
                        ui.label(RichText::new("Mic").small().color(ACCENT));
                        mic_meter(ui, snapshot.mic_peak, 42.0, 5.0);
                    }
                    ui.separator();
                    let hint = if let Some(error) = snapshot.output_error {
                        error.message()
                    } else if snapshot.monitor_unavailable {
                        "Monitor device unavailable. Choose another in Audio settings."
                    } else if self.library.importing() {
                        "Importing MIDI files…"
                    } else if snapshot.waiting {
                        win::OutputError::FocusLost.message()
                    } else if let Some(error) = self.save_error.as_deref() {
                        error
                    } else {
                        &self.hint
                    };
                    let width = (ui.available_width() - 196.0).max(60.0);
                    ui.add_sized(
                        [width, 18.0],
                        egui::Label::new(RichText::new(hint).color(MUTED)).truncate(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .small_button("Panic")
                            .on_hover_text("Stop and release every key (Ctrl+Shift+Space)")
                            .clicked()
                        {
                            self.panic();
                        }
                        let output = match self.settings.output {
                            Output::Keyboard => "Roblox keys",
                            Output::Preview => "Preview",
                            Output::Voice => "Voice chat",
                        };
                        chip(ui, output, MUTED);
                    });
                });
            });
    }

    fn navigation(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("navigation")
            .resizable(false)
            .exact_width(142.0)
            .frame(panel(NAVIGATION, 12))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (mark, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    ui.painter().rect_filled(
                        Rect::from_center_size(mark.center(), Vec2::splat(7.0)),
                        2.0,
                        BRAND,
                    );
                    ui.label(RichText::new(APP).size(22.0).strong());
                });
                ui.label(RichText::new("MIDI player").small().color(MUTED));
                ui.add_space(14.0);

                let mut indicator = self.nav_bar_y;
                for page in [Page::Player, Page::Finder, Page::Humanize, Page::Settings] {
                    let selected = self.page == page;
                    let (rect, response) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
                    let response = response.on_hover_text(match page {
                        Page::Player => "Ctrl+1",
                        Page::Finder => "Ctrl+4",
                        Page::Humanize => "Ctrl+2",
                        Page::Settings => "Ctrl+3",
                    });
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::Button,
                            true,
                            selected,
                            page.title(),
                        )
                    });
                    let hover = ctx.animate_bool_with_time(
                        response.id.with("nav-hover"),
                        response.hovered(),
                        0.10,
                    );
                    if selected {
                        indicator = rect.center().y;
                    }
                    if ui.is_rect_visible(rect) {
                        if selected {
                            ui.painter().rect_filled(rect, 5.0, SELECTION);
                        } else if hover > 0.0 {
                            ui.painter()
                                .rect_filled(rect, 5.0, with_alpha(TEXT, 0.045 * hover));
                        }
                        let color = if selected {
                            ACCENT
                        } else if response.hovered() {
                            TEXT
                        } else {
                            MUTED
                        };
                        paint_nav_icon(
                            ui.painter(),
                            Pos2::new(rect.left() + 16.0, rect.center().y),
                            page,
                            color,
                        );
                        ui.painter().text(
                            Pos2::new(rect.left() + 32.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            page.title(),
                            FontId::proportional(14.0),
                            color,
                        );
                    }
                    if response.clicked() {
                        self.show_page(page);
                    }
                }

                if self.nav_bar_y <= 0.0 || !self.settings.animations {
                    self.nav_bar_y = indicator;
                } else {
                    let dt = ctx.input(|input| input.stable_dt).clamp(0.0, 0.1);
                    let rate = 1.0 - (-dt * 18.0).exp();
                    self.nav_bar_y += (indicator - self.nav_bar_y) * rate;
                    if (indicator - self.nav_bar_y).abs() > 0.25 {
                        ctx.request_repaint();
                    }
                }
                let bar = Rect::from_center_size(
                    Pos2::new(ui.min_rect().left() - 8.0, self.nav_bar_y),
                    Vec2::new(3.0, 18.0),
                );
                ui.painter().rect_filled(bar, 1.5, BRAND);

                ui.with_layout(egui::Layout::bottom_up(Align::Min), |ui| {
                    ui.add_space(2.0);
                    if ui
                        .add_sized(
                            [ui.available_width(), 32.0],
                            egui::Button::new(if self.mini.is_some() {
                                "Close mini player"
                            } else {
                                "Mini player"
                            }),
                        )
                        .on_hover_text("Ctrl+M")
                        .clicked()
                    {
                        self.toggle_mini();
                    }
                    ui.checkbox(&mut self.settings.always_on_top, "Always on top");
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                            .small()
                            .color(with_alpha(MUTED, 0.7)),
                    );
                });
            });
    }

    fn toast_overlay(&mut self, ctx: &egui::Context) {
        let Some((text, color, remaining)) = self.toast.as_ref().map(|toast| {
            (
                toast.text.clone(),
                toast.kind.color(),
                (toast.until - Instant::now()).as_secs_f32(),
            )
        }) else {
            return;
        };
        if remaining <= 0.0 {
            self.toast = None;
            return;
        }
        let alpha = ((3.0 - remaining) / 0.12)
            .min(remaining / 0.35)
            .clamp(0.0, 1.0);
        egui::Area::new(egui::Id::new("toast"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -46.0))
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_opacity(alpha);
                Frame::new()
                    .fill(SURFACE)
                    .stroke(Stroke::new(1.0_f32, SEPARATOR))
                    .corner_radius(7)
                    .inner_margin(Margin::symmetric(14, 9))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                            ui.painter().circle_filled(dot.center(), 3.5, color);
                            ui.label(RichText::new(text).color(TEXT));
                        });
                    });
            });
        ctx.request_repaint_after(Duration::from_millis(50));
    }

    fn library_panel(&mut self, ctx: &egui::Context) {
        let playing = {
            let snapshot = self.snapshot();
            snapshot.playing() && !snapshot.waiting
        };
        let max_width = (ctx.screen_rect().width() - 620.0).clamp(228.0, 318.0);
        egui::SidePanel::left("library")
            .default_width(268.0)
            .width_range(228.0..=max_width)
            .frame(panel(LIBRARY, 12))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Library").size(19.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Refresh").clicked() {
                            self.reload_library();
                        }
                        if ui.small_button("Folder").clicked() {
                            self.choose_folder();
                        }
                    });
                });
                let folder = self.library.root.to_string_lossy();
                let folder_name = self
                    .library
                    .root
                    .file_name()
                    .map_or_else(|| folder.clone(), |name| name.to_string_lossy());
                ui.add(
                    egui::Label::new(RichText::new(folder_name.as_ref()).small().color(MUTED))
                        .truncate(),
                )
                .on_hover_text(folder.as_ref());
                let clear_search = !self.filter.is_empty();
                ui.horizontal(|ui| {
                    let width =
                        (ui.available_width() - if clear_search { 30.0 } else { 0.0 }).max(60.0);
                    let field = ui.add_sized(
                        [width, 29.0],
                        egui::TextEdit::singleline(&mut self.filter)
                            .id(egui::Id::new("library-search"))
                            .hint_text("Search songs"),
                    );
                    if field.has_focus() && ui.input(|input| input.key_pressed(Key::Escape)) {
                        self.filter.clear();
                        field.surrender_focus();
                    }
                    if clear_search
                        && ui
                            .add_sized([24.0, 29.0], egui::Button::new("×"))
                            .on_hover_text("Clear search (Esc)")
                            .clicked()
                    {
                        self.filter.clear();
                    }
                });
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.favorites_only, false, "All");
                    ui.selectable_value(&mut self.favorites_only, true, "Favorites");
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(RichText::new("Open MIDI").color(ACCENT))
                            .on_hover_text("Ctrl+O")
                            .clicked()
                        {
                            self.choose_files();
                        }
                    });
                });

                self.refresh_visible_songs();
                let count = self.visible_songs.len();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{count} songs")).small().color(MUTED));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let mut sort = self.settings.library_sort;
                        egui::ComboBox::from_id_salt("library-sort")
                            .width(96.0)
                            .selected_text(match sort {
                                LibrarySort::Name => "Name",
                                LibrarySort::Duration => "Duration",
                                LibrarySort::Recent => "Newest",
                            })
                            .show_ui(ui, |ui| {
                                for (value, label) in [
                                    (LibrarySort::Name, "Name"),
                                    (LibrarySort::Duration, "Duration"),
                                    (LibrarySort::Recent, "Newest first"),
                                ] {
                                    ui.selectable_value(&mut sort, value, label);
                                }
                            });
                        if sort != self.settings.library_sort {
                            self.settings.library_sort = sort;
                            self.library.set_sort(sort);
                            self.refresh_visible_songs();
                        }
                    });
                });
                ui.separator();
                if count == 0 {
                    ui.label(
                        RichText::new(if self.library.songs.is_empty() {
                            "Drop MIDI files or a folder here."
                        } else {
                            "No matching songs."
                        })
                        .color(MUTED),
                    );
                    if self.library.songs.is_empty()
                        && ui
                            .button(RichText::new("Find a song").color(ACCENT))
                            .on_hover_text("Search MuseScore")
                            .clicked()
                    {
                        self.show_page(Page::Finder);
                    }
                }
                let mut action = None;
                egui::ScrollArea::vertical().show_rows(ui, 51.0, count, |ui, rows| {
                    for index in rows {
                        let song = &self.library.songs[self.visible_songs[index]];
                        let selected = self
                            .selected
                            .as_deref()
                            .is_some_and(|path| library::same(&song.path, path));
                        let favorite = library::favorite(&self.settings, &song.path);
                        ui.horizontal(|ui| {
                            let current = self.is_current(&song.path);
                            let (indicator, _) =
                                ui.allocate_exact_size(Vec2::new(10.0, 29.0), Sense::hover());
                            if current {
                                let time = ui.input(|input| input.time) as f32;
                                for (bar, phase) in [0.0_f32, 1.7, 3.1].into_iter().enumerate() {
                                    let level = if playing {
                                        if self.settings.animations {
                                            ((time * 5.2 + phase).sin() * 0.5 + 0.5) * 0.65 + 0.35
                                        } else {
                                            0.8
                                        }
                                    } else {
                                        0.4
                                    };
                                    let center = Pos2::new(
                                        indicator.center().x + (bar as f32 - 1.0) * 3.4,
                                        indicator.center().y,
                                    );
                                    ui.painter().rect_filled(
                                        Rect::from_center_size(
                                            center,
                                            Vec2::new(2.2, 4.0 + level * 10.0),
                                        ),
                                        1.1,
                                        if playing {
                                            ACCENT
                                        } else {
                                            with_alpha(ACCENT, 0.55)
                                        },
                                    );
                                }
                                if playing && self.settings.animations {
                                    ui.ctx().request_repaint_after(Duration::from_millis(90));
                                }
                            }
                            let available = (ui.available_width() - 42.0).max(70.0);
                            let title = RichText::new(&song.title).color(if current {
                                ACCENT
                            } else {
                                TEXT
                            });
                            let size = egui::vec2(available, 29.0);
                            let response = ui
                                .allocate_ui_with_layout(
                                    size,
                                    egui::Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.add(
                                            egui::Button::new(title)
                                                .min_size(size)
                                                .selected(selected)
                                                .corner_radius(5)
                                                .stroke(Stroke::NONE)
                                                .truncate(),
                                        )
                                    },
                                )
                                .inner
                                .on_hover_text(song.path.display().to_string());
                            if response.double_clicked() {
                                action = Some((ListAction::Play, song.path.clone()));
                            } else if response.clicked() {
                                action = Some((ListAction::Select, song.path.clone()));
                            }
                            response.context_menu(|ui| {
                                for (title, what) in [
                                    ("Play", ListAction::Play),
                                    (
                                        if favorite {
                                            "Remove favorite"
                                        } else {
                                            "Add favorite"
                                        },
                                        ListAction::Favorite,
                                    ),
                                    ("Show in folder", ListAction::Reveal),
                                    ("Copy path", ListAction::Copy),
                                    ("Remove from list", ListAction::Remove),
                                ] {
                                    if ui.button(title).clicked() {
                                        action = Some((what, song.path.clone()));
                                        ui.close_menu();
                                    }
                                }
                            });
                            if ui
                                .add_sized(
                                    [34.0, 29.0],
                                    egui::Button::new(
                                        RichText::new(if favorite { "★" } else { "☆" })
                                            .color(if favorite { ACCENT } else { MUTED }),
                                    ),
                                )
                                .on_hover_text(if favorite {
                                    "Remove favorite"
                                } else {
                                    "Add favorite"
                                })
                                .clicked()
                            {
                                action = Some((ListAction::Favorite, song.path.clone()));
                            }
                        });
                        let (length, color) = match song.duration {
                            library::SongDuration::Known(seconds) => (format_time(seconds), MUTED),
                            library::SongDuration::Pending => ("…".into(), MUTED),
                            library::SongDuration::Unreadable => {
                                ("Unreadable MIDI".into(), WARNING)
                            }
                        };
                        let subtitle = if song.folder.is_empty() {
                            length
                        } else {
                            format!("{length}  ·  {}", song.folder)
                        };
                        ui.add(
                            egui::Label::new(RichText::new(subtitle).small().color(color))
                                .truncate(),
                        );
                    }
                });
                if let Some((action, path)) = action {
                    match action {
                        ListAction::Select => self.select(path),
                        ListAction::Play => {
                            self.selected = Some(path);
                            self.play_selected();
                        }
                        ListAction::Favorite => self.favorite(&path),
                        ListAction::Reveal => self.open_folder(&path),
                        ListAction::Copy => self.ctx.copy_text(path.to_string_lossy().into_owned()),
                        ListAction::Remove => self.remove(&path),
                    }
                }
            });
    }

    fn finder(&mut self, ui: &mut Ui) {
        // A score link in the clipboard is almost always meant for this page.
        if !self.finder_autofilled {
            self.finder_autofilled = true;
            if self.finder_link.trim().is_empty()
                && let Some(text) = win::clipboard_text()
                && let Some(link) = score_url(&text)
            {
                self.finder_link = link;
                self.toast(
                    "Pasted the score link from your clipboard.",
                    ToastKind::Info,
                );
            }
        }
        ui.heading("Song finder");
        ui.label(
            RichText::new("Find a score, turn it into MIDI, and it lands in your library.")
                .color(MUTED),
        );
        ui.add_space(6.0);

        card(ui, |ui| {
            step_heading(ui, 1, "Find a score");
            ui.label(
                RichText::new(
                    "Searches MuseScore in your browser. Free scores from other players convert best.",
                )
                .small()
                .color(MUTED),
            );
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 156.0).max(120.0);
                let field = ui.add_sized(
                    [width, 29.0],
                    egui::TextEdit::singleline(&mut self.settings.finder_query)
                        .id(egui::Id::new("finder-search"))
                        .hint_text("Song title or composer"),
                );
                let enter = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                let search = ui
                    .add_sized(
                        [148.0, 29.0],
                        egui::Button::new(RichText::new("Search MuseScore").color(ACCENT)),
                    )
                    .clicked();
                if enter || search {
                    let query = self.settings.finder_query.trim().to_owned();
                    if query.is_empty() {
                        self.toast("Type a song title first.", ToastKind::Warn);
                    } else if !win::open_url(&musescore_search(&query)) {
                        self.toast("Could not open the browser.", ToastKind::Warn);
                    }
                }
            });
        });

        ui.add_space(10.0);
        card(ui, |ui| {
            step_heading(ui, 2, "Convert it to MIDI");
            ui.label(
                RichText::new("Paste the score link. nanoMIDI converts it after its captcha.")
                    .small()
                    .color(MUTED),
            );
            ui.add_space(2.0);
            let ready = score_url(&self.finder_link).is_some();
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 248.0).max(120.0);
                let field = ui.add_sized(
                    [width, 29.0],
                    egui::TextEdit::singleline(&mut self.finder_link)
                        .id(egui::Id::new("finder-link"))
                        .hint_text("https://musescore.com/user/…/scores/…"),
                );
                let enter = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                if ui
                    .add_sized([64.0, 29.0], egui::Button::new("Paste"))
                    .on_hover_text("Read the link from the clipboard")
                    .clicked()
                {
                    match win::clipboard_text() {
                        Some(text) if !text.trim().is_empty() => {
                            self.finder_link = text.trim().to_owned();
                        }
                        _ => self.toast("The clipboard is empty.", ToastKind::Warn),
                    }
                }
                let button =
                    egui::Button::new(RichText::new("Copy + open nanoMIDI").color(if ready {
                        ACCENT
                    } else {
                        MUTED
                    }));
                let clicked = ui
                    .add_enabled(ready, button.min_size(egui::vec2(168.0, 29.0)))
                    .on_hover_text("Copies the link, then opens nanoMIDI")
                    .clicked();
                if enter || clicked {
                    self.send_to_nanomidi();
                }
            });
            if !self.finder_link.trim().is_empty() && !ready {
                ui.label(
                    RichText::new("That does not look like a MuseScore score link.")
                        .small()
                        .color(WARNING),
                );
            }
            ui.label(
                RichText::new("Official and paid scores cannot be converted; only free ones work.")
                    .small()
                    .color(MUTED),
            );
        });

        ui.add_space(10.0);
        card(ui, |ui| {
            step_heading(ui, 3, "Back in the library");
            ui.label(
                RichText::new(
                    "AztroMidi can pick up new MIDI files from your downloads folder by itself.",
                )
                .small()
                .color(MUTED),
            );
            ui.add_space(2.0);
            let mut watching = self.settings.finder_watch_downloads;
            ui.checkbox(&mut watching, "Import new downloads automatically");
            self.settings.finder_watch_downloads = watching;

            let folder = downloads_folder(&self.settings);
            ui.horizontal(|ui| {
                let (text, color) = match (&folder, watching) {
                    (Some(_), true) => ("Watching for new MIDI downloads…".to_owned(), ACCENT),
                    (Some(_), false) => ("Automatic import is off.".to_owned(), MUTED),
                    (None, _) => ("No downloads folder found. Choose one.".to_owned(), WARNING),
                };
                let width = (ui.available_width() - 168.0).max(80.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 22.0),
                    egui::Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add(egui::Label::new(RichText::new(text).color(color)).truncate());
                    },
                );
                if ui.small_button("Change…").clicked() {
                    self.choose_downloads_folder();
                }
                if ui.small_button("Open").clicked()
                    && let Some(folder) = downloads_folder(&self.settings)
                {
                    let _ = std::process::Command::new("explorer.exe")
                        .arg(folder)
                        .spawn();
                }
            });
            if let Some(folder) = &folder {
                ui.add(
                    egui::Label::new(
                        RichText::new(folder.display().to_string())
                            .small()
                            .color(MUTED),
                    )
                    .truncate(),
                )
                .on_hover_text(folder.display().to_string());
            }
            if let Some(downloads) = self
                .downloads
                .as_ref()
                .filter(|downloads| downloads.added > 0)
            {
                let name = downloads.last.as_ref().map_or_else(
                    || "song".into(),
                    |path| {
                        path.file_name()
                            .map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy())
                    },
                );
                let count = match downloads.added {
                    1 => "1 song added".to_owned(),
                    count => format!("{count} songs added"),
                };
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("{count} from downloads · last: {name}"))
                            .small()
                            .color(ACCENT),
                    )
                    .truncate(),
                )
                .on_hover_text(name.as_ref());
            }
            let action = match self.settings.drop_action {
                DropAction::Move => "moved",
                DropAction::Copy => "copied",
                DropAction::ListOnly => "only listed",
            };
            ui.label(
                RichText::new(format!(
                    "Downloads are {action} into the library, like dropped files."
                ))
                .small()
                .color(MUTED),
            );
        });
    }

    fn send_to_nanomidi(&mut self) {
        let Some(url) = score_url(&self.finder_link) else {
            let text = if self.finder_link.trim().is_empty() {
                "Paste a MuseScore score link first."
            } else {
                "That does not look like a MuseScore score link."
            };
            self.toast(text, ToastKind::Warn);
            return;
        };
        win::set_clipboard_text(&url);
        if win::open_url(NANOMIDI) {
            self.toast(
                "Link copied. Paste it on nanoMIDI to start the download.",
                ToastKind::Info,
            );
        } else {
            self.toast("Could not open the browser.", ToastKind::Warn);
        }
    }

    fn player(&mut self, ui: &mut Ui, snapshot: Snapshot) {
        card(ui, |ui| {
            let compact = ui.available_width() < 450.0;
            if let Some(song) = &self.song {
                ui.add(egui::Label::new(RichText::new(&song.title).size(22.0).strong()).truncate())
                    .on_hover_text(&song.title);
                let used = song
                    .midi
                    .tracks
                    .iter()
                    .filter(|track| track.note_count > 0)
                    .count();
                ui.label(
                    RichText::new(format!(
                        "{} notes  ·  {used} tracks  ·  {} BPM",
                        song.midi.notes.len(),
                        song.midi.bpm,
                    ))
                    .color(MUTED),
                );
            } else {
                ui.label(RichText::new("No song loaded").size(21.0).strong());
                ui.label(
                    RichText::new(
                        "Drop a MIDI file anywhere in this window, or open one from your library.",
                    )
                    .color(MUTED),
                );
                ui.horizontal(|ui| {
                    if primary(ui, "Open MIDI…").on_hover_text("Ctrl+O").clicked() {
                        self.choose_files();
                    }
                    if ui
                        .button(RichText::new("Find a song").color(ACCENT))
                        .on_hover_text("Search MuseScore and convert a score")
                        .clicked()
                    {
                        self.show_page(Page::Finder);
                    }
                });
            }
            if snapshot.state == State::Countdown {
                let total = f64::from(self.settings.countdown_seconds.max(1));
                let progress = (1.0 - snapshot.countdown / total).clamp(0.0, 1.0) as f32;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Starting in {:.0}", snapshot.countdown.ceil()))
                            .color(ACCENT)
                            .strong(),
                    );
                    progress_line(ui, progress, 4.0);
                });
            }
            let duration = snapshot.length;
            let mut position = self.seek_preview.unwrap_or(snapshot.position);
            let scrub = seek_bar(
                ui,
                &mut position,
                duration,
                &self.event_density,
                (self.loop_a, self.loop_b),
            );
            if scrub.dragged() {
                self.seek_preview = Some(position);
            }
            if scrub.drag_stopped() || scrub.clicked() {
                self.engine.send(Command::Seek(position));
                self.seek_preview = None;
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(format_time(position)).small().monospace());
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format_time(duration))
                            .small()
                            .monospace()
                            .color(MUTED),
                    );
                });
            });
            ui.horizontal(|ui| {
                let (label, color) = match (self.loop_a, self.loop_b) {
                    (Some(a), Some(b)) if (a - b).abs() <= 0.1 => {
                        ("Loop needs a wider range".into(), WARNING)
                    }
                    (Some(a), Some(b)) => (
                        format!("Loop {} – {}", format_time(a.min(b)), format_time(a.max(b))),
                        ACCENT,
                    ),
                    (Some(a), None) => (format!("A at {} · mark B", format_time(a)), ACCENT),
                    (None, Some(b)) => (format!("B at {} · mark A", format_time(b)), ACCENT),
                    (None, None) => ("Loop A–B".into(), MUTED),
                };
                ui.label(RichText::new(label).small().color(color));
                if ui
                    .small_button("A")
                    .on_hover_text("Mark loop start at the playhead ([)")
                    .clicked()
                {
                    self.set_loop_a(position);
                }
                if ui
                    .small_button("B")
                    .on_hover_text("Mark loop end at the playhead (])")
                    .clicked()
                {
                    self.set_loop_b(position);
                }
                if (self.loop_a.is_some() || self.loop_b.is_some())
                    && ui
                        .small_button("Clear")
                        .on_hover_text("Clear the loop (\\)")
                        .clicked()
                {
                    self.clear_loop();
                }
            });

            ui.horizontal_wrapped(|ui| {
                let playing = snapshot.playing();
                let morph = if self.settings.animations {
                    ui.ctx()
                        .animate_bool_with_time(egui::Id::new("transport-morph"), playing, 0.16)
                } else if playing {
                    1.0
                } else {
                    0.0
                };
                if transport_button(
                    ui,
                    Transport::Toggle,
                    if playing {
                        "Pause (Space)"
                    } else {
                        "Play (Space)"
                    },
                    !self.events.is_empty() || playing,
                    true,
                    morph,
                )
                .clicked()
                {
                    self.toggle_play(false);
                }
                if transport_button(
                    ui,
                    Transport::Stop,
                    "Stop",
                    snapshot.state != State::Stopped || snapshot.live,
                    false,
                    0.0,
                )
                .clicked()
                {
                    self.end_live_input();
                    self.engine.send(Command::Stop);
                }
                if transport_button(ui, Transport::Previous, "Previous song", true, false, 0.0)
                    .clicked()
                {
                    self.step(-1, snapshot.playing());
                }
                if transport_button(ui, Transport::Next, "Next song", true, false, 0.0).clicked() {
                    self.step(1, snapshot.playing());
                }
                if transport_button(
                    ui,
                    Transport::Random,
                    "Play a random song",
                    !self.library.songs.is_empty(),
                    false,
                    0.0,
                )
                .clicked()
                {
                    self.random_song();
                }
            });
            if compact {
                self.speed_control(ui);
                self.transpose_control(ui);
            } else {
                ui.horizontal(|ui| {
                    self.speed_control(ui);
                    self.transpose_control(ui);
                });
            }
            ui.horizontal_wrapped(|ui| {
                quick_choice(ui, "Output", &mut self.settings.output, &OUTPUTS, 145.0);
                if self.settings.output == Output::Voice {
                    if ui.small_button("Audio settings").clicked() {
                        self.settings_tab = SettingsTab::Audio;
                        self.show_page(Page::Settings);
                    }
                } else {
                    quick_choice(
                        ui,
                        "Layout",
                        &mut self.settings.layout,
                        &[(Layout::Keys61, "61 keys"), (Layout::Keys88, "88 keys")],
                        74.0,
                    );
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.settings.repeat, "Loop");
                ui.checkbox(&mut self.settings.auto_next, "Auto next");
                ui.checkbox(&mut self.settings.humanize.enabled, "Humanize");
            });
        });
        card(ui, |ui| {
            let voice = self.settings.output == Output::Voice;
            let upcoming =
                playback::upcoming(&self.events, snapshot.index, 8, self.settings.output);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Piano").strong());
                ui.separator();
                ui.label(
                    RichText::new(if voice { "Next notes" } else { "Next keys" })
                        .small()
                        .color(MUTED),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(if upcoming.is_empty() {
                            "—"
                        } else {
                            &upcoming
                        })
                        .color(ACCENT)
                        .monospace(),
                    )
                    .truncate(),
                );
            });
            let layout = self.settings.playback_layout();
            let animate = self.settings.animations;
            let dt = ui.ctx().input(|input| input.stable_dt).clamp(0.0, 0.1);
            piano(ui, layout, &snapshot.held, &mut self.key_glow, animate, dt);
            if voice {
                ui.checkbox(&mut self.settings.voice.live_keyboard, "Play with keyboard");
                if self.settings.voice.live_keyboard {
                    let hint = if snapshot.playing() {
                        "Pause or stop MIDI playback to play with the keyboard."
                    } else {
                        "Use the number row and letters. Hold Shift for black keys."
                    };
                    ui.label(RichText::new(hint).small().color(MUTED));
                }
            }
        });
        if let Some(song) = &mut self.song {
            let mut changed = false;
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Tracks").strong());
                    if ui.small_button("All").clicked() {
                        song.enabled.fill(true);
                        changed = true;
                    }
                    if ui.small_button("None").clicked() {
                        song.enabled.fill(false);
                        changed = true;
                    }
                });
                for (index, track) in song.midi.tracks.iter().enumerate() {
                    if track.note_count == 0 {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        let skipped = self.settings.skip_drums && track.drums();
                        if skipped {
                            ui.label(track.name(index));
                        } else {
                            changed |= ui
                                .checkbox(&mut song.enabled[index], track.name(index))
                                .changed();
                        }
                        ui.label(
                            RichText::new(format!("{} notes", track.note_count))
                                .small()
                                .color(MUTED),
                        );
                        if track.drums() {
                            let label = if skipped { "Drums skipped" } else { "Drums" };
                            ui.label(RichText::new(label).small().color(MUTED));
                        }
                        if !skipped && ui.small_button("Solo").clicked() {
                            song.enabled.fill(false);
                            song.enabled[index] = true;
                            changed = true;
                        }
                    });
                }
            });
            if changed {
                self.rebuild(true);
            }
        }
    }

    fn speed_control(&mut self, ui: &mut Ui) {
        let mut changed = false;
        ui.horizontal(|ui| {
            let label = ui.label(RichText::new("Speed").color(MUTED));
            ui.spacing_mut().slider_width = 84.0;
            changed = add_slider(
                ui,
                egui::Slider::new(&mut self.settings.speed, 0.25..=2.0)
                    .step_by(0.05)
                    .fixed_decimals(2)
                    .suffix("x"),
            )
            .labelled_by(label.id)
            .changed();
            self.song_remembered_mark(ui);
        });
        // Dragging the slider has to save the song's speed like the +/- keys do.
        if changed {
            self.remember_tuning();
        }
    }

    fn song_remembered_mark(&self, ui: &mut Ui) {
        if !self.settings.remember_song {
            return;
        }
        let saved = self.song.as_ref().is_some_and(|song| {
            self.settings
                .song_tuning
                .contains_key(&tuning_key(&song.path))
        });
        if saved {
            ui.label(RichText::new("saved").small().color(ACCENT))
                .on_hover_text("This song's speed and transpose are remembered.");
        }
    }

    fn transpose_control(&mut self, ui: &mut Ui) {
        let Some(song) = &mut self.song else { return };
        let voice = self.settings.output == Output::Voice;
        let current = song.transpose(self.settings.output);
        let transpose = ui
            .horizontal(|ui| {
                ui.label(RichText::new("Transpose").color(MUTED));
                let down = ui.button("−").on_hover_text("Transpose down").clicked();
                ui.monospace(format!("{current:+}"));
                let up = ui.button("+").on_hover_text("Transpose up").clicked();
                if ui
                    .small_button(if voice { "Reset" } else { "Auto" })
                    .clicked()
                {
                    if voice {
                        0
                    } else {
                        auto_transpose(song, &self.settings)
                    }
                } else {
                    (current + i32::from(up) - i32::from(down)).clamp(-48, 48)
                }
            })
            .inner;
        if transpose != current {
            if voice {
                song.voice_transpose = transpose;
            } else {
                song.transpose = transpose;
            }
            self.rebuild(true);
            self.remember_tuning();
        }
    }

    fn humanize(&mut self, ui: &mut Ui) {
        ui.heading("Humanize");
        let h = &mut self.settings.humanize;
        settings_card(ui, "Presets", |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.selectable_label(!h.enabled, "Off").clicked() {
                    h.enabled = false;
                }
                for (label, values) in [
                    ("Subtle", (4.0, 8.0, 1.0, 6.0, 3, 15.0, 0.0)),
                    ("Natural", (8.0, 14.0, 2.5, 12.0, 6, 35.0, 0.0)),
                    ("Expressive", (14.0, 24.0, 4.5, 20.0, 10, 70.0, 0.4)),
                    ("Sloppy", (22.0, 34.0, 6.0, 28.0, 14, 90.0, 2.0)),
                ] {
                    let (jitter, roll, drift, hold, velocity, breath, mistakes) = values;
                    let preset = Humanize {
                        enabled: true,
                        timing_jitter_ms: jitter,
                        chord_roll_ms: roll,
                        tempo_drift_percent: drift,
                        hold_variance_percent: hold,
                        velocity_variance: velocity,
                        phrase_breath_ms: breath,
                        mistake_chance_percent: mistakes,
                    };
                    if ui.selectable_label(*h == preset, label).clicked() {
                        *h = preset;
                    }
                }
            });
            ui.checkbox(&mut h.enabled, "Enable humanize");
        });
        settings_card(ui, "Adjustments", |ui| {
            slider(
                ui,
                &mut h.timing_jitter_ms,
                0.0,
                40.0,
                1.0,
                " ms",
                "Timing looseness",
            );
            slider(
                ui,
                &mut h.chord_roll_ms,
                0.0,
                60.0,
                1.0,
                " ms",
                "Chord roll",
            );
            slider(
                ui,
                &mut h.tempo_drift_percent,
                0.0,
                10.0,
                0.5,
                "%",
                "Tempo drift",
            );
            slider(
                ui,
                &mut h.hold_variance_percent,
                0.0,
                40.0,
                1.0,
                "%",
                "Key hold variation",
            );
            slider(
                ui,
                &mut h.phrase_breath_ms,
                0.0,
                150.0,
                5.0,
                " ms",
                "Phrase breathing",
            );
            setting_row(ui, "Velocity variation", |ui| {
                add_slider(ui, egui::Slider::new(&mut h.velocity_variance, 0..=30))
            });
            slider(
                ui,
                &mut h.mistake_chance_percent,
                0.0,
                5.0,
                0.1,
                "%",
                "Wrong-note slips",
            );
        });
    }

    fn preferences(&mut self, ui: &mut Ui, snapshot: Snapshot) {
        match self.settings_tab {
            SettingsTab::Audio => self.audio_settings(ui, snapshot),
            SettingsTab::LibraryAndWindow => self.library_settings(ui),
            SettingsTab::Hotkeys => self.hotkey_settings(ui),
        }
    }

    fn audio_settings(&mut self, ui: &mut Ui, snapshot: Snapshot) {
        let test = {
            let s = &mut self.settings;
            audio_devices(ui, s, &mut self.voice_devices);
            if s.output == Output::Voice {
                voice_setup(ui, &self.voice_devices, self.cable_test.as_ref())
            } else {
                false
            }
        };
        if test {
            self.start_cable_test();
        }
        let s = &mut self.settings;
        if s.output == Output::Voice {
            voice_mixer(ui, &mut s.voice, snapshot);
        }
        settings_card(ui, "MIDI playback", |ui| {
            setting_row(ui, "Out-of-range notes", |ui| {
                setting_choice(
                    ui,
                    "out-of-range",
                    &mut s.out_of_range,
                    &[
                        (OutOfRange::Fold, "Fold by octave"),
                        (OutOfRange::Skip, "Skip"),
                    ],
                )
            });
            setting_switch(ui, "Skip drum tracks", &mut s.skip_drums);
            if s.output != Output::Voice {
                setting_row(ui, "Sustain pedal", |ui| {
                    setting_choice(
                        ui,
                        "sustain",
                        &mut s.sustain,
                        &[
                            (Sustain::Off, "Off"),
                            (Sustain::FollowPedal, "Follow MIDI pedal"),
                        ],
                    )
                });
                setting_switch(ui, "Velocity keys", &mut s.velocity_keys);
                setting_switch(ui, "Auto transpose on load", &mut s.auto_transpose);
                setting_switch(ui, "Switch to Roblox on Play", &mut s.auto_focus_roblox);
                setting_row(ui, "Countdown", |ui| {
                    add_slider(
                        ui,
                        egui::Slider::new(&mut s.countdown_seconds, 0..=10).suffix(" s"),
                    )
                });
                slider(
                    ui,
                    &mut s.min_hold_ms,
                    5.0,
                    120.0,
                    5.0,
                    " ms",
                    "Shortest key press",
                );
                // Long notes are what sustain them on an 88-key layout.
                slider(
                    ui,
                    &mut s.max_hold_ms,
                    120.0,
                    4000.0,
                    50.0,
                    " ms",
                    "Longest key press",
                );
            }
            setting_switch(ui, "Remember per song", &mut s.remember_song);
            if s.remember_song {
                ui.label(
                    RichText::new("Speed and transpose come back when you open the song again.")
                        .small()
                        .color(MUTED),
                );
                if !s.song_tuning.is_empty()
                    && ui.small_button("Forget saved song settings").clicked()
                {
                    s.song_tuning.clear();
                }
            }
        });
    }

    fn library_settings(&mut self, ui: &mut Ui) {
        let s = &mut self.settings;
        settings_card(ui, "Library", |ui| {
            setting_row(ui, "Dropped files", |ui| {
                setting_choice(
                    ui,
                    "dropped files",
                    &mut s.drop_action,
                    &[
                        (DropAction::Move, "Move into library"),
                        (DropAction::Copy, "Copy into library"),
                        (DropAction::ListOnly, "Only add to list"),
                    ],
                )
            });
        });
        let mut mini = false;
        settings_card(ui, "Window and mini player", |ui| {
            setting_switch(ui, "Always on top", &mut s.always_on_top);
            setting_switch(ui, "Interface animations", &mut s.animations);
            setting_switch(ui, "Stick to Roblox", &mut s.mini_snap_to_roblox);
            let mut opacity = s.mini_opacity * 100.0;
            slider(ui, &mut opacity, 40.0, 100.0, 5.0, "%", "Opacity");
            s.mini_opacity = opacity / 100.0;
            setting_row(ui, "Overlay", |ui| {
                let button = ui.button(if self.mini.is_some() {
                    "Close mini player"
                } else {
                    "Open mini player"
                });
                mini = button.clicked();
                button
            });
        });
        settings_card(ui, "Windows", |ui| {
            let mut start = s.start_with_windows;
            setting_row(ui, "Start with Windows", |ui| {
                let text = if start { "On" } else { "Off" };
                ui.checkbox(&mut start, text)
            });
            s.start_with_windows = start;
            ui.label(
                RichText::new(
                    "Adds this copy to your sign-in apps. Moving the exe updates the entry.",
                )
                .small()
                .color(MUTED),
            );
        });
        if mini {
            self.toggle_mini();
        }
    }

    fn hotkey_settings(&mut self, ui: &mut Ui) {
        settings_card(ui, "Global hotkeys", |ui| {
            for (binding, label) in self.settings.hotkeys.bindings_mut().into_iter().zip([
                "Play / Pause",
                "Stop",
                "Slow down",
                "Speed up",
                "Next song",
                "Toggle humanize",
                "Toggle mini player",
                "Panic stop",
            ]) {
                setting_row(ui, label, |ui| {
                    egui::ComboBox::from_id_salt("hotkey")
                        .width(ui.available_width())
                        .truncate()
                        .selected_text(binding.as_str())
                        .show_ui(ui, |ui| {
                            for key in win::HOTKEYS {
                                if ui
                                    .selectable_label(binding.eq_ignore_ascii_case(key), key)
                                    .clicked()
                                {
                                    *binding = key.into();
                                }
                            }
                        })
                        .response
                });
            }
            if !self.hotkey_errors.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "Hotkeys unavailable: {}",
                        self.hotkey_errors.join(", ")
                    ))
                    .color(WARNING),
                );
            }
        });
    }
}

#[derive(Clone, Copy)]
enum ListAction {
    Select,
    Play,
    Favorite,
    Reveal,
    Copy,
    Remove,
}

fn settings_header(ui: &mut Ui, current: &mut SettingsTab) {
    ui.heading("Settings");
    ui.horizontal(|ui| {
        for tab in [
            SettingsTab::Audio,
            SettingsTab::LibraryAndWindow,
            SettingsTab::Hotkeys,
        ] {
            let selected = *current == tab;
            let title = tab.title();
            let width = (title.chars().count() as f32 * 7.4 + 30.0).max(84.0);
            let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
            let response = response.on_hover_text(match tab {
                SettingsTab::Audio => "Audio devices, playback range and mixer",
                SettingsTab::LibraryAndWindow => "Drop action, window and mini player",
                SettingsTab::Hotkeys => "Global playback hotkeys",
            });
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, title)
            });
            let hover = ui.ctx().animate_bool_with_time(
                response.id.with("settings-tab"),
                response.hovered(),
                0.10,
            );
            if ui.is_rect_visible(rect) {
                if selected {
                    ui.painter().rect_filled(rect, 5.0, SELECTION);
                } else if hover > 0.0 {
                    ui.painter()
                        .rect_filled(rect, 5.0, with_alpha(TEXT, 0.045 * hover));
                }
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    title,
                    FontId::proportional(14.0),
                    if selected {
                        ACCENT
                    } else if response.hovered() {
                        TEXT
                    } else {
                        MUTED
                    },
                );
            }
            if response.clicked() {
                *current = tab;
            }
        }
    });
    ui.add_space(2.0);
    ui.separator();
}

fn audio_devices(
    ui: &mut Ui,
    settings: &mut Settings,
    devices: &mut Option<Result<crate::voice::Devices, String>>,
) {
    card(ui, |ui| {
        let mut refresh = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Audio devices").size(16.0).strong());
            if settings.output == Output::Voice {
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    refresh = ui.small_button("Refresh devices").clicked();
                });
            }
        });
        ui.separator();
        ui.spacing_mut().item_spacing.y = 4.0;
        setting_row(ui, "Output", |ui| {
            setting_choice(ui, "output", &mut settings.output, &OUTPUTS)
        });
        if settings.output == Output::Voice {
            voice_devices(ui, &mut settings.voice, devices, refresh);
        }
    });
}

fn voice_devices(
    ui: &mut Ui,
    settings: &mut crate::settings::Voice,
    devices: &mut Option<Result<crate::voice::Devices, String>>,
    refresh: bool,
) {
    if refresh || devices.is_none() {
        *devices = Some(crate::voice::Devices::scan().map_err(|error| error.to_string()));
    }
    match devices.as_ref() {
        Some(Ok(devices)) => {
            let auto = if devices.cable().is_some() {
                "Automatic (VB-CABLE)"
            } else {
                "Automatic (VB-CABLE missing)"
            };
            endpoint_choice(
                ui,
                "Send audio to",
                &mut settings.destination,
                auto,
                devices.destinations.iter(),
            );
            endpoint_choice(
                ui,
                "Microphone",
                &mut settings.microphone,
                "Off (piano only)",
                devices.microphones.iter(),
            );
            let destination = &settings.destination;
            if settings.monitor == *destination {
                settings.monitor.clear();
            }
            let monitors = devices
                .destinations
                .iter()
                .filter(|device| !device.is_virtual_cable() && device.id != *destination);
            endpoint_choice(
                ui,
                "Monitor piano on",
                &mut settings.monitor,
                "Off",
                monitors,
            );
        }
        Some(Err(error)) => {
            ui.label(RichText::new("Windows audio devices could not be listed.").color(WARNING))
                .on_hover_text(error);
        }
        None => {}
    }
    if settings.microphone.is_empty() {
        ui.add_space(3.0);
        ui.label(
            RichText::new("Select your physical microphone above to speak or sing with piano.")
                .small()
                .color(ACCENT),
        );
    }
}

fn status_dot(ui: &mut Ui, ok: bool, label: &str) {
    let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
    ui.painter()
        .circle_filled(dot.center(), 3.5, if ok { ACCENT } else { WARNING });
    ui.label(
        RichText::new(label)
            .small()
            .color(if ok { TEXT } else { MUTED }),
    );
}

fn voice_setup(
    ui: &mut Ui,
    devices: &Option<Result<crate::voice::Devices, String>>,
    test: Option<&CableTest>,
) -> bool {
    let mut start = false;
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Voice Chat setup").size(16.0).strong());
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let running = matches!(test, Some(CableTest::Running(_)));
                if ui
                    .add_enabled_ui(!running, |ui| {
                        primary(ui, if running { "Testing…" } else { "Test tone" })
                    })
                    .inner
                    .on_hover_text("Send a short tone through VB-CABLE and listen for it")
                    .clicked()
                {
                    start = true;
                }
            });
        });
        ui.separator();
        ui.spacing_mut().item_spacing.y = 5.0;
        let (send, receive) = match devices {
            Some(Ok(devices)) => (devices.cable().is_some(), devices.cable_output),
            Some(Err(_)) | None => (false, false),
        };
        let ready = send && receive;
        ui.horizontal_wrapped(|ui| {
            status_dot(ui, send, "CABLE Input");
            ui.add_space(10.0);
            status_dot(ui, receive, "CABLE Output");
        });
        ui.label(
            RichText::new(if ready {
                "VB-CABLE is ready. AztroMidi sends the piano to CABLE Input."
            } else if send || receive {
                "VB-CABLE is only half set up. Reinstall it, then restart Windows audio."
            } else {
                "VB-CABLE was not found. Install it, then restart AztroMidi."
            })
            .small()
            .color(if ready { ACCENT } else { WARNING }),
        );
        for (index, text) in [
            "AztroMidi plays the piano into CABLE Input.",
            "In Roblox, set the microphone to CABLE Output.",
            "Keep both levels below clipping in Windows sound settings.",
        ]
        .into_iter()
        .enumerate()
        {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{}.", index + 1))
                        .small()
                        .color(ACCENT),
                );
                ui.label(RichText::new(text).small().color(MUTED));
            });
        }
        match test {
            Some(CableTest::Running(_)) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new("Sending a test tone through VB-CABLE…")
                            .small()
                            .color(MUTED),
                    );
                });
            }
            Some(CableTest::Done(Ok(peak))) if *peak > 0.01 => {
                ui.label(
                    RichText::new(format!(
                        "Test tone received on CABLE Output (level {:.0}%).",
                        (peak.sqrt() * 100.0).clamp(0.0, 100.0)
                    ))
                    .small()
                    .color(ACCENT),
                );
            }
            Some(CableTest::Done(Ok(_))) => {
                ui.label(
                    RichText::new(
                        "The test tone was sent, but CABLE Output stayed silent. Check the Windows recording level.",
                    )
                    .small()
                    .color(WARNING),
                );
            }
            Some(CableTest::Done(Err(error))) => {
                ui.label(RichText::new(error).small().color(WARNING));
            }
            None => {}
        }
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Open sound settings").clicked() {
                win::open_sound_settings();
            }
            if !ready {
                ui.hyperlink_to(
                    RichText::new("Get VB-CABLE").small(),
                    "https://vb-audio.com/Cable/",
                );
            }
        });
    });
    start
}

fn voice_mixer(ui: &mut Ui, settings: &mut crate::settings::Voice, snapshot: Snapshot) {
    settings_card(ui, "Mixer", |ui| {
        setting_row(ui, "Piano level", |ui| {
            add_slider(
                ui,
                egui::Slider::new(&mut settings.piano_level, 0.0..=100.0)
                    .step_by(1.0)
                    .max_decimals(0)
                    .suffix("%"),
            )
        });
        if !settings.microphone.is_empty() {
            setting_row(ui, "Keep mic live", |ui| {
                let state = if settings.keep_mic_live { "On" } else { "Off" };
                ui.checkbox(&mut settings.keep_mic_live, state)
                    .on_hover_text(
                        "Send microphone audio between songs with Voice Chat Piano selected.",
                    )
            });
            setting_row(ui, "Microphone level", |ui| {
                add_slider(
                    ui,
                    egui::Slider::new(&mut settings.mic_level, 0.0..=100.0)
                        .step_by(1.0)
                        .max_decimals(0)
                        .suffix("%"),
                )
            });
            setting_row(ui, "Mic signal", |ui| {
                if snapshot.mic_live {
                    let width = ui.available_width();
                    mic_meter(ui, snapshot.mic_peak, width, 8.0)
                } else {
                    ui.label(
                        RichText::new("Play a song or turn on Keep mic live")
                            .small()
                            .color(MUTED),
                    )
                }
            });
        }
        if !settings.monitor.is_empty() {
            setting_row(ui, "Monitor level", |ui| {
                add_slider(
                    ui,
                    egui::Slider::new(&mut settings.monitor_level, 0.0..=100.0)
                        .step_by(1.0)
                        .max_decimals(0)
                        .suffix("%"),
                )
            });
        }
        setting_row(ui, "Room reverb", |ui| {
            add_slider(
                ui,
                egui::Slider::new(&mut settings.room, 0.0..=60.0)
                    .step_by(1.0)
                    .max_decimals(0)
                    .suffix("%"),
            )
        });
        ui.horizontal_wrapped(|ui| {
            ui.hyperlink_to(
                RichText::new("Salamander Grand Piano V3").small(),
                "https://github.com/sfzinstruments/SalamanderGrandPiano",
            );
            ui.label(
                RichText::new("by Alexander Holm (adapted)")
                    .small()
                    .color(MUTED),
            );
            ui.hyperlink_to(
                RichText::new("CC BY 3.0").small(),
                "https://creativecommons.org/licenses/by/3.0/",
            );
        });
    });
}

fn mic_meter(ui: &mut Ui, peak: f32, width: f32, height: f32) -> egui::Response {
    ui.scope(|ui| {
        ui.visuals_mut().extreme_bg_color = CONTROL;
        ui.add(
            egui::ProgressBar::new(peak.sqrt())
                .fill(ACCENT)
                .desired_width(width)
                .desired_height(height),
        )
        .on_hover_text("Live microphone input level")
    })
    .inner
}

fn endpoint_choice<'a>(
    ui: &mut Ui,
    label: &str,
    selected: &mut String,
    default: &str,
    devices: impl Iterator<Item = &'a crate::voice::Endpoint> + Clone,
) {
    setting_row(ui, label, |ui| {
        let text = if selected.is_empty() {
            default
        } else {
            devices
                .clone()
                .find(|device| device.id == *selected)
                .map_or("Device unavailable", |device| device.name.as_str())
        };
        egui::ComboBox::from_id_salt(label)
            .width(ui.available_width())
            .truncate()
            .selected_text(text)
            .show_ui(ui, |ui| {
                if ui.selectable_label(selected.is_empty(), default).clicked() {
                    selected.clear();
                }
                for device in devices {
                    if ui
                        .selectable_label(device.id == *selected, &device.name)
                        .clicked()
                    {
                        selected.clone_from(&device.id);
                    }
                }
            })
            .response
            .on_hover_text(text)
    });
}

fn slider(ui: &mut Ui, value: &mut f64, min: f64, max: f64, step: f64, unit: &str, title: &str) {
    setting_row(ui, title, |ui| {
        add_slider(
            ui,
            egui::Slider::new(value, min..=max)
                .step_by(step)
                .suffix(unit),
        )
    });
}

fn output_settings(settings: &Settings) -> (Output, f64, bool, crate::settings::Voice) {
    (
        settings.output,
        settings.speed,
        settings.velocity_keys,
        settings.voice.clone(),
    )
}

fn schedule_settings(settings: &Settings) -> (Layout, Humanize, OutOfRange, Sustain, bool, f64) {
    (
        settings.layout,
        settings.humanize.clone(),
        settings.out_of_range,
        settings.sustain,
        settings.skip_drums,
        settings.min_hold_ms,
    )
}

fn piano(
    ui: &mut Ui,
    layout: Layout,
    held: &[bool; 128],
    glow: &mut [f32; 128],
    animate: bool,
    dt: f32,
) {
    let (first, last) = keys::range(layout);
    let whites = (first..=last).filter(|&n| !keys::is_black(n)).count();
    let (outer, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 92.0), egui::Sense::hover());
    if !ui.is_rect_visible(outer) {
        return;
    }
    let mut moving = false;
    let rate = 1.0 - (-dt * 26.0).exp();
    for pitch in first..=last {
        let target = f32::from(u8::from(held[pitch as usize]));
        let value = &mut glow[pitch as usize];
        if animate {
            *value += (target - *value) * rate;
            if (target - *value).abs() > 0.01 {
                moving = true;
            }
        } else {
            *value = target;
        }
    }
    if moving {
        ui.ctx().request_repaint();
    }
    let painter = ui.painter_at(outer);
    let width = outer.width() / whites as f32;
    let white = Color32::from_rgb(224, 228, 234);
    let mut column = 0;
    for pitch in first..=last {
        if keys::is_black(pitch) {
            continue;
        }
        let left = outer.left() + column as f32 * width;
        let rect = Rect::from_min_size(
            Pos2::new(left, outer.top()),
            egui::vec2(width, outer.height()),
        );
        painter.rect(
            rect,
            1,
            mix(white, BRAND, glow[pitch as usize]),
            Stroke::new(1.0_f32, NAVIGATION),
            StrokeKind::Inside,
        );
        if width >= 8.0
            && let Some(key) = keys::lookup(pitch as u8)
        {
            painter.text(
                rect.center_bottom() - egui::vec2(0.0, 4.0),
                Align2::CENTER_BOTTOM,
                key.label as char,
                FontId::monospace((width * 0.84).clamp(7.0, 10.0)),
                BASE,
            );
        }
        column += 1;
    }
    let mut column = 0;
    for pitch in first..=last {
        if !keys::is_black(pitch) {
            column += 1;
            continue;
        }
        let x = outer.left() + column as f32 * width;
        let rect = Rect::from_min_size(
            Pos2::new(x - width * 0.33, outer.top()),
            egui::vec2(width * 0.66, 54.0),
        );
        let value = glow[pitch as usize];
        painter.rect_filled(rect, 2, mix(BASE, BRAND, value));
        if width >= 12.0
            && let Some(key) = keys::lookup(pitch as u8)
        {
            painter.text(
                rect.center_bottom() - egui::vec2(0.0, 3.0),
                Align2::CENTER_BOTTOM,
                key.label as char,
                FontId::monospace(9.0),
                mix(TEXT, BASE, value),
            );
        }
    }
}

#[cfg(test)]
mod settings_tests {
    use super::*;
    use crate::voice::{Devices, Endpoint};

    #[test]
    fn voice_settings_fit_with_long_device_names_and_live_input() {
        let ctx = egui::Context::default();
        setup(&ctx);
        let mut settings = Settings {
            output: Output::Voice,
            ..Settings::default()
        };
        settings.voice.microphone = "mic".into();
        settings.voice.monitor = "headphones".into();
        let mut tab = SettingsTab::Audio;
        let mut devices = Some(Ok(Devices {
            destinations: vec![
                Endpoint {
                    id: "cable".into(),
                    name: "CABLE Input (VB-Audio Virtual Cable)".into(),
                },
                Endpoint {
                    id: "headphones".into(),
                    name: "Headphones (Realtek(R) Audio Digital Playback Device)".into(),
                },
            ],
            microphones: vec![Endpoint {
                id: "mic".into(),
                name: "Microphone (6- Rexus Xora-II Microphone USB Audio Device)".into(),
            }],
            cable_output: true,
        }));
        let snapshot = Snapshot {
            mic_live: true,
            mic_peak: 0.17,
            ..Snapshot::default()
        };
        let width = 820;
        let height = 640;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width as f32, height as f32),
            )),
            ..Default::default()
        };
        let mut bounds = [0.0; 4];
        let _ = ctx.run(input, |ctx| {
            egui::SidePanel::left("navigation")
                .exact_width(142.0)
                .frame(panel(NAVIGATION, 12))
                .show(ctx, |ui| {
                    ui.label(RichText::new(APP).size(22.0).strong());
                    ui.add_space(7.0);
                    for page in [Page::Player, Page::Humanize, Page::Settings] {
                        let button =
                            egui::Button::new(page.title()).selected(page == Page::Settings);
                        let _ = ui.add_sized([ui.available_width(), 36.0], button);
                    }
                });
            egui::CentralPanel::default()
                .frame(panel(BASE, 18))
                .show(ctx, |ui| {
                    bounds[0] = ui.max_rect().right();
                    settings_header(ui, &mut tab);
                    bounds[1] = ui.min_rect().right();
                    audio_devices(ui, &mut settings, &mut devices);
                    bounds[2] = ui.min_rect().right();
                    assert!(!voice_setup(ui, &devices, None));
                    voice_mixer(ui, &mut settings.voice, snapshot);
                    bounds[3] = ui.min_rect().right();
                });
        });
        assert!(
            bounds[3] <= bounds[0] + 0.5,
            "settings exceed their column: {bounds:?}"
        );
    }
}
