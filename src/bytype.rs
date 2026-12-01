//! The "Cards by type" pane of the Building the Deck window: every card
//! EDHREC suggests for the commander, under its card type (Creatures,
//! Instants, Sorceries, Artifacts, Enchantments...), each with its synergy,
//! the share of decks that play it, and its price, best synergy first.
//!
//! EDHREC's lists already come by type ("Creatures", "Utility Artifacts",
//! "Mana Artifacts", "Utility Lands"...), and its cards carry no type line,
//! so the type is the list a card is in. A card found only in the mixed
//! lists ("Top Cards", "New Cards", "High Synergy Cards", "Game Changers")
//! takes its type from Scryfall (see `from_edhrec`). Without an EDHREC page the suggestions are Scryfall's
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
///
/// EDHREC puts each card in ONE list: a card in "Top Cards" is left out of
/// "Creatures" (Nazgûl for Sauron, 2026-12-01; about 25 of Sauron's cards
/// were in the mixed lists, among them the most played). So those cards take
/// their type from Scryfall's type line, by card id (`type_line_of`, which
/// the suggestions' price lookup fills in), and only go under Other until
/// it's known.
pub fn from_edhrec(lists: &[CardList], type_line_of: &dyn Fn(&str) -> Option<String>) -> Vec<(&'static str, Vec<Row>)> {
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
        let type_line = type_line_of(&cv.id);
        let g = group
            .get(cv.name.as_str())
            .copied()
            .or_else(|| type_line.as_deref().map(deck::group_for))
            .unwrap_or("Other");
        rows.push((
            g,
            Row {
                id: cv.id.clone(),
                name: cv.name.clone(),
                type_line,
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

/// The Find box's state, kept in egui's memory between frames.
#[derive(Clone, Default)]
struct FindState {
    text: String,
    /// Which match is shown (wraps round).
    at: usize,
    /// Scroll to it: set by typing or Next, cleared once it has been drawn
    /// (its group may need a frame to open first).
    pending: bool,
}

/// What the list needs from the Find box this frame.
struct Find {
    /// The card to highlight.
    target: Option<String>,
    /// Scroll to it this frame.
    jump: bool,
    id: egui::Id,
}

/// Names matching `text` (any part of the name, any case), in list order,
/// and those of them the Budget rule hides.
fn matches<'a>(groups: &'a [(&'static str, Vec<Row>)], text: &str, keep: Option<&dyn Fn(&str) -> bool>) -> (Vec<&'a str>, Vec<&'a str>) {
    let needle = text.trim().to_lowercase();
    let (mut shown, mut hidden) = (Vec::new(), Vec::new());
    if needle.is_empty() {
        return (shown, hidden);
    }
    for r in groups.iter().flat_map(|(_, rows)| rows) {
        if r.name.to_lowercase().contains(&needle) {
            if keep.is_none_or(|k| k(&r.id)) {
                shown.push(r.name.as_str());
            } else {
                hidden.push(r.name.as_str());
            }
        }
    }
    (shown, hidden)
}

/// "Find: [____] 2 of 5  Next": the browser's own find can't see into the
/// app (it's drawn, not text), so this brings a card into view instead.
fn find_bar(ui: &mut egui::Ui, groups: &[(&'static str, Vec<Row>)], input: &Input) -> Find {
    let id = ui.id().with("by-type-find");
    let mut st: FindState = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let shown = ui.horizontal_wrapped(|ui| {
        ui.label("Find:");
        let field = crate::touch_keyboard::note(ui.add(
            egui::TextEdit::singleline(&mut st.text).hint_text("card name").desired_width(170.0),
        ));
        if field.changed() {
            st.at = 0;
            st.pending = true;
        }
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        // After the edit, so a letter just typed counts this frame.
        let (shown, hidden) = matches(groups, &st.text, input.keep);
        if st.text.trim().is_empty() {
            return shown;
        }
        match shown.len() {
            0 if !hidden.is_empty() => {
                ui.label(RichText::new(format!("{}: hidden by Budget", hidden[0])).color(crate::theme::warn()));
            }
            0 => {
                ui.label(RichText::new("Not among the suggestions").weak());
            }
            n => {
                ui.label(format!("{} of {n}", st.at % n + 1));
                if (ui.add_enabled(n > 1, egui::Button::new("Next")).clicked() || enter) && n > 1 {
                    st.at = (st.at + 1) % n;
                    st.pending = true;
                }
            }
        }
        if ui.small_button("×").on_hover_text("Clear").clicked() {
            st = FindState::default();
            return Vec::new();
        }
        shown
    })
    .inner;
    let target = (!shown.is_empty()).then(|| shown[st.at % shown.len()].to_string());
    let jump = st.pending && target.is_some();
    ui.data_mut(|d| d.insert_temp(id, st));
    Find { target, jump, id }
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
    let find = find_bar(ui, groups, &input);
    let mut scrolled = false;
    egui::ScrollArea::vertical().id_salt("by-type").auto_shrink(false).show(ui, |ui| {
        for (group, rows) in groups {
            let shown: Vec<&Row> = rows.iter().filter(|r| input.keep.is_none_or(|k| k(&r.id))).collect();
            let header = if shown.len() < rows.len() {
                format!("{group} ({} of {})", shown.len(), rows.len())
            } else {
                format!("{group} ({})", rows.len())
            };
            let found_here = find.target.as_ref().is_some_and(|t| shown.iter().any(|r| r.name == *t));
            egui::CollapsingHeader::new(header)
                .id_salt(("by-type", *group))
                .default_open(true)
                // A found card's group opens, even if it was folded away.
                .open((found_here && find.jump).then_some(true))
                .show(ui, |ui| {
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
                        let found = find.target.as_deref() == Some(r.name.as_str());
                        let mut name = RichText::new(&r.name);
                        if found {
                            name = name.strong().background_color(crate::theme::mix(
                                ui.visuals().panel_fill,
                                crate::theme::good(),
                                0.35,
                            ));
                        }
                        let label = ui.add(egui::Label::new(name).sense(egui::Sense::hover())).on_hover_ui(move |ui| {
                            ui.add(egui::Image::new(image.as_str()).max_width(240.0));
                        });
                        if found && find.jump {
                            label.scroll_to_me(Some(egui::Align::Center));
                            scrolled = true;
                        }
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
    if scrolled {
        ui.data_mut(|d| d.get_temp_mut_or_default::<FindState>(find.id).pending = false);
    }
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
        let unknown = |_: &str| None;
        let g = from_edhrec(&lists, &unknown);
        let names = |g: &[(&'static str, Vec<Row>)]| -> Vec<(&'static str, Vec<String>)> {
            g.iter().map(|(g, rows)| (*g, rows.iter().map(|r| r.name.clone()).collect())).collect()
        };
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            names(&g),
            vec![
                ("Creatures", v(&["Dragon", "Elf"])),
                ("Instants", v(&["Bolt"])),
                ("Artifacts", v(&["Orb", "Sol Ring"])),
                ("Lands", v(&["Crypt", "Command Tower"])),
                ("Other", v(&["Mystery"])),
            ],
            "Sol Ring is listed once, under its type list rather than Top Cards"
        );
        assert_eq!(g[0].1[0].inclusion, Some(0.25));

        // EDHREC's real shape (Sauron, 2026-12-01): Nazgûl only in Top Cards.
        // With Scryfall's type lines it goes under Creatures; the type list
        // still wins where there is one, and an unknown card stays in Other.
        let lists = vec![
            list("Top Cards", vec![cv("Nazgûl", 0.6), cv("Reanimate", 0.1), cv("Mystery", 0.5)]),
            list("Creatures", vec![cv("Lord of the Nazgûl", 0.3)]),
        ];
        let scryfall = |id: &str| match id {
            "id-Nazgûl" => Some("Creature — Wraith Knight".to_string()),
            "id-Reanimate" => Some("Sorcery".to_string()),
            "id-Lord of the Nazgûl" => Some("Legendary Creature — Wraith Noble".to_string()),
            _ => None,
        };
        let g = from_edhrec(&lists, &scryfall);
        assert_eq!(
            names(&g),
            vec![
                ("Creatures", v(&["Nazgûl", "Lord of the Nazgûl"])),
                ("Sorceries", v(&["Reanimate"])),
                ("Other", v(&["Mystery"])),
            ]
        );
        assert_eq!(g[0].1[0].type_line.as_deref(), Some("Creature — Wraith Knight"));
    }

    #[test]
    fn find_matches_in_list_order() {
        let g = from_edhrec(&[
            list("Creatures", vec![cv("Relentless Rats", 0.5), cv("Rat Colony", 0.1)]),
            list("Instants", vec![cv("Pirate's Pillage", 0.2), cv("Dark Ritual", 0.2)]),
        ], &|_| None);
        let keep_all = None;
        assert_eq!(matches(&g, " RAT", keep_all).0, ["Relentless Rats", "Rat Colony", "Pirate's Pillage"]);
        assert_eq!(matches(&g, "colony", keep_all).0, ["Rat Colony"]);
        assert!(matches(&g, "  ", keep_all).0.is_empty(), "an empty box finds nothing");
        // Budget hides Rat Colony: it's reported, not jumped to.
        let cheap = |id: &str| id != "id-Rat Colony";
        let (shown, hidden) = matches(&g, "colony", Some(&cheap));
        assert!(shown.is_empty());
        assert_eq!(hidden, ["Rat Colony"]);
    }

    #[test]
    fn group_names_from_headers() {
        assert_eq!(group_of_list("Sorceries"), Some("Sorceries"));
        assert_eq!(group_of_list("Mana Artifacts"), Some("Artifacts"));
        assert_eq!(group_of_list("High Synergy Cards"), None);
        assert_eq!(group_of_list("Game Changers"), None);
    }
}
