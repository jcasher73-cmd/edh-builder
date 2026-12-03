//! Every official Commander precon, for the Import window: search by deck,
//! commander, set or year, then open one like a pasted list.
//!
//! The decks come from `precons.json`, served beside the page (Trunk copies
//! `assets/precons.json` in; `tools/make_precons.py` builds it from the full
//! MTGJSON lists in the Playground's `precons` folder). It is fetched the
//! first time the precon list is shown, not at start-up: 570 KB, 170 KB
//! compressed. Each deck's `list` is the importer's own text, with the set
//! and collector number of every card, so it opens as the printing in the box.

use crate::{identity_pips, net, theme, touch_keyboard};
use eframe::egui::{self, RichText};
use serde::Deserialize;

#[derive(Clone, Deserialize)]
pub struct Precon {
    pub name: String,
    pub set: String,
    /// Release date, "2026-11-13".
    pub date: String,
    pub commanders: Vec<String>,
    /// The commanders' colour identity in WUBRG order ("" for colourless).
    #[serde(default)]
    pub colours: String,
    /// The importer's text: a "Commander" section and a "Deck" section.
    pub list: String,
}

#[derive(Deserialize)]
struct File {
    decks: Vec<Precon>,
}

pub enum State {
    NotLoaded,
    Loading,
    Loaded(Vec<Precon>),
    Failed(String),
}

/// Relative, so it is found beside the page wherever the site is served.
const URL: &str = "precons.json";

pub async fn load() -> Result<Vec<Precon>, String> {
    match net::get_json::<File>(URL).await? {
        Some(f) => Ok(f.decks),
        None => Err("the precon list isn't on the server".into()),
    }
}

impl Precon {
    fn year(&self) -> &str {
        self.date.get(..4).unwrap_or("")
    }

    /// Every word typed is somewhere in the deck's name, commanders, set
    /// code or year (so "atraxa 2025" or "c13 riku" both work).
    pub fn matches(&self, filter: &str) -> bool {
        let hay = format!("{} {} {} {}", self.name, self.commanders.join(" "), self.set, self.year()).to_lowercase();
        filter.to_lowercase().split_whitespace().all(|w| hay.contains(w))
    }
}

/// The search and the list. Returns the deck to open, if one was clicked.
pub fn show(ui: &mut egui::Ui, state: &State, filter: &mut String) -> Option<Precon> {
    let decks = match state {
        State::NotLoaded | State::Loading => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading the precon list…");
            });
            return None;
        }
        State::Failed(e) => {
            ui.colored_label(theme::error(), format!("Couldn't load the precon list: {e}"));
            return None;
        }
        State::Loaded(d) => d,
    };
    ui.horizontal(|ui| {
        let clear = !filter.is_empty();
        let width = ui.available_width() - if clear { 34.0 } else { 0.0 };
        touch_keyboard::note(ui.add(
            egui::TextEdit::singleline(filter).hint_text("🔍 Deck, commander, set or year").desired_width(width),
        ));
        if clear && ui.button("×").on_hover_text("Clear the search").clicked() {
            filter.clear();
        }
    });
    let shown: Vec<&Precon> = decks.iter().filter(|p| p.matches(filter)).collect();
    let count = if shown.len() == decks.len() {
        format!("All {} Commander precons, newest first.", decks.len())
    } else {
        format!("{} of {} precons.", shown.len(), decks.len())
    };
    ui.label(RichText::new(count).weak());
    let mut chosen = None;
    egui::ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
        for p in shown {
            ui.horizontal(|ui| {
                if ui.button("Open").on_hover_text("Look the deck's cards up and open it").clicked() {
                    chosen = Some(p.clone());
                }
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        let identity: Vec<String> = p.colours.chars().map(String::from).collect();
                        identity_pips(ui, &identity);
                        ui.add(egui::Label::new(RichText::new(&p.name).strong()).wrap());
                    });
                    let about = format!("{} · {} {}", p.commanders.join(" & "), p.set, p.year());
                    ui.add(egui::Label::new(RichText::new(about).weak()).wrap());
                });
            });
            ui.add_space(2.0);
        }
    });
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::importer;

    fn decks() -> Vec<Precon> {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/precons.json");
        let text = std::fs::read_to_string(path).expect("assets/precons.json (tools/make_precons.py)");
        serde_json::from_str::<File>(&text).unwrap().decks
    }

    /// Every precon reads as a 100-card list with its commander marked,
    /// and every card as an exact printing (set and number).
    #[test]
    fn every_precon_parses_to_100() {
        let decks = decks();
        assert!(decks.len() >= 206, "{} decks", decks.len());
        for p in &decks {
            let w = importer::parse(&p.list).unwrap_or_else(|e| panic!("{}: {e}", p.name));
            assert!(w.commander.is_some(), "{}: no commander", p.name);
            let total: u32 =
                1 + w.cards.iter().map(|c| c.copies).sum::<u32>() + w.basics.values().sum::<u32>();
            assert_eq!(total, 100, "{}", p.name);
            for c in w.cards.iter().chain(w.commander.iter()) {
                assert!(matches!(c.ident, importer::Ident::Printing { .. }), "{}: {:?}", p.name, c.ident);
            }
        }
    }

    /// Every precon's every card looked up on Scryfall by set and number,
    /// as the Import window does. About 4 minutes (Scryfall's rate limit).
    #[test]
    #[ignore]
    fn live_every_precon_resolves() {
        let mut missing = Vec::new();
        for p in decks() {
            let r = crate::scryfall::block(importer::resolve(importer::parse(&p.list).unwrap())).unwrap();
            if r.commander.is_none() {
                missing.push(format!("{}: commander not found", p.name));
            }
            if !r.not_found.is_empty() {
                missing.push(format!("{}: {}", p.name, r.not_found.join(", ")));
            }
        }
        assert!(missing.is_empty(), "{}", missing.join("\n"));
    }

    #[test]
    fn search_words_anywhere() {
        let decks = decks();
        let riku = decks.iter().find(|p| p.name == "Mirror Mastery").unwrap();
        assert!(riku.matches("riku cmd"));
        assert!(riku.matches("MIRROR 2011"));
        assert!(!riku.matches("riku 2012"));
    }
}
