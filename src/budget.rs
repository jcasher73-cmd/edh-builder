//! "Building on a budget?" on the suggested cards: Yes or No, then either
//! limit or both:
//!
//! - *Card price limit*: every suggested card costs less than an amount
//!   (default $1).
//! - *Deck price limit*: the whole deck, commander included (as the deck
//!   panel totals it), stays within an amount. Suggestions are the cards
//!   that still fit in what's left, and Complete deck picks so that the
//!   finished deck fits (see `template::complete`). Basic lands don't count
//!   unless asked to, at a price per basic that the user sets (the deck holds
//!   basics as counts, with no printing to price).
//!
//! The rule applies to the Cards page, the Template's suggestions and
//! Complete deck, and the Mana base window.
//!
//! A card's price is the one the deck panel would show for it: the printing
//! suggested (the one + adds), non-foil, at the chosen price source. A card
//! with no non-foil printing uses its cheapest finish. A card whose price
//! isn't known is left out, since it can't be shown to fit.

use crate::storage;
use serde::{Deserialize, Serialize};

const KEY: &str = "budget.json";

/// Before 2026-12-01 Budget was one limit or the other: Card value, or Deck
/// value with an optional card limit. Only read, to carry old settings over.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
enum Constraint {
    CardValue,
    DeckValue,
}

/// The switch and its settings, remembered between runs.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Building on a budget?
    pub on: bool,
    /// Each card under `card_limit` dollars.
    pub card_cap: bool,
    pub card_limit: f32,
    /// The deck's total no more than `deck_limit` dollars.
    pub deck_cap: bool,
    pub deck_limit: f32,
    /// Basic lands count toward the deck's total, at `basic_price` each.
    pub count_basics: bool,
    pub basic_price: f32,

    // Older settings, see `Constraint`.
    #[serde(skip_serializing)]
    constraint: Option<Constraint>,
    #[serde(skip_serializing)]
    deck_card_cap: Option<bool>,
    #[serde(skip_serializing)]
    deck_card_limit: Option<f32>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            on: false,
            card_cap: true,
            card_limit: 1.0,
            deck_cap: false,
            deck_limit: 100.0,
            count_basics: false,
            basic_price: 0.10,
            constraint: None,
            deck_card_cap: None,
            deck_card_limit: None,
        }
    }
}

/// What may be suggested right now.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Rule {
    /// Each card strictly under this price.
    Under(f32),
    /// The deck has `left` to spend: a card may cost up to it, and (with a
    /// card limit) strictly under `each`.
    Left { left: f32, each: Option<f32> },
}

impl Rule {
    pub fn allows(&self, price: Option<f32>) -> bool {
        match (self, price) {
            (Rule::Under(limit), Some(p)) => p < *limit,
            (Rule::Left { left, each }, Some(p)) => p <= *left && each.is_none_or(|e| p < e),
            _ => false,
        }
    }

    /// "under $1.00 each", "within the $23.40 left of the deck's $100.00"
    pub fn describe(&self, s: &Settings) -> String {
        match self {
            Rule::Under(l) => format!("under ${l:.2} each"),
            Rule::Left { left, each } => {
                let each = each.map(|e| format!(", under ${e:.2} each")).unwrap_or_default();
                format!("within the ${left:.2} left of the deck's ${:.2}{each}", s.deck_limit)
            }
        }
    }

    /// The money Complete deck has to fill the deck with, for Deck value.
    pub fn money_left(&self) -> Option<f32> {
        match self {
            Rule::Left { left, .. } => Some(*left),
            Rule::Under(_) => None,
        }
    }
}

impl Settings {
    /// The rule, given what the deck costs now (basics included when they
    /// count); `None` with the switch off, or with neither limit ticked.
    pub fn rule(&self, deck_total: f32) -> Option<Rule> {
        match (self.on, self.card_cap, self.deck_cap) {
            (false, _, _) | (true, false, false) => None,
            (true, true, false) => Some(Rule::Under(self.card_limit)),
            (true, card, true) => Some(Rule::Left {
                left: (self.deck_limit - deck_total).max(0.0),
                each: card.then_some(self.card_limit),
            }),
        }
    }

    /// What the deck's basics add to its total: nothing unless they count.
    pub fn basics_cost(&self, basics: u32) -> f32 {
        if self.deck_cap && self.count_basics { basics as f32 * self.basic_price } else { 0.0 }
    }

    /// Old settings in the new shape: Card value is a card limit alone;
    /// Deck value is a deck limit, with its card limit if it had one.
    fn upgraded(mut self) -> Self {
        match self.constraint.take() {
            Some(Constraint::CardValue) => {
                self.card_cap = true;
                self.deck_cap = false;
            }
            Some(Constraint::DeckValue) => {
                self.deck_cap = true;
                self.card_cap = self.deck_card_cap.unwrap_or(false);
                if self.card_cap {
                    self.card_limit = self.deck_card_limit.unwrap_or(self.card_limit);
                }
            }
            None => {}
        }
        self.deck_card_cap = None;
        self.deck_card_limit = None;
        self
    }
}

/// The price to judge a card by: non-foil if it has one, else its cheapest
/// other finish.
pub fn judged_price(nonfoil: Option<f32>, foil: Option<f32>, etched: Option<f32>) -> Option<f32> {
    nonfoil.or_else(|| [foil, etched].into_iter().flatten().reduce(f32::min))
}

/// Last time's settings. Older versions saved just `true`/`false`.
pub fn saved() -> Settings {
    let Some(bytes) = storage::read(KEY) else { return Settings::default() };
    serde_json::from_slice::<Settings>(&bytes)
        .ok()
        .map(Settings::upgraded)
        .or_else(|| serde_json::from_slice::<bool>(&bytes).ok().map(|on| Settings { on, ..Default::default() }))
        .unwrap_or_default()
}

pub fn save(s: &Settings) {
    if let Ok(json) = serde_json::to_vec(s) {
        let _ = storage::write(KEY, &json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_value_is_strictly_under() {
        let r = Settings { on: true, ..Default::default() }.rule(500.0).unwrap();
        assert!(r.allows(Some(0.25)));
        assert!(r.allows(Some(0.99)));
        assert!(!r.allows(Some(1.0)), "$1.00 is not under $1");
        assert!(!r.allows(None), "unknown price: can't show it's under $1");
        let r = Settings { on: true, card_limit: 5.0, ..Default::default() }.rule(0.0).unwrap();
        assert!(r.allows(Some(4.99)) && !r.allows(Some(5.0)));
    }

    #[test]
    fn deck_value_is_what_is_left() {
        let s = Settings { on: true, card_cap: false, deck_cap: true, deck_limit: 50.0, ..Default::default() };
        let r = s.rule(42.5).unwrap();
        assert_eq!(r, Rule::Left { left: 7.5, each: None });
        assert!(r.allows(Some(7.5)) && !r.allows(Some(7.51)) && !r.allows(None));
        assert_eq!(r.money_left(), Some(7.5));
        assert_eq!(s.rule(80.0), Some(Rule::Left { left: 0.0, each: None }), "already over: nothing left");
        assert_eq!(Settings::default().rule(0.0), None, "switched off");
    }

    #[test]
    fn deck_value_with_a_card_limit() {
        let s = Settings {
            on: true,
            card_cap: true,
            card_limit: 5.0,
            deck_cap: true,
            deck_limit: 100.0,
            ..Default::default()
        };
        let r = s.rule(20.0).unwrap();
        assert!(r.allows(Some(4.99)), "under both");
        assert!(!r.allows(Some(5.0)), "the card limit is strictly under, like Card value");
        assert!(!r.allows(Some(30.0)), "fits the deck, not the card limit");
        assert_eq!(r.money_left(), Some(80.0));
        assert!(r.describe(&s).ends_with("under $5.00 each"), "{}", r.describe(&s));
        let tight = s.rule(97.0).unwrap();
        assert!(!tight.allows(Some(4.0)), "under the card limit, but only $3 left");
        let off = Settings { card_cap: false, ..s };
        assert!(off.rule(20.0).unwrap().allows(Some(30.0)), "card limit switched off");
    }

    #[test]
    fn old_saved_switch_still_reads() {
        let on: Settings = serde_json::from_slice::<Settings>(b"true")
            .ok()
            .or_else(|| serde_json::from_slice::<bool>(b"true").ok().map(|on| Settings { on, ..Default::default() }))
            .unwrap();
        assert!(on.on && on.card_limit == 1.0);
        let partial: Settings = serde_json::from_str::<Settings>(r#"{"on":true,"constraint":"DeckValue"}"#).unwrap().upgraded();
        assert_eq!(partial.deck_limit, 100.0);
        assert!(partial.deck_cap && !partial.card_cap, "older Deck value: no card limit");
    }

    #[test]
    fn old_settings_carry_over() {
        let read = |json: &str| serde_json::from_str::<Settings>(json).unwrap().upgraded();
        let card = read(r#"{"on":true,"constraint":"CardValue","card_limit":2.5,"deck_limit":80.0}"#);
        assert!(card.card_cap && !card.deck_cap && card.card_limit == 2.5);
        let deck = read(
            r#"{"on":true,"constraint":"DeckValue","card_limit":1.0,"deck_limit":80.0,
                "deck_card_cap":true,"deck_card_limit":4.0}"#,
        );
        assert!(deck.deck_cap && deck.card_cap && deck.card_limit == 4.0 && deck.deck_limit == 80.0);
        // What's saved now has no old fields, and reads back the same.
        let again = read(&serde_json::to_string(&deck).unwrap());
        assert_eq!(again, deck);
        assert!(!serde_json::to_string(&deck).unwrap().contains("constraint"));
    }

    #[test]
    fn limits_independent_and_basics_optional() {
        let s = Settings { on: true, card_cap: false, deck_cap: false, ..Default::default() };
        assert_eq!(s.rule(0.0), None, "Yes, but nothing ticked: nothing limited");
        let s = Settings { on: true, card_cap: false, deck_cap: true, deck_limit: 50.0, ..Default::default() };
        assert_eq!(s.basics_cost(30), 0.0, "basics don't count by default");
        let counted = Settings { count_basics: true, basic_price: 0.25, ..s };
        assert_eq!(counted.basics_cost(30), 7.5);
        let card_only = Settings { deck_cap: false, ..counted };
        assert_eq!(card_only.basics_cost(30), 0.0, "only a deck limit has a total for basics to add to");
    }

    /// Hits EDHREC and Scryfall: `cargo test -- --ignored`. The same path as
    /// the app: EDHREC's suggested printings, priced by Scryfall's ids.
    #[test]
    #[ignore]
    fn live_suggestions_split_by_budget() {
        use crate::{edhrec, scryfall};
        let lists = scryfall::block(edhrec::commander_lists("Atraxa, Praetors' Voice")).unwrap().unwrap();
        let mut ids: Vec<String> = lists.iter().flat_map(|l| &l.cardviews).map(|cv| cv.id.clone()).collect();
        ids.sort();
        ids.dedup();
        let cards = scryfall::block(scryfall::cards_by_id(&ids)).unwrap();
        assert!(cards.len() * 10 >= ids.len() * 9, "Scryfall knew only {} of {} ids", cards.len(), ids.len());
        let rule = Rule::Under(1.0);
        let cheap = cards
            .iter()
            .filter(|c| {
                let p = &c.prices;
                rule.allows(judged_price(p.for_finish("nonfoil"), p.for_finish("foil"), p.for_finish("etched")))
            })
            .count();
        println!("{cheap} of {} suggestions under $1", cards.len());
        assert!(cheap > 10 && cheap < cards.len(), "{cheap} of {}", cards.len());
    }

    #[test]
    fn non_foil_first_then_cheapest_finish() {
        assert_eq!(judged_price(Some(0.5), Some(0.1), None), Some(0.5));
        assert_eq!(judged_price(None, Some(3.0), Some(0.8)), Some(0.8));
        assert_eq!(judged_price(None, Some(0.4), None), Some(0.4));
        assert_eq!(judged_price(None, None, None), None);
    }
}
