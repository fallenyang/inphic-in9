//! Native eframe/egui GUI for the Inphic IN9.
//!
//! Design notes: quiet, restrained, precise. Neutral surfaces, hairline
//! borders, one calm accent blue, no gamer clutter. The look is loosely
//! inspired by AprilNEA/OpenLogi's local-first Rust UI.
//!
//! All HID I/O (device probing and applying configuration) runs on background
//! `std::thread`s and reports back through an `mpsc` channel, so the UI never
//! blocks on hidraw ioctls or the 60 ms inter-packet delays.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Frame, Label, Layout,
    Margin, Rect, Response, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextWrapMode, Ui,
    Vec2,
};

use crate::config::{display_path, ButtonsConfig, Config, BUTTON_LABELS};
use crate::hid::{probe_device, ConnectionMode, In9Device, In9Error};
use crate::protocol::{
    button_name, ChargingState, LightingMode, MediaAction, PollingRate, Rgb, SensorKind,
    ShortcutAction, BUTTON_COUNT, DPI_STAGE_COUNT, PAW3325_DPI_TABLE,
};

const SIDEBAR_WIDTH: f32 = 236.0;
const TOAST_TTL: Duration = Duration::from_secs(4);
const MOUSE_PNG: &[u8] = include_bytes!("../assets/inphic-in9.png");

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

/// Launches the native GUI window. Intended to be called from the main thread.
pub fn run(config_path: PathBuf) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Inphic IN9")
            .with_app_id("inphic-in9")
            .with_inner_size([900.0, 640.0])
            .with_min_inner_size([760.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Inphic IN9",
        options,
        Box::new(move |cc| Ok(Box::new(In9App::new(cc, config_path)))),
    )
    .map_err(|e| format!("failed to launch GUI: {e}"))
}

// ---------------------------------------------------------------------------
// Theme & palette
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThemeMode {
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy)]
struct Palette {
    bg: Color32,
    sidebar: Color32,
    card: Color32,
    card_alt: Color32,
    hover: Color32,
    input_bg: Color32,
    border: Color32,
    border_strong: Color32,
    text: Color32,
    muted: Color32,
    faint: Color32,
    accent: Color32,
    accent_hover: Color32,
    accent_soft: Color32,
    on_accent: Color32,
    info_fg: Color32,
    success_fg: Color32,
    success_bg: Color32,
    warning_fg: Color32,
    warning_bg: Color32,
    warning_border: Color32,
    danger_fg: Color32,
    danger_bg: Color32,
    danger_border: Color32,
    track: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

fn palette(mode: ThemeMode) -> Palette {
    match mode {
        ThemeMode::Dark => Palette {
            bg: rgb(0x101114),
            sidebar: rgb(0x16171A),
            card: rgb(0x1B1D21),
            card_alt: rgb(0x24272C),
            hover: rgb(0x2C3037),
            input_bg: rgb(0x202328),
            border: rgb(0x2A2D33),
            border_strong: rgb(0x3C414A),
            text: rgb(0xE9EBEE),
            muted: rgb(0x8E949D),
            faint: rgb(0x646A73),
            accent: rgb(0x3B82F6),
            accent_hover: rgb(0x2F74E8),
            accent_soft: rgb(0x1D2E4D),
            on_accent: rgb(0xFFFFFF),
            info_fg: rgb(0x8AB4FF),
            success_fg: rgb(0x5BD38A),
            success_bg: rgb(0x15271E),
            warning_fg: rgb(0xF2B24C),
            warning_bg: rgb(0x2A2113),
            warning_border: rgb(0x5A431B),
            danger_fg: rgb(0xF07A72),
            danger_bg: rgb(0x2B1715),
            danger_border: rgb(0x5C2925),
            track: rgb(0x3A3E46),
        },
        ThemeMode::Light => Palette {
            bg: rgb(0xF4F5F7),
            sidebar: rgb(0xFAFAFB),
            card: rgb(0xFFFFFF),
            card_alt: rgb(0xF1F3F5),
            hover: rgb(0xE8EBEF),
            input_bg: rgb(0xF6F7F9),
            border: rgb(0xE2E5EA),
            border_strong: rgb(0xC9CED6),
            text: rgb(0x17191E),
            muted: rgb(0x68707C),
            faint: rgb(0x9AA1AB),
            accent: rgb(0x3B82F6),
            accent_hover: rgb(0x2F74E8),
            accent_soft: rgb(0xE8F0FE),
            on_accent: rgb(0xFFFFFF),
            info_fg: rgb(0x1D4ED8),
            success_fg: rgb(0x18794E),
            success_bg: rgb(0xE7F6EE),
            warning_fg: rgb(0x945800),
            warning_bg: rgb(0xFFF4DC),
            warning_border: rgb(0xE8C98A),
            danger_fg: rgb(0xB42318),
            danger_bg: rgb(0xFEECEA),
            danger_border: rgb(0xF0B4AE),
            track: rgb(0xC9CED6),
        },
    }
}

fn apply_theme(ctx: &egui::Context, pal: &Palette, dark: bool) {
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.override_text_color = Some(pal.text);
    v.panel_fill = pal.bg;
    v.window_fill = pal.card;
    v.window_stroke = Stroke::new(1.0_f32, pal.border_strong);
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(8);
    v.extreme_bg_color = pal.input_bg;
    v.faint_bg_color = pal.card_alt;
    v.code_bg_color = pal.card_alt;
    v.selection.bg_fill = pal.accent;
    v.selection.stroke = Stroke::new(1.0_f32, pal.on_accent);
    v.hyperlink_color = pal.accent;
    v.striped = false;

    let r = CornerRadius::same(6);
    v.widgets.noninteractive.bg_fill = pal.card;
    v.widgets.noninteractive.weak_bg_fill = pal.card;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal.text);
    v.widgets.noninteractive.corner_radius = r;
    v.widgets.noninteractive.expansion = 0.0;

    v.widgets.inactive.bg_fill = pal.card_alt;
    v.widgets.inactive.weak_bg_fill = pal.card_alt;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, pal.border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text);
    v.widgets.inactive.corner_radius = r;
    v.widgets.inactive.expansion = 0.0;

    v.widgets.hovered.bg_fill = pal.hover;
    v.widgets.hovered.weak_bg_fill = pal.hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, pal.border_strong);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, pal.text);
    v.widgets.hovered.corner_radius = r;
    v.widgets.hovered.expansion = 0.0;

    v.widgets.active.bg_fill = pal.hover;
    v.widgets.active.weak_bg_fill = pal.hover;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, pal.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, pal.text);
    v.widgets.active.corner_radius = r;
    v.widgets.active.expansion = 0.0;

    v.widgets.open.bg_fill = pal.hover;
    v.widgets.open.weak_bg_fill = pal.hover;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, pal.border_strong);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, pal.text);
    v.widgets.open.corner_radius = r;
    v.widgets.open.expansion = 0.0;

    ctx.set_visuals(v);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size = egui::vec2(36.0, 24.0);
    style.spacing.combo_width = 120.0;
    style.text_styles = [
        (
            egui::TextStyle::Heading,
            FontId::new(22.0, FontFamily::Proportional),
        ),
        (
            egui::TextStyle::Body,
            FontId::new(14.0, FontFamily::Proportional),
        ),
        (
            egui::TextStyle::Button,
            FontId::new(13.0, FontFamily::Proportional),
        ),
        (
            egui::TextStyle::Small,
            FontId::new(11.5, FontFamily::Proportional),
        ),
        (
            egui::TextStyle::Monospace,
            FontId::new(12.0, FontFamily::Monospace),
        ),
    ]
    .into();
    ctx.set_style(style);
}

// ---------------------------------------------------------------------------
// Shared visual helpers (custom painted for a consistent, restrained look)
// ---------------------------------------------------------------------------

fn card_frame(pal: &Palette) -> Frame {
    Frame::new()
        .fill(pal.card)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(18))
}

fn section_card<R>(
    ui: &mut Ui,
    pal: &Palette,
    title: &str,
    subtitle: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    card_frame(pal)
        .show(ui, |ui| {
            // Always span the full pane width, even when the content is narrow.
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(title).size(15.5).strong().color(pal.text));
            if !subtitle.is_empty() {
                ui.add_space(2.0);
                ui.add(
                    Label::new(RichText::new(subtitle).size(12.0).color(pal.muted)).wrap(),
                );
            }
            ui.add_space(14.0);
            add(ui)
        })
        .inner
}

fn hairline(ui: &mut Ui, pal: &Palette) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.border);
}

fn alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtnKind {
    Primary,
    Outline,
    Secondary,
}

fn paint_button(
    ui: &mut Ui,
    pal: &Palette,
    label: &str,
    kind: BtnKind,
    enabled: bool,
    size: Vec2,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let hovered = enabled && resp.hovered();
    let (fill, stroke_color, text_color) = match kind {
        BtnKind::Primary => (
            if !enabled {
                pal.card_alt
            } else if hovered {
                pal.accent_hover
            } else {
                pal.accent
            },
            if !enabled { pal.border } else { pal.accent },
            if !enabled { pal.faint } else { pal.on_accent },
        ),
        BtnKind::Outline => (
            if !enabled {
                Color32::TRANSPARENT
            } else if hovered {
                pal.hover
            } else {
                pal.card
            },
            if enabled { pal.border_strong } else { pal.border },
            if enabled { pal.text } else { pal.faint },
        ),
        BtnKind::Secondary => (
            if !enabled {
                pal.card_alt
            } else if hovered {
                pal.hover
            } else {
                pal.card_alt
            },
            pal.border,
            if enabled { pal.text } else { pal.faint },
        ),
    };
    let radius = CornerRadius::same(6);
    ui.painter().rect_filled(rect, radius, fill);
    if stroke_color != Color32::TRANSPARENT {
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(1.0_f32, stroke_color),
            StrokeKind::Inside,
        );
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.0),
        text_color,
    );
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// Segmented pill control. Returns `true` when the selection changed.
fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    pal: &Palette,
    width: f32,
    height: f32,
    options: &[(T, &str)],
    current: &mut T,
) -> bool {
    let mut changed = false;
    let gap = 4.0;
    let n = options.len() as f32;
    let seg_w = ((width - gap * (n - 1.0)) / n).max(24.0).floor();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (i, (value, label)) in options.iter().enumerate() {
            let w = if i + 1 == options.len() {
                (width - (seg_w + gap) * (n - 1.0)).max(seg_w)
            } else {
                seg_w
            };
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, height), Sense::click());
            let selected = *current == *value;
            let hovered = resp.hovered();
            let fill = if selected {
                if hovered {
                    pal.accent_hover
                } else {
                    pal.accent
                }
            } else if hovered {
                pal.hover
            } else {
                pal.card_alt
            };
            let text_color = if selected { pal.on_accent } else { pal.text };
            let radius = CornerRadius::same(6);
            ui.painter().rect_filled(rect, radius, fill);
            if !selected {
                ui.painter().rect_stroke(
                    rect,
                    radius,
                    Stroke::new(1.0_f32, pal.border),
                    StrokeKind::Inside,
                );
            }
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                *label,
                FontId::proportional(12.5),
                text_color,
            );
            if hovered {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if resp.clicked() && !selected {
                *current = *value;
                changed = true;
            }
        }
    });
    changed
}

fn radio(ui: &mut Ui, pal: &Palette, selected: bool, enabled: bool) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(18.0, 22.0), sense);
    let c = rect.center();
    let ring = if selected {
        pal.accent
    } else if enabled && resp.hovered() {
        pal.border_strong
    } else {
        pal.faint
    };
    ui.painter()
        .circle_stroke(c, 7.0, Stroke::new(1.5_f32, ring));
    if selected {
        ui.painter().circle_filled(c, 3.6, pal.accent);
    }
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

fn checkbox(ui: &mut Ui, pal: &Palette, checked: bool, enabled: bool) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(18.0, 22.0), sense);
    let box_rect = Rect::from_center_size(rect.center(), egui::vec2(16.0, 16.0));
    let radius = CornerRadius::same(4);
    if checked {
        let fill = if enabled {
            pal.accent
        } else {
            pal.border_strong
        };
        ui.painter().rect_filled(box_rect, radius, fill);
        let c = box_rect.center();
        let stroke = Stroke::new(
            1.8_f32,
            if enabled { pal.on_accent } else { pal.card },
        );
        let p1 = egui::pos2(c.x - 3.6, c.y + 0.2);
        let p2 = egui::pos2(c.x - 1.0, c.y + 2.7);
        let p3 = egui::pos2(c.x + 3.7, c.y - 2.8);
        ui.painter().line_segment([p1, p2], stroke);
        ui.painter().line_segment([p2, p3], stroke);
    } else {
        let hovered = enabled && resp.hovered();
        let fill = if hovered { pal.hover } else { pal.input_bg };
        ui.painter().rect_filled(box_rect, radius, fill);
        ui.painter().rect_stroke(
            box_rect,
            radius,
            Stroke::new(
                1.0_f32,
                if hovered {
                    pal.border_strong
                } else if enabled {
                    pal.faint
                } else {
                    pal.border
                },
            ),
            StrokeKind::Inside,
        );
    }
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

fn toggle(ui: &mut Ui, pal: &Palette, on: &mut bool, enabled: bool) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(38.0, 22.0), sense);
    if resp.clicked() && enabled {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
    let track = if *on {
        if enabled {
            pal.accent
        } else {
            pal.border_strong
        }
    } else if enabled {
        pal.track
    } else {
        pal.border
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(11), track);
    let knob_r = 8.0;
    let x_min = rect.left() + 3.0 + knob_r;
    let x_max = rect.right() - 3.0 - knob_r;
    let cx = x_min + (x_max - x_min) * t;
    let knob = if enabled {
        Color32::WHITE
    } else {
        pal.muted
    };
    ui.painter()
        .circle_filled(egui::pos2(cx, rect.center().y), knob_r, knob);
    if !*on {
        ui.painter().circle_stroke(
            egui::pos2(cx, rect.center().y),
            knob_r,
            Stroke::new(1.0_f32, alpha(Color32::BLACK, 40)),
        );
    }
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// Two-column setting row: labels on the left, a control of `control_width`
/// on the right.
fn setting_row(
    ui: &mut Ui,
    pal: &Palette,
    title: &str,
    desc: &str,
    control_width: f32,
    add_control: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        let total = ui.available_width();
        let left_w = (total - control_width - 16.0).max(80.0);
        ui.allocate_ui_with_layout(
            egui::vec2(left_w, 0.0),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_min_width(left_w);
                ui.set_max_width(left_w);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).size(13.5).color(pal.text));
                if !desc.is_empty() {
                    ui.add(
                        Label::new(RichText::new(desc).size(11.5).color(pal.muted)).wrap(),
                    );
                }
            },
        );
        ui.allocate_ui_with_layout(
            egui::vec2(control_width, 36.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                add_control(ui);
            },
        );
    });
}

fn option_tile(
    ui: &mut Ui,
    pal: &Palette,
    label: &str,
    selected: bool,
    size: Vec2,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hovered = resp.hovered();
    let fill = if selected {
        if hovered {
            pal.accent_hover
        } else {
            pal.accent
        }
    } else if hovered {
        pal.hover
    } else {
        pal.card_alt
    };
    let text_color = if selected { pal.on_accent } else { pal.text };
    let radius = CornerRadius::same(6);
    ui.painter().rect_filled(rect, radius, fill);
    if !selected {
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(1.0_f32, pal.border),
            StrokeKind::Inside,
        );
    }
    ui.painter().text(
        egui::pos2(rect.left() + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        text_color,
    );
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

fn color_row(ui: &mut Ui, pal: &Palette, label: &str, color: &mut Rgb) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.allocate_ui_with_layout(
            egui::vec2(74.0, 26.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(74.0);
                ui.label(RichText::new(label).size(12.5).color(pal.muted));
            },
        );
        let mut arr = color.to_array();
        if ui.color_edit_button_srgb(&mut arr).changed() {
            *color = Rgb::from_array(arr);
        }
        ui.label(
            RichText::new(color.to_hex())
                .monospace()
                .size(12.0)
                .color(pal.text),
        );
    });
    ui.add_space(4.0);
}

fn battery_glyph(ui: &mut Ui, pal: &Palette, pct: Option<u8>, charging: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(30.0, 14.0), Sense::hover());
    let body = Rect::from_min_size(egui::pos2(rect.left(), rect.top() + 1.0), egui::vec2(24.0, 12.0));
    let radius = CornerRadius::same(3);
    ui.painter().rect_filled(body, radius, pal.card_alt);
    ui.painter().rect_stroke(
        body,
        radius,
        Stroke::new(1.0_f32, pal.faint),
        StrokeKind::Inside,
    );
    let tip = Rect::from_min_size(
        egui::pos2(body.right() + 1.5, body.center().y - 3.0),
        egui::vec2(2.5, 6.0),
    );
    ui.painter().rect_filled(tip, CornerRadius::same(1), pal.faint);
    if let Some(p) = pct {
        let inner = body.shrink(2.0);
        let frac = (p.min(100) as f32 / 100.0).max(0.04);
        let fill_rect = Rect::from_min_size(
            inner.min,
            egui::vec2(inner.width() * frac, inner.height()),
        );
        let color = if charging {
            pal.warning_fg
        } else if p <= 15 {
            pal.danger_fg
        } else {
            pal.success_fg
        };
        ui.painter()
            .rect_filled(fill_rect, CornerRadius::same(1), color);
    }
}

fn draw_pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).strong().color(fg));
        });
}

// ---------------------------------------------------------------------------
// Background worker plumbing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct DeviceSnapshot {
    mode: ConnectionMode,
    path: String,
    sensor: SensorKind,
    sensor_id: u8,
    sensor_name: String,
    battery_pct: u8,
    charging: ChargingState,
}

impl DeviceSnapshot {
    fn from_info(mode: ConnectionMode, path: String, info: crate::protocol::BatteryInfo) -> Self {
        Self {
            mode,
            path,
            sensor: SensorKind::from_id(info.sensor_id),
            sensor_id: info.sensor_id,
            sensor_name: info.sensor_name().to_string(),
            battery_pct: info.battery_pct,
            charging: info.charging,
        }
    }
}

#[derive(Debug, Clone)]
enum DeviceState {
    Checking,
    Connected(DeviceSnapshot),
    Disconnected,
    PermissionDenied { path: String },
}

struct ApplyResult {
    count: usize,
    snapshot: Option<DeviceSnapshot>,
}

enum WorkerMsg {
    Probe(Result<DeviceSnapshot, In9Error>),
    Apply(Result<ApplyResult, In9Error>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    Probing,
    Applying,
}

fn spawn_probe(tx: Sender<WorkerMsg>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let result = probe_device()
            .map(|(mode, path, info)| DeviceSnapshot::from_info(mode, path, info));
        let _ = tx.send(WorkerMsg::Probe(result));
        ctx.request_repaint();
    });
}

fn spawn_apply(
    tx: Sender<WorkerMsg>,
    ctx: egui::Context,
    config: Config,
    sensor_hint: SensorKind,
) {
    std::thread::spawn(move || {
        let result = (|| -> Result<ApplyResult, In9Error> {
            // Re-validate on the worker as a final guard (includes the Left Click safeguard).
            config.validate()?;
            let mut dev = In9Device::open()?;
            let mode = dev.mode();
            let path = dev.path_display();
            dev.handshake()?;
            // Detect the live sensor via cmd 0x20 reply[15]; fall back to the
            // sensor passed from the GUI if the query fails.
            let live_sensor = dev
                .query_battery()
                .map(|info| SensorKind::from_id(info.sensor_id))
                .unwrap_or(sensor_hint);
            let count = dev.apply_config(&config, Some(live_sensor))?;
            let snapshot = dev
                .query_battery()
                .ok()
                .map(|info| DeviceSnapshot::from_info(mode, path, info));
            Ok(ApplyResult { count, snapshot })
        })();
        let _ = tx.send(WorkerMsg::Apply(result));
        ctx.request_repaint();
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToastKind {
    Success,
    Error,
    Info,
}

struct Toast {
    text: String,
    kind: ToastKind,
    at: Instant,
}

impl Toast {
    fn new(kind: ToastKind, text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind,
            at: Instant::now(),
        }
    }
    fn success(text: impl Into<String>) -> Self {
        Self::new(ToastKind::Success, text)
    }
    fn error(text: impl Into<String>) -> Self {
        Self::new(ToastKind::Error, text)
    }
    fn info(text: impl Into<String>) -> Self {
        Self::new(ToastKind::Info, text)
    }
}

// ---------------------------------------------------------------------------
// Navigation
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    DpiSensor,
    Lighting,
    Buttons,
    Config,
}

impl Section {
    const ALL: [Section; 4] = [
        Section::DpiSensor,
        Section::Lighting,
        Section::Buttons,
        Section::Config,
    ];

    fn label(self) -> &'static str {
        match self {
            Section::DpiSensor => "DPI & Sensor",
            Section::Lighting => "Lighting",
            Section::Buttons => "Buttons",
            Section::Config => "Config",
        }
    }

    fn title(self) -> &'static str {
        self.label()
    }

    fn subtitle(self) -> &'static str {
        match self {
            Section::DpiSensor => {
                "Sensitivity stages, polling rate, lift-off distance and power behaviour."
            }
            Section::Lighting => "Pick one of the ten IN9 lighting effects and tune its colors.",
            Section::Buttons => "Rebind the six physical buttons. Keep at least one Left Click.",
            Section::Config => "Your local TOML file and a quick reference for the CLI.",
        }
    }
}

// ---------------------------------------------------------------------------
// Button action kinds for the dropdown
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionKind {
    LeftClick,
    RightClick,
    MiddleClick,
    Backward,
    Forward,
    DpiLoop,
    DpiPlus,
    DpiMinus,
    DpiLock,
    ThreeClick,
    FireKey,
    SwitchEffect,
    Media,
    Shortcut,
    Disable,
}

impl ActionKind {
    const ALL: [ActionKind; 15] = [
        ActionKind::LeftClick,
        ActionKind::RightClick,
        ActionKind::MiddleClick,
        ActionKind::Backward,
        ActionKind::Forward,
        ActionKind::DpiLoop,
        ActionKind::DpiPlus,
        ActionKind::DpiMinus,
        ActionKind::DpiLock,
        ActionKind::ThreeClick,
        ActionKind::FireKey,
        ActionKind::SwitchEffect,
        ActionKind::Media,
        ActionKind::Shortcut,
        ActionKind::Disable,
    ];

    fn label(self) -> &'static str {
        match self {
            ActionKind::LeftClick => "Left Click",
            ActionKind::RightClick => "Right Click",
            ActionKind::MiddleClick => "Middle Click",
            ActionKind::Backward => "Backward",
            ActionKind::Forward => "Forward",
            ActionKind::DpiLoop => "DPI Loop",
            ActionKind::DpiPlus => "DPI +",
            ActionKind::DpiMinus => "DPI -",
            ActionKind::DpiLock => "DPI Lock",
            ActionKind::ThreeClick => "Three Click",
            ActionKind::FireKey => "Fire Key",
            ActionKind::SwitchEffect => "Switch Effect",
            ActionKind::Media => "Media",
            ActionKind::Shortcut => "Shortcut",
            ActionKind::Disable => "Disabled",
        }
    }

    fn of(action: crate::protocol::ButtonAction) -> Self {
        use crate::protocol::ButtonAction as A;
        match action {
            A::LeftClick => Self::LeftClick,
            A::RightClick => Self::RightClick,
            A::MiddleClick => Self::MiddleClick,
            A::Backward => Self::Backward,
            A::Forward => Self::Forward,
            A::DpiLoop => Self::DpiLoop,
            A::DpiPlus => Self::DpiPlus,
            A::DpiMinus => Self::DpiMinus,
            A::DpiLock(_) => Self::DpiLock,
            A::ThreeClick => Self::ThreeClick,
            A::FireKey { .. } => Self::FireKey,
            A::SwitchEffect => Self::SwitchEffect,
            A::Media(_) => Self::Media,
            A::Shortcut(_) => Self::Shortcut,
            A::Disable => Self::Disable,
        }
    }

    fn convert(self, old: crate::protocol::ButtonAction) -> crate::protocol::ButtonAction {
        use crate::protocol::ButtonAction as A;
        match self {
            Self::LeftClick => A::LeftClick,
            Self::RightClick => A::RightClick,
            Self::MiddleClick => A::MiddleClick,
            Self::Backward => A::Backward,
            Self::Forward => A::Forward,
            Self::DpiLoop => A::DpiLoop,
            Self::DpiPlus => A::DpiPlus,
            Self::DpiMinus => A::DpiMinus,
            Self::DpiLock => match old {
                A::DpiLock(dpi) => A::DpiLock(dpi),
                _ => A::DpiLock(800),
            },
            Self::ThreeClick => A::ThreeClick,
            Self::FireKey => match old {
                A::FireKey { interval, count } => A::FireKey { interval, count },
                _ => A::FireKey {
                    interval: 50,
                    count: 3,
                },
            },
            Self::SwitchEffect => A::SwitchEffect,
            Self::Media => match old {
                A::Media(m) => A::Media(m),
                _ => A::Media(MediaAction::PlayPause),
            },
            Self::Shortcut => match old {
                A::Shortcut(s) => A::Shortcut(s),
                _ => A::Shortcut(ShortcutAction::Copy),
            },
            Self::Disable => A::Disable,
        }
    }
}

fn default_breath_color(index: usize) -> Rgb {
    const PALETTE: [Rgb; 7] = [
        Rgb::new(0x3b, 0x82, 0xf6),
        Rgb::new(0xa8, 0x55, 0xf7),
        Rgb::new(0xec, 0x48, 0x99),
        Rgb::new(0xf5, 0x9e, 0x0b),
        Rgb::new(0x10, 0xb9, 0x81),
        Rgb::new(0x06, 0xb6, 0xd4),
        Rgb::new(0xf4, 0x3f, 0x5e),
    ];
    PALETTE[index % PALETTE.len()]
}

/// Crops the embedded 800x800 transparent PNG to its alpha bounding box (with
/// a small padding) and uploads it as one texture. Called exactly once.
fn load_mouse_texture(ctx: &egui::Context) -> Option<(egui::TextureHandle, Vec2)> {
    let decoded = image::load_from_memory(MOUSE_PNG).ok()?.to_rgba8();
    let (w, h) = (decoded.width(), decoded.height());

    // Find the non-transparent bounding box so the mouse fills the tile.
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0u32, 0u32);
    let mut found = false;
    for (x, y, p) in decoded.enumerate_pixels() {
        if p[3] > 8 {
            found = true;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    let (crop_x, crop_y, crop_w, crop_h) = if found {
        let pad = 10u32;
        let x0 = min_x.saturating_sub(pad);
        let y0 = min_y.saturating_sub(pad);
        let x1 = (max_x + pad).min(w - 1);
        let y1 = (max_y + pad).min(h - 1);
        (x0, y0, x1 - x0 + 1, y1 - y0 + 1)
    } else {
        (0, 0, w, h)
    };
    let cropped = image::imageops::crop_imm(&decoded, crop_x, crop_y, crop_w, crop_h).to_image();
    let color_image = egui::ColorImage::from_rgba_unmultiplied(
        [cropped.width() as usize, cropped.height() as usize],
        cropped.as_raw(),
    );
    let handle = ctx.load_texture("inphic-in9-mouse", color_image, egui::TextureOptions::LINEAR);
    Some((
        handle,
        egui::vec2(cropped.width() as f32, cropped.height() as f32),
    ))
}

// ---------------------------------------------------------------------------
// Application state
// ---------------------------------------------------------------------------

struct In9App {
    config: Config,
    config_path: PathBuf,
    theme: ThemeMode,
    applied_theme: Option<ThemeMode>,
    section: Section,
    device: DeviceState,
    mouse_tex: Option<(egui::TextureHandle, Vec2)>,
    tx: Sender<WorkerMsg>,
    rx: Receiver<WorkerMsg>,
    busy: Option<Busy>,
    probe_toast: bool,
    toast: Option<Toast>,
    dirty: bool,
    last_non_off_mode: LightingMode,
}

impl In9App {
    fn new(cc: &eframe::CreationContext<'_>, config_path: PathBuf) -> Self {
        let (config, load_error) = match Config::load(&config_path) {
            Ok(Some(cfg)) => (cfg, None),
            Ok(None) => (Config::default(), None),
            Err(e) => (
                Config::default(),
                Some(format!("Could not load config ({e}); using factory defaults.")),
            ),
        };
        let last_non_off_mode = if config.lighting.is_on() {
            config.lighting.mode
        } else {
            LightingMode::ColorfulStreaming
        };
        let (tx, rx) = mpsc::channel();
        let mouse_tex = load_mouse_texture(&cc.egui_ctx);

        let mut app = Self {
            config,
            config_path,
            theme: ThemeMode::Dark,
            applied_theme: None,
            section: Section::DpiSensor,
            device: DeviceState::Checking,
            mouse_tex,
            tx,
            rx,
            busy: Some(Busy::Probing),
            probe_toast: false,
            toast: None,
            dirty: false,
            last_non_off_mode,
        };
        if let Some(err) = load_error {
            app.toast = Some(Toast::error(err));
        }
        // Probe the device once on startup on a background thread.
        spawn_probe(app.tx.clone(), cc.egui_ctx.clone());
        app
    }

    fn start_probe(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(Busy::Probing);
        self.probe_toast = true;
        self.device = DeviceState::Checking;
        spawn_probe(self.tx.clone(), ctx.clone());
    }

    fn active_sensor(&self) -> SensorKind {
        match &self.device {
            DeviceState::Connected(snapshot) => snapshot.sensor,
            _ => SensorKind::Paw3325,
        }
    }

    fn start_apply(&mut self, ctx: &egui::Context) {
        if self.busy.is_some() {
            return;
        }
        match self.config.validate() {
            Ok(()) => {
                self.busy = Some(Busy::Applying);
                let sensor = self.active_sensor();
                spawn_apply(self.tx.clone(), ctx.clone(), self.config.clone(), sensor);
            }
            Err(e) => {
                self.toast = Some(Toast::error(e.to_string()));
            }
        }
    }

    fn save_config(&mut self) {
        match self.config.save(&self.config_path) {
            Ok(()) => {
                self.dirty = false;
                self.toast = Some(Toast::success(format!(
                    "Saved {}",
                    display_path(&self.config_path)
                )));
            }
            Err(e) => {
                self.toast = Some(Toast::error(format!("Save failed: {e}")));
            }
        }
    }

    fn reload_config(&mut self) {
        match Config::load(&self.config_path) {
            Ok(Some(cfg)) => {
                self.config = cfg;
                self.dirty = false;
                if self.config.lighting.is_on() {
                    self.last_non_off_mode = self.config.lighting.mode;
                }
                self.toast = Some(Toast::success("Reloaded config from disk."));
            }
            Ok(None) => {
                self.config = Config::default();
                self.dirty = false;
                self.last_non_off_mode = LightingMode::ColorfulStreaming;
                self.toast = Some(Toast::info(
                    "No config file on disk yet — loaded factory defaults.",
                ));
            }
            Err(e) => {
                self.toast = Some(Toast::error(format!("Reload failed: {e}")));
            }
        }
    }

    fn restore_defaults(&mut self) {
        self.config = Config::reset_defaults();
        self.dirty = true;
        self.last_non_off_mode = LightingMode::ColorfulStreaming;
        self.toast = Some(Toast::info(
            "Restored factory defaults (not yet saved or applied).",
        ));
    }

    fn handle_device_error(&mut self, err: &In9Error) {
        match err {
            In9Error::PermissionDenied { path } => {
                self.device = DeviceState::PermissionDenied { path: path.clone() };
            }
            In9Error::DeviceNotFound => {
                self.device = DeviceState::Disconnected;
            }
            _ => {}
        }
    }

    fn drain_worker(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::Probe(result) => {
                    if self.busy == Some(Busy::Probing) {
                        self.busy = None;
                    }
                    let show_toast = self.probe_toast;
                    self.probe_toast = false;
                    match result {
                        Ok(snapshot) => {
                            if show_toast {
                                self.toast = Some(Toast::success(format!(
                                    "Connected: {} · {} · {}%",
                                    snapshot.mode.label(),
                                    snapshot.sensor_name,
                                    snapshot.battery_pct
                                )));
                            }
                            self.device = DeviceState::Connected(snapshot);
                        }
                        Err(e) => {
                            self.handle_device_error(&e);
                            // A transport error while probing means we could not talk to it.
                            if matches!(self.device, DeviceState::Checking) {
                                self.device = DeviceState::Disconnected;
                            }
                            if show_toast {
                                self.toast = Some(Toast::error(e.to_string()));
                            }
                        }
                    }
                }
                WorkerMsg::Apply(result) => {
                    if self.busy == Some(Busy::Applying) {
                        self.busy = None;
                    }
                    match result {
                        Ok(out) => {
                            if let Some(snapshot) = out.snapshot {
                                self.device = DeviceState::Connected(snapshot);
                            }
                            self.toast = Some(Toast::success(format!(
                                "Applied {} packet{} to the mouse.",
                                out.count,
                                if out.count == 1 { "" } else { "s" }
                            )));
                        }
                        Err(e) => {
                            self.handle_device_error(&e);
                            self.toast = Some(Toast::error(format!("Apply failed: {e}")));
                        }
                    }
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Sidebar
    // -----------------------------------------------------------------------

    fn render_sidebar(&mut self, ctx: &egui::Context, pal: &Palette) {
        let frame = Frame::new()
            .fill(pal.sidebar)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .inner_margin(Margin {
                left: 16,
                right: 16,
                top: 16,
                bottom: 16,
            });
        egui::SidePanel::left("sidebar")
            .resizable(false)
            .exact_width(SIDEBAR_WIDTH)
            .frame(frame)
            .show(ctx, |ui| {
                self.device_card(ui, pal);
                ui.add_space(16.0);
                ui.label(
                    RichText::new("SETTINGS")
                        .size(10.5)
                        .strong()
                        .color(pal.faint),
                );
                ui.add_space(2.0);
                for section in Section::ALL {
                    let selected = self.section == section;
                    if nav_button(ui, pal, section.label(), selected).clicked() {
                        self.section = section;
                    }
                    ui.add_space(4.0);
                }
                self.sidebar_footer(ui, pal, ctx);
            });
    }

    fn device_card(&mut self, ui: &mut Ui, pal: &Palette) {
        // Snapshot state up front so the closures below do not conflict with `self`.
        let state = self.device.clone();
        let probing = self.busy == Some(Busy::Probing);
        let busy = self.busy.is_some();
        let tex = self.mouse_tex.as_ref().map(|(t, s)| (t.id(), *s));
        let mut refresh_clicked = false;

        card_frame(pal)
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                let w = ui.available_width();
                // Product tile (the PNG is a transparent cutout, so it blends with any surface).
                let tile_h = 150.0;
                let (tile_rect, _) = ui.allocate_exact_size(egui::vec2(w, tile_h), Sense::hover());
                ui.painter().rect_filled(
                    tile_rect,
                    CornerRadius::same(8),
                    pal.card_alt,
                );
                ui.painter().rect_stroke(
                    tile_rect,
                    CornerRadius::same(8),
                    Stroke::new(1.0_f32, pal.border),
                    StrokeKind::Inside,
                );
                if let Some((tex_id, tex_size)) = tex {
                    let avail = egui::vec2(w - 28.0, tile_h - 16.0);
                    let scale = (avail.x / tex_size.x).min(avail.y / tex_size.y);
                    let draw_size = tex_size * scale;
                    let img_rect = Rect::from_center_size(tile_rect.center(), draw_size);
                    ui.painter().image(
                        tex_id,
                        img_rect,
                        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }

                ui.add_space(10.0);
                ui.label(
                    RichText::new("Inphic IN9")
                        .size(17.0)
                        .strong()
                        .color(pal.text),
                );
                ui.add_space(5.0);

                // Connection badge.
                let (badge_text, badge_fg, badge_bg): (&str, Color32, Color32) = match &state {
                    DeviceState::Checking => ("Checking…", pal.muted, pal.card_alt),
                    DeviceState::Connected(s) => match s.mode {
                        ConnectionMode::Wired => ("USB Wired", pal.success_fg, pal.success_bg),
                        ConnectionMode::Wireless => ("2.4GHz Wireless", pal.info_fg, pal.accent_soft),
                    },
                    DeviceState::Disconnected => ("Disconnected", pal.muted, pal.card_alt),
                    DeviceState::PermissionDenied { .. } => {
                        ("Permission Denied", pal.warning_fg, pal.warning_bg)
                    }
                };
                ui.horizontal(|ui| {
                    draw_pill(ui, badge_text, badge_fg, badge_bg);
                });

                ui.add_space(8.0);
                // Sensor chip.
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Sensor").size(12.0).color(pal.muted));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let text = match &state {
                            DeviceState::Connected(s) => {
                                format!("{} (0x{:02X})", s.sensor_name, s.sensor_id)
                            }
                            DeviceState::Checking => "Checking…".to_string(),
                            _ => format!("{} (default)", SensorKind::Paw3325.label()),
                        };
                        ui.label(
                            RichText::new(text)
                                .size(12.0)
                                .strong()
                                .color(pal.text),
                        );
                    });
                });

                ui.add_space(4.0);
                // Battery + charging indicator.
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    match &state {
                        DeviceState::Connected(s) => {
                            let charging = s.charging.is_charging();
                            battery_glyph(ui, pal, Some(s.battery_pct), charging);
                            ui.label(
                                RichText::new(format!("{}%", s.battery_pct))
                                    .size(13.0)
                                    .strong()
                                    .color(pal.text),
                            );
                            if charging {
                                let color = if s.charging == ChargingState::Complete {
                                    pal.success_fg
                                } else {
                                    pal.warning_fg
                                };
                                ui.label(
                                    RichText::new(s.charging.label()).size(12.0).color(color),
                                );
                            }
                        }
                        _ => {
                            battery_glyph(ui, pal, None, false);
                            ui.label(RichText::new("—").size(13.0).color(pal.muted));
                        }
                    }
                });

                if let DeviceState::Connected(s) = &state {
                    ui.add_space(6.0);
                    ui.add(
                        Label::new(
                            RichText::new(format!("{} · {}", s.path, s.mode.usb_id()))
                                .monospace()
                                .size(10.5)
                                .color(pal.faint),
                        )
                        .truncate(),
                    );
                }

                ui.add_space(10.0);
                let label = if probing { "Refreshing…" } else { "Refresh" };
                if paint_button(
                    ui,
                    pal,
                    label,
                    BtnKind::Outline,
                    !busy,
                    egui::vec2(w, 30.0),
                )
                .clicked()
                {
                    refresh_clicked = true;
                }
            });

        if refresh_clicked {
            self.start_probe(ui.ctx());
        }
    }

    fn sidebar_footer(&mut self, ui: &mut Ui, pal: &Palette, ctx: &egui::Context) {
        let w = ui.available_width();
        let footer_h = 30.0 + 6.0 + 34.0 + 6.0 + 36.0 + if self.dirty { 22.0 } else { 0.0 };
        let remaining = ui.available_height();
        if remaining > footer_h + 12.0 {
            ui.add_space(remaining - footer_h);
        } else {
            ui.add_space(10.0);
        }

        if self.dirty {
            ui.label(
                RichText::new("● Unsaved changes")
                    .size(11.0)
                    .color(pal.warning_fg),
            );
            ui.add_space(4.0);
        }

        // Theme toggle: Light / Dark.
        let mut theme = self.theme;
        if segmented(
            ui,
            pal,
            w,
            30.0,
            &[(ThemeMode::Light, "Light"), (ThemeMode::Dark, "Dark")],
            &mut theme,
        ) {
            self.theme = theme;
        }
        ui.add_space(6.0);

        // Reset Defaults (subtle outline).
        let reset = paint_button(
            ui,
            pal,
            "Reset Defaults",
            BtnKind::Outline,
            true,
            egui::vec2(w, 34.0),
        );
        if reset.clicked() {
            self.restore_defaults();
        }
        ui.add_space(6.0);

        // Apply to Mouse (accent primary).
        let valid = self.config.validate().is_ok();
        let applying = self.busy == Some(Busy::Applying);
        let can_apply = valid && !applying && self.busy != Some(Busy::Probing);
        let label = if applying { "Applying…" } else { "Apply to Mouse" };
        let apply = paint_button(
            ui,
            pal,
            label,
            BtnKind::Primary,
            can_apply,
            egui::vec2(w, 36.0),
        );
        let apply = if !valid {
            apply.on_disabled_hover_text(
                "Assign Left Click to at least one button before applying.",
            )
        } else if self.busy == Some(Busy::Probing) {
            apply.on_disabled_hover_text("Waiting for the device check to finish…")
        } else {
            apply
        };
        if apply.clicked() {
            self.start_apply(ctx);
        }

        if self.busy.is_some() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }

    // -----------------------------------------------------------------------
    // Main pane
    // -----------------------------------------------------------------------

    fn render_main(&mut self, ctx: &egui::Context, pal: &Palette) {
        let before = self.config.clone();
        let frame = Frame::new().fill(pal.bg).inner_margin(Margin {
            left: 24,
            right: 24,
            top: 22,
            bottom: 0,
        });
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            ScrollArea::vertical()
                .id_salt("main_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    self.main_contents(ui, pal);
                });
        });
        if self.config != before {
            self.dirty = true;
            if self.config.lighting.is_on() {
                self.last_non_off_mode = self.config.lighting.mode;
            }
        }
    }

    fn main_contents(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.label(
            RichText::new(self.section.title())
                .size(22.0)
                .strong()
                .color(pal.text),
        );
        ui.add_space(2.0);
        ui.add(
            Label::new(
                RichText::new(self.section.subtitle())
                    .size(12.5)
                    .color(pal.muted),
            )
            .wrap(),
        );
        ui.add_space(14.0);

        if let Some(toast) = &self.toast {
            draw_toast(ui, pal, toast);
            ui.add_space(12.0);
        }

        let mut retry_probe = false;
        match self.device.clone() {
            DeviceState::PermissionDenied { path } => {
                draw_permission_banner(ui, pal, &path, &mut retry_probe);
                ui.add_space(14.0);
            }
            DeviceState::Disconnected => {
                draw_disconnected_banner(ui, pal, &mut retry_probe);
                ui.add_space(14.0);
            }
            _ => {}
        }
        if retry_probe {
            let ctx = ui.ctx().clone();
            self.start_probe(&ctx);
        }

        match self.section {
            Section::DpiSensor => self.view_dpi_sensor(ui, pal),
            Section::Lighting => self.view_lighting(ui, pal),
            Section::Buttons => self.view_buttons(ui, pal),
            Section::Config => self.view_config(ui, pal),
        }
        ui.add_space(20.0);
    }

    // -----------------------------------------------------------------------
    // DPI & Sensor view
    // -----------------------------------------------------------------------

    fn view_dpi_sensor(&mut self, ui: &mut Ui, pal: &Palette) {
        // Polling rate.
        section_card(
            ui,
            pal,
            "Polling Rate",
            "How often the mouse reports to the host. Higher rates reduce input latency.",
            |ui| {
                let mut rate = self.config.polling_rate;
                if segmented(
                    ui,
                    pal,
                    ui.available_width(),
                    34.0,
                    &[
                        (PollingRate::Hz125, "125 Hz"),
                        (PollingRate::Hz250, "250 Hz"),
                        (PollingRate::Hz500, "500 Hz"),
                        (PollingRate::Hz1000, "1000 Hz"),
                    ],
                    &mut rate,
                ) {
                    self.config.polling_rate = rate;
                }
            },
        );
        ui.add_space(14.0);

        // DPI stages.
        let sensor = self.active_sensor();
        let dpi_subtitle = if sensor.uses_paw3325_table() {
            format!(
                "Eight sensitivity stages for {} (200–5000 DPI in 100-DPI steps, then 5500, 6000, 6400, 7000, 7500, 8000, 8500, 9000, 9500 and 10000). At least one stage must stay enabled.",
                sensor.label()
            )
        } else {
            format!(
                "Eight sensitivity stages for {} (50–26000 DPI, step 50). Choose the active stage and which stages cycle on the mouse. At least one stage must stay enabled.",
                sensor.label()
            )
        };
        section_card(ui, pal, "DPI Stages", &dpi_subtitle, |ui| {
            for i in 0..DPI_STAGE_COUNT {
                self.dpi_row(ui, pal, i, sensor);
                if i + 1 < DPI_STAGE_COUNT {
                    ui.add_space(2.0);
                    hairline(ui, pal);
                    ui.add_space(2.0);
                }
            }
        });
        ui.add_space(14.0);

        // Sensor & power.
        section_card(
            ui,
            pal,
            "Sensor & Power",
            "Lift-off distance, click debounce and power behaviour.",
            |ui| {
                // LOD height.
                setting_row(
                    ui,
                    pal,
                    "LOD Height",
                    "Lift-off distance in millimetres.",
                    220.0,
                    |ui| {
                        let mut lod = self.config.lod_mm;
                        if segmented(
                            ui,
                            pal,
                            220.0,
                            32.0,
                            &[(1u8, "1 mm"), (2u8, "2 mm")],
                            &mut lod,
                        ) {
                            self.config.lod_mm = lod;
                        }
                    },
                );
                ui.add_space(12.0);
                hairline(ui, pal);
                ui.add_space(12.0);

                // Debounce.
                setting_row(
                    ui,
                    pal,
                    "Debounce Time",
                    "Ignore contact bounce after a click (0–30 ms).",
                    250.0,
                    |ui| {
                        let mut ms = self.config.debounce_ms as i32;
                        let slider = ui.add_sized(
                            [166.0, 24.0],
                            egui::Slider::new(&mut ms, 0..=30).show_value(false),
                        );
                        let drag = ui.add_sized(
                            [76.0, 26.0],
                            egui::DragValue::new(&mut ms)
                                .range(0..=30)
                                .speed(1.0)
                                .suffix(" ms"),
                        );
                        if slider.changed() || drag.changed() {
                            self.config.debounce_ms = ms.clamp(0, 30) as u8;
                        }
                    },
                );
                ui.add_space(12.0);
                hairline(ui, pal);
                ui.add_space(12.0);

                // Sleep timer.
                setting_row(
                    ui,
                    pal,
                    "Sleep Timer",
                    "Power down the sensor after inactivity (3–10 min).",
                    250.0,
                    |ui| {
                        let mut minutes = self.config.powerdown_min as i32;
                        let slider = ui.add_sized(
                            [166.0, 24.0],
                            egui::Slider::new(&mut minutes, 3..=10).show_value(false),
                        );
                        let drag = ui.add_sized(
                            [76.0, 26.0],
                            egui::DragValue::new(&mut minutes)
                                .range(3..=10)
                                .speed(1.0)
                                .suffix(" min"),
                        );
                        if slider.changed() || drag.changed() {
                            self.config.powerdown_min = minutes.clamp(3, 10) as u8;
                        }
                    },
                );
                ui.add_space(12.0);
                hairline(ui, pal);
                ui.add_space(12.0);

                // Lights off while moving.
                setting_row(
                    ui,
                    pal,
                    "Lights Off While Moving",
                    "Turn RGB lighting off while the mouse is in motion.",
                    220.0,
                    |ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut v = self.config.lights_off_on_move;
                            if toggle(ui, pal, &mut v, true).changed() {
                                self.config.lights_off_on_move = v;
                            }
                        });
                    },
                );
                ui.add_space(12.0);
                hairline(ui, pal);
                ui.add_space(12.0);

                // Motion wake-up.
                setting_row(
                    ui,
                    pal,
                    "Motion Wakeup",
                    "Wake the mouse from sleep when it is moved.",
                    220.0,
                    |ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut v = self.config.motion_wakeup;
                            if toggle(ui, pal, &mut v, true).changed() {
                                self.config.motion_wakeup = v;
                            }
                        });
                    },
                );
                ui.add_space(12.0);
                hairline(ui, pal);
                ui.add_space(10.0);

                ui.add(
                    Label::new(
                        RichText::new(
                            "Angle Snap is not supported over USB by IN9 firmware: the vendor tool only stores it in its profile file, and no HID command transmits it.",
                        )
                        .size(11.5)
                        .color(pal.muted),
                    )
                    .wrap(),
                );
            },
        );
    }

    fn dpi_row(&mut self, ui: &mut Ui, pal: &Palette, i: usize, sensor: SensorKind) {
        let mut enabled = self.config.dpi_enabled[i];
        let mut dpi = self.config.dpi_stages[i];
        if !sensor.is_valid_dpi(dpi) {
            dpi = sensor.snap_dpi(dpi);
        }
        let mut color = self.config.dpi_colors[i];
        let active = self.config.active_dpi_stage == i as u8;
        let enabled_count = self.config.dpi_enabled.iter().filter(|b| **b).count();
        let is_last_enabled = enabled && enabled_count == 1;

        let mut active_clicked = false;
        let mut enable_clicked = false;
        let row_width = ui.available_width();

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;

            // Active stage radio.
            let r = radio(ui, pal, active, true);
            if r.clicked() {
                active_clicked = true;
            }

            // Stage enable checkbox; the last enabled stage cannot be disabled.
            let cb = checkbox(ui, pal, enabled, !is_last_enabled);
            let cb = if is_last_enabled {
                cb.on_hover_text("At least one DPI stage must stay enabled")
            } else if !enabled {
                cb.on_hover_text("Enable this stage (also selects it)")
            } else {
                cb
            };
            if cb.clicked() {
                enable_clicked = true;
            }

            // Stage label.
            let label_color = if enabled { pal.text } else { pal.faint };
            ui.allocate_ui_with_layout(
                egui::vec2(50.0, 26.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(50.0);
                    ui.label(
                        RichText::new(format!("Stage {}", i + 1))
                            .size(12.5)
                            .color(label_color),
                    );
                },
            );

            // Slider + value + swatch (disabled while the stage is off).
            let fixed = 18.0 + 18.0 + 50.0 + 88.0 + 36.0 + 50.0 + 6.0 * 8.0;
            let slider_w = (row_width - fixed - 6.0).max(90.0);
            ui.add_enabled_ui(enabled, |ui| {
                if sensor.uses_paw3325_table() {
                    // Discrete 59-entry PAW3325 selector: one slider step per table entry.
                    let idx = PAW3325_DPI_TABLE
                        .iter()
                        .position(|&v| v == dpi)
                        .unwrap_or(0);
                    let mut idx_i = idx as i32;
                    let slider = egui::Slider::new(
                        &mut idx_i,
                        0..=(PAW3325_DPI_TABLE.len() as i32 - 1),
                    )
                    .step_by(1.0)
                    .show_value(false)
                    .custom_formatter(|v, _| {
                        let i = (v.round() as usize).min(PAW3325_DPI_TABLE.len() - 1);
                        format!("{} DPI", PAW3325_DPI_TABLE[i])
                    });
                    if ui.add_sized([slider_w, 24.0], slider).changed() {
                        let idx = idx_i.clamp(0, PAW3325_DPI_TABLE.len() as i32 - 1) as usize;
                        dpi = PAW3325_DPI_TABLE[idx];
                    }

                    let mut dpi_v = i32::from(dpi);
                    let drag = egui::DragValue::new(&mut dpi_v)
                        .range(i32::from(sensor.min_dpi())..=i32::from(sensor.max_dpi()))
                        .speed(100.0)
                        .max_decimals(0);
                    if ui.add_sized([84.0, 26.0], drag).changed() {
                        let clamped = dpi_v.clamp(
                            i32::from(sensor.min_dpi()),
                            i32::from(sensor.max_dpi()),
                        ) as u16;
                        dpi = sensor.snap_dpi(clamped);
                    }
                } else {
                    // PAW3395: 50..=26000 DPI in 50-DPI steps.
                    let mut dpi_i = dpi as i32;
                    let slider = egui::Slider::new(&mut dpi_i, 50..=26000)
                        .step_by(50.0)
                        .show_value(false);
                    if ui.add_sized([slider_w, 24.0], slider).changed() {
                        let clamped = dpi_i.clamp(50, 26000) as u16;
                        dpi = sensor.snap_dpi(clamped);
                    }

                    let mut dpi_v = dpi as i32;
                    let drag = egui::DragValue::new(&mut dpi_v)
                        .range(50..=26000)
                        .speed(50.0)
                        .max_decimals(0);
                    if ui.add_sized([84.0, 26.0], drag).changed() {
                        let clamped = dpi_v.clamp(50, 26000) as u16;
                        dpi = sensor.snap_dpi(clamped);
                    }
                }

                let mut arr = color.to_array();
                if ui.color_edit_button_srgb(&mut arr).changed() {
                    color = Rgb::from_array(arr);
                }
                ui.label(
                    RichText::new(color.to_hex())
                        .monospace()
                        .size(11.0)
                        .color(pal.muted),
                );
            });
        });

        if active_clicked {
            self.config.active_dpi_stage = i as u8;
            if !enabled {
                enabled = true;
            }
        }
        if enable_clicked {
            enabled = !enabled;
        }
        self.config.dpi_stages[i] = dpi;
        self.config.dpi_colors[i] = color;
        self.config.dpi_enabled[i] = enabled;

        if !enabled && self.config.active_dpi_stage == i as u8 {
            if let Some(next) = self.config.dpi_enabled.iter().position(|on| *on) {
                self.config.active_dpi_stage = next as u8;
            } else {
                // Defensive: the last enabled stage cannot be unchecked in the UI.
                self.config.dpi_enabled[i] = true;
            }
        }
    }

    // -----------------------------------------------------------------------
    // Lighting view
    // -----------------------------------------------------------------------

    fn view_lighting(&mut self, ui: &mut Ui, pal: &Palette) {
        // Effect card.
        section_card(
            ui,
            pal,
            "Lighting Effect",
            "The IN9 applies one effect at a time. Use the master switch or pick any of the ten verified modes.",
            |ui| {
                setting_row(
                    ui,
                    pal,
                    "Lighting Enabled",
                    "Master switch for all RGB lighting (Off = mode 0).",
                    220.0,
                    |ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut on = self.config.lighting.is_on();
                            if toggle(ui, pal, &mut on, true).changed() {
                                if on {
                                    let mode = self.last_non_off_mode;
                                    self.config.lighting.mode = if mode == LightingMode::Off {
                                        LightingMode::ColorfulStreaming
                                    } else {
                                        mode
                                    };
                                } else {
                                    if self.config.lighting.mode != LightingMode::Off {
                                        self.last_non_off_mode = self.config.lighting.mode;
                                    }
                                    self.config.lighting.mode = LightingMode::Off;
                                }
                            }
                        });
                    },
                );
                ui.add_space(12.0);
                hairline(ui, pal);
                ui.add_space(14.0);

                let gap = 8.0;
                let col_w = ((ui.available_width() - gap) / 2.0).floor().max(120.0);
                for chunk in LightingMode::ALL.chunks(2) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for mode in chunk {
                            let selected = self.config.lighting.mode == *mode;
                            let resp =
                                option_tile(ui, pal, mode.label(), selected, egui::vec2(col_w, 36.0));
                            if resp.clicked() && !selected {
                                self.config.lighting.mode = *mode;
                                if *mode != LightingMode::Off {
                                    self.last_non_off_mode = *mode;
                                }
                            }
                        }
                    });
                    ui.add_space(gap);
                }
            },
        );
        ui.add_space(14.0);

        // Parameters card.
        let mode = self.config.lighting.mode;
        let subtitle = if mode == LightingMode::Off {
            "Lighting is off. Turn it on or pick an effect above to adjust its parameters."
        } else {
            "Brightness and speed map to the IN9's four levels (sent as level + 1 nibbles)."
        };
        section_card(ui, pal, "Effect Parameters", subtitle, |ui| {
            if mode == LightingMode::Off {
                ui.label(
                    RichText::new(format!(
                        "Current effect: {} (mode {}).",
                        mode.label(),
                        mode.code()
                    ))
                    .size(12.5)
                    .color(pal.muted),
                );
                return;
            }

            // Brightness (UI 1..=4 -> protocol 0..=3).
            setting_row(
                ui,
                pal,
                "Brightness",
                "LED brightness level, 1 (dim) to 4 (bright).",
                220.0,
                |ui| {
                    let mut b = self.config.lighting.brightness;
                    if segmented(
                        ui,
                        pal,
                        220.0,
                        32.0,
                        &[(0u8, "1"), (1u8, "2"), (2u8, "3"), (3u8, "4")],
                        &mut b,
                    ) {
                        self.config.lighting.brightness = b;
                    }
                },
            );
            ui.add_space(12.0);
            hairline(ui, pal);
            ui.add_space(12.0);

            // Speed (UI 1..=4 -> protocol 0..=3).
            setting_row(
                ui,
                pal,
                "Speed",
                "Animation speed, 1 (slow) to 4 (fast).",
                220.0,
                |ui| {
                    let mut s = self.config.lighting.speed;
                    if segmented(
                        ui,
                        pal,
                        220.0,
                        32.0,
                        &[(0u8, "1"), (1u8, "2"), (2u8, "3"), (3u8, "4")],
                        &mut s,
                    ) {
                        self.config.lighting.speed = s;
                    }
                },
            );

            if mode.supports_direction() {
                ui.add_space(12.0);
                hairline(ui, pal);
                ui.add_space(12.0);
                setting_row(
                    ui,
                    pal,
                    "Direction",
                    "Flow direction for Colorful Streaming.",
                    220.0,
                    |ui| {
                        let mut d = self.config.lighting.direction;
                        if segmented(
                            ui,
                            pal,
                            220.0,
                            32.0,
                            &[(0u8, "Forward"), (1u8, "Reverse")],
                            &mut d,
                        ) {
                            self.config.lighting.direction = d;
                        }
                    },
                );
            }

            if mode.uses_colors() {
                ui.add_space(12.0);
                hairline(ui, pal);
                ui.add_space(14.0);
                self.lighting_colors_editor(ui, pal, mode);
            }
        });
    }

    fn lighting_colors_editor(&mut self, ui: &mut Ui, pal: &Palette, mode: LightingMode) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Colors").size(13.5).color(pal.text));
            match mode {
                LightingMode::Breathing => {
                    let count = self.config.lighting.breathing.colors.len();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let plus = paint_button(
                            ui,
                            pal,
                            "+",
                            BtnKind::Secondary,
                            count < 7,
                            egui::vec2(28.0, 24.0),
                        )
                        .on_disabled_hover_text("Breathing supports up to 7 colors");
                        if plus.clicked() {
                            let c = default_breath_color(count);
                            self.config.lighting.breathing.colors.push(c);
                        }
                        ui.label(
                            RichText::new(format!("{count} / 7"))
                                .size(12.0)
                                .color(pal.muted),
                        );
                        let minus = paint_button(
                            ui,
                            pal,
                            "-",
                            BtnKind::Secondary,
                            count > 1,
                            egui::vec2(28.0, 24.0),
                        )
                        .on_disabled_hover_text("Breathing needs at least 1 color");
                        if minus.clicked() {
                            self.config.lighting.breathing.colors.pop();
                        }
                    });
                }
                LightingMode::Steady => {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("Single color").size(11.5).color(pal.muted),
                        );
                    });
                }
                LightingMode::Flicker => {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("Alternates between two colors")
                                .size(11.5)
                                .color(pal.muted),
                        );
                    });
                }
                LightingMode::ColorfulSteady => {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("Seven fixed slots").size(11.5).color(pal.muted),
                        );
                    });
                }
                _ => {}
            }
        });
        ui.add_space(10.0);

        match mode {
            LightingMode::Breathing => {
                let colors = &mut self.config.lighting.breathing.colors;
                for (i, c) in colors.iter_mut().enumerate() {
                    color_row(ui, pal, &format!("Color {}", i + 1), c);
                }
                ui.add_space(2.0);
                ui.add(
                    Label::new(
                        RichText::new("Breathing cycles through 1 to 7 colors. Use + / - above to change how many.")
                            .size(11.5)
                            .color(pal.muted),
                    )
                    .wrap(),
                );
            }
            LightingMode::Steady => {
                color_row(ui, pal, "Color", &mut self.config.lighting.steady.color);
            }
            LightingMode::Flicker => {
                let [c0, c1] = &mut self.config.lighting.flicker.colors;
                color_row(ui, pal, "Color 1", c0);
                color_row(ui, pal, "Color 2", c1);
            }
            LightingMode::ColorfulSteady => {
                let colors = &mut self.config.lighting.colorful_steady.colors;
                for (i, c) in colors.iter_mut().enumerate() {
                    color_row(ui, pal, &format!("Slot {}", i + 1), c);
                }
            }
            _ => {}
        }
    }

    // -----------------------------------------------------------------------
    // Buttons view
    // -----------------------------------------------------------------------

    fn view_buttons(&mut self, ui: &mut Ui, pal: &Palette) {
        let has_left = self.config.buttons.has_left_click();
        if !has_left {
            Frame::new()
                .fill(pal.warning_bg)
                .stroke(Stroke::new(1.0_f32, pal.warning_border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("Left Click is not assigned")
                            .size(13.5)
                            .strong()
                            .color(pal.warning_fg),
                    );
                    ui.add_space(2.0);
                    ui.add(
                        Label::new(
                            RichText::new(
                                "At least one button must stay bound to Left Click. Saving and applying are disabled until you assign it again.",
                            )
                            .size(12.5)
                            .color(pal.text),
                        )
                        .wrap(),
                    );
                });
            ui.add_space(14.0);
        }

        section_card(
            ui,
            pal,
            "Button Bindings",
            "Choose an action for each physical button. Wire IDs follow the IN9 firmware layout: ID 3 is Backward and ID 4 is Forward.",
            |ui| {
                for wire_id in 0..BUTTON_COUNT as u8 {
                    self.button_row(ui, pal, wire_id);
                    if wire_id + 1 < BUTTON_COUNT as u8 {
                        ui.add_space(6.0);
                        hairline(ui, pal);
                        ui.add_space(6.0);
                    }
                }
            },
        );
        ui.add_space(14.0);

        // Compact reference of the wire order so the swap is explicit.
        section_card(
            ui,
            pal,
            "Wire Order",
            "The vendor tool swaps profile slots 3 and 4 before sending, so the mouse receives:",
            |ui| {
                for wire_id in 0..BUTTON_COUNT as u8 {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("ID {wire_id}"))
                                .monospace()
                                .size(11.5)
                                .color(pal.faint),
                        );
                        let name = button_name(wire_id);
                        ui.label(RichText::new(name).size(12.5).strong().color(pal.text));
                        let default_action = default_button_label(wire_id);
                        ui.label(
                            RichText::new(format!("default: {default_action}"))
                                .size(12.0)
                                .color(pal.muted),
                        );
                    });
                }
            },
        );
    }

    fn button_row(&mut self, ui: &mut Ui, pal: &Palette, wire_id: u8) {
        use crate::protocol::ButtonAction;

        let mut action = self
            .config
            .buttons
            .get(wire_id)
            .unwrap_or(ButtonAction::Disable);
        let name = BUTTON_LABELS
            .get(wire_id as usize)
            .copied()
            .unwrap_or("Button");

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;

            // Label column.
            ui.allocate_ui_with_layout(
                egui::vec2(80.0, 38.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_width(80.0);
                    ui.set_max_width(80.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(RichText::new(name).size(13.5).color(pal.text));
                    ui.label(
                        RichText::new(format!("ID {wire_id}"))
                            .monospace()
                            .size(10.5)
                            .color(pal.faint),
                    );
                },
            );

            // Action kind dropdown.
            let old_kind = ActionKind::of(action);
            let mut new_kind = old_kind;
            egui::ComboBox::from_id_salt(("button_kind", wire_id))
                .width(130.0)
                .height(320.0)
                .selected_text(old_kind.label())
                .show_ui(ui, |ui| {
                    for kind in ActionKind::ALL {
                        ui.selectable_value(&mut new_kind, kind, kind.label());
                    }
                });
            if new_kind != old_kind {
                action = new_kind.convert(action);
            }

            // Inline parameters.
            match action {
                ButtonAction::DpiLock(mut dpi) => {
                    let old = dpi;
                    egui::ComboBox::from_id_salt(("dpi_lock", wire_id))
                        .width(104.0)
                        .selected_text(format!("{dpi} DPI"))
                        .show_ui(ui, |ui| {
                            for value in (200..=1200).step_by(100) {
                                ui.selectable_value(&mut dpi, value, format!("{value} DPI"));
                            }
                        });
                    if dpi != old {
                        action = ButtonAction::DpiLock(dpi);
                    }
                }
                ButtonAction::FireKey {
                    mut interval,
                    mut count,
                } => {
                    let old = (interval, count);
                    let interval_resp = ui.add_sized(
                        [124.0, 26.0],
                        egui::DragValue::new(&mut interval)
                            .range(5..=255)
                            .speed(1.0)
                            .prefix("Interval ")
                            .suffix(" ms"),
                    );
                    let count_resp = ui.add_sized(
                        [96.0, 26.0],
                        egui::DragValue::new(&mut count)
                            .range(0..=255)
                            .speed(1.0)
                            .prefix("Loops "),
                    );
                    if interval_resp.changed() || count_resp.changed() {
                        action = ButtonAction::FireKey { interval, count };
                    }
                    let _ = old;
                }
                ButtonAction::Media(mut media) => {
                    let old = media;
                    egui::ComboBox::from_id_salt(("media_action", wire_id))
                        .width(170.0)
                        .selected_text(media.label())
                        .show_ui(ui, |ui| {
                            for m in MediaAction::ALL {
                                ui.selectable_value(&mut media, m, m.label());
                            }
                        });
                    if media != old {
                        action = ButtonAction::Media(media);
                    }
                }
                ButtonAction::Shortcut(mut shortcut) => {
                    let old = shortcut;
                    egui::ComboBox::from_id_salt(("shortcut_action", wire_id))
                        .width(220.0)
                        .height(320.0)
                        .selected_text(shortcut.label())
                        .show_ui(ui, |ui| {
                            for s in ShortcutAction::ALL {
                                ui.selectable_value(&mut shortcut, s, s.label());
                            }
                        });
                    if shortcut != old {
                        action = ButtonAction::Shortcut(shortcut);
                    }
                }
                _ => {}
            }
        });

        self.config.buttons.set(wire_id, action);
    }

    // -----------------------------------------------------------------------
    // Config view
    // -----------------------------------------------------------------------

    fn view_config(&mut self, ui: &mut Ui, pal: &Palette) {
        let can_save = self.config.validate().is_ok() && self.busy != Some(Busy::Applying);
        let file_exists = self.config_path.exists();

        section_card(
            ui,
            pal,
            "Configuration File",
            "Settings are stored locally as plain TOML. Nothing leaves this machine.",
            |ui| {
                Frame::new()
                    .fill(pal.card_alt)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(
                            Label::new(
                                RichText::new(self.config_path.display().to_string())
                                    .monospace()
                                    .size(12.0)
                                    .color(pal.text),
                            )
                            .wrap(),
                        );
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(format!(
                                "Shown as {} — override with --config <PATH>.",
                                display_path(&self.config_path)
                            ))
                            .size(11.0)
                            .color(pal.muted),
                        );
                    });

                ui.add_space(8.0);
                let (status, status_color) = if self.dirty {
                    (
                        "Unsaved changes — save to disk or apply to the mouse.".to_string(),
                        pal.warning_fg,
                    )
                } else if file_exists {
                    ("Saved on disk.".to_string(), pal.muted)
                } else {
                    (
                        "No file written yet — showing built-in factory defaults.".to_string(),
                        pal.muted,
                    )
                };
                ui.add(Label::new(RichText::new(status).size(11.5).color(status_color)).wrap());

                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                    let save = paint_button(
                        ui,
                        pal,
                        "Save to Disk",
                        BtnKind::Primary,
                        can_save,
                        egui::vec2(124.0, 34.0),
                    );
                    let save = if !can_save {
                        save.on_disabled_hover_text(
                            "Fix the highlighted problem (Left Click must stay assigned) before saving.",
                        )
                    } else {
                        save
                    };
                    if save.clicked() {
                        self.save_config();
                    }
                    if paint_button(
                        ui,
                        pal,
                        "Reload from Disk",
                        BtnKind::Outline,
                        self.busy.is_none(),
                        egui::vec2(140.0, 34.0),
                    )
                    .clicked()
                    {
                        self.reload_config();
                    }
                    if paint_button(
                        ui,
                        pal,
                        "Reset to Factory Defaults",
                        BtnKind::Outline,
                        true,
                        egui::vec2(188.0, 34.0),
                    )
                    .clicked()
                    {
                        self.restore_defaults();
                    }
                });
            },
        );
        ui.add_space(14.0);

        // Read-only TOML preview.
        let toml_text = self.config.to_toml();
        section_card(
            ui,
            pal,
            "TOML Preview",
            "Live, read-only view of what is written to config.toml.",
            |ui| {
                Frame::new()
                    .fill(pal.card_alt)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ScrollArea::both()
                            .id_salt("toml_preview_scroll")
                            .max_height(260.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.add(
                                    Label::new(
                                        RichText::new(&toml_text)
                                            .monospace()
                                            .size(11.5)
                                            .color(pal.text),
                                    )
                                    .selectable(true)
                                    .wrap_mode(TextWrapMode::Extend),
                                );
                            });
                    });
            },
        );
        ui.add_space(14.0);

        // CLI & udev quick reference.
        section_card(
            ui,
            pal,
            "CLI & udev Quick Reference",
            "Everything the GUI does is also available from the terminal, with --dry-run for a device-free preview.",
            |ui| {
                let entries: [(&str, &str); 9] = [
                    (
                        "sudo ./install-udev.sh",
                        "Install the udev rule (TAG+=\"uaccess\") for 248a:5b2e and 248a:5b2f, then reconnect the mouse.",
                    ),
                    (
                        "inphic-in9 status",
                        "Show connection mode, hidraw path, sensor chip, battery and charging state.",
                    ),
                    (
                        "inphic-in9 apply",
                        "Apply config.toml to the mouse (alias: --dry-run to print the 33-byte hex packets).",
                    ),
                    (
                        "inphic-in9 set-polling 1000",
                        "Set the polling rate: 125, 250, 500 or 1000 Hz.",
                    ),
                    (
                        "inphic-in9 set-dpi --active 3 --mask 3f 500 800 1200 1600 2500 2600",
                        "Set DPI stages (1–8 values, padded), enable mask and active stage.",
                    ),
                    (
                        "inphic-in9 set-light wave --brightness 2 --speed 3",
                        "Change the lighting effect; use 'off' to disable lighting. Add --colors ff0000,00ff00 for color modes.",
                    ),
                    (
                        "inphic-in9 set-lod 1",
                        "Set lift-off distance (1 or 2 mm). Also: set-debounce, set-powerdown, set-motion-wakeup.",
                    ),
                    (
                        "inphic-in9 set-button forward firekey:50:3",
                        "Rebind a button (0..5 or left/right/middle/backward/forward/dpi) to an action such as dpilock:800, media:play_pause, threeclick, dpi+, disable.",
                    ),
                    (
                        "inphic-in9 reset",
                        "Save factory defaults and apply them to the mouse.",
                    ),
                ];
                for (i, (cmd, desc)) in entries.iter().enumerate() {
                    Frame::new()
                        .fill(pal.card_alt)
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                Label::new(
                                    RichText::new(*cmd)
                                        .monospace()
                                        .size(11.5)
                                        .color(pal.text),
                                )
                                .selectable(true)
                                .wrap(),
                            );
                        });
                    ui.add_space(3.0);
                    ui.add(
                        Label::new(RichText::new(*desc).size(11.5).color(pal.muted)).wrap(),
                    );
                    if i + 1 < entries.len() {
                        ui.add_space(10.0);
                    }
                }
            },
        );
    }
}

impl eframe::App for In9App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let dark = self.theme == ThemeMode::Dark;
        let pal = palette(self.theme);
        if self.applied_theme != Some(self.theme) {
            apply_theme(ctx, &pal, dark);
            self.applied_theme = Some(self.theme);
        }

        self.drain_worker();

        // Expire old toasts.
        if let Some(t) = &self.toast {
            if t.at.elapsed() >= TOAST_TTL {
                self.toast = None;
            }
        }

        self.render_sidebar(ctx, &pal);
        self.render_main(ctx, &pal);

        // Keep animations/repaints ticking while a toast or worker is active.
        if let Some(t) = &self.toast {
            let elapsed = t.at.elapsed();
            if elapsed < TOAST_TTL {
                ctx.request_repaint_after(TOAST_TTL - elapsed);
            }
        }
        if self.busy.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

// ---------------------------------------------------------------------------
// Sidebar nav + banners + toast drawing
// ---------------------------------------------------------------------------

fn nav_button(ui: &mut Ui, pal: &Palette, label: &str, selected: bool) -> Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 36.0), Sense::click());
    let hovered = resp.hovered();
    let fill = if selected {
        if hovered {
            pal.accent_hover
        } else {
            pal.accent
        }
    } else if hovered {
        pal.hover
    } else {
        Color32::TRANSPARENT
    };
    let text_color = if selected { pal.on_accent } else { pal.text };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(6), fill);
    ui.painter().text(
        egui::pos2(rect.left() + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.5),
        text_color,
    );
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

fn draw_toast(ui: &mut Ui, pal: &Palette, toast: &Toast) {
    let (fg, bg, border, label) = match toast.kind {
        ToastKind::Success => (
            pal.success_fg,
            pal.success_bg,
            alpha(pal.success_fg, 90),
            "Success",
        ),
        ToastKind::Error => (pal.danger_fg, pal.danger_bg, pal.danger_border, "Error"),
        ToastKind::Info => (pal.info_fg, pal.accent_soft, alpha(pal.info_fg, 90), "Info"),
    };
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (dot_rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 16.0), Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.5, fg);
                ui.add(
                    Label::new(
                        RichText::new(format!("{label}: {}", toast.text))
                            .size(12.5)
                            .color(fg),
                    )
                    .wrap(),
                );
            });
        });
}

fn draw_permission_banner(ui: &mut Ui, pal: &Palette, path: &str, retry: &mut bool) {
    Frame::new()
        .fill(pal.warning_bg)
        .stroke(Stroke::new(1.0_f32, pal.warning_border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Permission required to open the mouse")
                    .size(14.0)
                    .strong()
                    .color(pal.warning_fg),
            );
            ui.add_space(3.0);
            ui.add(
                Label::new(
                    RichText::new(format!(
                        "{path} exists but your user cannot open it. Run this once from the project directory, then reconnect the mouse:"
                    ))
                    .size(12.5)
                    .color(pal.text),
                )
                .wrap(),
            );
            ui.add_space(8.0);
            Frame::new()
                .fill(pal.card)
                .stroke(Stroke::new(1.0_f32, pal.warning_border))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(Margin::symmetric(9, 5))
                .show(ui, |ui| {
                    ui.add(
                        Label::new(
                            RichText::new("sudo ./install-udev.sh")
                                .monospace()
                                .size(12.5)
                                .color(pal.text),
                        )
                        .selectable(true),
                    );
                });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if paint_button(ui, pal, "Retry", BtnKind::Outline, true, egui::vec2(84.0, 30.0))
                    .clicked()
                {
                    *retry = true;
                }
                ui.add(
                    Label::new(
                        RichText::new(
                            "The udev rule uses TAG+=\"uaccess\" for 248a:5b2e (wired) and 248a:5b2f (wireless).",
                        )
                        .size(11.5)
                        .color(pal.muted),
                    )
                    .wrap(),
                );
            });
        });
}

fn draw_disconnected_banner(ui: &mut Ui, pal: &Palette, retry: &mut bool) {
    Frame::new()
        .fill(pal.card)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let (dot_rect, _) =
                    ui.allocate_exact_size(egui::vec2(8.0, 20.0), Sense::hover());
                ui.painter()
                    .circle_filled(dot_rect.center(), 3.5, pal.muted);
                ui.add(
                    Label::new(
                        RichText::new(
                            "No Inphic IN9 detected. Connect it over USB (248a:5b2e) or the 2.4 GHz dongle (248a:5b2f), then refresh. You can still edit and save settings offline.",
                        )
                        .size(12.5)
                        .color(pal.muted),
                    )
                    .wrap(),
                );
            });
            ui.add_space(8.0);
            if paint_button(ui, pal, "Refresh", BtnKind::Outline, true, egui::vec2(96.0, 30.0))
                .clicked()
            {
                *retry = true;
            }
        });
}

fn default_button_label(wire_id: u8) -> &'static str {
    let defaults = ButtonsConfig::default();
    let action = defaults.get(wire_id).unwrap_or(crate::protocol::ButtonAction::Disable);
    match action {
        crate::protocol::ButtonAction::LeftClick => "Left Click",
        crate::protocol::ButtonAction::RightClick => "Right Click",
        crate::protocol::ButtonAction::MiddleClick => "Middle Click",
        crate::protocol::ButtonAction::Backward => "Backward",
        crate::protocol::ButtonAction::Forward => "Forward",
        crate::protocol::ButtonAction::DpiLoop => "DPI Loop",
        _ => "Custom",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palettes_are_distinct_and_accent_is_calm_blue() {
        let dark = palette(ThemeMode::Dark);
        let light = palette(ThemeMode::Light);
        assert_eq!(dark.accent, rgb(0x3B82F6));
        assert_eq!(light.accent, rgb(0x3B82F6));
        assert_ne!(dark.bg, light.bg);
        assert_ne!(dark.card, light.card);
        assert_ne!(dark.text, light.text);
        assert_eq!(dark.on_accent, rgb(0xFFFFFF));
        assert_eq!(light.on_accent, rgb(0xFFFFFF));
    }

    #[test]
    fn action_kind_round_trips_through_convert() {
        use crate::protocol::ButtonAction;
        let actions = [
            ButtonAction::LeftClick,
            ButtonAction::RightClick,
            ButtonAction::MiddleClick,
            ButtonAction::Backward,
            ButtonAction::Forward,
            ButtonAction::DpiLoop,
            ButtonAction::DpiPlus,
            ButtonAction::DpiMinus,
            ButtonAction::DpiLock(600),
            ButtonAction::ThreeClick,
            ButtonAction::FireKey { interval: 80, count: 9 },
            ButtonAction::SwitchEffect,
            ButtonAction::Media(MediaAction::Mute),
            ButtonAction::Shortcut(ShortcutAction::Save),
            ButtonAction::Disable,
        ];
        for action in actions {
            let kind = ActionKind::of(action);
            assert_eq!(kind.convert(action), action, "{action:?}");
        }
        // Switching to parameterised kinds picks sensible defaults.
        assert_eq!(
            ActionKind::DpiLock.convert(ButtonAction::Disable),
            ButtonAction::DpiLock(800)
        );
        assert_eq!(
            ActionKind::FireKey.convert(ButtonAction::Disable),
            ButtonAction::FireKey { interval: 50, count: 3 }
        );
        // Parameterised values survive when the same kind is re-selected.
        assert_eq!(
            ActionKind::DpiLock.convert(ButtonAction::DpiLock(300)),
            ButtonAction::DpiLock(300)
        );
    }

    #[test]
    fn breathing_default_palette_is_valid() {
        for i in 0..12 {
            let c = default_breath_color(i);
            let _ = c.to_hex();
        }
    }

    #[test]
    fn embedded_mouse_png_decodes_and_crops_to_content() {
        let decoded = image::load_from_memory(MOUSE_PNG).unwrap().to_rgba8();
        assert_eq!((decoded.width(), decoded.height()), (800, 800));
        // Transparent corners, opaque pixels in the middle.
        assert_eq!(decoded.get_pixel(0, 0)[3], 0);
        assert!(decoded.enumerate_pixels().any(|(_, _, p)| p[3] > 200));
    }
}
