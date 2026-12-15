//! The Challenge rating: how hard a finished deck is to play against, from 1
//! (easy) to 11 (yikes). Three parts (James, 2026-12-14):
//!
//! 1. **Bracket floor**: the lowest Commander bracket the deck's cards allow,
//!    by Wizards' rules as of the 2026-12-14 beta update. Game Changers and
//!    Permanent Fast Mana are counted here (`stats::min_bracket`); mass land
//!    denial, extra turns and two-card combos come from Commander Spellbook
//!    (backend.commanderspellbook.com/estimate-bracket), which flags each
//!    card and finds every combo in the list. Base: Bracket 1-2 → 3, 3 → 5,
//!    4 → 7, 5 → 9.
//! 2. **Power**, -2 to +1: whether the deck plays below or above its floor.
//!    Points for tutors (Scryfall Tagger `otag:tutor`), fast mana, a fast
//!    two-card combo, lots of interaction and a low curve; a high curve with
//!    little of that takes points away.
//! 3. **Salt**, 0 or +1: how miserable it is to face. EDHREC's salt per card
//!    (the average, and how many score 2 or more) and the saltiest combo's
//!    salt on Commander Spellbook.
//!
//! So 11 takes a Bracket 5 deck that also plays hard and is salty.
//! Thresholds were set against the bundled precons (which land at 2-4) and
//! two cEDH / stax lists (10-11) on 2026-12-14; see `tests`.
//!
//! The lookups run once the deck has all 100 cards, and again whenever its
//! cards change; nothing is saved with the deck.

use crate::deck::Deck;
use crate::stats;
use eframe::egui::{self, Color32, RichText};
use serde::{Deserialize, Serialize};

/// What Commander Spellbook and Scryfall say about a deck's cards.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lookup {
    /// Cards that destroy or lock down many lands (Armageddon, Winter Orb).
    pub mass_land_denial: Vec<String>,
    /// Cards that take an extra turn.
    pub extra_turns: Vec<String>,
    /// Combos the deck holds in full.
    pub combos: Vec<Combo>,
    /// Cards that search the library for a card (Scryfall Tagger).
    pub tutors: Vec<String>,
    /// Counterspells (Scryfall Tagger `otag:counterspell`): interaction the
    /// template's `removal` tag doesn't cover.
    pub counterspells: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Combo {
    pub cards: Vec<String>,
    /// Wins or locks with just two cards: not allowed below Bracket 4.
    pub two_card: bool,
    /// Commander Spellbook's speed, higher = sooner.
    pub speed: u8,
    /// Commander Spellbook's salt for the combo, 0 to 4.
    pub salt: f32,
}

// Commander Spellbook's reply, the parts used here.
#[derive(Debug, Deserialize)]
struct Reply {
    #[serde(default)]
    cards: Vec<ClassifiedCard>,
    #[serde(default)]
    combos: Vec<ClassifiedCombo>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClassifiedCard {
    card: Named,
    #[serde(default)]
    mass_land_denial: Option<bool>,
    #[serde(default)]
    extra_turn: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct Named {
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClassifiedCombo {
    combo: ComboInfo,
    #[serde(default)]
    definitely_two_card: Option<bool>,
    #[serde(default)]
    speed: Option<u8>,
}

#[derive(Debug, Deserialize)]
struct ComboInfo {
    #[serde(default)]
    uses: Vec<Used>,
    #[serde(default)]
    salt: Option<f32>,
}

#[derive(Debug, Deserialize)]
struct Used {
    card: Named,
}

/// What Commander Spellbook is asked: the deck's commanders and its 99.
#[derive(Debug, Serialize)]
struct Ask<'a> {
    commanders: Vec<Entry<'a>>,
    main: Vec<Entry<'a>>,
}

#[derive(Debug, Serialize)]
struct Entry<'a> {
    card: &'a str,
}

const SPELLBOOK: &str = "https://backend.commanderspellbook.com/estimate-bracket";

/// Tutors on Scryfall Tagger, put after `otag:`. Plain `tutor` also takes in
/// everything that fetches a land (fetch lands, Evolving Wilds, Cultivate,
/// even Path to Exile): 20 "tutors" in the World Shaper precon on
/// 2026-12-14. Leaving out `tutor-land` and lands keeps Demonic Tutor,
/// Worldly Tutor, Green Sun's Zenith, Entomb and the like.
const TUTOR_TAG: &str = "tutor -otag:tutor-land -t:land";

fn read_reply(r: Reply) -> Lookup {
    let named = |pick: fn(&ClassifiedCard) -> bool| -> Vec<String> {
        r.cards.iter().filter(|c| pick(c)).map(|c| c.card.name.clone()).collect()
    };
    Lookup {
        mass_land_denial: named(|c| c.mass_land_denial == Some(true)),
        extra_turns: named(|c| c.extra_turn == Some(true)),
        combos: r
            .combos
            .iter()
            .map(|c| Combo {
                cards: c.combo.uses.iter().map(|u| u.card.name.clone()).collect(),
                two_card: c.definitely_two_card == Some(true),
                speed: c.speed.unwrap_or(0),
                salt: c.combo.salt.unwrap_or(0.0),
            })
            .collect(),
        tutors: Vec::new(),
        counterspells: Vec::new(),
    }
}

/// Asks Commander Spellbook about the deck, then Scryfall which cards are
/// tutors and which are counterspells: 1 request, plus 2 per 30 cards. In
/// the browser Commander
/// Spellbook goes through EDH Builder's own server (`api/?a=bracket`), as it
/// doesn't let other sites call it directly.
pub async fn look_up(commanders: Vec<String>, cards: Vec<String>) -> Result<Lookup, String> {
    let ask = Ask {
        commanders: commanders.iter().map(|c| Entry { card: c }).collect(),
        main: cards.iter().map(|c| Entry { card: c }).collect(),
    };
    let body = serde_json::to_value(&ask).map_err(|e| e.to_string())?;
    #[cfg(not(target_arch = "wasm32"))]
    let reply: Reply = crate::net::post_json(SPELLBOOK, &body).await?;
    #[cfg(target_arch = "wasm32")]
    let reply: Reply = {
        let _ = SPELLBOOK;
        let v = crate::net::api("a=bracket", Some(&body)).await?;
        serde_json::from_value(v).map_err(|e| format!("couldn't read Commander Spellbook's reply: {e}"))?
    };
    let mut lookup = read_reply(reply);
    lookup.tutors = crate::scryfall::names_with_tag(TUTOR_TAG, &cards).await?;
    // Checked 2026-12-14: catches Counterspell, Mana Drain, Force of Will,
    // An Offer You Can't Refuse, Swan Song...; none of them is also tagged
    // `removal`, and redirects (Deflecting Swat) aren't in it.
    lookup.counterspells = crate::scryfall::names_with_tag("counterspell", &cards).await?;
    Ok(lookup)
}

/// Everything the rating is worked out from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inputs {
    pub game_changers: usize,
    pub fast_mana: usize,
    pub mass_land_denial: Vec<String>,
    pub extra_turns: Vec<String>,
    /// Two-card combos, each as "A + B".
    pub two_card_combos: Vec<String>,
    /// The fastest two-card combo's speed (0: none).
    pub fastest_two_card: u8,
    pub tutors: usize,
    /// Targeted removal, board wipes and counterspells, each card once.
    pub interaction: usize,
    pub ramp: usize,
    /// Average mana value of the non-land cards.
    pub average_mv: Option<f32>,
    /// Average EDHREC salt per card, commander included.
    pub average_salt: f32,
    /// Cards with an EDHREC salt of 2 or more, saltiest first.
    pub salty_cards: Vec<String>,
    /// The saltiest combo's salt on Commander Spellbook, and its cards.
    pub combo_salt: f32,
    pub saltiest_combo: Option<String>,
}

/// EDHREC salt from which a card counts as salty: the stax, land
/// destruction and free-spell level (Stasis 3.05, Armageddon, Rhystic Study).
pub const SALTY_CARD: f32 = 2.0;

impl Inputs {
    pub fn new(deck: &Deck, commander_gc: bool, lookup: &Lookup) -> Inputs {
        let s = stats::compute(deck, commander_gc);
        let has_role = |c: &crate::deck::DeckCard, roles: &[&str]| {
            c.roles.as_ref().is_some_and(|r| r.iter().any(|x| roles.contains(&x.as_str())))
        };
        let count = |roles: &[&str]| deck.cards.iter().filter(|&c| !c.is_land() && has_role(c, roles)).count();
        let interaction = deck
            .cards
            .iter()
            .filter(|&c| !c.is_land() && (has_role(c, &["removal", "wipe"][..]) || lookup.counterspells.contains(&c.name)))
            .count();
        let mut salty: Vec<(String, f32)> = deck
            .commander_salt
            .map(|x| (deck.commander_name.clone(), x))
            .into_iter()
            .chain(deck.cards.iter().filter_map(|c| Some((c.name.clone(), c.salt?))))
            .filter(|(_, x)| *x >= SALTY_CARD)
            .collect();
        salty.sort_by(|a, b| b.1.total_cmp(&a.1));
        let two: Vec<&Combo> = lookup.combos.iter().filter(|c| c.two_card).collect();
        let saltiest = lookup.combos.iter().max_by(|a, b| a.salt.total_cmp(&b.salt));
        Inputs {
            game_changers: s.game_changers.len(),
            fast_mana: s.fast_mana.len(),
            mass_land_denial: lookup.mass_land_denial.clone(),
            extra_turns: lookup.extra_turns.clone(),
            two_card_combos: two.iter().map(|c| c.cards.join(" + ")).collect(),
            fastest_two_card: two.iter().map(|c| c.speed).max().unwrap_or(0),
            tutors: lookup.tutors.len(),
            interaction,
            ramp: count(&["ramp"][..]),
            average_mv: s.average,
            average_salt: if s.salt_cards > 0 { s.salt_total / s.salt_cards as f32 } else { 0.0 },
            salty_cards: salty.into_iter().map(|(n, _)| n).collect(),
            combo_salt: saltiest.map_or(0.0, |c| c.salt),
            saltiest_combo: saltiest.filter(|c| c.salt > 0.0).map(|c| c.cards.join(" + ")),
        }
    }
}

/// The worked-out rating, with its reasons in words.
#[derive(Debug, Clone, PartialEq)]
pub struct Rating {
    /// 1 to 11.
    pub score: u8,
    /// The lowest bracket the cards allow: 2 stands for "1 or 2", which the
    /// rules can't tell apart.
    pub floor: u8,
    pub floor_reasons: Vec<String>,
    /// -2 to +1.
    pub power: i8,
    pub power_reasons: Vec<String>,
    /// 0 or 1.
    pub salt: u8,
    pub salt_reasons: Vec<String>,
}

// Power points: what makes a deck play harder than its bracket says.
/// Tutors for one point / two points.
pub const TUTORS: (usize, usize) = (5, 8);
/// Removal, board wipes and counterspells for a point.
pub const INTERACTION: usize = 18;
/// Average mana value at or under which the curve earns a point, and at or
/// over which it loses one.
pub const LOW_CURVE: f32 = 2.4;
pub const HIGH_CURVE: f32 = 3.6;
/// Commander Spellbook speed from which a two-card combo is fast.
pub const FAST_COMBO: u8 = 4;
/// Points for +1 power, by floor (1-2, 3, 4, 5): a deck plays above its
/// bracket when it has this many.
const ABOVE: [i32; 4] = [3, 4, 5, 6];

// Salt.
/// Average EDHREC salt per card for +1.
pub const SALTY_AVERAGE: f32 = 0.9;
/// Salty cards (`SALTY_CARD` or more) for +1.
pub const SALTY_COUNT: usize = 6;
/// Combo salt on Commander Spellbook for +1. Not 2.5: the World Shaper
/// precon has a 2.73 combo; Kinnan's are 3.47.
pub const SALTY_COMBO: f32 = 3.0;

pub fn rate(i: &Inputs) -> Rating {
    // 1. The floor.
    let mut floor = stats::min_bracket(i.game_changers, i.fast_mana).max(2);
    let mut floor_reasons = Vec::new();
    let mut raise = |to: u8, why: String| {
        if to > floor {
            floor = to;
        }
        floor_reasons.push(why);
    };
    match i.game_changers {
        0 => {}
        n @ 1..=3 => raise(3, format!("{n} Game Changer(s): Bracket 3 allows up to 3.")),
        n @ 4..=6 => raise(4, format!("{n} Game Changers: Bracket 3 allows 3, Bracket 4 up to 6.")),
        n => raise(5, format!("{n} Game Changers: Bracket 4 allows at most 6.")),
    }
    if i.fast_mana > 3 {
        raise(5, format!("{} Permanent Fast Mana cards: Bracket 4 allows at most 3.", i.fast_mana));
    } else if i.fast_mana > 0 {
        raise(4, format!("{} Permanent Fast Mana card(s): Bracket 3 allows none.", i.fast_mana));
    }
    if let Some(first) = i.two_card_combos.first() {
        let more = i.two_card_combos.len() - 1;
        let extra = if more > 0 { format!(" and {more} more") } else { String::new() };
        raise(4, format!("Two-card combo: {first}{extra}. Not allowed below Bracket 4."));
    }
    if i.extra_turns.len() > 1 {
        raise(4, format!("{} extra-turn cards ({}): Brackets 1-3 allow one.", i.extra_turns.len(), i.extra_turns.join(", ")));
    }
    if !i.mass_land_denial.is_empty() {
        raise(5, format!("Mass land denial ({}): only Bracket 5 allows it.", i.mass_land_denial.join(", ")));
    }
    if floor_reasons.is_empty() {
        floor_reasons.push("No Game Changers, fast mana, two-card combos, extra-turn chains or mass land denial.".into());
    }

    // 2. Power.
    let mut points = 0;
    let mut power_reasons = Vec::new();
    if i.tutors >= TUTORS.1 {
        points += 2;
        power_reasons.push(format!("{} tutors", i.tutors));
    } else if i.tutors >= TUTORS.0 {
        points += 1;
        power_reasons.push(format!("{} tutors", i.tutors));
    }
    if i.fast_mana >= 2 {
        points += 1;
        power_reasons.push(format!("{} fast mana", i.fast_mana));
    }
    if i.fastest_two_card >= FAST_COMBO {
        points += 2;
        power_reasons.push("a fast two-card combo".into());
    }
    if i.interaction >= INTERACTION {
        points += 1;
        power_reasons.push(format!("{} removal, board wipes and counterspells", i.interaction));
    }
    match i.average_mv {
        Some(mv) if mv <= LOW_CURVE => {
            points += 1;
            power_reasons.push(format!("a low curve (average {mv:.2})"));
        }
        Some(mv) if mv >= HIGH_CURVE => {
            points -= 1;
            power_reasons.push(format!("a high curve (average {mv:.2})"));
        }
        _ => {}
    }
    let above = ABOVE[(floor.max(2) - 2) as usize];
    let power: i8 = if points >= above {
        1
    } else if floor <= 2 && points < 0 && i.tutors == 0 && i.interaction < 8 {
        // Slower and lighter than a precon: Exhibition territory.
        -2
    } else if points < 0 {
        -1
    } else {
        0
    };
    if power_reasons.is_empty() {
        power_reasons.push("Nothing that makes it play above or below its bracket.".into());
    }

    // 3. Salt.
    let mut salt_reasons = Vec::new();
    if i.average_salt >= SALTY_AVERAGE {
        salt_reasons.push(format!("average salt {:.2} a card", i.average_salt));
    }
    if i.salty_cards.len() >= SALTY_COUNT {
        let shown: Vec<&str> = i.salty_cards.iter().take(4).map(String::as_str).collect();
        salt_reasons.push(format!("{} salty cards ({}…)", i.salty_cards.len(), shown.join(", ")));
    }
    if i.combo_salt >= SALTY_COMBO {
        if let Some(c) = &i.saltiest_combo {
            salt_reasons.push(format!("a salty combo ({c}, {:.1})", i.combo_salt));
        }
    }
    let salt = u8::from(!salt_reasons.is_empty());

    let base: i32 = match floor {
        0..=2 => 3,
        3 => 5,
        4 => 7,
        _ => 9,
    };
    let score = (base + i32::from(power) + i32::from(salt)).clamp(1, 11) as u8;
    Rating { score, floor, floor_reasons, power, power_reasons, salt, salt_reasons }
}

/// The word for a score.
pub fn label(score: u8) -> &'static str {
    match score {
        0..=2 => "Easy",
        3..=4 => "Relaxed",
        5..=6 => "Fair fight",
        7..=8 => "Tough",
        9..=10 => "Brutal",
        _ => "Yikes",
    }
}

/// The bracket the floor stands for, in words.
pub fn floor_label(floor: u8) -> &'static str {
    match floor {
        0..=2 => "Bracket 1-2 (Exhibition / Battlecruiser)",
        3 => "Bracket 3 (Clash)",
        4 => "Bracket 4 (High-Power)",
        _ => "Bracket 5 (Unlimited)",
    }
}

/// Badge colours (background, text), from green (easy) through yellow and
/// orange to red and purple (yikes). Fixed, like the Game Changer badge's,
/// and the score is written on it too.
pub fn colours(score: u8) -> (Color32, Color32) {
    let dark = Color32::from_rgb(30, 30, 30);
    match score {
        0..=2 => (Color32::from_rgb(120, 200, 120), dark),
        3..=4 => (Color32::from_rgb(190, 225, 120), dark),
        5..=6 => (Color32::from_rgb(250, 214, 50), dark),
        7..=8 => (Color32::from_rgb(240, 140, 30), dark),
        9..=10 => (Color32::from_rgb(200, 40, 40), Color32::WHITE),
        _ => (Color32::from_rgb(110, 30, 140), Color32::WHITE),
    }
}

/// Where the lookups for the open deck stand.
#[derive(Debug, Clone, Default)]
pub enum State {
    /// Not asked: the deck isn't full yet.
    #[default]
    None,
    Loading,
    Loaded(Lookup),
    Failed(String),
}

/// What the lookups were made for: the commanders and every card's name.
/// When it changes, they're made again.
pub fn key(deck: &Deck) -> String {
    let mut names: Vec<&str> = deck.cards.iter().map(|c| c.name.as_str()).collect();
    names.sort_unstable();
    let partner = deck.partner.as_ref().map_or("", |p| p.name.as_str());
    format!("{}|{}|{}", deck.commander_name, partner, names.join("|"))
}

/// The commanders and the 99 by name, as Commander Spellbook is asked.
/// Basic lands are left out: they change nothing.
pub fn names(deck: &Deck) -> (Vec<String>, Vec<String>) {
    let commanders = std::iter::once(deck.commander_name.clone()).chain(deck.partner.iter().map(|p| p.name.clone())).collect();
    (commanders, deck.cards.iter().map(|c| c.name.clone()).collect())
}

/// The small badge beside the Game Changer one: "Challenge 7 · Tough".
pub fn badge(ui: &mut egui::Ui, state: &State, rating: Option<&Rating>) -> Option<egui::Response> {
    let (text, fill, colour, hint) = match (state, rating) {
        (_, Some(r)) => {
            let (fill, colour) = colours(r.score);
            let hint = format!("{}. Click for why.", floor_label(r.floor));
            (format!("Challenge {} · {}", r.score, label(r.score)), fill, colour, hint)
        }
        (State::Loading, None) => (
            "Challenge: rating…".to_string(),
            ui.visuals().faint_bg_color,
            ui.visuals().text_color(),
            "Checking combos, extra turns, land denial and tutors".to_string(),
        ),
        _ => return None,
    };
    let frame = egui::Frame::none()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0_f32, Color32::from_gray(120)))
        .rounding(6.0)
        .inner_margin(egui::Margin::symmetric(8.0, 3.0));
    let response = frame.show(ui, |ui| ui.label(RichText::new(text).strong().color(colour))).response;
    Some(response.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint))
}

/// The Challenge section of Stats and the Finish page.
pub fn show(ui: &mut egui::Ui, state: &State, rating: Option<&Rating>, full: bool) {
    ui.heading("Challenge");
    match (state, rating) {
        (_, Some(r)) => {
            let (fill, colour) = colours(r.score);
            ui.horizontal(|ui| {
                egui::Frame::none().fill(fill).rounding(6.0).inner_margin(egui::Margin::symmetric(10.0, 2.0)).show(ui, |ui| {
                    ui.label(RichText::new(r.score.to_string()).size(28.0).strong().color(colour));
                });
                ui.label(RichText::new(format!("{} of 11", label(r.score))).size(18.0).strong());
            });
            ui.label(RichText::new(floor_label(r.floor)).strong());
            for why in &r.floor_reasons {
                ui.label(format!("• {why}"));
            }
            let power = match r.power {
                1 => "+1 power: plays above its bracket, with ".to_string(),
                -1 => "-1 power: plays below its bracket, with ".to_string(),
                -2 => "-2 power: gentler than a precon, with ".to_string(),
                _ => "No power adjustment: ".to_string(),
            };
            ui.label(format!("{power}{}.", r.power_reasons.join(", ")));
            if r.salt > 0 {
                ui.label(format!("+1 salt: {}.", r.salt_reasons.join("; ")));
            } else {
                ui.label("No salt adjustment.");
            }
        }
        (State::Loading, None) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Checking combos, extra turns, land denial and tutors…");
            });
        }
        (State::Failed(e), None) => {
            ui.colored_label(crate::theme::error(), format!("Couldn't rate the deck: {e}"));
        }
        (State::None, None) | (State::Loaded(_), None) => {
            if full {
                ui.label("Rated once every card has been looked up.");
            } else {
                ui.label("Rated once the deck has all 100 cards.");
            }
        }
    }
    ui.label(
        RichText::new(
            "1 (easy) to 11 (yikes): the lowest bracket Wizards' rules allow for these cards (2026-12-14 update; \
             combos, extra turns and land denial from Commander Spellbook), then up or down for how hard it plays \
             (tutors, fast mana, fast combos, interaction, curve) and up for salt (EDHREC's per card, Commander \
             Spellbook's per combo). A guide for talking it over before a game, not a rule.",
        )
        .weak(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn precon() -> Inputs {
        Inputs { tutors: 1, interaction: 10, ramp: 10, average_mv: Some(3.2), average_salt: 0.6, ..Default::default() }
    }

    #[test]
    fn precon_is_relaxed() {
        let r = rate(&precon());
        assert_eq!(r.floor, 2);
        assert_eq!((r.power, r.salt), (0, 0));
        assert_eq!(r.score, 3);
        assert_eq!(label(r.score), "Relaxed");
    }

    #[test]
    fn gentle_theme_deck_is_easy() {
        let r = rate(&Inputs { tutors: 0, interaction: 4, average_mv: Some(3.9), ..precon() });
        assert_eq!(r.power, -2);
        assert_eq!(r.score, 1);
    }

    #[test]
    fn floor_rules() {
        let floor = |i: Inputs| rate(&i).floor;
        assert_eq!(floor(Inputs { game_changers: 3, ..precon() }), 3);
        assert_eq!(floor(Inputs { game_changers: 4, ..precon() }), 4);
        assert_eq!(floor(Inputs { game_changers: 7, ..precon() }), 5);
        assert_eq!(floor(Inputs { fast_mana: 1, ..precon() }), 4);
        assert_eq!(floor(Inputs { fast_mana: 4, ..precon() }), 5);
        assert_eq!(floor(Inputs { two_card_combos: vec!["A + B".into()], ..precon() }), 4);
        assert_eq!(floor(Inputs { extra_turns: vec!["Time Warp".into()], ..precon() }), 2, "one extra turn is fine");
        assert_eq!(floor(Inputs { extra_turns: vec!["Time Warp".into(), "Temporal Manipulation".into()], ..precon() }), 4);
        assert_eq!(floor(Inputs { mass_land_denial: vec!["Armageddon".into()], ..precon() }), 5);
    }

    #[test]
    fn reasons_name_the_cards() {
        let r = rate(&Inputs {
            two_card_combos: vec!["Thassa's Oracle + Demonic Consultation".into()],
            mass_land_denial: vec!["Armageddon".into()],
            ..precon()
        });
        assert_eq!(r.floor, 5);
        assert!(r.floor_reasons.iter().any(|w| w.contains("Thassa's Oracle + Demonic Consultation")));
        assert!(r.floor_reasons.iter().any(|w| w.contains("Armageddon")));
    }

    #[test]
    fn cedh_is_yikes() {
        let r = rate(&Inputs {
            game_changers: 18,
            fast_mana: 8,
            two_card_combos: vec!["Thassa's Oracle + Demonic Consultation".into()],
            fastest_two_card: 5,
            tutors: 12,
            interaction: 20,
            average_mv: Some(1.6),
            average_salt: 1.1,
            salty_cards: (0..9).map(|n| format!("Card {n}")).collect(),
            ..Default::default()
        });
        assert_eq!((r.floor, r.power, r.salt), (5, 1, 1));
        assert_eq!(r.score, 11);
        assert_eq!(label(r.score), "Yikes");
    }

    /// Real decks measured on 2026-12-14 (Commander Spellbook, Scryfall
    /// Tagger, EDHREC salt): ten bundled precons, two hand-built lists and
    /// one user deck. Precons have to come out at 2-4, cEDH and stax at
    /// 10-11. Interaction includes counterspells.
    #[test]
    fn calibrated_decks() {
        // (deck, interaction, average mana value, average salt, expected score)
        let precons = [
            ("Klingon Fury", 15, 3.44, 0.14, 3),
            ("Wretched Ranks", 13, 3.17, 0.22, 3),
            ("Tramplesaurus Rex", 13, 3.50, 0.28, 3),
            ("Keen Engineering", 17, 3.80, 0.30, 2),
            ("Calling All Angels", 16, 3.56, 0.26, 3),
            ("Goblin Storm", 15, 2.62, 0.31, 3),
            ("Quandrix Unlimited", 18, 2.41, 0.24, 3),
            ("World Shaper", 21, 3.51, 0.28, 3),
            ("Counter Intelligence", 13, 3.34, 0.23, 3),
        ];
        for (name, interaction, mv, salt, want) in precons {
            let i = Inputs { tutors: 1, interaction, ramp: 12, average_mv: Some(mv), average_salt: salt, ..Default::default() };
            let r = rate(&i);
            assert_eq!(r.score, want, "{name}: {r:?}");
            assert!((2..=4).contains(&r.score), "{name}");
        }
        // World Shaper's combo has 2.73 salt: not enough for +1.
        let shaper = Inputs { interaction: 21, average_mv: Some(3.51), average_salt: 0.28, combo_salt: 2.73, saltiest_combo: Some("A + B".into()), ..Default::default() };
        assert_eq!(rate(&shaper).salt, 0);

        let kinnan = Inputs {
            game_changers: 23,
            fast_mana: 9,
            two_card_combos: vec!["Basalt Monolith + Kinnan, Bonder Prodigy".into(); 7],
            fastest_two_card: 5,
            tutors: 10,
            interaction: 22,
            ramp: 28,
            average_mv: Some(1.83),
            average_salt: 0.88,
            salty_cards: vec!["x".into(); 10],
            combo_salt: 3.47,
            saltiest_combo: Some("A + B".into()),
            ..Default::default()
        };
        let r = rate(&kinnan);
        assert_eq!((r.floor, r.power, r.salt, r.score), (5, 1, 1, 11), "Kinnan: {r:?}");

        let stax = Inputs {
            game_changers: 17,
            fast_mana: 2,
            mass_land_denial: vec!["Armageddon".into(); 9],
            extra_turns: vec!["Time Warp".into(), "Temporal Manipulation".into()],
            tutors: 3,
            interaction: 14,
            ramp: 9,
            average_mv: Some(2.63),
            average_salt: 1.51,
            salty_cards: vec!["x".into(); 21],
            ..Default::default()
        };
        let r = rate(&stax);
        assert_eq!((r.floor, r.power, r.salt, r.score), (5, 0, 1, 10), "Grand Arbiter stax: {r:?}");

        // James's Ovika, Enigma Goliath (Moxfield): 4 Game Changers, no
        // combos, 7 removal and wipes plus 6 counterspells (some overlap).
        let ovika = Inputs {
            game_changers: 4,
            tutors: 0,
            interaction: 15,
            ramp: 19,
            average_mv: Some(3.02),
            average_salt: 0.60,
            salty_cards: vec!["x".into(); 4],
            ..Default::default()
        };
        let r = rate(&ovika);
        assert_eq!((r.floor, r.power, r.salt, r.score), (4, 0, 0, 7), "Ovika: {r:?}");
    }

    #[test]
    fn salt_from_cards_or_combo() {
        let salty = |i: Inputs| rate(&i).salt;
        assert_eq!(salty(Inputs { average_salt: SALTY_AVERAGE, ..precon() }), 1);
        assert_eq!(salty(Inputs { salty_cards: (0..SALTY_COUNT).map(|n| n.to_string()).collect(), ..precon() }), 1);
        assert_eq!(salty(Inputs { combo_salt: 3.0, saltiest_combo: Some("A + B".into()), ..precon() }), 1);
        assert_eq!(salty(precon()), 0);
    }

    #[test]
    fn score_stays_in_range() {
        for floor_gc in [0, 2, 5, 9] {
            for tutors in [0, 6, 12] {
                for salt in [0.0, 2.0] {
                    let r = rate(&Inputs { game_changers: floor_gc, tutors, average_salt: salt, ..precon() });
                    assert!((1..=11).contains(&r.score), "{r:?}");
                }
            }
        }
    }

    #[test]
    fn labels() {
        assert_eq!(label(1), "Easy");
        assert_eq!(label(6), "Fair fight");
        assert_eq!(label(8), "Tough");
        assert_eq!(label(10), "Brutal");
        assert_eq!(label(11), "Yikes");
    }

    #[test]
    fn reads_spellbook_reply() {
        let json = r#"{
            "bracketTag": "R",
            "cards": [
                {"card": {"name": "Armageddon"}, "quantity": 1, "massLandDenial": true, "extraTurn": false, "gameChanger": false},
                {"card": {"name": "Time Warp"}, "quantity": 1, "massLandDenial": false, "extraTurn": true, "gameChanger": false},
                {"card": {"name": "Sol Ring"}, "quantity": 1, "massLandDenial": false, "extraTurn": false, "gameChanger": false}
            ],
            "combos": [
                {"combo": {"uses": [{"card": {"name": "Thassa's Oracle"}}, {"card": {"name": "Demonic Consultation"}}], "salt": 2.9},
                 "definitelyTwoCard": true, "speed": 5, "relevant": true}
            ]
        }"#;
        let l = read_reply(serde_json::from_str(json).unwrap());
        assert_eq!(l.mass_land_denial, ["Armageddon"]);
        assert_eq!(l.extra_turns, ["Time Warp"]);
        assert_eq!(l.combos.len(), 1);
        assert_eq!(l.combos[0].cards, ["Thassa's Oracle", "Demonic Consultation"]);
        assert!(l.combos[0].two_card);
        assert_eq!(l.combos[0].speed, 5);
        assert!((l.combos[0].salt - 2.9).abs() < 1e-4);
    }

    #[test]
    fn inputs_from_deck() {
        use crate::deck::{Deck, Details};
        fn add(d: &mut Deck, name: &str, cmc: f32, gc: bool, roles: Vec<&str>, salt: f32) {
            d.add(name, name, None);
            d.set_details(
                name,
                &Details {
                    type_line: Some("Sorcery".into()),
                    cmc,
                    mana_cost: String::new(),
                    produced_mana: Vec::new(),
                    set: String::new(),
                    collector_number: String::new(),
                    game_changer: gc,
                    max_copies: 1,
                },
            );
            d.set_roles(name, roles.iter().map(|s| s.to_string()).collect());
            d.set_salt(name, salt);
        }
        let mut d = Deck::new("c", "Cmd");
        add(&mut d, "Demonic Tutor", 2.0, true, vec![], 1.0);
        add(&mut d, "Armageddon", 4.0, false, vec!["wipe"], 3.0);
        add(&mut d, "Swords to Plowshares", 1.0, false, vec!["removal"], 0.5);
        add(&mut d, "Cultivate", 3.0, false, vec!["ramp"], 0.1);
        // No template role: counted as interaction from the counterspell lookup.
        add(&mut d, "Counterspell", 2.0, false, vec![], 0.3);
        d.commander_salt = Some(2.5);
        let lookup = Lookup {
            mass_land_denial: vec!["Armageddon".into()],
            tutors: vec!["Demonic Tutor".into()],
            counterspells: vec!["Counterspell".into()],
            combos: vec![Combo { cards: vec!["A".into(), "B".into()], two_card: true, speed: 3, salt: 1.5 }],
            ..Default::default()
        };
        let i = Inputs::new(&d, false, &lookup);
        assert_eq!(i.game_changers, 1);
        assert_eq!(i.tutors, 1);
        assert_eq!(i.interaction, 3, "Armageddon (wipe), Swords (removal), Counterspell");
        assert_eq!(i.ramp, 1);
        assert_eq!(i.average_mv, Some(2.4));
        assert_eq!(i.salty_cards, ["Armageddon", "Cmd"]);
        assert_eq!(i.two_card_combos, ["A + B"]);
        assert_eq!(i.fastest_two_card, 3);
        assert_eq!(i.saltiest_combo.as_deref(), Some("A + B"));
        assert!((i.average_salt - (1.0 + 3.0 + 0.5 + 0.1 + 0.3 + 2.5) / 6.0).abs() < 1e-4);
        assert_eq!(rate(&i).floor, 5);

        // A card that's both removal and a counterspell counts once.
        d.set_roles("Counterspell", vec!["removal".into()]);
        assert_eq!(Inputs::new(&d, false, &lookup).interaction, 3);
    }

    #[test]
    fn key_ignores_order_and_changes_with_cards() {
        use crate::deck::Deck;
        let mut a = Deck::new("c", "Cmd");
        a.add("1", "Sol Ring", None);
        a.add("2", "Counterspell", None);
        let mut b = Deck::new("c", "Cmd");
        b.add("2", "Counterspell", None);
        b.add("1", "Sol Ring", None);
        assert_eq!(key(&a), key(&b));
        b.add("3", "Opt", None);
        assert_ne!(key(&a), key(&b));
    }
}
