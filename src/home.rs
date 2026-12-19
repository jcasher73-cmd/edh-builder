//! The landing page: what the site opens on. Four ways in: build a deck,
//! make a card list, import a deck (a pasted list or any precon), or see
//! what a precon is missing from your cards.

use crate::{is_narrow, logo, theme, App, Tab};
use eframe::egui::{self, text::LayoutJob, Color32, FontId, RichText, TextFormat};

impl App {
    pub(crate) fn home_page(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(if is_narrow(ctx) { 12.0 } else { 40.0 });
                    logo(ui, 88.0);
                    ui.label(RichText::new("EDH Builder").size(30.0).strong());
                    ui.label(RichText::new("What would you like to do?").size(17.0).weak());
                    ui.add_space(18.0);
                    let width = ui.available_width().min(560.0);
                    let choices = [
                        (
                            "🛠  Build an EDH deck",
                            "Pick a commander, set a budget, then add the cards that work best with it, step by step.",
                            1,
                        ),
                        (
                            "📝  Create a card list",
                            "Find cards with any Scryfall search, or pick lands by type, and collect them: a wishlist, \
                             a trade binder, a shopping list.",
                            4,
                        ),
                        (
                            "📥  Import a deck",
                            "Paste a list from Moxfield, Archidekt or anywhere else, or open any official Commander precon.",
                            6,
                        ),
                        (
                            "🔍  What's my precon missing?",
                            "Pick a Commander precon and add the cards you have: see which cards you still need, \
                             ready to copy or send to a cart.",
                            3,
                        ),
                    ];
                    for (i, (title, about, colour)) in choices.into_iter().enumerate() {
                        if choice(ui, width, title, about, theme::step(colour)).clicked() {
                            match i {
                                0 => self.tab = Tab::Builder,
                                1 => self.tab = Tab::List,
                                2 => self.import_open = true,
                                _ => self.tab = Tab::Missing,
                            }
                        }
                        ui.add_space(12.0);
                    }
                });
            });
        });
    }
}

/// A big filled button: the choice in large type, what it does under it.
fn choice(ui: &mut egui::Ui, width: f32, title: &str, about: &str, fill: Color32) -> egui::Response {
    let mut job = LayoutJob::default();
    let white = Color32::WHITE;
    job.append(title, 0.0, TextFormat { font_id: FontId::proportional(22.0), color: white, ..Default::default() });
    job.append("\n", 0.0, TextFormat::default());
    let soft = theme::mix(white, fill, 0.15);
    job.append(about, 0.0, TextFormat { font_id: FontId::proportional(15.0), color: soft, ..Default::default() });
    job.wrap.max_width = width - 32.0;
    job.halign = egui::Align::LEFT;
    let button = egui::Button::new(job)
        .fill(fill)
        .stroke(egui::Stroke::new(2.0_f32, theme::mix(fill, white, 0.4)))
        .rounding(10.0)
        .min_size(egui::vec2(width, 92.0));
    ui.add(button)
}

#[cfg(test)]
mod tests {
    use crate::{cardlist, scryfall::Card, App, Tab};
    use eframe::egui;

    fn card(id: &str, name: &str, type_line: &str) -> Card {
        serde_json::from_value(serde_json::json!({ "id": id, "name": name, "type_line": type_line })).unwrap()
    }

    /// Draws `tab` a few frames at `width` and returns how wide everything
    /// drawn was: nothing may run off a phone's screen.
    /// `page`: "home", "search" or "list" (the Card list's two phone tabs),
    /// or "missing-pick" and "missing" (What's My Precon Missing?, with
    /// every real precon and a long list).
    fn drawn_width(page: &str, width: f32) -> f32 {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 800.0))),
            ..Default::default()
        };
        let mut app = None;
        let mut used = 0.0;
        for _ in 0..4 {
            let _ = ctx.run(input.clone(), |ctx| {
                let app = app.get_or_insert_with(|| {
                    let mut a = App::new(ctx);
                    a.list.list = cardlist::CardList::default();
                    let long = "Legendary Creature — Phyrexian Praetor Horror Avatar Elder Dragon";
                    let cards = vec![
                        card("1", "Atraxa, Praetors' Voice", long),
                        card("2", "Agadeem's Awakening // Agadeem, the Undercrypt", "Sorcery // Land"),
                    ];
                    for c in &cards {
                        a.list.list.add(&c.id, &c.name, c.type_line.clone());
                    }
                    a.list.results = cardlist::Results::Done { total: 2, cards };
                    a.list.priced = true;
                    if page == "paste" {
                        let miss = "12 Agadeem's Awakening Misspelt Beyond All Recognition (ZNR) 90";
                        a.list.list.not_found = vec![miss.to_string(), "2 Zzqx".to_string()];
                        a.list.paste.open = true;
                        a.list.paste.text = "4 Lightning Bolt\n2 Sol Rnig".to_string();
                        a.list.paste.report = Some(cardlist::Report {
                            added: 6,
                            different: 2,
                            corrected: vec![("Atraxa Praetors Voise".into(), "Atraxa, Praetors' Voice".into())],
                            not_found: vec![miss.to_string()],
                        });
                    }
                    if page.starts_with("missing") {
                        #[derive(serde::Deserialize)]
                        struct File {
                            decks: Vec<crate::precons::Precon>,
                        }
                        let f: File = serde_json::from_str(include_str!("../assets/precons.json")).unwrap();
                        a.missing.deck = Some(f.decks[0].name.clone());
                        a.missing.mine = f.decks[1].list.clone() + "\n1 Some Card With A Very Long Name Indeed (ABCDEF) 1234a";
                        a.missing.picking = page == "missing-pick";
                        a.precons = crate::precons::State::Loaded(f.decks);
                    }
                    a
                });
                app.tab = match page {
                    "home" => Tab::Home,
                    p if p.starts_with("missing") => Tab::Missing,
                    _ => Tab::List,
                };
                app.list.show_list = page == "list" || page == "paste";
                match app.tab {
                    Tab::Home => app.home_page(ctx),
                    Tab::Missing => app.missing_page(ctx),
                    _ => app.list_page(ctx),
                }
                used = ctx.used_rect().width();
            });
        }
        used
    }

    #[test]
    fn home_and_card_list_fit_a_phone() {
        for page in ["home", "search", "list", "paste", "missing-pick", "missing"] {
            for width in [360.0, 1200.0] {
                let w = drawn_width(page, width);
                assert!(w <= width + 0.5, "{page} drew {w} px wide on a {width} px screen");
            }
        }
    }
}
