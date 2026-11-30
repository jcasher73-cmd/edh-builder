//! Colour schemes: Dark, Light, and Red-green (dark, with colours that
//! people with red-green colour blindness can tell apart).
//!
//! Every colour that means something (good / warning / error, the W U B R G
//! pips) comes from here rather than being written in place, so it follows
//! the scheme. The choice is kept in a global so drawing code anywhere can
//! ask for it, and saved so it's remembered between runs.
//!
//! Red-green uses the Okabe-Ito palette (designed to stay distinct for all
//! common colour blindness): "good" is sky blue instead of green, "problem"
//! is orange instead of red, and the pips are yellow / blue / grey /
//! vermillion / bluish green.

use crate::storage;
use eframe::egui::{self, Color32};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Scheme {
    #[default]
    Dark,
    Light,
    RedGreen,
}

impl Scheme {
    pub const ALL: [Scheme; 3] = [Scheme::Light, Scheme::Dark, Scheme::RedGreen];

    pub fn label(self) -> &'static str {
        match self {
            Scheme::Dark => "Dark mode",
            Scheme::Light => "Light mode",
            Scheme::RedGreen => "Red-green mode",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Scheme::Dark => "Light text on a dark background.",
            Scheme::Light => "Dark text on a light background.",
            Scheme::RedGreen => "Dark, with blue for good and orange for problems instead of green and red, \
                                 for red-green colour blindness.",
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn current() -> Scheme {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Scheme::Light,
        2 => Scheme::RedGreen,
        _ => Scheme::Dark,
    }
}

const KEY: &str = "colour-scheme.json";

pub fn saved() -> Scheme {
    storage::read(KEY).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Makes `scheme` the current one: egui's own colours and everything here.
pub fn apply(ctx: &egui::Context, scheme: Scheme) {
    CURRENT.store(
        match scheme {
            Scheme::Dark => 0,
            Scheme::Light => 1,
            Scheme::RedGreen => 2,
        },
        Ordering::Relaxed,
    );
    // set_theme, not set_visuals: it also stops egui following the system.
    ctx.set_theme(if scheme == Scheme::Light { egui::Theme::Light } else { egui::Theme::Dark });
}

fn save(scheme: Scheme) {
    if let Ok(json) = serde_json::to_vec(&scheme) {
        let _ = storage::write(KEY, &json);
    }
}

/// Done, enough, in range: green (blue in Red-green mode).
pub fn good() -> Color32 {
    match current() {
        Scheme::Dark => Color32::from_rgb(110, 200, 110),
        Scheme::Light => Color32::from_rgb(30, 130, 50),
        Scheme::RedGreen => Color32::from_rgb(86, 180, 233),
    }
}

/// Needs attention, not wrong: amber (yellow in Red-green mode).
pub fn warn() -> Color32 {
    match current() {
        Scheme::Dark => Color32::from_rgb(230, 160, 60),
        Scheme::Light => Color32::from_rgb(180, 100, 0),
        Scheme::RedGreen => Color32::from_rgb(240, 228, 66),
    }
}

/// Wrong or failed: red (orange in Red-green mode).
pub fn error() -> Color32 {
    match current() {
        Scheme::Dark => Color32::LIGHT_RED,
        Scheme::Light => Color32::from_rgb(200, 40, 40),
        Scheme::RedGreen => Color32::from_rgb(230, 159, 0),
    }
}

/// Neutral highlight: blue (reddish purple in Red-green mode, where blue
/// already means good): the inventory tab, the Template's budget note.
pub fn info() -> Color32 {
    match current() {
        Scheme::Dark => Color32::from_rgb(120, 180, 255),
        Scheme::Light => Color32::from_rgb(30, 100, 200),
        Scheme::RedGreen => Color32::from_rgb(204, 121, 167),
    }
}

/// A colour pip: W U B R G, anything else grey.
pub fn pip(letter: &str) -> Color32 {
    let [w, u, b, r, g] = match current() {
        Scheme::Dark => [(248, 231, 185), (80, 150, 220), (150, 130, 140), (230, 90, 70), (70, 170, 100)],
        // Darker, so the pale ones still show on white.
        Scheme::Light => [(190, 160, 90), (40, 110, 200), (90, 80, 90), (200, 60, 40), (30, 140, 70)],
        Scheme::RedGreen => [(240, 228, 66), (86, 180, 233), (150, 130, 140), (213, 94, 0), (0, 158, 115)],
    };
    let (r_, g_, b_) = match letter {
        "W" => w,
        "U" => u,
        "B" => b,
        "R" => r,
        "G" => g,
        _ => return Color32::GRAY,
    };
    Color32::from_rgb(r_, g_, b_)
}

/// The guided view's step colours, 1 to 4: blue moving to green as the
/// deck comes together (blue to bluish green in Red-green mode, which stays
/// distinct without red-green vision). Dark enough for white text on top.
pub fn step(n: usize) -> Color32 {
    let colours = match current() {
        Scheme::Dark | Scheme::Light => [(52, 101, 164), (30, 124, 140), (30, 128, 96), (40, 136, 56)],
        Scheme::RedGreen => [(0, 72, 140), (0, 105, 170), (0, 120, 140), (0, 130, 100)],
    };
    let (r, g, b) = colours[n.clamp(1, 4) - 1];
    Color32::from_rgb(r, g, b)
}

/// `a` moved `t` (0 to 1) of the way towards `b`.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Text drawn on top of a pip-coloured fill.
pub fn on_pip() -> Color32 {
    if current() == Scheme::Light { Color32::WHITE } else { Color32::BLACK }
}

/// The colour scheme button: hovering it (or tapping it, on a phone, which
/// has no hover) opens the three choices below it. Returns the new scheme if
/// one was picked; it's already applied and saved.
pub fn menu(ui: &mut egui::Ui) -> Option<Scheme> {
    let ctx = ui.ctx().clone();
    let id = ui.make_persistent_id("colour-scheme-menu");
    // (pinned open by a tap/click, pointer was over the list last frame)
    let (mut pinned, over_list) = ctx.data(|d| d.get_temp::<(bool, bool)>(id)).unwrap_or_default();

    let button = ui.button("🎨 Colours").on_hover_cursor(egui::CursorIcon::PointingHand);
    if button.clicked() {
        pinned = !pinned;
    }
    let mut chosen = None;
    let mut over_list_now = false;
    if pinned || over_list || button.hovered() {
        let area = egui::Area::new(id.with("list"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(button.rect.right_bottom())
            .show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_width(150.0);
                    for s in Scheme::ALL {
                        if ui.selectable_label(current() == s, s.label()).on_hover_text(s.hint()).clicked() {
                            chosen = Some(s);
                        }
                    }
                });
            });
        // Grown by a few points so moving from the button down to the list
        // doesn't cross a gap that closes it.
        over_list_now = ctx.pointer_hover_pos().is_some_and(|p| area.response.rect.expand(6.0).contains(p));
        // A click anywhere else closes a pinned list.
        if pinned && !over_list_now && !button.hovered() && ctx.input(|i| i.pointer.any_click()) {
            pinned = false;
        }
    }
    if let Some(s) = chosen {
        apply(&ctx, s);
        save(s);
        pinned = false;
        over_list_now = false;
    }
    ctx.data_mut(|d| d.insert_temp(id, (pinned, over_list_now)));
    chosen
}
