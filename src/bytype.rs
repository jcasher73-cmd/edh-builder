//! The "Cards by type" pane of the Building the Deck window: every card
//! EDHREC suggests for the commander, under its card type (Creatures,
//! Instants, Sorceries, Artifacts, Enchantments...), each with its synergy,
//! the share of decks that play it, and its price, best synergy first.
//!
//! EDHREC's lists already come by type ("Creatures", "Utility Artifacts",
//! "Mana Artifacts", "Utility Lands"...), and its cards carry no type line,
//! so the type is the list a card is in. A card found only in the mixed
//! lists ("Top Cards", "New Cards", "High Synergy Cards", "Game Changers")
//! goes under Other. Without an EDHREC page the suggestions are Scryfall's
//! most-played cards, which do carry a type line (and no synergy).

use eframe::egui::{self, RichText};

use crate::deck::{self, Deck};
use crate::edhrec::CardList;
use crate::scryfall::{self, Card};

/// One suggested card.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub type_line: Option<String>,
    /// EDHREC synergy (`None` without an EDHREC page).
    pub synergy: Option<f32>,
    /// Share of this commander's decks that play it.
    pub inclusion: Option<f32>,
}

/// The type group an EDHREC list's cards belong to; `None` for the mixed
/// lists.
fn group_of_list(header: &str) -> Option<&'static str> {
    let h = header.to_lowercase();
    for (word, group) in [
        ("creature", "Creatures"),
        ("planeswalker", "Planeswalkers"),
        ("battle", "Battles"),
        ("instant", "Instants"),
        ("sorcer", "Sorceries"),
        ("artifact", "Artifacts"),
        ("enchantment", "Enchantments"),
        ("land", "Lands"),
    ] {
        if h.contains(word) {
            return Some(group);
        }
    }
    None
}

/// EDHREC's lists sorted into type groups, in the deck panel's order, each
/// group best synergy first. A card is listed once.
pub fn from_edhrec(lists: &[CardList]) -> Vec<(&'static str, Vec<Row>)> {
    let mut group: std::collections::HashMap<&str, &'static str> = std::collections::HashMap::new();
    for list in lists {
        if let Some(g) = group_of_list(&list.header) {
            for cv in &list.cardviews {
                group.entry(cv.name.as_str()).or_insert(g);
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    let mut rows: Vec<(&'static str, Row)> = Vec::new();
    for cv in lists.iter().flat_map(|l| &l.cardviews) {
        if !seen.insert(cv.name.as_str()) {
            continue;
        }
        let g = group.get(cv.name.as_str()).copied().unwrap_or("Other");
        rows.push((
            g,
            Row {
                id: cv.id.clone(),
                name: cv.name.clone(),
                type_line: None,
                synergy: Some(cv.synergy),
                inclusion: Some(cv.inclusion()),
            },
        ));
    }
    grouped(rows)
}

/// Scryfall's most-played cards (no EDHREC page), by their type lines, in
/// the order Scryfall gave (most played first).
pub fn from_popular(cards: &[Card]) -> Vec<(&'static str, Vec<Row>)> {
    let rows = cards
        .iter()
        .map(|c| {
            let g = c.type_line.as_deref().map_or("Other", deck::group_for);
            (g, Row { id: c.id.clone(), name: c.name.clone(), type_line: c.type_line.clone(), synergy: None, inclusion: None })
        })
        .collect();
    grouped(rows)
}

fn grouped(rows: Vec<(&'static str, Row)>) -> Vec<(&'static str, Vec<Row>)> {
    let mut out = Vec::new();
    for g in deck::GROUPS {
        let mut in_group: Vec<Row> = rows.iter().filter(|(rg, _)| *rg == g).map(|(_, r)| r.clone()).collect();
        // Stable: equal synergy (or none) keeps the source order.
        in_group.sort_by(|a, b| b.synergy.unwrap_or(0.0).total_cmp(&a.synergy.unwrap_or(0.0)));
        if !in_group.is_empty() {
            out.push((g, in_group));
        }
    }
    out
}

/// What the pane needs besides the cards.
pub struct Input<'a> {
    pub price: &'a dyn Fn(&str) -> Option<f32>,
    /// The Budget rule: hide what it doesn't allow (`None`: Budget off).
    pub keep: Option<&'a dyn Fn(&str) -> bool>,
    /// "under $1.00 each", for the line saying what's hidden.
    pub budget_rule: String,
    pub prices_loading: bool,
}

/// Draws the pane; returns the card whose + was clicked.
pub fn show(ui: &mut egui::Ui, groups: &[(&'static str, Vec<Row>)], deck: &Deck, input: Input) -> Option<Row> {
    let mut add = None;
    ui.label(
        RichText::new(
            "Everything EDHREC suggests for this commander, by card type, best synergy first. Synergy: how much \
             more this commander's decks play the card than other decks in its colours. In decks: the share of \
             this commander's decks that run it.",
        )
        .weak(),
    );
    if input.prices_loading {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(RichText::new("Looking up prices…").weak());
        });
    }
    if groups.is_empty() {
        ui.label(RichText::new("No suggestions yet.").weak());
        return None;
    }
    if input.keep.is_some() {
        ui.label(
            RichText::new(format!("Budget: Yes, so only cards {} are listed.", input.budget_rule))
                .color(crate::theme::info()),
        );
    }
    egui::ScrollArea::vertical().id_salt("by-type").auto_shrink(false).show(ui, |ui| {
        for (group, rows) in groups {
            let shown: Vec<&Row> = rows.iter().filter(|r| input.keep.is_none_or(|k| k(&r.id))).collect();
            let header = if shown.len() < rows.len() {
                format!("{group} ({} of {})", shown.len(), rows.len())
            } else {
                format!("{group} ({})", rows.len())
            };
            egui::CollapsingHeader::new(header).id_salt(("by-type", *group)).default_open(true).show(ui, |ui| {
                if shown.is_empty() {
                    ui.label(RichText::new("None within the budget.").weak());
                    return;
                }
                egui::Grid::new(("by-type-grid", *group)).striped(true).num_columns(5).show(ui, |ui| {
                    ui.label("");
                    ui.strong("Card");
                    ui.strong("Synergy");
                    ui.strong("In decks");
                    ui.strong("Price");
                    ui.end_row();
                    for r in shown {
                        if crate::add_button(ui, Some(deck), &r.name) {
                            add = Some(r.clone());
                        }
                        let image = scryfall::image_url_for_id(&r.id);
                        ui.add(egui::Label::new(&r.name).sense(egui::Sense::hover())).on_hover_ui(move |ui| {
                            ui.add(egui::Image::new(image.as_str()).max_width(240.0));
                        });
                        match r.synergy {
                            Some(s) => {
                                let pct = s * 100.0;
                                let colour = if pct >= 20.0 {
                                    crate::theme::good()
                                } else if pct < 0.0 {
                                    egui::Color32::GRAY
                                } else {
                                    ui.visuals().text_color()
                                };
                                ui.colored_label(colour, format!("{pct:+.0}%"));
                            }
                            None => {
                                ui.label(RichText::new("—").weak());
                            }
                        }
                        match r.inclusion {
                            Some(i) => ui.label(format!("{:.0}%", i * 100.0)),
                            None => ui.label(RichText::new("—").weak()),
                        };
                        crate::price_cell(ui, (input.price)(&r.id));
                        ui.end_row();
                    }
                });
            });
        }
    });
    add
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edhrec::CardView;

    fn cv(name: &str, synergy: f32) -> CardView {
        CardView {
            id: format!("id-{name}"),
            name: name.into(),
            synergy,
            num_decks: 1,
            potential_decks: 4,
            url: String::new(),
        }
    }

    fn list(header: &str, cards: Vec<CardView>) -> CardList {
        CardList { header: header.into(), cardviews: cards }
    }

    #[test]
    fn edhrec_lists_become_type_groups() {
        let lists = vec![
            list("Top Cards", vec![cv("Sol Ring", 0.1), cv("Mystery", 0.5)]),
            list("Creatures", vec![cv("Elf", 0.05), cv("Dragon", 0.4)]),
            list("Utility Artifacts", vec![cv("Orb", 0.2)]),
            list("Mana Artifacts", vec![cv("Sol Ring", 0.1)]),
            list("Utility Lands", vec![cv("Crypt", 0.3)]),
            list("Lands", vec![cv("Command Tower", 0.0)]),
            list("Instants", vec![cv("Bolt", 0.0)]),
        ];
        let g = from_edhrec(&lists);
        let names: Vec<(&str, Vec<&str>)> =
            g.iter().map(|(g, rows)| (*g, rows.iter().map(|r| r.name.as_str()).collect())).collect();
        assert_eq!(
            names,
            vec![
                ("Creatures", vec!["Dragon", "Elf"]),
                ("Instants", vec!["Bolt"]),
                ("Artifacts", vec!["Orb", "Sol Ring"]),
                ("Lands", vec!["Crypt", "Command Tower"]),
                ("Other", vec!["Mystery"]),
            ],
            "Sol Ring is listed once, under its type list rather than Top Cards"
        );
        assert_eq!(g[0].1[0].inclusion, Some(0.25));
    }

    #[test]
    fn group_names_from_headers() {
        assert_eq!(group_of_list("Sorceries"), Some("Sorceries"));
        assert_eq!(group_of_list("Mana Artifacts"), Some("Artifacts"));
        assert_eq!(group_of_list("High Synergy Cards"), None);
        assert_eq!(group_of_list("Game Changers"), None);
    }
}
