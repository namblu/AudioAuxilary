//! Native desktop window for Audio Auxilary (egui / eframe).
//!
//! The layout mirrors the browser receiver: dark glass cards, a gradient
//! accent, a live output meter, a scannable QR code and inline setup controls.

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Response,
    RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2,
};

use crate::audio::DeviceInfo;
use crate::config::SourceKind;
use crate::engine::Engine;
use crate::events::Snapshot;
use crate::qr;
use crate::util::{format_uptime, now_ms};
use crate::{APP_NAME, QUALITY_PRESETS, VERSION};

// ---------- Palette ----------

const BG: Color32 = Color32::from_rgb(0x06, 0x0A, 0x17);
const CARD: Color32 = Color32::from_rgb(0x0E, 0x17, 0x2E);
const CARD_HI: Color32 = Color32::from_rgb(0x13, 0x1E, 0x3B);
const FIELD: Color32 = Color32::from_rgb(0x0A, 0x11, 0x24);
const STROKE: Color32 = Color32::from_rgb(0x21, 0x2E, 0x50);
const STROKE_SOFT: Color32 = Color32::from_rgb(0x1A, 0x25, 0x42);
const TEXT: Color32 = Color32::from_rgb(0xF2, 0xF5, 0xFF);
const MUTED: Color32 = Color32::from_rgb(0xA2, 0xB0, 0xD0);
const MUTED_DIM: Color32 = Color32::from_rgb(0x74, 0x85, 0xAB);
const ACCENT: Color32 = Color32::from_rgb(0x6C, 0x5C, 0xFF);
const ACCENT_HOVER: Color32 = Color32::from_rgb(0x80, 0x72, 0xFF);
const VIOLET: Color32 = Color32::from_rgb(0xA4, 0x8F, 0xFF);
const BLUE: Color32 = Color32::from_rgb(0x5B, 0xA8, 0xFF);
const CYAN: Color32 = Color32::from_rgb(0x3F, 0xDD, 0xF4);
const GREEN: Color32 = Color32::from_rgb(0x3D, 0xE3, 0xA3);
const AMBER: Color32 = Color32::from_rgb(0xFF, 0xB4, 0x54);
const RED: Color32 = Color32::from_rgb(0xFF, 0x6B, 0x81);

const CARD_RADIUS: u8 = 22;
const CARD_PAD: f32 = 24.0;
const CARD_GAP: f32 = 18.0;
const HERO_H: f32 = 356.0;
const METER_BARS: usize = 58;

fn display_family() -> FontFamily {
    FontFamily::Name("display".into())
}

fn display_font(size: f32) -> FontId {
    FontId::new(size, display_family())
}

fn body_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

fn rgba(rgb: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(rgb.r(), rgb.g(), rgb.b(), alpha)
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

// ---------- Actions emitted while painting ----------

enum Action {
    Start,
    Stop,
    SetSource(SourceKind),
    SetDevice(Option<String>),
    SetQuality(u32),
    ApplyPort(u16),
    SetLegacyUdp(bool),
    Copy(String, String),
    Open(String),
}

#[derive(Clone)]
struct Toast {
    text: String,
    error: bool,
    expires: Instant,
}

struct QrCache {
    data: String,
    width: usize,
    modules: Vec<bool>,
}

// ---------- Buttons and chips ----------

#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonKind {
    Primary,
    Stop,
    Outline,
}

struct ButtonSpec<'a> {
    label: &'a str,
    kind: ButtonKind,
    icon: Option<IconKind>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IconKind {
    Play,
    Stop,
}

fn paint_button(ui: &mut Ui, spec: ButtonSpec<'_>, size: Vec2, enabled: bool) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();

    let (fill, stroke, text_color, icon_color) = match spec.kind {
        ButtonKind::Primary => (
            if hovered { ACCENT_HOVER } else { ACCENT },
            rgba(Color32::WHITE, 52),
            Color32::WHITE,
            Color32::WHITE,
        ),
        ButtonKind::Stop => {
            let base = Color32::from_rgb(0x3A, 0x17, 0x27);
            let hi = Color32::from_rgb(0x4C, 0x1D, 0x32);
            (
                if hovered { hi } else { base },
                rgba(RED, 120),
                Color32::from_rgb(0xFF, 0xD9, 0xDF),
                Color32::from_rgb(0xFF, 0x93, 0xA3),
            )
        }
        ButtonKind::Outline => (
            if hovered {
                Color32::from_rgb(0x22, 0x30, 0x56)
            } else {
                CARD_HI
            },
            if hovered {
                Color32::from_rgb(0x46, 0x5A, 0x8E)
            } else {
                STROKE
            },
            if enabled { TEXT } else { MUTED_DIM },
            if enabled { TEXT } else { MUTED_DIM },
        ),
    };

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let rect = if pressed {
            rect.translate(Vec2::new(0.0, 1.0))
        } else {
            rect
        };
        let radius = CornerRadius::same((size.y * 0.32).min(16.0) as u8);

        if spec.kind == ButtonKind::Primary {
            // Soft colour halo below the primary action.
            painter.rect_filled(
                rect.translate(Vec2::new(0.0, 4.0)).expand(1.0),
                radius,
                rgba(ACCENT, 46),
            );
        }
        painter.rect_filled(rect, radius, fill);
        painter.rect_stroke(rect, radius, Stroke::new(1.0, stroke), StrokeKind::Inside);

        let font = display_font(if size.y >= 46.0 { 15.5 } else { 13.5 });
        let text_width = spec.label.chars().count() as f32 * font.size * 0.57;
        let icon_slot = if spec.icon.is_some() { 20.0 } else { 0.0 };
        let total = text_width + icon_slot;
        let start_x = rect.center().x - total * 0.5;

        if let Some(icon) = spec.icon {
            let cx = start_x + 6.0;
            let cy = rect.center().y;
            match icon {
                IconKind::Play => {
                    let points = vec![
                        Pos2::new(cx - 3.5, cy - 6.0),
                        Pos2::new(cx + 6.5, cy),
                        Pos2::new(cx - 3.5, cy + 6.0),
                    ];
                    painter.add(egui::Shape::convex_polygon(
                        points,
                        icon_color,
                        Stroke::NONE,
                    ));
                }
                IconKind::Stop => {
                    let sq = Rect::from_center_size(Pos2::new(cx, cy), Vec2::splat(10.0));
                    painter.rect_filled(sq, CornerRadius::same(3), icon_color);
                }
            }
        }

        painter.text(
            Pos2::new(start_x + icon_slot, rect.center().y),
            Align2::LEFT_CENTER,
            spec.label,
            font,
            text_color,
        );
    }

    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

fn chip(
    ui: &mut Ui,
    size: Vec2,
    title: &str,
    subtitle: Option<&str>,
    selected: bool,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let hovered = enabled && response.hovered();

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let radius = CornerRadius::same(12);
        let (fill, stroke, title_color, sub_color) = if selected {
            (
                Color32::from_rgb(0x30, 0x2B, 0x82),
                Color32::from_rgb(0x7C, 0x6C, 0xFF),
                Color32::WHITE,
                Color32::from_rgb(0xC9, 0xC2, 0xFF),
            )
        } else {
            (
                if hovered {
                    Color32::from_rgb(0x17, 0x23, 0x42)
                } else {
                    FIELD
                },
                if hovered {
                    Color32::from_rgb(0x35, 0x46, 0x74)
                } else {
                    STROKE_SOFT
                },
                if enabled {
                    Color32::from_rgb(0xD3, 0xDD, 0xF6)
                } else {
                    MUTED_DIM
                },
                MUTED_DIM,
            )
        };
        painter.rect_filled(rect, radius, fill);
        painter.rect_stroke(rect, radius, Stroke::new(1.0, stroke), StrokeKind::Inside);

        let center = rect.center();
        if let Some(sub) = subtitle {
            painter.text(
                Pos2::new(center.x, center.y - 8.0),
                Align2::CENTER_CENTER,
                title,
                display_font(12.5),
                title_color,
            );
            painter.text(
                Pos2::new(center.x, center.y + 9.0),
                Align2::CENTER_CENTER,
                sub,
                body_font(10.0),
                sub_color,
            );
        } else {
            painter.text(
                center,
                Align2::CENTER_CENTER,
                title,
                display_font(12.5),
                title_color,
            );
        }
    }

    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, STROKE))
        .corner_radius(CornerRadius::same(CARD_RADIUS))
        .inner_margin(egui::Margin::same(CARD_PAD as i8))
}

fn eyebrow(ui: &mut Ui, text: &str, color: Color32) {
    ui.label(
        RichText::new(text)
            .font(body_font(10.5))
            .color(color)
            .strong(),
    );
}

fn stat_tile(ui: &mut Ui, width: f32, label: &str, value: &str, meta: &str, value_color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 48.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    p.text(
        Pos2::new(rect.left(), rect.top() + 6.0),
        Align2::LEFT_CENTER,
        label,
        body_font(9.5),
        MUTED_DIM,
    );
    p.text(
        Pos2::new(rect.left(), rect.top() + 25.0),
        Align2::LEFT_CENTER,
        value,
        display_font(17.0),
        value_color,
    );
    p.text(
        Pos2::new(rect.left(), rect.top() + 41.0),
        Align2::LEFT_CENTER,
        meta,
        body_font(10.0),
        MUTED_DIM,
    );
}

// ---------- App ----------

pub struct RelayApp {
    engine: Arc<Engine>,
    snapshot: Snapshot,
    devices: Vec<DeviceInfo>,
    devices_for: Option<SourceKind>,
    devices_error: Option<String>,
    port_text: String,
    port_text_for: u16,
    icon: Option<TextureHandle>,
    meter: Vec<f32>,
    meter_amp: f32,
    meter_phase: f32,
    qr_cache: Option<QrCache>,
    toast: Option<Toast>,
}

impl RelayApp {
    pub fn new(cc: &eframe::CreationContext<'_>, engine: Arc<Engine>) -> Self {
        install_fonts(&cc.egui_ctx);
        install_style(&cc.egui_ctx);

        let icon_image = egui::ColorImage::from_rgba_unmultiplied(
            [128, 128],
            &include_bytes!("../assets/icon-128.rgba")[..],
        );
        let icon = Some(cc.egui_ctx.load_texture(
            "aa-icon",
            icon_image,
            egui::TextureOptions::LINEAR,
        ));

        let snapshot = engine.snapshot();
        let port_text = snapshot.port.to_string();
        Self {
            engine,
            snapshot,
            devices: Vec::new(),
            devices_for: None,
            devices_error: None,
            port_text,
            port_text_for: 0,
            icon,
            meter: vec![0.0; METER_BARS],
            meter_amp: 0.0,
            meter_phase: 0.0,
            qr_cache: None,
            toast: None,
        }
    }

    fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            error,
            expires: Instant::now() + Duration::from_millis(if error { 5200 } else { 2800 }),
        });
    }

    fn reload_devices(&mut self, kind: SourceKind) {
        self.devices_for = Some(kind);
        match self.engine.devices(kind) {
            Ok(list) => {
                self.devices = list;
                self.devices_error = None;
            }
            Err(e) => {
                self.devices = Vec::new();
                self.devices_error = Some(e);
            }
        }
    }

    fn refresh(&mut self) {
        let snap = self.engine.snapshot();
        if self.devices_for != Some(snap.settings.source) {
            self.reload_devices(snap.settings.source);
        }
        if snap.port != self.port_text_for {
            self.port_text_for = snap.port;
            self.port_text = snap.port.to_string();
        }

        // Output meter: map RMS to a 0..1 amplitude and animate the bars.
        let target = if snap.active {
            let rms = snap.level_rms.max(1e-6);
            ((rms.log10() + 3.0) / 3.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let blend = if target > self.meter_amp { 0.32 } else { 0.14 };
        self.meter_amp += (target - self.meter_amp) * blend;
        let speed = 0.055 + self.meter_amp * 0.13;
        self.meter_phase += speed;
        if self.meter_phase > std::f32::consts::TAU * 100.0 {
            self.meter_phase -= std::f32::consts::TAU * 100.0;
        }
        for (i, bar) in self.meter.iter_mut().enumerate() {
            let fi = i as f32;
            let wave = 0.30
                + 0.48 * (fi * 0.47 + self.meter_phase).sin().abs()
                + 0.22 * (fi * 0.19 - self.meter_phase * 0.63 + 1.3).sin().abs();
            let envelope =
                0.55 + 0.45 * ((fi / (METER_BARS as f32 - 1.0)) * std::f32::consts::PI).sin();
            let idle = 0.035 + 0.02 * (fi * 0.35 + self.meter_phase * 0.55).sin().abs();
            let target_bar = (self.meter_amp * wave * envelope).max(idle).clamp(0.0, 1.0);
            let k = if target_bar > *bar { 0.42 } else { 0.16 };
            *bar += (target_bar - *bar) * k;
        }

        self.snapshot = snap;
    }

    fn handle_actions(&mut self, ctx: &egui::Context, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Start => match self.engine.start_stream() {
                    Ok(info) => {
                        let label = format!(
                            "Broadcasting {} · {} kbps. Share the link or QR code to listen.",
                            info.source_label, info.bitrate_kbps
                        );
                        self.toast(label, false);
                    }
                    Err(e) => self.toast(e, true),
                },
                Action::Stop => {
                    self.engine.stop_stream();
                    self.toast("Stream stopped.", false);
                }
                Action::SetSource(kind) => {
                    if kind != self.snapshot.settings.source {
                        let mut next = self.engine.settings();
                        next.source = kind;
                        next.device_id = None;
                        match self.engine.apply_settings(next) {
                            Ok(()) => {
                                let was_active = self.snapshot.active;
                                if was_active {
                                    self.toast(
                                        format!("Switched source to {}.", kind.label()),
                                        false,
                                    );
                                }
                                self.reload_devices(kind);
                            }
                            Err(e) => self.toast(format!("Could not switch source: {e}"), true),
                        }
                    }
                }
                Action::SetDevice(choice) => {
                    if choice != self.snapshot.settings.device_id {
                        match self.engine.select_device(choice) {
                            Ok(()) => {
                                if self.snapshot.active {
                                    self.toast("Switched device — broadcast restarted.", false);
                                }
                            }
                            Err(e) => self.toast(e, true),
                        }
                    }
                }
                Action::SetQuality(kbps) => {
                    if kbps != self.snapshot.settings.bitrate_kbps {
                        let mut next = self.engine.settings();
                        next.bitrate_kbps = kbps;
                        match self.engine.apply_settings(next) {
                            Ok(()) => {
                                if self.snapshot.active {
                                    self.toast(format!("Quality changed to {kbps} kbps."), false);
                                }
                            }
                            Err(e) => self.toast(e, true),
                        }
                    }
                }
                Action::ApplyPort(port) => {
                    if port == 0 {
                        self.toast("Port must be between 1 and 65535.", true);
                        self.port_text = self.snapshot.port.to_string();
                    } else if port != self.snapshot.port {
                        let mut next = self.engine.settings();
                        next.port = port;
                        match self.engine.apply_settings(next) {
                            Ok(()) => self.toast(
                                format!("Server moved to port {port}. Share the new address."),
                                false,
                            ),
                            Err(e) => {
                                self.port_text = self.snapshot.port.to_string();
                                self.toast(e, true);
                            }
                        }
                    }
                }
                Action::SetLegacyUdp(enabled) => {
                    if enabled != self.snapshot.settings.legacy_udp {
                        let mut next = self.engine.settings();
                        next.legacy_udp = enabled;
                        match self.engine.apply_settings(next) {
                            Ok(()) => {
                                let msg = if enabled {
                                    "PCstream UDP bridge enabled — the original Android app can now connect."
                                } else {
                                    "PCstream UDP bridge disabled."
                                };
                                self.toast(msg, false);
                            }
                            Err(e) => self.toast(e, true),
                        }
                    }
                }
                Action::Copy(text, label) => {
                    ctx.copy_text(text);
                    self.toast(format!("{label} copied to clipboard."), false);
                }
                Action::Open(url) => {
                    ctx.open_url(egui::OpenUrl::new_tab(url));
                }
            }
        }
    }

    // ---------- Update loop ----------

    fn page(
        &mut self,
        ui: &mut Ui,
        snap: &Snapshot,
        icon: Option<&TextureHandle>,
        actions: &mut Vec<Action>,
    ) {
        let full_width = ui.available_width();
        let content_width = (full_width - 48.0).clamp(720.0, 1180.0);
        let side = ((full_width - content_width) * 0.5).max(16.0);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(side);
            ui.vertical(|ui| {
                ui.set_width(content_width);
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);

                self.paint_header(ui, snap, icon);
                ui.add_space(8.0);
                self.paint_hero_row(ui, snap, actions);
                self.paint_settings(ui, snap, actions);
                self.paint_listeners(ui, snap);
                self.paint_footer(ui);
            });
            ui.add_space(side);
        });
    }

    fn paint_header(&mut self, ui: &mut Ui, snap: &Snapshot, icon: Option<&TextureHandle>) {
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), 54.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                if let Some(tex) = icon {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(46.0), Sense::hover());
                    ui.painter().image(
                        tex.id(),
                        rect,
                        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    ui.add_space(4.0);
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(RichText::new(APP_NAME).font(display_font(21.0)).color(TEXT));
                    ui.label(
                        RichText::new("WIRELESS AUDIO RELAY  ·  LOCAL NETWORK")
                            .font(body_font(9.5))
                            .color(MUTED_DIM)
                            .strong(),
                    );
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let active = snap.active;
                    let (label, dot, fill, stroke, text_color) = if active {
                        (
                            "LIVE",
                            GREEN,
                            rgba(GREEN, 24),
                            rgba(GREEN, 92),
                            Color32::from_rgb(0xD9, 0xFF, 0xF1),
                        )
                    } else {
                        (
                            "READY",
                            VIOLET,
                            rgba(ACCENT, 30),
                            rgba(ACCENT, 100),
                            Color32::from_rgb(0xDC, 0xD6, 0xFF),
                        )
                    };
                    let (pill_rect, _) =
                        ui.allocate_exact_size(Vec2::new(98.0, 32.0), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(pill_rect, CornerRadius::same(16), fill);
                    p.rect_stroke(
                        pill_rect,
                        CornerRadius::same(16),
                        Stroke::new(1.0, stroke),
                        StrokeKind::Inside,
                    );
                    let dot_pos = Pos2::new(pill_rect.left() + 17.0, pill_rect.center().y);
                    p.circle_filled(dot_pos, 4.0, dot);
                    p.circle_filled(dot_pos, 7.0, rgba(dot, 34));
                    p.text(
                        Pos2::new(pill_rect.left() + 30.0, pill_rect.center().y),
                        Align2::LEFT_CENTER,
                        label,
                        display_font(11.5),
                        text_color,
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!("Port {}", snap.port))
                            .font(body_font(11.5))
                            .color(MUTED_DIM),
                    );
                });
            },
        );
    }

    fn paint_hero_row(&mut self, ui: &mut Ui, snap: &Snapshot, actions: &mut Vec<Action>) {
        let total = ui.available_width();
        let left_w = ((total - CARD_GAP) * 0.545).floor();
        let right_w = total - CARD_GAP - left_w;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(CARD_GAP, 0.0);
            self.paint_stream_card(ui, left_w, snap, actions);
            self.paint_connect_card(ui, right_w, snap, actions);
        });
    }

    fn paint_stream_card(
        &mut self,
        ui: &mut Ui,
        width: f32,
        snap: &Snapshot,
        actions: &mut Vec<Action>,
    ) {
        ui.allocate_ui_with_layout(Vec2::new(width, HERO_H), Layout::top_down(Align::Min), |ui| {
            card_frame().show(ui, |ui| {
                ui.set_width(width - 2.0 * CARD_PAD);
                ui.set_min_height(HERO_H - 2.0 * CARD_PAD);
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 5.0);

                let active = snap.active;
                ui.horizontal(|ui| {
                    eyebrow(ui, "BROADCAST", VIOLET);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (status, color) = if active {
                            ("●  On air", GREEN)
                        } else {
                            ("○  Off air", MUTED_DIM)
                        };
                        ui.label(RichText::new(status).font(body_font(11.0)).color(color).strong());
                    });
                });

                let title = if active { "You're live." } else { "Stream your PC's sound." };
                ui.label(RichText::new(title).font(display_font(26.0)).color(TEXT));

                let subtitle = if active {
                    let s = snap.stream.as_ref().expect("active stream has info");
                    format!(
                        "Streaming {} from {}. Anyone on your Wi-Fi can tune in right now.",
                        s.source_label, s.device_name
                    )
                } else {
                    "Share system audio or your microphone with any phone, tablet or laptop on your Wi-Fi. Low latency, nothing leaves your network.".to_string()
                };
                ui.add(egui::Label::new(RichText::new(subtitle).font(body_font(12.5)).color(MUTED)).wrap());

                ui.add_space(2.0);
                self.paint_meter(ui, width - 2.0 * CARD_PAD, 62.0, active);

                ui.add_space(2.0);
                let (btn_label, kind, icon) = if active {
                    ("Stop streaming", ButtonKind::Stop, Some(IconKind::Stop))
                } else {
                    ("Start streaming", ButtonKind::Primary, Some(IconKind::Play))
                };
                let response = paint_button(
                    ui,
                    ButtonSpec { label: btn_label, kind, icon },
                    Vec2::new(196.0, 46.0),
                    true,
                );
                if response.clicked() {
                    actions.push(if active { Action::Stop } else { Action::Start });
                }
                ui.add_space(4.0);

                if let Some(err) = &snap.last_error {
                    ui.add(egui::Label::new(RichText::new(truncate(err, 110)).font(body_font(11.0)).color(RED)).wrap());
                } else if active {
                    let target = snap.stream.as_ref().map(|s| s.bitrate_kbps).unwrap_or(snap.settings.bitrate_kbps);
                    ui.label(
                        RichText::new(format!("Encoding Opus · 48 kHz stereo · {} kbps target", target))
                            .font(body_font(11.0))
                            .color(MUTED_DIM),
                    );
                } else {
                    ui.label(
                        RichText::new("No audio is being sent until you start streaming.")
                            .font(body_font(11.0))
                            .color(MUTED_DIM),
                    );
                }

                ui.add_space(4.0);
                let col_w = (width - 2.0 * CARD_PAD) / 4.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let listeners = snap.listeners.len();
                    stat_tile(
                        ui,
                        col_w,
                        "LISTENERS",
                        &listeners.to_string(),
                        if active { "connected" } else { "waiting" },
                        if active && listeners > 0 { CYAN } else { TEXT },
                    );
                    stat_tile(ui, col_w, "SENT", &format_bytes(snap.bytes), &format!("{} frames", snap.frames), TEXT);
                    let bitrate = if active && snap.measured_kbps >= 1.0 {
                        format!("{:.0} kbps", snap.measured_kbps)
                    } else if active {
                        format!("{} kbps", snap.settings.bitrate_kbps)
                    } else {
                        "—".to_string()
                    };
                    stat_tile(ui, col_w, "BITRATE", &bitrate, "measured output", if active { BLUE } else { MUTED_DIM });
                    let uptime = snap
                        .stream
                        .as_ref()
                        .map(|s| format_uptime(now_ms().saturating_sub(s.started_at_ms) / 1000))
                        .unwrap_or_else(|| "—".to_string());
                    stat_tile(ui, col_w, "UPTIME", &uptime, "this session", TEXT);
                });
            });
        });
    }

    fn paint_meter(&mut self, ui: &mut Ui, width: f32, height: f32, active: bool) {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let p = ui.painter();
        let radius = CornerRadius::same(14);
        p.rect_filled(rect, radius, FIELD);
        p.rect_stroke(
            rect,
            radius,
            Stroke::new(1.0, STROKE_SOFT),
            StrokeKind::Inside,
        );

        let inner = rect.shrink2(Vec2::new(14.0, 10.0));
        let center_y = inner.center().y;
        let bar_pitch = inner.width() / METER_BARS as f32;
        let bar_w = (bar_pitch * 0.56).clamp(2.0, 5.0);
        let max_h = inner.height() * 0.5 - 1.5;

        // Center guide line.
        p.line_segment(
            [
                Pos2::new(inner.left(), center_y),
                Pos2::new(inner.right(), center_y),
            ],
            Stroke::new(1.0, rgba(Color32::WHITE, 10)),
        );

        for (i, level) in self.meter.iter().enumerate() {
            let x = inner.left() + (i as f32 + 0.5) * bar_pitch;
            let t = i as f32 / (METER_BARS as f32 - 1.0);
            let color = lerp_color(VIOLET, CYAN, (t * 1.15).min(1.0));
            let color = if t > 0.55 && t < 0.8 {
                lerp_color(VIOLET, BLUE, (t - 0.55) / 0.25)
            } else {
                color
            };
            let h = (level * max_h).max(1.5);
            let alpha = if active { 235 } else { 110 };
            let fill = rgba(color, alpha);
            let top = Rect::from_min_max(
                Pos2::new(x - bar_w * 0.5, center_y - h),
                Pos2::new(x + bar_w * 0.5, center_y - 1.0),
            );
            let bottom = Rect::from_min_max(
                Pos2::new(x - bar_w * 0.5, center_y + 1.0),
                Pos2::new(x + bar_w * 0.5, center_y + h),
            );
            p.rect_filled(top, CornerRadius::same(2), fill);
            p.rect_filled(bottom, CornerRadius::same(2), fill);
        }
    }

    fn paint_connect_card(
        &mut self,
        ui: &mut Ui,
        width: f32,
        snap: &Snapshot,
        actions: &mut Vec<Action>,
    ) {
        ui.allocate_ui_with_layout(
            Vec2::new(width, HERO_H),
            Layout::top_down(Align::Min),
            |ui| {
                card_frame().show(ui, |ui| {
                    let inner_w = width - 2.0 * CARD_PAD;
                    ui.set_width(inner_w);
                    ui.set_min_height(HERO_H - 2.0 * CARD_PAD);
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 5.0);

                    eyebrow(ui, "LISTEN ANYWHERE", CYAN);
                    ui.label(
                        RichText::new("Scan to tune in.")
                            .font(display_font(24.0))
                            .color(TEXT),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "Open this address on any device connected to the same Wi-Fi.",
                            )
                            .font(body_font(12.0))
                            .color(MUTED),
                        )
                        .wrap(),
                    );
                    ui.add_space(2.0);

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 16.0;
                        let qr_size = 152.0;
                        let (qr_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(qr_size), Sense::hover());
                        self.paint_qr(ui, qr_rect, &snap.primary_url);

                        let col_w = inner_w - qr_size - 16.0;
                        ui.allocate_ui_with_layout(
                            Vec2::new(col_w, qr_size),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_width(col_w);
                                ui.spacing_mut().item_spacing = Vec2::new(8.0, 5.0);
                                ui.add_space(4.0);
                                eyebrow(ui, "PRIMARY ADDRESS", MUTED_DIM);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&snap.primary_url)
                                            .font(display_font(15.0))
                                            .color(TEXT),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    let copy_clicked = paint_button(
                                        ui,
                                        ButtonSpec {
                                            label: "Copy link",
                                            kind: ButtonKind::Primary,
                                            icon: None,
                                        },
                                        Vec2::new(104.0, 36.0),
                                        true,
                                    )
                                    .clicked();
                                    if copy_clicked {
                                        actions.push(Action::Copy(
                                            snap.primary_url.clone(),
                                            "Primary link".into(),
                                        ));
                                    }
                                    let open_clicked = paint_button(
                                        ui,
                                        ButtonSpec {
                                            label: "Open",
                                            kind: ButtonKind::Outline,
                                            icon: None,
                                        },
                                        Vec2::new(74.0, 36.0),
                                        true,
                                    )
                                    .clicked();
                                    if open_clicked {
                                        actions.push(Action::Open(snap.primary_url.clone()));
                                    }
                                });
                                ui.add_space(2.0);
                                let local_resp = ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("Local  {}", snap.local_url))
                                            .font(body_font(11.0))
                                            .color(MUTED),
                                    )
                                    .sense(Sense::click()),
                                );
                                if local_resp.hovered() {
                                    local_resp
                                        .clone()
                                        .on_hover_text("Click to copy the address for this PC");
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if local_resp.clicked() {
                                    actions.push(Action::Copy(
                                        snap.local_url.clone(),
                                        "Local link".into(),
                                    ));
                                }
                            },
                        );
                    });

                    ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                        ui.add_space(2.0);
                        let (dot, note, color) = if snap.mdns_active {
                            (
                                GREEN,
                                "Discoverable on the network via mDNS".to_string(),
                                MUTED,
                            )
                        } else if snap.settings.mdns {
                            (
                                AMBER,
                                "mDNS could not start — share the QR code instead".to_string(),
                                MUTED,
                            )
                        } else {
                            (
                                MUTED_DIM,
                                "mDNS is off — share the QR code or link".to_string(),
                                MUTED,
                            )
                        };
                        ui.horizontal(|ui| {
                            let (dot_rect, _) =
                                ui.allocate_exact_size(Vec2::new(12.0, 14.0), Sense::hover());
                            ui.painter().circle_filled(dot_rect.center(), 3.5, dot);
                            ui.label(RichText::new(note).font(body_font(11.0)).color(color));
                        });
                    });
                });
            },
        );
    }

    fn paint_qr(&mut self, ui: &mut Ui, rect: Rect, url: &str) {
        let needs_refresh = match &self.qr_cache {
            Some(cache) => cache.data != url,
            None => true,
        };
        if needs_refresh {
            if let Ok((width, modules)) = qr::qr_matrix(url) {
                self.qr_cache = Some(QrCache {
                    data: url.to_string(),
                    width,
                    modules,
                });
            }
        }

        if !ui.is_rect_visible(rect) {
            return;
        }
        let p = ui.painter();
        p.rect_filled(
            rect,
            CornerRadius::same(16),
            Color32::from_rgb(0xFB, 0xFC, 0xFF),
        );
        let Some(cache) = &self.qr_cache else {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "QR unavailable",
                body_font(11.0),
                MUTED_DIM,
            );
            return;
        };

        let quiet = 4usize;
        let total = cache.width + quiet * 2;
        let pad = 12.0;
        let module = (rect.width() - pad * 2.0) / total as f32;
        let grid = module * total as f32;
        let origin = Pos2::new(rect.center().x - grid * 0.5, rect.center().y - grid * 0.5);
        let dark = Color32::from_rgb(0x0B, 0x10, 0x22);
        for (i, is_dark) in cache.modules.iter().enumerate() {
            if !*is_dark {
                continue;
            }
            let col = (i % cache.width + quiet) as f32;
            let row = (i / cache.width + quiet) as f32;
            let min = Pos2::new(origin.x + col * module, origin.y + row * module);
            // Tiny overdraw avoids hairline seams between modules.
            let cell = Rect::from_min_size(min, Vec2::splat(module + 0.25));
            p.rect_filled(cell, CornerRadius::ZERO, dark);
        }
    }

    fn paint_settings(&mut self, ui: &mut Ui, snap: &Snapshot, actions: &mut Vec<Action>) {
        let settings = &snap.settings;
        let active = snap.active;
        let total_w = ui.available_width();

        card_frame().show(ui, |ui| {
            let inner_w = total_w - 2.0 * CARD_PAD;
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 6.0);

            ui.horizontal(|ui| {
                eyebrow(ui, "SETUP", VIOLET);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(if active {
                            "Changes apply instantly — live broadcasts restart automatically"
                        } else {
                            "Changes apply instantly"
                        })
                        .font(body_font(11.0))
                        .color(MUTED_DIM),
                    );
                });
            });
            ui.add_space(2.0);

            let gap = 24.0;
            let source_w = 214.0;
            let device_w = ((inner_w - source_w - gap * 2.0) * 0.43).floor().max(210.0);
            let quality_w = inner_w - source_w - device_w - gap * 2.0;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(gap, 0.0);

                // --- Source ---
                ui.allocate_ui_with_layout(Vec2::new(source_w, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(source_w);
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                    eyebrow(ui, "AUDIO SOURCE", MUTED_DIM);
                    ui.horizontal(|ui| {
                        let w = (source_w - 8.0) * 0.5;
                        if chip(ui, Vec2::new(w, 52.0), "System", Some("What you hear"), settings.source == SourceKind::System, true).clicked() {
                            actions.push(Action::SetSource(SourceKind::System));
                        }
                        if chip(ui, Vec2::new(w, 52.0), "Microphone", Some("Mic or line-in"), settings.source == SourceKind::Microphone, true).clicked() {
                            actions.push(Action::SetSource(SourceKind::Microphone));
                        }
                    });
                    let hint = match settings.source {
                        SourceKind::System => "Loopback of everything playing through the selected output.",
                        SourceKind::Microphone => "Captures the selected recording input.",
                    };
                    ui.add(egui::Label::new(RichText::new(hint).font(body_font(10.5)).color(MUTED_DIM)).wrap());
                });

                // --- Device ---
                ui.allocate_ui_with_layout(Vec2::new(device_w, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(device_w);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    let device_kind = match settings.source {
                        SourceKind::System => "PLAYBACK DEVICE",
                        SourceKind::Microphone => "RECORDING DEVICE",
                    };
                    eyebrow(ui, device_kind, MUTED_DIM);

                    let default_device = self.devices.iter().find(|d| d.is_default).or_else(|| self.devices.first());
                    let default_name = default_device.map(|d| truncate(&d.name, 30)).unwrap_or_else(|| "none found".into());
                    let selected_name = settings
                        .device_id
                        .as_ref()
                        .and_then(|id| self.devices.iter().find(|d| &d.id == id))
                        .map(|d| truncate(&d.name, 34))
                        .unwrap_or_else(|| format!("Windows default · {default_name}"));

                    let mut choice = settings.device_id.clone();
                    egui::ComboBox::from_id_salt("aa_device_combo")
                        .width(device_w - 4.0)
                        .selected_text(RichText::new(selected_name).font(body_font(12.5)).color(TEXT))
                        .show_ui(ui, |ui| {
                            ui.set_min_width(device_w - 4.0);
                            ui.selectable_value(&mut choice, None, format!("Windows default · {default_name}"));
                            for device in &self.devices {
                                let label = if device.is_default {
                                    format!("{}  ·  default", truncate(&device.name, 36))
                                } else {
                                    truncate(&device.name, 46)
                                };
                                ui.selectable_value(&mut choice, Some(device.id.clone()), label);
                            }
                        });
                    if choice != settings.device_id {
                        actions.push(Action::SetDevice(choice));
                    }

                    if let Some(err) = &self.devices_error {
                        ui.add(egui::Label::new(RichText::new(truncate(err, 72)).font(body_font(10.5)).color(AMBER)).wrap());
                    } else if settings.device_id.is_none() {
                        ui.label(
                            RichText::new("Follows the Windows default device automatically.")
                                .font(body_font(10.5))
                                .color(MUTED_DIM),
                        );
                    } else {
                        ui.label(
                            RichText::new("Pinned to this device until you pick another.")
                                .font(body_font(10.5))
                                .color(MUTED_DIM),
                        );
                    }
                });

                // --- Quality ---
                ui.allocate_ui_with_layout(Vec2::new(quality_w, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(quality_w);
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    let current = QUALITY_PRESETS
                        .iter()
                        .find(|(rate, _, _)| *rate == settings.bitrate_kbps)
                        .map(|(_, name, _)| *name)
                        .unwrap_or("Custom");
                    eyebrow(ui, &format!("QUALITY  ·  {current}"), MUTED_DIM);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let chip_w = ((quality_w - 4.0 * 6.0) / 5.0).floor().max(58.0);
                        for (rate, name, _) in QUALITY_PRESETS {
                            let selected = *rate == settings.bitrate_kbps;
                            let sub = format!("{rate} kbps");
                            if chip(ui, Vec2::new(chip_w, 52.0), name, Some(&sub), selected, true).clicked() {
                                actions.push(Action::SetQuality(*rate));
                            }
                        }
                    });
                    let hint = QUALITY_PRESETS
                        .iter()
                        .find(|(rate, _, _)| *rate == settings.bitrate_kbps)
                        .map(|(_, _, hint)| *hint)
                        .unwrap_or("Opus VBR audio tuned for your network.");
                    ui.add(egui::Label::new(RichText::new(hint).font(body_font(10.5)).color(MUTED_DIM)).wrap());
                });
            });

            ui.add_space(4.0);
            let (line_rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 1.0), Sense::hover());
            ui.painter().rect_filled(line_rect, CornerRadius::ZERO, STROKE_SOFT);
            ui.add_space(4.0);

            // --- Port row ---
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                eyebrow(ui, "SERVER PORT", MUTED_DIM);
                let edit = egui::TextEdit::singleline(&mut self.port_text)
                    .desired_width(58.0)
                    .font(body_font(13.0))
                    .align(Align2::CENTER_CENTER)
                    .char_limit(5);
                let response = ui.add(edit);
                if response.changed() {
                    self.port_text.retain(|c| c.is_ascii_digit());
                }
                let enabled = !self.port_text.is_empty() && self.port_text != snap.port.to_string();
                let clicked = paint_button(
                    ui,
                    ButtonSpec { label: "Apply", kind: ButtonKind::Outline, icon: None },
                    Vec2::new(68.0, 30.0),
                    enabled,
                )
                .clicked();
                let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (clicked || enter) && !self.port_text.is_empty() {
                    match self.port_text.trim().parse::<u16>() {
                        Ok(port) => actions.push(Action::ApplyPort(port)),
                        Err(_) => actions.push(Action::ApplyPort(0)),
                    }
                }
                ui.label(
                    RichText::new("Listen URL:  http://<this-PC>:%PORT%")
                        .font(body_font(10.5))
                        .color(MUTED_DIM),
                );
            });

            ui.add_space(3.0);

            // --- Legacy PCstream UDP bridge ---
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                eyebrow(ui, "PCSTREAM UDP BRIDGE", MUTED_DIM);
                let enabled = settings.legacy_udp;
                let clicked = paint_button(
                    ui,
                    ButtonSpec {
                        label: if enabled { "Bridge on" } else { "Bridge off" },
                        kind: ButtonKind::Outline,
                        icon: None,
                    },
                    Vec2::new(112.0, 30.0),
                    true,
                )
                .clicked();
                if clicked {
                    actions.push(Action::SetLegacyUdp(!enabled));
                }

                let (dot, note, color) = if enabled && snap.legacy_udp_active {
                    (
                        GREEN,
                        format!(
                            "Listening on UDP :{} (announce) and :{} (media keys) · PCM out to UDP :{}",
                            crate::legacy::REGISTER_PORT,
                            crate::legacy::COMMAND_PORT,
                            crate::legacy::AUDIO_PORT
                        ),
                        MUTED,
                    )
                } else if enabled {
                    (
                        AMBER,
                        "UDP 4052/4053 are busy — the bridge could not bind".to_string(),
                        MUTED,
                    )
                } else {
                    (
                        MUTED_DIM,
                        "Optional bridge for the original PCstream Android app (raw PCM, no aptX)".to_string(),
                        MUTED_DIM,
                    )
                };
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::new(12.0, 14.0), Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.5, dot);
                ui.label(RichText::new(note).font(body_font(10.5)).color(color));
            });
        });
    }

    fn paint_listeners(&mut self, ui: &mut Ui, snap: &Snapshot) {
        let total_w = ui.available_width();
        card_frame().show(ui, |ui| {
            let inner_w = total_w - 2.0 * CARD_PAD;
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 5.0);

            ui.horizontal(|ui| {
                eyebrow(ui, "CONNECTED LISTENERS", MUTED_DIM);
                let count = snap.listeners.len();
                let (badge_rect, _) = ui.allocate_exact_size(Vec2::new(30.0, 20.0), Sense::hover());
                ui.painter().rect_filled(badge_rect, CornerRadius::same(10), rgba(ACCENT, 42));
                ui.painter().text(
                    badge_rect.center(),
                    Align2::CENTER_CENTER,
                    count.to_string(),
                    display_font(10.5),
                    Color32::from_rgb(0xDC, 0xD6, 0xFF),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new("If a device can't connect, allow Audio Auxilary through Windows Firewall for private networks.")
                            .font(body_font(10.5))
                            .color(MUTED_DIM),
                    );
                });
            });

            if snap.listeners.is_empty() {
                ui.add_space(2.0);
                ui.label(
                    RichText::new("No one is tuned in yet. Scan the QR code with a phone on the same Wi-Fi, then press Start listening.")
                        .font(body_font(12.0))
                        .color(MUTED),
                );
                return;
            }

            ui.add_space(2.0);
            let now = now_ms();
            for listener in snap.listeners.iter().take(5) {
                let (row_rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 34.0), Sense::hover());
                if !ui.is_rect_visible(row_rect) {
                    continue;
                }
                let p = ui.painter();
                p.rect_filled(row_rect, CornerRadius::same(10), FIELD);
                p.rect_stroke(row_rect, CornerRadius::same(10), Stroke::new(1.0, STROKE_SOFT), StrokeKind::Inside);
                let cy = row_rect.center().y;
                p.circle_filled(Pos2::new(row_rect.left() + 16.0, cy), 4.0, GREEN);
                p.text(
                    Pos2::new(row_rect.left() + 30.0, cy),
                    Align2::LEFT_CENTER,
                    &listener.device,
                    display_font(12.5),
                    TEXT,
                );
                let device_w = (listener.device.chars().count() as f32 * 7.2 + 34.0).clamp(120.0, 280.0);
                p.text(
                    Pos2::new(row_rect.left() + 30.0 + device_w, cy),
                    Align2::LEFT_CENTER,
                    &listener.addr,
                    body_font(11.0),
                    MUTED_DIM,
                );

                let since = format_uptime(now.saturating_sub(listener.connected_at_ms) / 1000);
                p.text(
                    Pos2::new(row_rect.right() - 14.0, cy),
                    Align2::RIGHT_CENTER,
                    format!("listening {since}"),
                    body_font(10.5),
                    MUTED,
                );
                let fmt = listener.format.to_uppercase();
                let tag = Rect::from_center_size(Pos2::new(row_rect.right() - 150.0, cy), Vec2::new(46.0, 20.0));
                let tag_color = match listener.format.as_str() {
                    "pcm" => AMBER,
                    "udp" => VIOLET,
                    _ => CYAN,
                };
                p.rect_filled(tag, CornerRadius::same(7), rgba(tag_color, 28));
                p.text(tag.center(), Align2::CENTER_CENTER, fmt, display_font(9.5), tag_color);
            }
            if snap.listeners.len() > 5 {
                ui.label(
                    RichText::new(format!("+ {} more listeners", snap.listeners.len() - 5))
                        .font(body_font(11.0))
                        .color(MUTED),
                );
            }
        });
    }

    fn paint_footer(&mut self, ui: &mut Ui) {
        ui.add_space(2.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(format!(
                    "{APP_NAME} v{VERSION}  ·  Built in Rust  ·  Audio stays on your local network"
                ))
                .font(body_font(10.5))
                .color(MUTED_DIM),
            );
        });
        ui.add_space(6.0);
    }

    fn paint_toast(&mut self, ctx: &egui::Context) {
        if self
            .toast
            .as_ref()
            .map(|t| Instant::now() >= t.expires)
            .unwrap_or(false)
        {
            self.toast = None;
        }
        let Some(toast) = &self.toast else {
            return;
        };
        let remaining = toast.expires.saturating_duration_since(Instant::now());
        ctx.request_repaint_after(remaining.min(Duration::from_millis(250)));

        let (fill, stroke, text_color) = if toast.error {
            (
                Color32::from_rgb(0x3A, 0x17, 0x27),
                Color32::from_rgb(0x99, 0x41, 0x5A),
                Color32::from_rgb(0xFF, 0xDC, 0xE2),
            )
        } else {
            (
                Color32::from_rgb(0x15, 0x21, 0x42),
                Color32::from_rgb(0x38, 0x4B, 0x7C),
                TEXT,
            )
        };
        egui::Area::new(egui::Id::unique("aa_toast"))
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -24.0))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0, stroke))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::symmetric(20, 11))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(&toast.text)
                                .font(body_font(12.5))
                                .color(text_color),
                        );
                    });
            });
    }
}

impl eframe::App for RelayApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.refresh();
        let snap = self.snapshot.clone();
        let icon = self.icon.clone();
        let mut actions: Vec<Action> = Vec::new();
        let ctx = ui.ctx().clone();

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("aa_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add_space(18.0);
                        self.page(ui, &snap, icon.as_ref(), &mut actions);
                    });
            });

        if !actions.is_empty() {
            self.handle_actions(&ctx, actions);
            self.refresh();
        }
        self.paint_toast(&ctx);
        ctx.request_repaint_after(Duration::from_millis(80));
    }
}

// ---------- Fonts & style ----------

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "manrope".to_owned(),
        Arc::new(egui::FontData::from_static(
            &include_bytes!("web/fonts/manrope-600.ttf")[..],
        )),
    );
    fonts.font_data.insert(
        "sora".to_owned(),
        Arc::new(egui::FontData::from_static(
            &include_bytes!("web/fonts/sora-700.ttf")[..],
        )),
    );

    let proportional = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut body = Vec::with_capacity(proportional.len() + 1);
    body.push("manrope".to_owned());
    body.extend(proportional.iter().cloned());
    fonts
        .families
        .insert(FontFamily::Proportional, body.clone());

    let mut display = Vec::with_capacity(body.len() + 1);
    display.push("sora".to_owned());
    display.extend(body);
    fonts
        .families
        .insert(FontFamily::Name("display".into()), display);
    ctx.set_fonts(fonts);
}

fn install_style(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.all_styles_mut(|style| {
        style.visuals = make_visuals();
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(12.0, 7.0);
        style.spacing.interact_size = Vec2::new(40.0, 32.0);
        style.spacing.combo_width = 220.0;
        style
            .text_styles
            .insert(egui::TextStyle::Body, body_font(13.5));
        style
            .text_styles
            .insert(egui::TextStyle::Button, body_font(13.0));
        style
            .text_styles
            .insert(egui::TextStyle::Small, body_font(11.0));
        style
            .text_styles
            .insert(egui::TextStyle::Heading, display_font(20.0));
    });
}

fn make_visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.window_stroke = Stroke::new(1.0, STROKE);
    v.window_corner_radius = CornerRadius::same(14);
    v.menu_corner_radius = CornerRadius::same(12);
    v.extreme_bg_color = FIELD;
    v.text_edit_bg_color = Some(FIELD);
    v.faint_bg_color = CARD_HI;
    v.hyperlink_color = CYAN;
    v.warn_fg_color = AMBER;
    v.error_fg_color = RED;
    v.selection = egui::style::Selection {
        bg_fill: rgba(ACCENT, 110),
        stroke: Stroke::new(1.0, rgba(VIOLET, 200)),
    };

    v.widgets.noninteractive.bg_fill = CARD;
    v.widgets.noninteractive.weak_bg_fill = CARD;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, STROKE_SOFT);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(10);

    v.widgets.inactive.bg_fill = FIELD;
    v.widgets.inactive.weak_bg_fill = FIELD;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, STROKE_SOFT);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.corner_radius = CornerRadius::same(10);

    v.widgets.hovered.bg_fill = Color32::from_rgb(0x1B, 0x27, 0x48);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x1B, 0x27, 0x48);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x3E, 0x50, 0x88));
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.hovered.corner_radius = CornerRadius::same(10);
    v.widgets.hovered.expansion = 0.0;

    v.widgets.active.bg_fill = Color32::from_rgb(0x25, 0x33, 0x5C);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(0x25, 0x33, 0x5C);
    v.widgets.active.bg_stroke = Stroke::new(1.0, rgba(ACCENT, 200));
    v.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.active.corner_radius = CornerRadius::same(10);
    v.widgets.active.expansion = 0.0;

    v.widgets.open.bg_fill = Color32::from_rgb(0x1B, 0x27, 0x48);
    v.widgets.open.weak_bg_fill = Color32::from_rgb(0x1B, 0x27, 0x48);
    v.widgets.open.bg_stroke = Stroke::new(1.0, rgba(ACCENT, 180));
    v.widgets.open.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.open.corner_radius = CornerRadius::same(10);

    v
}

/// Open the desktop window and run until the user closes it.
pub fn run(engine: Arc<Engine>) -> eframe::Result<()> {
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1120.0, 820.0])
        .with_min_inner_size([940.0, 680.0])
        .with_title(APP_NAME)
        .with_icon(egui::IconData {
            rgba: include_bytes!("../assets/icon-128.rgba").to_vec(),
            width: 128,
            height: 128,
        });

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| Ok(Box::new(RelayApp::new(cc, engine)))),
    )
}
