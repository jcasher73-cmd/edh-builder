//! The deckbuilding template from The Command Zone podcast, episode 658,
//! "Commander Deckbuilding Template for the New Era" (February 2025):
//! 38 lands, 10 ramp, 12 card advantage, 12 targeted disruption, 6 mass
//! disruption, about 30 plan cards. Those add up to more than 99 on purpose:
//! a card that does two jobs (removal that draws) counts for both.
//! Numbers checked 2026-11-29 against several write-ups of the episode.
//!
//! What each card does comes from Scryfall Tagger's crowd-sourced function
//! tags, looked up once per card and saved with the deck:
//! - Ramp: `otag:ramp`. Card advantage: `otag:card-advantage`.
//! - Targeted disruption: `otag:removal` but not a board wipe.
//! - Mass disruption: `otag:board-wipe`.
//! - Plan: non-land cards with none of those, i.e. the cards that do what
//!   the deck is for.
//!   Lands count only as lands.

use crate::deck::{self, Deck};
use crate::scryfall::Card;
use eframe::egui::{self, Color32, RichText};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Role name saved in the deck -> Scryfall tag.
pub const TAGS: [(&str, &str); 4] = [
    ("ramp", "ramp"),
    ("draw", "card-advantage"),
    ("removal", "removal"),
    ("wipe", "board-wipe"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Targets {
    pub lands: u32,
    pub ramp: u32,
    pub draw: u32,
    pub targeted: u32,
    pub mass: u32,
    pub plan: u32,
}

/// The Command Zone's numbers.
pub const COMMAND_ZONE: Targets = Targets { lands: 38, ramp: 10, draw: 12, targeted: 12, mass: 6, plan: 30 };

impl Default for Targets {
    fn default() -> Self {
        COMMAND_ZONE
    }
}

/// Looks up which roles each card has. Every name asked about gets an
/// entry, empty if it has none. 4 tags, one request per 15 cards each.
pub async fn look_up_roles(names: &[String]) -> Result<HashMap<String, Vec<String>>, String> {
    let mut roles: HashMap<String, Vec<String>> = names.iter().map(|n| (n.clone(), Vec::new())).collect();
    for (role, tag) in TAGS {
        for name in crate::scryfall::names_with_tag(tag, names).await? {
            if let Some(r) = roles.get_mut(&name) {
                r.push(role.to_string());
            }
        }
    }
    Ok(roles)
}

/// The Scryfall search for popular cards of a category in these colours,
/// most played first. `None` for lands and plan cards, which aren't tags.
pub fn suggestion_query(cat: Category, identity: &[String]) -> Option<String> {
    let tag = match cat {
        Category::Ramp => "otag:ramp",
        Category::Draw => "otag:card-advantage",
        Category::Targeted => "otag:removal -otag:board-wipe",
        Category::Mass => "otag:board-wipe",
        Category::Lands | Category::Plan => return None,
    };
    let ci = if identity.is_empty() { "c".to_string() } else { identity.concat() };
    Some(format!("{tag} -t:land legal:commander id<={ci}"))
}

/// The four tag searches for a commander's colours: four requests.
pub async fn load_suggestions(identity: &[String]) -> Result<HashMap<&'static str, Vec<Card>>, String> {
    let mut out = HashMap::new();
    for cat in Category::ALL {
        if let Some(q) = suggestion_query(cat, identity) {
            out.insert(cat.label(), crate::scryfall::search(&q).await?.data);
        }
    }
    Ok(out)
}

/// A card suggested for a category.
pub struct Pick {
    pub id: String,
    pub name: String,
    pub type_line: Option<String>,
    pub image: String,
    /// "in 45% of this commander's decks", or "popular".
    pub note: String,
}

/// How this commander's EDHREC decks play a card: share of decks, synergy.
pub type EdhrecPlay = HashMap<String, (f32, f32)>;

/// Up to 10 cards for a category the deck is short on: ones this commander's
/// EDHREC decks play first (most played first), then generally popular ones.
/// Never a card already in the deck or the commander.
pub fn picks(candidates: &[Card], deck: &Deck, edhrec: &EdhrecPlay) -> Vec<Pick> {
    let fresh = candidates.iter().filter(|c| !deck.contains(&c.name));
    let (mut played, popular): (Vec<&Card>, Vec<&Card>) = fresh.partition(|c| edhrec.contains_key(&c.name));
    played.sort_by(|a, b| edhrec[&b.name].0.total_cmp(&edhrec[&a.name].0));
    played
        .into_iter()
        .map(|c| (c, format!("in {:.0}% of this commander's decks", edhrec[&c.name].0 * 100.0)))
        .chain(popular.into_iter().map(|c| (c, "popular in these colours".to_string())))
        .take(10)
        .map(|(c, note)| Pick {
            id: c.id.clone(),
            name: c.name.clone(),
            type_line: c.type_line.clone(),
            image: c.image_url(),
            note,
        })
        .collect()
}

/// Plan-card suggestions: `pool` is EDHREC's best-synergy cards for the
/// commander (or, with no EDHREC page, its most-played cards in colour),
/// already ordered; anything that's a land or in one of the tag searches is
/// left out, as it would count toward another category.
pub fn plan_picks(pool: Vec<Pick>, deck: &Deck, tagged: &HashMap<&'static str, Vec<Card>>) -> Vec<Pick> {
    let in_tags = |name: &str| tagged.values().flatten().any(|c| c.name == name);
    pool.into_iter()
        .filter(|p| !deck.contains(&p.name) && !in_tags(&p.name))
        .filter(|p| !p.type_line.as_deref().is_some_and(|t| t.contains("Land")))
        .take(10)
        .collect()
}

pub enum Suggestions {
    Loading,
    Loaded(HashMap<&'static str, Vec<Card>>),
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Lands,
    Ramp,
    Draw,
    Targeted,
    Mass,
    Plan,
}

impl Category {
    pub const ALL: [Category; 6] =
        [Category::Lands, Category::Ramp, Category::Draw, Category::Targeted, Category::Mass, Category::Plan];

    pub fn label(self) -> &'static str {
        match self {
            Category::Lands => "Lands",
            Category::Ramp => "Ramp",
            Category::Draw => "Card advantage",
            Category::Targeted => "Targeted disruption",
            Category::Mass => "Mass disruption",
            Category::Plan => "Plan cards",
        }
    }

    pub fn explain(self) -> &'static str {
        match self {
            Category::Lands => "Lands, basics included.",
            Category::Ramp => "Extra mana: rocks, dorks, land searching.",
            Category::Draw => "Draw, impulse draw, card selection that nets cards.",
            Category::Targeted => "Removal aimed at one thing: kill, exile, bounce, counter.",
            Category::Mass => "Board wipes and other mass removal.",
            Category::Plan => "Everything else: the cards that do what the deck is for.",
        }
    }

    fn target(self, t: &Targets) -> u32 {
        match self {
            Category::Lands => t.lands,
            Category::Ramp => t.ramp,
            Category::Draw => t.draw,
            Category::Targeted => t.targeted,
            Category::Mass => t.mass,
            Category::Plan => t.plan,
        }
    }

    fn target_mut(self, t: &mut Targets) -> &mut u32 {
        match self {
            Category::Lands => &mut t.lands,
            Category::Ramp => &mut t.ramp,
            Category::Draw => &mut t.draw,
            Category::Targeted => &mut t.targeted,
            Category::Mass => &mut t.mass,
            Category::Plan => &mut t.plan,
        }
    }
}

/// The deck's cards in each category. A card can be in more than one.
/// Cards whose roles aren't known yet are in none (counted in `unknown`).
pub struct Fill {
    pub cards: HashMap<&'static str, Vec<String>>,
    pub lands: u32,
    pub unknown: u32,
}

impl Fill {
    pub fn count(&self, c: Category) -> u32 {
        match c {
            Category::Lands => self.lands,
            _ => self.cards.get(c.label()).map_or(0, |v| v.len() as u32),
        }
    }
}

/// The one category a non-land card is shown under in the Deck view, when
/// it fits several: ramp, then card advantage, then mass, then targeted.
pub fn primary(roles: Option<&Vec<String>>) -> Option<Category> {
    let roles = roles?;
    let has = |r: &str| roles.iter().any(|x| x == r);
    Some(if has("ramp") {
        Category::Ramp
    } else if has("draw") {
        Category::Draw
    } else if has("wipe") {
        Category::Mass
    } else if has("removal") {
        Category::Targeted
    } else {
        Category::Plan
    })
}

pub fn fill(deck: &Deck) -> Fill {
    let mut cards: HashMap<&'static str, Vec<String>> = HashMap::new();
    let mut unknown = 0;
    for c in deck.cards.iter().filter(|c| !c.is_land()) {
        let Some(roles) = &c.roles else {
            unknown += 1;
            continue;
        };
        let has = |r: &str| roles.iter().any(|x| x == r);
        let mut put = |cat: Category| cards.entry(cat.label()).or_default().push(c.name.clone());
        if has("ramp") {
            put(Category::Ramp);
        }
        if has("draw") {
            put(Category::Draw);
        }
        if has("wipe") {
            put(Category::Mass);
        } else if has("removal") {
            put(Category::Targeted);
        }
        if !["ramp", "draw", "removal", "wipe"].iter().any(|r| has(r)) {
            put(Category::Plan);
        }
    }
    for list in cards.values_mut() {
        list.sort();
    }
    Fill { cards, lands: deck.land_count(), unknown }
}

pub enum Edit {
    Targets(Targets),
    /// Set the Mana base land total to the template's land count.
    MatchLands(u32),
    Add { id: String, name: String, type_line: Option<String> },
    OpenManaBase,
    RetrySuggestions,
}

/// What the window needs for suggestions: the tag searches, how this
/// commander's EDHREC decks play cards, and the plan-card pool.
pub struct SuggestInput<'a> {
    pub tagged: &'a Suggestions,
    pub edhrec: &'a EdhrecPlay,
    pub plan_pool: Vec<Pick>,
}

pub fn show(ui: &mut egui::Ui, deck: &Deck, sugg: SuggestInput) -> Vec<Edit> {
    let mut edits = Vec::new();
    let f = fill(deck);
    let mut targets = deck.template.unwrap_or_default();
    let before = targets;

    ui.label(
        RichText::new(
            "The Command Zone's deckbuilding template (episode 658, 2025). Targets add up to more than 99 on \
             purpose: a card that does two jobs counts for both. Change any target to suit the deck.",
        )
        .weak(),
    );
    if f.unknown > 0 {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!("Sorting {} card{} into categories…", f.unknown, if f.unknown == 1 { "" } else { "s" }));
        });
    }
    ui.add_space(6.0);

    egui::ScrollArea::vertical().show(ui, |ui| {
        egui::Grid::new("template").num_columns(4).spacing([14.0, 8.0]).show(ui, |ui| {
            ui.strong("Category");
            ui.strong("Target");
            ui.strong("In deck");
            ui.strong("");
            ui.end_row();
            for cat in Category::ALL {
                let have = f.count(cat);
                ui.label(cat.label()).on_hover_text(cat.explain());
                ui.add(egui::DragValue::new(cat.target_mut(&mut targets)).range(0..=99));
                let want = cat.target(&targets);
                ui.label(format!("{have} / {want}"));
                ui.horizontal(|ui| {
                    progress(ui, have, want);
                    let (text, colour) = if have >= want {
                        ("✓".to_string(), Color32::from_rgb(110, 200, 110))
                    } else {
                        (format!("need {}", want - have), Color32::from_rgb(230, 160, 60))
                    };
                    ui.colored_label(colour, text);
                });
                ui.end_row();
            }
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Reset to Command Zone numbers").clicked() {
                targets = COMMAND_ZONE;
            }
            let lands = targets.lands.clamp(deck::LAND_TARGET_MIN, deck::LAND_TARGET_MAX);
            let set = ui.add_enabled(deck.land_target() != lands, egui::Button::new(format!("Set land total to {lands}")));
            if set.on_hover_text("Sets the Mana base land total, which tops up basics to match").clicked() {
                edits.push(Edit::MatchLands(lands));
            }
        });
        ui.separator();

        let short: Vec<Category> = Category::ALL.into_iter().filter(|c| f.count(*c) < c.target(&targets)).collect();
        if !short.is_empty() {
            ui.heading("Suggestions");
            suggestions(ui, deck, &f, &targets, &short, sugg, &mut edits);
            ui.separator();
        }

        ui.heading("In the deck");
        for cat in Category::ALL.into_iter().filter(|c| *c != Category::Lands) {
            let list = f.cards.get(cat.label()).map(Vec::as_slice).unwrap_or(&[]);
            egui::CollapsingHeader::new(format!("{} ({})", cat.label(), list.len()))
                .id_salt(cat.label())
                .show(ui, |ui| {
                    if list.is_empty() {
                        ui.label(RichText::new("None yet.").weak());
                    }
                    for name in list {
                        ui.label(name);
                    }
                });
        }
        ui.label(
            RichText::new(
                "Categories come from Scryfall Tagger's crowd-sourced tags, so the odd card may sit somewhere \
                 you'd argue with.",
            )
            .weak(),
        );
    });

    if targets != before {
        edits.push(Edit::Targets(targets));
    }
    edits
}

/// One open drop-down per short category, up to 10 cards each with a +.
fn suggestions(
    ui: &mut egui::Ui,
    deck: &Deck,
    f: &Fill,
    targets: &Targets,
    short: &[Category],
    sugg: SuggestInput,
    edits: &mut Vec<Edit>,
) {
    let tagged = match sugg.tagged {
        Suggestions::Loaded(t) => Some(t),
        Suggestions::Loading => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Finding cards for the categories you're short on…");
            });
            None
        }
        Suggestions::Failed(e) => {
            ui.colored_label(Color32::LIGHT_RED, format!("Couldn't load suggestions: {e}"));
            if ui.button("Try again").clicked() {
                edits.push(Edit::RetrySuggestions);
            }
            None
        }
    };
    let mut plan_pool = Some(sugg.plan_pool);
    for &cat in short {
        let need = cat.target(targets) - f.count(cat);
        let header = format!("{} (need {need})", cat.label());
        if cat == Category::Lands {
            ui.horizontal(|ui| {
                ui.strong(header);
                if ui.button("Open Mana base…").clicked() {
                    edits.push(Edit::OpenManaBase);
                }
            });
            if !deck.auto_basics {
                ui.label(RichText::new("Automatic basics are off, so add lands there or by hand.").weak());
            }
            continue;
        }
        let Some(tagged) = tagged else { continue };
        let list = match cat {
            Category::Plan => plan_picks(plan_pool.take().unwrap_or_default(), deck, tagged),
            _ => picks(tagged.get(cat.label()).map(Vec::as_slice).unwrap_or(&[]), deck, sugg.edhrec),
        };
        egui::CollapsingHeader::new(header).id_salt(("suggest", cat.label())).default_open(true).show(ui, |ui| {
            if list.is_empty() {
                ui.label(RichText::new("Nothing left to suggest here.").weak());
            }
            for p in list {
                ui.horizontal(|ui| {
                    if ui.small_button("+").on_hover_text("Add to deck").clicked() {
                        edits.push(Edit::Add { id: p.id.clone(), name: p.name.clone(), type_line: p.type_line.clone() });
                    }
                    let image = p.image.clone();
                    ui.label(&p.name).on_hover_ui(move |ui| {
                        ui.add(egui::Image::new(image.as_str()).max_width(240.0));
                    });
                    ui.label(RichText::new(&p.note).weak().small());
                });
            }
        });
    }
}

fn progress(ui: &mut egui::Ui, have: u32, want: u32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(120.0, 10.0), egui::Sense::hover());
    let share = if want == 0 { 1.0 } else { (have as f32 / want as f32).min(1.0) };
    let colour = if have >= want { Color32::from_rgb(110, 200, 110) } else { Color32::from_rgb(230, 160, 60) };
    ui.painter().rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
    let mut filled = rect;
    filled.set_width(rect.width() * share);
    ui.painter().rect_filled(filled, 3.0, colour);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(d: &mut Deck, name: &str, type_line: &str, roles: &[&str]) {
        d.add(name, name, Some(type_line.into()));
        d.set_roles(name, roles.iter().map(|s| s.to_string()).collect());
    }

    #[test]
    fn sorts_into_categories() {
        let mut d = Deck::new("c", "Cmd");
        d.auto_basics = false;
        card(&mut d, "Sol Ring", "Artifact", &["ramp"]);
        card(&mut d, "Rhystic Study", "Enchantment", &["draw"]);
        card(&mut d, "Swords to Plowshares", "Instant", &["removal"]);
        card(&mut d, "Wrath of God", "Sorcery", &["removal", "wipe"]);
        card(&mut d, "Bala Ged Recovery // Bala Ged Sanctuary", "Sorcery // Land", &["draw"]);
        card(&mut d, "Ramp And Draw", "Creature — Elf", &["ramp", "draw"]);
        card(&mut d, "Craterhoof Behemoth", "Creature — Beast", &[]);
        card(&mut d, "Ancient Tomb", "Land", &["ramp"]);
        d.add("x", "Not Looked Up", Some("Instant".into()));
        d.change_basic("Forest", 30);

        let f = fill(&d);
        let names = |c: Category| f.cards.get(c.label()).cloned().unwrap_or_default();
        assert_eq!(names(Category::Ramp), ["Ramp And Draw", "Sol Ring"], "the land isn't counted as ramp");
        assert_eq!(names(Category::Draw).len(), 3);
        assert_eq!(names(Category::Targeted), ["Swords to Plowshares"]);
        assert_eq!(names(Category::Mass), ["Wrath of God"], "a wipe isn't also targeted");
        assert_eq!(names(Category::Plan), ["Craterhoof Behemoth"]);
        assert_eq!(f.count(Category::Lands), 31);
        assert_eq!(f.unknown, 1);
    }

    fn scry(name: &str, type_line: &str) -> Card {
        serde_json::from_value(serde_json::json!({ "id": name, "name": name, "type_line": type_line })).unwrap()
    }

    #[test]
    fn picks_rank_this_commanders_cards_first() {
        let mut d = Deck::new("c", "Cmd");
        d.add("sr", "Sol Ring", None);
        let candidates =
            vec![scry("Sol Ring", "Artifact"), scry("Arcane Signet", "Artifact"), scry("Cultivate", "Sorcery"), scry("Cmd", "Creature")];
        let edhrec: EdhrecPlay = [("Cultivate".to_string(), (0.4, 0.1)), ("Arcane Signet".to_string(), (0.9, 0.0))].into();
        let p = picks(&candidates, &d, &edhrec);
        let names: Vec<&str> = p.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Arcane Signet", "Cultivate"], "in deck and the commander left out; most played first");
        assert!(p[0].note.contains("90%"));
    }

    #[test]
    fn plan_picks_skip_other_categories_and_lands() {
        let d = Deck::new("c", "Cmd");
        let tagged: HashMap<&'static str, Vec<Card>> = [("Ramp", vec![scry("Cultivate", "Sorcery")])].into();
        let pick = |name: &str, t: Option<&str>| Pick {
            id: name.into(),
            name: name.into(),
            type_line: t.map(String::from),
            image: String::new(),
            note: String::new(),
        };
        let pool = vec![pick("Cultivate", None), pick("Rogue's Passage", Some("Land")), pick("Craterhoof Behemoth", None)];
        let names: Vec<String> = plan_picks(pool, &d, &tagged).into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["Craterhoof Behemoth"]);
    }

    /// Hits Scryfall: `cargo test live_suggestion -- --ignored`.
    #[test]
    #[ignore]
    fn live_suggestion_searches() {
        let id: Vec<String> = ["G", "W"].iter().map(|s| s.to_string()).collect();
        let s = crate::scryfall::block(load_suggestions(&id)).unwrap();
        for cat in [Category::Ramp, Category::Draw, Category::Targeted, Category::Mass] {
            let cards = &s[cat.label()];
            assert!(cards.len() >= 20, "{}: only {}", cat.label(), cards.len());
            assert!(cards.iter().all(|c| c.color_identity.iter().all(|x| x == "G" || x == "W")));
            let top: Vec<&str> = cards.iter().take(4).map(|c| c.name.as_str()).collect();
            println!("{}: {top:?}", cat.label());
        }
    }

    #[test]
    fn command_zone_numbers() {
        assert_eq!(Targets::default(), COMMAND_ZONE);
        let t = COMMAND_ZONE;
        assert_eq!(t.lands + t.ramp + t.draw + t.targeted + t.mass + t.plan, 108, "9 more than 99: overlap");
    }

    /// Hits Scryfall: `cargo test live_roles -- --ignored`.
    #[test]
    #[ignore]
    fn live_roles() {
        let names: Vec<String> =
            ["Sol Ring", "Rhystic Study", "Swords to Plowshares", "Wrath of God", "Craterhoof Behemoth"]
                .iter()
                .map(|s| s.to_string())
                .collect();
        let roles = crate::scryfall::block(look_up_roles(&names)).unwrap();
        assert!(roles["Sol Ring"].contains(&"ramp".to_string()));
        assert!(roles["Rhystic Study"].contains(&"draw".to_string()));
        assert!(roles["Swords to Plowshares"].contains(&"removal".to_string()));
        assert!(roles["Wrath of God"].contains(&"wipe".to_string()));
        println!("{roles:?}");
    }
}
