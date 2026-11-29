//! The "Budget" switch on the suggested cards: when it's on, only cards under
//! $1 are listed.
//!
//! The price is the one the deck panel would show for that card: the printing
//! EDHREC suggests (the one + adds), non-foil, at the chosen price source
//! (TCGplayer via Scryfall, or a store's list). A card with no non-foil
//! printing uses its cheapest finish. A card whose price isn't known is left
//! out, since it can't be shown to be under $1.

use crate::storage;

/// Strictly under this many dollars counts as budget.
pub const LIMIT: f32 = 1.0;

const KEY: &str = "budget.json";

/// The price to judge a card by: non-foil if it has one, else its cheapest
/// other finish.
pub fn judged_price(nonfoil: Option<f32>, foil: Option<f32>, etched: Option<f32>) -> Option<f32> {
    nonfoil.or_else(|| [foil, etched].into_iter().flatten().reduce(f32::min))
}

pub fn under_limit(price: Option<f32>) -> bool {
    matches!(price, Some(p) if p < LIMIT)
}

/// Whether the switch was on last time (off the first time).
pub fn saved() -> bool {
    storage::read(KEY).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(false)
}

pub fn save(on: bool) {
    if let Ok(json) = serde_json::to_vec(&on) {
        let _ = storage::write(KEY, &json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn under_a_dollar_only() {
        assert!(under_limit(Some(0.25)));
        assert!(under_limit(Some(0.99)));
        assert!(!under_limit(Some(1.0)), "$1.00 is not under $1");
        assert!(!under_limit(Some(12.5)));
        assert!(!under_limit(None), "unknown price: can't show it's under $1");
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
        let cheap = cards
            .iter()
            .filter(|c| {
                let p = &c.prices;
                under_limit(judged_price(p.for_finish("nonfoil"), p.for_finish("foil"), p.for_finish("etched")))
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
