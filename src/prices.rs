//! Where deck prices come from: TCGplayer (through Scryfall), Mana Pool or
//! Card Kingdom.
//!
//! TCGplayer prices arrive with each card from Scryfall (see `main.rs`). Mana
//! Pool and Card Kingdom each publish one public list of every card's price,
//! keyed by Scryfall id, about 68 MB each (2026-11-29). That's downloaded the
//! first time the store is picked, boiled down to just id -> prices, and kept
//! for a day (see `storage`; on the desktop, `%APPDATA%\EDH Builder\prices\`)
//! before being fetched again.
//!
//! Star City Games publishes no price list, and its robots.txt bars automated
//! access to its search, so it's offered as a link to open in the browser
//! instead (see `versions.rs`).

use crate::storage;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use web_time::SystemTime;

#[cfg(not(target_arch = "wasm32"))]
const MANA_POOL_URL: &str = "https://manapool.com/api/v1/prices/singles";
#[cfg(not(target_arch = "wasm32"))]
const CARD_KINGDOM_URL: &str = "https://api.cardkingdom.com/api/v2/pricelist";
const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Source {
    #[default]
    Tcgplayer,
    ManaPool,
    CardKingdom,
}

impl Source {
    pub const ALL: [Source; 3] = [Source::Tcgplayer, Source::ManaPool, Source::CardKingdom];

    /// Whether this build can get the prices: the stores' lists are desktop
    /// only for now (see `download`).
    pub fn available(self) -> bool {
        self == Source::Tcgplayer || cfg!(not(target_arch = "wasm32"))
    }

    pub fn label(self) -> &'static str {
        match self {
            Source::Tcgplayer => "TCGplayer",
            Source::ManaPool => "Mana Pool",
            Source::CardKingdom => "Card Kingdom",
        }
    }

    /// One line on what the number means, for hover text and the Stats page.
    pub fn explain(self) -> &'static str {
        match self {
            Source::Tcgplayer => "TCGplayer market price, via Scryfall, updated daily.",
            Source::ManaPool => "Mana Pool's cheapest current listing in that finish, from its daily price list.",
            Source::CardKingdom => "Card Kingdom's retail price for that printing and finish, from its daily price list.",
        }
    }

    fn file(self) -> &'static str {
        match self {
            Source::Tcgplayer => "tcgplayer.json",
            Source::ManaPool => "manapool.json",
            Source::CardKingdom => "cardkingdom.json",
        }
    }
}

/// One card's prices in cents. `None`: the store has none in that finish.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Cents {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nonfoil: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foil: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etched: Option<u32>,
}

impl Cents {
    pub fn for_finish(&self, finish: &str) -> Option<f32> {
        let c = match finish {
            "foil" => self.foil,
            "etched" => self.etched,
            _ => self.nonfoil,
        };
        c.map(|c| c as f32 / 100.0)
    }

    /// Keeps the cheaper of two prices for a finish (a card can be listed
    /// more than once: languages, variants).
    #[cfg(not(target_arch = "wasm32"))]
    fn keep_cheapest(slot: &mut Option<u32>, new: Option<u32>) {
        if let Some(n) = new {
            *slot = Some(slot.map_or(n, |old| old.min(n)));
        }
    }
}

/// A store's whole price list, by Scryfall id.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct PriceList {
    /// When the store says the list was made, as it wrote it.
    pub as_of: String,
    pub cards: HashMap<String, Cents>,
    /// When this copy was downloaded, in seconds since 1970, so a cached copy
    /// knows its age wherever it's kept. 0 (lists cached before this field
    /// existed) counts as stale.
    #[serde(default)]
    pub fetched_at: u64,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The store's price list: the saved copy if it's under a day old, else
/// downloaded (17-24 s on the desktop) and saved.
pub async fn load(source: Source) -> Result<PriceList, String> {
    let key = format!("prices/{}", source.file());
    let cached: Option<PriceList> = storage::read(&key).and_then(|b| serde_json::from_slice(&b).ok());
    if let Some(list) = cached.filter(|l| now_secs().saturating_sub(l.fetched_at) < MAX_AGE.as_secs()) {
        return Ok(list);
    }
    let mut list = download(source).await?;
    list.fetched_at = now_secs();
    // A failed save only costs a download next time.
    if let Ok(json) = serde_json::to_vec(&list) {
        let _ = storage::write(&key, &json);
    }
    Ok(list)
}

#[cfg(not(target_arch = "wasm32"))]
async fn download(source: Source) -> Result<PriceList, String> {
    match source {
        Source::Tcgplayer => Err("TCGplayer prices come from Scryfall, not a list".into()),
        Source::ManaPool => mana_pool(),
        Source::CardKingdom => card_kingdom(),
    }
}

/// In a browser the 68 MB lists are too much to download, and Mana Pool's
/// doesn't allow it (no CORS header, checked 2026-11-29): the web version
/// will get a boiled-down copy from its own server instead.
#[cfg(target_arch = "wasm32")]
async fn download(source: Source) -> Result<PriceList, String> {
    Err(format!("{} prices aren't available in the web version yet", source.label()))
}

const CHOICE_KEY: &str = "price-source.json";

/// Which store was picked last, so the app opens on it.
pub fn saved_choice() -> Source {
    // A store this build can't price from (one picked before the web
    // version greyed them out) falls back to TCGplayer.
    storage::read(CHOICE_KEY)
        .and_then(|b| serde_json::from_slice::<Source>(&b).ok())
        .filter(|s| s.available())
        .unwrap_or_default()
}

pub fn save_choice(source: Source) {
    if let Ok(json) = serde_json::to_vec(&source) {
        let _ = storage::write(CHOICE_KEY, &json);
    }
}

// Mana Pool: one row per card, prices in cents, `null` when nothing's listed.

#[cfg(not(target_arch = "wasm32"))]
#[derive(Deserialize)]
struct MpList {
    meta: MpMeta,
    data: Vec<MpRow>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Deserialize)]
struct MpMeta {
    #[serde(default)]
    as_of: String,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Deserialize)]
struct MpRow {
    #[serde(default)]
    scryfall_id: Option<String>,
    price_cents: Option<u32>,
    price_cents_foil: Option<u32>,
    price_cents_etched: Option<u32>,
}

#[cfg(not(target_arch = "wasm32"))]
fn mana_pool() -> Result<PriceList, String> {
    let raw: MpList = crate::net::get_big_json(MANA_POOL_URL)?;
    Ok(from_mana_pool(raw))
}

#[cfg(not(target_arch = "wasm32"))]
fn from_mana_pool(raw: MpList) -> PriceList {
    let mut cards: HashMap<String, Cents> = HashMap::new();
    for row in raw.data {
        let Some(id) = row.scryfall_id.filter(|s| !s.is_empty()) else { continue };
        let c = cards.entry(id).or_default();
        Cents::keep_cheapest(&mut c.nonfoil, row.price_cents);
        Cents::keep_cheapest(&mut c.foil, row.price_cents_foil);
        Cents::keep_cheapest(&mut c.etched, row.price_cents_etched);
    }
    PriceList { as_of: raw.meta.as_of, cards, fetched_at: 0 }
}

// Card Kingdom: one row per card per foil-or-not, prices as dollar strings.
// Etched cards are foil rows whose variation says "Foil Etched".

#[cfg(not(target_arch = "wasm32"))]
#[derive(Deserialize)]
struct CkList {
    meta: CkMeta,
    data: Vec<CkRow>,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Deserialize)]
struct CkMeta {
    #[serde(default)]
    created_at: String,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Deserialize)]
struct CkRow {
    #[serde(default)]
    scryfall_id: Option<String>,
    #[serde(default)]
    variation: String,
    #[serde(default)]
    is_foil: String,
    #[serde(default)]
    price_retail: String,
}

#[cfg(not(target_arch = "wasm32"))]
fn card_kingdom() -> Result<PriceList, String> {
    let raw: CkList = crate::net::get_big_json(CARD_KINGDOM_URL)?;
    Ok(from_card_kingdom(raw))
}

#[cfg(not(target_arch = "wasm32"))]
fn from_card_kingdom(raw: CkList) -> PriceList {
    let mut cards: HashMap<String, Cents> = HashMap::new();
    for row in raw.data {
        let Some(id) = row.scryfall_id.filter(|s| !s.is_empty()) else { continue };
        let Some(cents) = dollars_to_cents(&row.price_retail) else { continue };
        let c = cards.entry(id).or_default();
        let slot = if row.is_foil != "true" {
            &mut c.nonfoil
        } else if row.variation.contains("Etched") {
            &mut c.etched
        } else {
            &mut c.foil
        };
        Cents::keep_cheapest(slot, Some(cents));
    }
    PriceList { as_of: raw.meta.created_at, cards, fetched_at: 0 }
}

/// "1.79" -> 179. Done on the digits, so no float rounding can creep in.
#[cfg(not(target_arch = "wasm32"))]
fn dollars_to_cents(s: &str) -> Option<u32> {
    let s = s.trim();
    let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
    if whole.is_empty() || frac.len() > 2 || !whole.chars().chain(frac.chars()).all(|c| c.is_ascii_digit()) {
        return None;
    }
    let frac = format!("{frac:0<2}");
    Some(whole.parse::<u32>().ok()? * 100 + frac.parse::<u32>().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cents() {
        assert_eq!(dollars_to_cents("1.79"), Some(179));
        assert_eq!(dollars_to_cents("0.5"), Some(50));
        assert_eq!(dollars_to_cents("12"), Some(1200));
        assert_eq!(dollars_to_cents(""), None);
        assert_eq!(dollars_to_cents("1.234"), None);
        assert_eq!(dollars_to_cents("-1.00"), None);
    }

    #[test]
    fn mana_pool_rows_keep_the_cheapest() {
        let raw: MpList = serde_json::from_str(
            r#"{"meta":{"as_of":"2026-11-29T13:51:23Z"},"data":[
                {"scryfall_id":"a","price_cents":230,"price_cents_foil":1664,"price_cents_etched":null},
                {"scryfall_id":"a","price_cents":199,"price_cents_foil":null,"price_cents_etched":null},
                {"scryfall_id":null,"price_cents":5,"price_cents_foil":null,"price_cents_etched":null}
            ]}"#,
        )
        .unwrap();
        let list = from_mana_pool(raw);
        assert_eq!(list.cards.len(), 1);
        assert_eq!(list.cards["a"], Cents { nonfoil: Some(199), foil: Some(1664), etched: None });
        assert_eq!(list.cards["a"].for_finish("foil"), Some(16.64));
    }

    #[test]
    fn card_kingdom_rows_by_finish() {
        let raw: CkList = serde_json::from_str(
            r#"{"meta":{"created_at":"2026-11-29 05:05:07"},"data":[
                {"scryfall_id":"p","variation":"","is_foil":"false","price_retail":"0.35"},
                {"scryfall_id":"p","variation":"","is_foil":"true","price_retail":"2.99"},
                {"scryfall_id":"p","variation":"Foil Etched","is_foil":"true","price_retail":"1.79"},
                {"scryfall_id":"","variation":"","is_foil":"false","price_retail":"9.99"}
            ]}"#,
        )
        .unwrap();
        let list = from_card_kingdom(raw);
        assert_eq!(list.cards.len(), 1);
        assert_eq!(list.cards["p"], Cents { nonfoil: Some(35), foil: Some(299), etched: Some(179) });
    }

    /// Downloads both 68 MB lists: `cargo test live_store -- --ignored`.
    #[test]
    #[ignore]
    fn live_store_lists() {
        type Fetch = fn() -> Result<PriceList, String>;
        for (fetch, name) in [(mana_pool as Fetch, "Mana Pool"), (card_kingdom as Fetch, "Card Kingdom")] {
            let list = fetch().unwrap();
            assert!(list.cards.len() > 50_000, "{name}: only {}", list.cards.len());
            let priced = list.cards.values().filter(|c| c.nonfoil.is_some()).count();
            // Scryfall's default Sol Ring printing on 2026-11-29.
            let ring = list.cards.get("fc817e07-c1f3-469f-9cf7-0945dea7400f");
            println!(
                "{name}: {} cards, {priced} with a non-foil price, as of {}; that Sol Ring: {:?}",
                list.cards.len(),
                list.as_of,
                ring.map(|c| c.for_finish("nonfoil"))
            );
        }
    }
}
