//! "Pick a random commander" as a spinning wheel (James, 2026-12-10).
//!
//! The wheel is a reel of commanders matching the search, shuffled. It
//! cruises while Scryfall picks the real random commander, then slows
//! smoothly to land on that pick. STOP takes whichever commander is in the
//! middle at that moment.
//!
//! The motion is kept apart from the drawing so it can be tested: positions
//! are in cards (1.0 = one card along the reel), times in seconds.

use crate::scryfall::Card;
use eframe::egui::{self, Color32, RichText};

/// Cruising speed, cards a second.
const SPEED: f64 = 9.0;
/// The wheel spins at least this long before it starts slowing, so a quick
/// reply still looks like a spin.
const MIN_CRUISE: f64 = 1.2;
/// It slows over at least this many cards: about three seconds at SPEED.
const MIN_SLOWING: f64 = 14.0;
/// After landing, the winner shows this long before it's chosen.
const HOLD: f64 = 1.0;
/// The reel is at least this long, repeating a short pool, so it never shows
/// the same card twice on screen.
const MIN_REEL: usize = 12;
/// How many of the search's commanders go on the reel.
const MAX_REEL: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Motion {
    /// Constant speed from `p0` at `t0`.
    Cruise { p0: f64, t0: f64 },
    /// Constant slowing from `p0` at `t0`, coming to rest `d` cards on.
    Slowing { p0: f64, t0: f64, d: f64 },
    /// At rest at `p` since `t`.
    Stopped { p: f64, t: f64 },
}

pub struct Wheel {
    reel: Vec<Card>,
    motion: Motion,
    started: f64,
    /// The real random pick, waiting for the minimum cruise to pass.
    target: Option<usize>,
    /// Set once the winner has been handed back.
    done: bool,
}

/// What the wheel wants this frame.
pub enum Outcome {
    Spinning,
    Chosen(Card),
}

impl Wheel {
    /// A wheel of `pool` (the search's commanders), shuffled by `seed`, set
    /// spinning at `now`. `None` for an empty pool.
    pub fn new(mut pool: Vec<Card>, seed: u64, now: f64) -> Option<Self> {
        if pool.is_empty() {
            return None;
        }
        shuffle(&mut pool, seed);
        pool.truncate(MAX_REEL);
        let mut reel = pool.clone();
        while reel.len() < MIN_REEL {
            reel.extend(pool.iter().cloned());
        }
        Some(Self { reel, motion: Motion::Cruise { p0: 0.0, t0: now }, started: now, target: None, done: false })
    }

    /// Where the wheel is at `t`.
    fn pos(&self, t: f64) -> f64 {
        match self.motion {
            Motion::Cruise { p0, t0 } => p0 + SPEED * (t - t0).max(0.0),
            Motion::Slowing { p0, t0, d } => {
                let total = 2.0 * d / SPEED;
                let s = (t - t0).clamp(0.0, total);
                p0 + SPEED * s - SPEED * SPEED * s * s / (4.0 * d)
            }
            Motion::Stopped { p, .. } => p,
        }
    }

    /// The reel index of the card in the middle at `t`.
    fn featured(&self, t: f64) -> usize {
        (self.pos(t).round() as i64).rem_euclid(self.reel.len() as i64) as usize
    }

    pub fn stopped(&self) -> bool {
        matches!(self.motion, Motion::Stopped { .. })
    }

    /// Scryfall's random pick has arrived: the wheel will land on it. A card
    /// not on the reel takes the place of the one half a reel from the
    /// middle, which is off screen, so nothing visibly jumps.
    pub fn land_on(&mut self, card: Card, now: f64) {
        if self.stopped() || self.target.is_some() {
            return;
        }
        let i = match self.reel.iter().position(|c| c.name == card.name) {
            Some(i) => i,
            None => {
                let i = (self.featured(now) + self.reel.len() / 2) % self.reel.len();
                self.reel[i] = card;
                i
            }
        };
        self.target = Some(i);
        self.tick(now);
    }

    /// Starts slowing once there is a target and the wheel has cruised long
    /// enough; comes to rest when the slowing is over.
    fn tick(&mut self, now: f64) {
        match self.motion {
            Motion::Cruise { .. } => {
                let Some(k) = self.target else { return };
                if now < self.started + MIN_CRUISE {
                    return;
                }
                let p0 = self.pos(now);
                let n = self.reel.len() as f64;
                // The first stop on the target at least MIN_SLOWING cards on.
                let laps = ((p0 + MIN_SLOWING - k as f64) / n).ceil();
                let d = k as f64 + laps * n - p0;
                self.motion = Motion::Slowing { p0, t0: now, d };
            }
            Motion::Slowing { p0, t0, d } => {
                if now >= t0 + 2.0 * d / SPEED {
                    self.motion = Motion::Stopped { p: (p0 + d).round(), t: now };
                }
            }
            Motion::Stopped { .. } => {}
        }
    }

    /// STOP: the wheel halts on the card in the middle now.
    pub fn stop(&mut self, now: f64) {
        if !self.stopped() {
            self.motion = Motion::Stopped { p: self.pos(now).round(), t: now };
        }
    }

    /// Moves the wheel on to `now` and hands back the winner once it has
    /// been shown for a moment.
    fn advance(&mut self, now: f64) -> Outcome {
        self.tick(now);
        match self.motion {
            Motion::Stopped { t, .. } if !self.done && now >= t + HOLD => {
                self.done = true;
                Outcome::Chosen(self.reel[self.featured(now)].clone())
            }
            _ => Outcome::Spinning,
        }
    }

    /// Draws the wheel in a window over everything else.
    pub fn show(&mut self, ctx: &egui::Context) -> Outcome {
        let now = ctx.input(|i| i.time);
        let outcome = self.advance(now);
        if matches!(outcome, Outcome::Chosen(_)) {
            return outcome;
        }
        let screen = ctx.screen_rect();
        // Dim what's behind, and keep clicks off it.
        egui::Area::new(egui::Id::new("spin_backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(150));
                ui.allocate_rect(screen, egui::Sense::click());
            });
        // Every card's image starts loading now, not when it first spins past.
        for c in &self.reel {
            let _ = ctx.try_load_image(&c.image_url(), egui::SizeHint::default());
        }
        let width = (screen.width() - 24.0).clamp(240.0, 640.0);
        egui::Window::new("Picking a random commander")
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .collapsible(false)
            .resizable(false)
            .fixed_size([width, 0.0])
            .show(ctx, |ui| self.draw(ui, now, width));
        if !self.stopped() || !self.done {
            ctx.request_repaint();
        }
        Outcome::Spinning
    }

    fn draw(&mut self, ui: &mut egui::Ui, now: f64, width: f32) {
        let card_h = (width * 0.62).min(300.0).min(ui.ctx().screen_rect().height() * 0.45);
        let card_w = card_h * 488.0 / 680.0;
        let spacing = card_w * 0.72;
        let (strip, _) = ui.allocate_exact_size(egui::vec2(width, card_h + 16.0), egui::Sense::hover());
        let painter = ui.painter_at(strip);
        let p = self.pos(now);
        let n = self.reel.len() as i64;
        let base = p.floor() as i64;
        // Farthest first, so the middle card is drawn on top.
        let mut slots: Vec<(i64, f64)> = (-4..=5).map(|j| (base + j, (base + j) as f64 - p)).collect();
        slots.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
        for (i, off) in slots {
            let dist = off.abs() as f32;
            let scale = (1.0 - 0.16 * dist).max(0.4);
            let x = strip.center().x + off as f32 * spacing;
            let size = egui::vec2(card_w, card_h) * scale;
            let rect = egui::Rect::from_center_size(egui::pos2(x, strip.center().y), size);
            if !rect.intersects(strip) {
                continue;
            }
            let shade = (255.0 * (1.0 - 0.22 * dist).max(0.25)) as u8;
            let card = &self.reel[i.rem_euclid(n) as usize];
            egui::Image::new(card.image_url())
                .rounding(8.0 * scale)
                .tint(Color32::from_gray(shade))
                .paint_at(ui, rect);
        }
        // The pointer: a notch above and below the middle card.
        let accent = ui.visuals().selection.bg_fill;
        let mid = strip.center().x;
        for (y, dir) in [(strip.top(), 1.0), (strip.bottom(), -1.0)] {
            painter.add(egui::Shape::convex_polygon(
                vec![egui::pos2(mid - 9.0, y), egui::pos2(mid + 9.0, y), egui::pos2(mid, y + 11.0 * dir)],
                accent,
                egui::Stroke::NONE,
            ));
        }
        let featured = self.reel[self.featured(now)].clone();
        ui.vertical_centered(|ui| {
            let name = if self.stopped() { format!("★ {} ★", featured.name) } else { featured.name.clone() };
            ui.label(RichText::new(name).size(18.0).strong());
            ui.add_space(4.0);
            let stop = egui::Button::new(RichText::new("STOP").size(20.0).strong())
                .min_size(egui::vec2(140.0, 40.0));
            let clicked = ui
                .add_enabled(!self.stopped(), stop)
                .on_hover_text("Take the commander in the middle now")
                .clicked();
            if clicked {
                self.stop(now);
            }
        });
    }
}

/// Fisher–Yates with a small xorshift: good enough for a shuffle, and no
/// random-number crate to add.
fn shuffle<T>(v: &mut [T], seed: u64) {
    let mut x = seed | 1;
    for i in (1..v.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.swap(i, (x % (i as u64 + 1)) as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(name: &str) -> Card {
        serde_json::from_value(serde_json::json!({ "id": format!("id-{name}"), "name": name })).unwrap()
    }

    fn pool(n: usize) -> Vec<Card> {
        (0..n).map(|i| card(&format!("C{i}"))).collect()
    }

    /// Runs the wheel frame by frame until it hands back a winner.
    fn run(w: &mut Wheel, from: f64) -> (Card, f64) {
        let mut t = from;
        let mut last = w.pos(t);
        loop {
            t += 1.0 / 60.0;
            let p = w.pos(t);
            assert!(p >= last - 1e-9, "the wheel never turns back ({last} → {p} at {t})");
            last = p;
            if let Outcome::Chosen(c) = w.advance(t) {
                return (c, t);
            }
            assert!(t < from + 30.0, "the wheel stops");
        }
    }

    #[test]
    fn lands_on_the_random_pick_on_the_reel() {
        let mut w = Wheel::new(pool(30), 7, 0.0).unwrap();
        assert_eq!(w.reel.len(), MAX_REEL);
        let pick = w.reel[5].clone();
        w.land_on(pick.clone(), 0.3);
        let (chosen, t) = run(&mut w, 0.3);
        assert_eq!(chosen.name, pick.name);
        assert!(t > MIN_CRUISE + 2.0 * MIN_SLOWING / SPEED, "it cruised, then slowed ({t}s)");
    }

    #[test]
    fn a_pick_off_the_reel_replaces_a_card_out_of_sight() {
        let mut w = Wheel::new(pool(30), 3, 0.0).unwrap();
        let before = w.featured(2.0);
        w.land_on(card("Outsider"), 2.0);
        let k = w.target.unwrap();
        assert_eq!(w.reel[k].name, "Outsider");
        let gap = (k as i64 - before as i64).rem_euclid(w.reel.len() as i64);
        assert!(gap > 4 && gap < w.reel.len() as i64 - 4, "the swap happened off screen");
        assert_eq!(run(&mut w, 2.0).0.name, "Outsider");
    }

    #[test]
    fn slowing_is_smooth() {
        let mut w = Wheel::new(pool(30), 1, 0.0).unwrap();
        w.land_on(w.reel[0].clone(), 2.0);
        // No jump where cruising turns into slowing.
        assert!(matches!(w.motion, Motion::Slowing { .. }));
        assert!((w.pos(2.0) - SPEED * 2.0).abs() < 1e-9);
        let v = |t: f64| (w.pos(t + 1e-4) - w.pos(t)) / 1e-4;
        assert!((v(2.0) - SPEED).abs() < 0.01, "starts slowing at full speed");
    }

    #[test]
    fn stop_takes_the_card_in_the_middle() {
        let mut w = Wheel::new(pool(30), 9, 0.0).unwrap();
        let middle = w.reel[w.featured(0.77)].name.clone();
        w.stop(0.77);
        // Scryfall's pick arriving after STOP changes nothing.
        w.land_on(card("Late"), 0.8);
        let (chosen, t) = run(&mut w, 0.77);
        assert_eq!(chosen.name, middle);
        assert!(t - 0.77 >= HOLD - 0.02 && t - 0.77 < HOLD + 0.05);
    }

    #[test]
    fn a_small_pool_is_repeated_and_an_empty_one_is_no_wheel() {
        let w = Wheel::new(pool(1), 1, 0.0).unwrap();
        assert!(w.reel.len() >= MIN_REEL);
        assert!(Wheel::new(Vec::new(), 1, 0.0).is_none());
    }

    /// The wheel's window fits a phone and a desktop, spinning and stopped.
    #[test]
    fn wheel_fits_the_screen() {
        for (w, h) in [(360.0, 640.0), (1280.0, 800.0)] {
            let ctx = egui::Context::default();
            let mut wheel = Wheel::new(pool(30), 5, 0.0).unwrap();
            for frame in 0..6 {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h))),
                    time: Some(frame as f64 * 0.1),
                    ..Default::default()
                };
                if frame == 4 {
                    wheel.stop(0.4);
                }
                let _ = ctx.run(input, |ctx| {
                    let _ = wheel.show(ctx);
                });
                let used = ctx.used_rect();
                assert!(used.width() <= w + 0.5 && used.height() <= h + 0.5, "{w}x{h}: {used:?}");
            }
        }
    }

    #[test]
    fn shuffle_keeps_every_card() {
        let mut v: Vec<u32> = (0..50).collect();
        shuffle(&mut v, 12345);
        assert_ne!(v, (0..50).collect::<Vec<_>>());
        v.sort();
        assert_eq!(v, (0..50).collect::<Vec<_>>());
    }
}
