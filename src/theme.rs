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

/// egui's built-in fonts, with Hack (its monospace font) as the last
/// fallback for ordinary text too: it alone has → and ●, which showed as
/// boxes in labels (2026-12-19). Set once at start-up.
pub fn fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        list.push("Hack".to_owned());
    }
    ctx.set_fonts(fonts);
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

/// Larger text for the screens where you pick cards (James, 2026-12-03:
/// "increase font size for all card selection screens"): the commander
/// list, Cards that work with it, Building the Deck (Template and Cards by
/// type) and Mana base. Applies to `ui` and what's drawn inside it only.
/// egui's own sizes are 12.5 body/button, 9 small, 18 heading.
pub fn card_text(ui: &mut egui::Ui) {
    use egui::{FontId, TextStyle};
    let styles = &mut ui.style_mut().text_styles;
    styles.insert(TextStyle::Body, FontId::proportional(15.0));
    styles.insert(TextStyle::Button, FontId::proportional(15.0));
    styles.insert(TextStyle::Small, FontId::proportional(11.5));
    styles.insert(TextStyle::Heading, FontId::proportional(21.0));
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

/// The guided view's step colours, 1 to 6: blue moving to green as the
/// deck comes together (blue to bluish green in Red-green mode, which stays
/// distinct without red-green vision). Dark enough for white text on top.
pub fn step(n: usize) -> Color32 {
    let colours = match current() {
        Scheme::Dark | Scheme::Light => {
            [(52, 101, 164), (42, 110, 155), (34, 119, 146), (30, 126, 128), (30, 128, 96), (40, 136, 56)]
        }
        Scheme::RedGreen => [(0, 72, 140), (0, 85, 152), (0, 98, 165), (0, 110, 160), (0, 120, 140), (0, 130, 100)],
    };
    let (r, g, b) = colours[n.clamp(1, colours.len()) - 1];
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

impl Scheme {
    fn short(self) -> &'static str {
        match self {
            Scheme::Dark => "Dark",
            Scheme::Light => "Light",
            Scheme::RedGreen => "Red-green",
        }
    }

    /// What its slice of the wheel looks like, whatever the current scheme:
    /// (background, text, accent).
    fn swatch(self) -> (Color32, Color32, Color32) {
        let dark = Color32::from_rgb(34, 34, 38);
        let pale = Color32::from_rgb(232, 232, 232);
        match self {
            Scheme::Dark => (dark, pale, Color32::from_rgb(110, 200, 110)),
            Scheme::Light => (Color32::from_rgb(246, 246, 240), Color32::from_rgb(30, 30, 30), Color32::from_rgb(30, 130, 50)),
            Scheme::RedGreen => (dark, pale, Color32::from_rgb(230, 159, 0)),
        }
    }
}

/// The wheel's outer radius when fully open, and its centre circle's.
const WHEEL: f32 = 80.0;
const HUB: f32 = 26.0;
/// How long the wheel takes to grow open (seconds).
const GROW: f32 = 0.18;
/// One scheme's share of the wheel, in radians.
const SLICE: f32 = std::f32::consts::TAU / Scheme::ALL.len() as f32;

/// The colour button's size, and its gap from the screen's corner.
const BUTTON: f32 = 52.0;
const CORNER_GAP: f32 = 16.0;

/// The colour scheme button: a circle floating in the screen's lower right
/// corner, over everything, with an eye on a colour gradient (James,
/// 2026-12-04; it was "🎨 Colours" in the menu bar). Hovering it (or tapping
/// it, on a phone, which has no hover) grows a wheel above it, the schemes
/// as slices around a centre circle. Returns the new scheme if one was
/// picked; it's already applied and saved.
pub fn menu(ctx: &egui::Context) -> Option<Scheme> {
    let ctx = ctx.clone();
    let id = egui::Id::new("colour-scheme-menu");
    // (pinned open by a tap/click, pointer was over the wheel last frame)
    let (mut pinned, over_wheel) = ctx.data(|d| d.get_temp::<(bool, bool)>(id)).unwrap_or_default();

    // The wheel's centre circle: the step bar's first colour, which white
    // reads on in every scheme.
    let fill = step(1);
    let rim = egui::Stroke::new(2.0_f32, mix(fill, Color32::WHITE, 0.45));
    let button = egui::Area::new(id.with("button"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-CORNER_GAP, -CORNER_GAP))
        .show(&ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(BUTTON, BUTTON), egui::Sense::click());
            paint_eye_button(ui.painter(), rect, resp.hovered() || resp.is_pointer_button_down_on());
            resp
        })
        .inner
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if button.clicked() {
        pinned = !pinned;
    }
    let want = pinned || over_wheel || button.hovered();
    // 0 to 1 as it opens (and back as it closes), eased out.
    let t = ctx.animate_bool_with_time(id.with("grow"), want, GROW);
    let grown = 1.0 - (1.0 - t).powi(3);
    let mut chosen = None;
    let mut over_now = false;
    if t > 0.0 {
        let size = 2.0 * WHEEL + 16.0;
        let area = egui::Area::new(id.with("wheel"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::RIGHT_BOTTOM)
            .fixed_pos(button.rect.right_top() + egui::vec2(0.0, -6.0))
            // Closing: clicks go through to whatever is under it.
            .interactable(want)
            .show(&ctx, |ui| {
                ui.set_width(size);
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
                let c = rect.center();
                let (r, hub) = (WHEEL * grown, HUB * grown);
                let hit = resp.hover_pos().and_then(|p| wheel_hit(p - c, hub, r));
                let painter = ui.painter();
                painter.circle(c, r + 6.0, ui.visuals().window_fill, ui.visuals().window_stroke);
                for (i, s) in Scheme::ALL.into_iter().enumerate() {
                    let (bg, fg, accent) = s.swatch();
                    let on = current() == s;
                    let hovered = hit == Some(Some(i));
                    let mid = -std::f32::consts::FRAC_PI_2 + i as f32 * SLICE;
                    let (a0, a1) = (mid - SLICE / 2.0 + 0.04, mid + SLICE / 2.0 - 0.04);
                    let outer = if hovered { r + 5.0 } else { r };
                    let inner = hub + 4.0 * grown;
                    painter.add(ring_slice(c, inner, outer, a0, a1, bg));
                    // An accent band along the rim: the scheme's "good" colour.
                    painter.add(ring_slice(c, outer - 7.0 * grown, outer, a0, a1, accent));
                    let edge = if on {
                        egui::Stroke::new(3.0_f32, accent)
                    } else if hovered {
                        egui::Stroke::new(2.0_f32, fg)
                    } else {
                        egui::Stroke::new(1.0_f32, mix(bg, fg, 0.3))
                    };
                    painter.add(egui::Shape::closed_line(slice_outline(c, inner, outer, a0, a1), edge));
                    if grown > 0.5 {
                        let at = c + egui::vec2(mid.cos(), mid.sin()) * (inner + outer - 7.0) / 2.0;
                        let label = if on { format!("✔ {}", s.short()) } else { s.short().to_string() };
                        let font = egui::FontId::proportional(13.0 * grown);
                        painter.text(at, egui::Align2::CENTER_CENTER, label, font, fg);
                    }
                }
                // The centre circle: closes the wheel.
                let hub_fill = if hit == Some(None) { mix(fill, Color32::WHITE, 0.2) } else { fill };
                painter.circle(c, hub, hub_fill, rim);
                if grown > 0.5 {
                    let font = egui::FontId::proportional(18.0 * grown);
                    painter.text(c, egui::Align2::CENTER_CENTER, "🎨", font, Color32::WHITE);
                }
                if hit.is_some() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                // What the slice under the pointer means.
                if t >= 1.0 {
                    let caption = match hit {
                        Some(Some(i)) => format!("{}: {}", Scheme::ALL[i].label(), Scheme::ALL[i].hint()),
                        Some(None) => "Close".to_string(),
                        None => "Pick a colour scheme.".to_string(),
                    };
                    ui.add(egui::Label::new(egui::RichText::new(caption).small()).wrap());
                }
                if resp.clicked() {
                    match resp.interact_pointer_pos().and_then(|p| wheel_hit(p - c, hub, r)) {
                        Some(Some(i)) => chosen = Some(Scheme::ALL[i]),
                        Some(None) => pinned = false,
                        None => {}
                    }
                }
                (c, r)
            });
        let (c, r) = area.inner;
        // The wheel's disc and the area around it, grown a little so moving
        // from the button up to it doesn't cross a gap that closes it.
        over_now = ctx
            .pointer_hover_pos()
            .is_some_and(|p| p.distance(c) <= r + 12.0 || area.response.rect.expand(6.0).contains(p));
        // A click anywhere else closes a pinned wheel.
        if pinned && !over_now && !button.hovered() && ctx.input(|i| i.pointer.any_click()) {
            pinned = false;
        }
    }
    if let Some(s) = chosen {
        apply(&ctx, s);
        save(s);
        pinned = false;
        over_now = false;
    }
    ctx.data_mut(|d| d.insert_temp(id, (pinned, over_now)));
    chosen
}

/// The colour button: a disc shading around its edge through the colour
/// wheel's hues (a fan of triangles, each rim point its own hue, the centre
/// pale), and an eye drawn on it. Drawn rather than an emoji, so it looks
/// the same in every browser. `lit`: hovered or pressed.
fn paint_eye_button(painter: &egui::Painter, rect: egui::Rect, lit: bool) {
    let c = rect.center();
    let r = rect.width() / 2.0;
    // A soft shadow, so it reads as floating over the page.
    painter.circle_filled(c + egui::vec2(0.0, 2.0), r + 1.0, Color32::from_black_alpha(70));
    let mut mesh = egui::Mesh::default();
    let centre = if lit { Color32::WHITE } else { Color32::from_rgb(235, 235, 245) };
    mesh.colored_vertex(c, centre);
    const RIM_STEPS: u32 = 48;
    for k in 0..=RIM_STEPS {
        let t = k as f32 / RIM_STEPS as f32;
        let a = t * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let hue: Color32 = egui::ecolor::Hsva::new(t, 0.75, if lit { 0.95 } else { 0.85 }, 1.0).into();
        mesh.colored_vertex(c + egui::vec2(a.cos(), a.sin()) * r, hue);
        if k > 0 {
            mesh.add_triangle(0, k, k + 1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
    painter.circle_stroke(c, r, egui::Stroke::new(2.0_f32, Color32::from_white_alpha(200)));

    // The eye: an almond of white with a dark outline, a blue iris, a
    // black pupil and a glint.
    let (w, h) = (r * 1.25, r * 0.72);
    let ink = Color32::from_rgb(25, 25, 35);
    let n = 24;
    let mut almond = Vec::with_capacity(2 * n);
    for i in 0..=n {
        let t = i as f32 / n as f32;
        almond.push(c + egui::vec2(-w / 2.0 + w * t, -h / 2.0 * (std::f32::consts::PI * t).sin()));
    }
    for i in (1..n).rev() {
        let t = i as f32 / n as f32;
        almond.push(c + egui::vec2(-w / 2.0 + w * t, h / 2.0 * (std::f32::consts::PI * t).sin()));
    }
    painter.add(egui::Shape::convex_polygon(almond, Color32::WHITE, egui::Stroke::new(2.0_f32, ink)));
    painter.circle_filled(c, h * 0.42, Color32::from_rgb(40, 110, 200));
    painter.circle_filled(c, h * 0.2, ink);
    painter.circle_filled(c + egui::vec2(-h * 0.13, -h * 0.13), h * 0.08, Color32::WHITE);
}

/// What's at `d` from the wheel's centre: `Some(None)` the centre circle,
/// `Some(Some(i))` slice `i` (the first at the top, then clockwise), `None`
/// outside.
fn wheel_hit(d: egui::Vec2, hub: f32, r: f32) -> Option<Option<usize>> {
    let dist = d.length();
    if dist <= hub {
        return Some(None);
    }
    if dist > r + 6.0 {
        return None;
    }
    // Screen y points down, so atan2 runs clockwise; turned so slice 0's
    // middle is straight up.
    let a = (d.y.atan2(d.x) + std::f32::consts::FRAC_PI_2 + SLICE / 2.0).rem_euclid(std::f32::consts::TAU);
    Some(Some(((a / SLICE) as usize).min(Scheme::ALL.len() - 1)))
}

/// A filled piece of a ring, between radii `r0` and `r1`, angles `a0` to `a1`
/// (not convex, so a mesh rather than egui's convex polygon).
fn ring_slice(c: egui::Pos2, r0: f32, r1: f32, a0: f32, a1: f32, colour: Color32) -> egui::Shape {
    let mut mesh = egui::Mesh::default();
    for k in 0..=ARC_STEPS {
        let a = a0 + (a1 - a0) * k as f32 / ARC_STEPS as f32;
        let dir = egui::vec2(a.cos(), a.sin());
        mesh.colored_vertex(c + dir * r1, colour);
        mesh.colored_vertex(c + dir * r0, colour);
    }
    for k in 0..ARC_STEPS {
        let i = 2 * k;
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i + 1, i + 3, i + 2);
    }
    egui::Shape::mesh(mesh)
}

/// The same piece's outline: out along the rim, back along the inside.
fn slice_outline(c: egui::Pos2, r0: f32, r1: f32, a0: f32, a1: f32) -> Vec<egui::Pos2> {
    let arc = |r: f32| -> Vec<egui::Pos2> {
        (0..=ARC_STEPS)
            .map(|k| {
                let a = a0 + (a1 - a0) * k as f32 / ARC_STEPS as f32;
                c + egui::vec2(a.cos(), a.sin()) * r
            })
            .collect()
    };
    let mut points = arc(r1);
    points.extend(arc(r0).into_iter().rev());
    points
}

/// Straight pieces per slice edge: smooth at the wheel's size.
const ARC_STEPS: u32 = 24;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_slices() {
        let (hub, r) = (HUB, WHEEL);
        assert_eq!(wheel_hit(egui::vec2(0.0, 0.0), hub, r), Some(None));
        // Straight up is the first scheme, then clockwise (screen y is down).
        assert_eq!(wheel_hit(egui::vec2(0.0, -50.0), hub, r), Some(Some(0)));
        assert_eq!(wheel_hit(egui::vec2(45.0, 25.0), hub, r), Some(Some(1)));
        assert_eq!(wheel_hit(egui::vec2(-45.0, 25.0), hub, r), Some(Some(2)));
        assert_eq!(wheel_hit(egui::vec2(0.0, -200.0), hub, r), None);
    }

    /// Every character in the app's string literals is one the app's fonts
    /// can draw; any other shows as a box (🛒, 🏔, ✕ and ✦ did, and → and ●
    /// until Hack was added behind ordinary text, 2026-12-19). Comments are skipped; so are the emoji variation selector
    /// and zero-width joiner, which draw nothing anyway. The fonts are the
    /// app's own (`fonts`), with Hack behind ordinary text.
    #[test]
    fn every_symbol_has_a_glyph() {
        let ctx = egui::Context::default();
        fonts(&ctx);
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        let font = egui::FontId::proportional(14.0);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut missing = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for (n, line) in text.lines().enumerate() {
                if line.trim_start().starts_with("//") {
                    continue;
                }
                // The text between double quotes, as plain as a line allows.
                let mut in_string = false;
                let mut escaped = false;
                for c in line.chars() {
                    if in_string {
                        if escaped {
                            escaped = false;
                        } else if c == '\\' {
                            escaped = true;
                        } else if c == '"' {
                            in_string = false;
                        } else if !c.is_ascii()
                            && c != '\u{fe0f}'
                            && c != '\u{200d}'
                            && !ctx.fonts(|f| f.has_glyph(&font, c))
                        {
                            let file = path.file_name().unwrap().to_string_lossy();
                            missing.push(format!("{c} (U+{:04X}) at {file}:{}", c as u32, n + 1));
                        }
                    } else if c == '"' {
                        in_string = true;
                    }
                }
            }
        }
        assert!(missing.is_empty(), "egui's fonts can't draw these:\n{}", missing.join("\n"));
    }
}
