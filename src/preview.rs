//! A card's picture, large, beside the pointer while it's over the card
//! (James, 2026-12-11). This replaces egui tooltips for card pictures: those
//! wait for the pointer to rest before showing, and were 240 px wide.

use eframe::egui::{self, RichText};

/// The picture's width when the screen has room: Scryfall's "normal" image
/// is 488 × 680, so this is shown at about 3/4 size.
const WIDTH: f32 = 340.0;
/// Between the pointer and the picture, so the pointer doesn't cover it.
const GAP: f32 = 24.0;
/// Kept clear at the screen's edges.
const MARGIN: f32 = 8.0;
/// The frame's padding around the picture, each side.
const PAD: f32 = 6.0;
/// Room for the note line under the picture.
const NOTE_H: f32 = 20.0;

/// Shows `url`'s picture beside the pointer while `resp` is hovered, with
/// `note` (e.g. what a click does) under it.
pub fn on_hover(resp: &egui::Response, url: &str, note: Option<&str>) {
    if resp.hovered() {
        show(&resp.ctx, url, note);
    }
}

/// Shows `url`'s picture beside the pointer this frame.
pub fn show(ctx: &egui::Context, url: &str, note: Option<&str>) {
    let Some(pointer) = ctx.pointer_hover_pos() else { return };
    let screen = ctx.screen_rect();
    let extra = if note.is_some() { NOTE_H } else { 0.0 };
    let picture = fit(screen.size(), extra);
    let outer = picture + egui::vec2(2.0 * PAD, 2.0 * PAD + extra);
    let pos = place(screen, pointer, outer);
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

/// Where the preview's top-left goes: right of the pointer if it fits there,
/// else left of it; centred on the pointer's height; on screen either way.
fn place(screen: egui::Rect, pointer: egui::Pos2, size: egui::Vec2) -> egui::Pos2 {
    let right = pointer.x + GAP;
    let x = if right + size.x <= screen.right() - MARGIN { right } else { pointer.x - GAP - size.x };
    let x = x.min(screen.right() - MARGIN - size.x).max(screen.left() + MARGIN);
    let y = (pointer.y - size.y / 2.0).min(screen.bottom() - MARGIN - size.y).max(screen.top() + MARGIN);
    egui::pos2(x, y)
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
    fn beside_the_pointer_and_on_screen() {
        let s = screen(1280.0, 800.0);
        let size = egui::vec2(352.0, 486.0);
        // Room on the right: it goes there.
        let p = place(s, egui::pos2(200.0, 400.0), size);
        assert_eq!(p.x, 200.0 + GAP);
        // Near the right edge: it flips to the left, clear of the pointer.
        let p = place(s, egui::pos2(1200.0, 400.0), size);
        assert!(p.x + size.x <= 1200.0 - GAP + 0.01);
        // Near the bottom: it stays on screen.
        let p = place(s, egui::pos2(200.0, 790.0), size);
        assert!(p.y + size.y <= 800.0 - MARGIN + 0.01);
        // A phone: on screen even though it can't avoid the pointer.
        let s = screen(360.0, 640.0);
        let size = egui::vec2(330.0, 460.0);
        let p = place(s, egui::pos2(180.0, 100.0), size);
        assert!(p.x >= MARGIN && p.x + size.x <= 360.0 - MARGIN + 0.01 && p.y >= MARGIN);
    }
}
