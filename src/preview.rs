//! A card's picture, large, while the pointer is over the card (James,
//! 2026-12-11). This replaces egui tooltips for card pictures: those wait for
//! the pointer to rest before showing, and were 240 px wide.
//!
//! Where (2026-12-16): always the same spot, on the other half of the screen
//! from the card's name: a name on the left half shows the picture at the
//! right edge, and the other way round; centred top to bottom. It doesn't
//! jump about with the pointer, and never covers the name it belongs to
//! (except on a phone, where the picture is nearly the screen's width).

use eframe::egui::{self, RichText};

/// The picture's width when the screen has room: Scryfall's "normal" image
/// is 488 × 680, so this is shown at about 3/4 size.
const WIDTH: f32 = 340.0;
/// Kept clear at the screen's edges.
const MARGIN: f32 = 16.0;
/// The frame's padding around the picture, each side.
const PAD: f32 = 6.0;
/// Room for the note line under the picture.
const NOTE_H: f32 = 20.0;

/// Shows `url`'s picture while `resp` is hovered, across the screen from
/// it, with `note` (e.g. what a click does) under it.
pub fn on_hover(resp: &egui::Response, url: &str, note: Option<&str>) {
    if resp.hovered() {
        show_at(&resp.ctx, resp.rect.center().x, url, note);
    }
}

/// Shows `url`'s picture this frame, across the screen from the pointer.
pub fn show(ctx: &egui::Context, url: &str, note: Option<&str>) {
    let Some(pointer) = ctx.pointer_hover_pos() else { return };
    show_at(ctx, pointer.x, url, note);
}

/// Shows `url`'s picture this frame, on the half of the screen away from
/// `x` (the card's name).
fn show_at(ctx: &egui::Context, x: f32, url: &str, note: Option<&str>) {
    let screen = ctx.screen_rect();
    let extra = if note.is_some() { NOTE_H } else { 0.0 };
    let picture = fit(screen.size(), extra);
    let outer = picture + egui::vec2(2.0 * PAD, 2.0 * PAD + extra);
    let pos = place(screen, x, outer);
    egui::Area::new(egui::Id::new("card_preview"))
        .order(egui::Order::Tooltip)
        .fixed_pos(pos)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(PAD).rounding(10.0).show(ui, |ui| {
                ui.add(egui::Image::new(url).fit_to_exact_size(picture).rounding(picture.x * 0.045));
                if let Some(n) = note {
                    ui.label(RichText::new(n).weak());
                }
            });
        });
}

/// The picture's size: WIDTH, or smaller to fit the screen with its frame
/// and `extra` (the note) below.
fn fit(screen: egui::Vec2, extra: f32) -> egui::Vec2 {
    let aspect = 680.0 / 488.0;
    let mut w = WIDTH.min(screen.x - 2.0 * (MARGIN + PAD));
    let room = screen.y - 2.0 * (MARGIN + PAD) - extra;
    if w * aspect > room {
        w = room / aspect;
    }
    let w = w.max(60.0);
    egui::vec2(w, w * aspect)
}

/// Where the preview's top-left goes: against the right edge if `x` (the
/// card's name) is on the left half of the screen, else against the left
/// edge; centred top to bottom; on screen either way.
fn place(screen: egui::Rect, x: f32, size: egui::Vec2) -> egui::Pos2 {
    let left = screen.left() + MARGIN;
    let right = screen.right() - MARGIN - size.x;
    let px = if x < screen.center().x { right } else { left };
    let px = px.min(right).max(left);
    let py = (screen.center().y - size.y / 2.0).min(screen.bottom() - MARGIN - size.y).max(screen.top() + MARGIN);
    egui::pos2(px, py)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(w: f32, h: f32) -> egui::Rect {
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))
    }

    #[test]
    fn full_size_on_a_desktop_and_smaller_on_a_short_or_narrow_screen() {
        assert_eq!(fit(egui::vec2(1280.0, 800.0), 0.0).x, WIDTH);
        let short = fit(egui::vec2(1280.0, 400.0), NOTE_H);
        assert!(short.y + NOTE_H + 2.0 * (MARGIN + PAD) <= 400.0 + 0.01);
        let phone = fit(egui::vec2(320.0, 640.0), 0.0);
        assert!(phone.x + 2.0 * (MARGIN + PAD) <= 320.0 + 0.01);
    }

    #[test]
    fn across_the_screen_from_the_name_and_always_the_same_spot() {
        let s = screen(1280.0, 800.0);
        let size = egui::vec2(352.0, 486.0);
        // A name on the left half: pinned to the right edge, centred.
        let p = place(s, 200.0, size);
        assert_eq!(p, egui::pos2(1280.0 - MARGIN - size.x, (800.0 - size.y) / 2.0));
        // Anywhere else on the left half: the same spot.
        assert_eq!(place(s, 630.0, size), p);
        // A name on the right half: pinned to the left edge, same height.
        let q = place(s, 1000.0, size);
        assert_eq!(q, egui::pos2(MARGIN, p.y));
        // Never covers the name.
        assert!(q.x + size.x < 1000.0 && p.x > 200.0);
        // Taller than the screen's middle allows: kept on screen.
        let s = screen(1280.0, 400.0);
        let p = place(s, 200.0, egui::vec2(300.0, 360.0));
        assert!(p.y >= MARGIN && p.y + 360.0 <= 400.0 - MARGIN);
        // A phone: on screen either way.
        let s = screen(360.0, 640.0);
        let size = egui::vec2(330.0, 460.0);
        for x in [20.0, 340.0] {
            let p = place(s, x, size);
            assert!(p.x >= 0.0 && p.x + size.x <= 360.0 + 0.01 && p.y >= MARGIN && p.y + size.y <= 640.0);
        }
    }
}
