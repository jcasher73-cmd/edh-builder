//! Mana Pool seller API: read your inventory, change prices and quantities.
//! Reference: https://manapool.com/api/docs (OpenAPI spec v0.65.0 when written,
//! 2026-11-23; it says the v1 API "can change without notice").
//!
//! Every write here changes the LIVE store. Nothing in this module writes
//! unless the UI has already shown the user exactly what will change.

use crate::net::{self, HttpError};
use serde::Deserialize;

const API: &str = "https://manapool.com/api/v1";
/// The API allows 10,000 per page; smaller pages keep a slow connection from
/// timing out and let the UI show progress.
const PAGE: u32 = 1000;
/// The bulk-update endpoint takes at most 2,000 items per request.
const BULK_MAX: usize = 2000;

#[derive(Clone)]
pub struct Creds {
    pub email: String,
    pub token: String,
}

impl Creds {
    /// From `MANAPOOL_EMAIL` and `MANAPOOL_ACCESS_TOKEN`, if both are set.
    pub fn from_env() -> Option<Self> {
        let email = std::env::var("MANAPOOL_EMAIL").ok()?.trim().to_string();
        let token = std::env::var("MANAPOOL_ACCESS_TOKEN").ok()?.trim().to_string();
        (!email.is_empty() && !token.is_empty()).then_some(Self { email, token })
    }

    fn headers(&self) -> [(&str, &str); 2] {
        [("X-ManaPool-Email", self.email.as_str()), ("X-ManaPool-Access-Token", self.token.as_str())]
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct InventoryItem {
    pub product_type: String,
    pub product_id: String,
    pub product: Product,
    pub price_cents: i64,
    pub quantity: i64,
    #[serde(default)]
    pub pricing_anomaly: Option<Anomaly>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Product {
    pub single: Option<Single>,
    pub sealed: Option<Sealed>,
    /// Present for a one-of-a-kind listing (graded, signed, altered...).
    pub unique: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Single {
    pub scryfall_id: Option<String>,
    pub name: String,
    pub set: String,
    pub number: String,
    pub language_id: String,
    pub condition_id: String,
    pub finish_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Sealed {
    pub name: String,
    pub set: String,
    pub language_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Anomaly {
    pub anomaly_type: String,
}

impl InventoryItem {
    pub fn key(&self) -> (String, String) {
        (self.product_type.clone(), self.product_id.clone())
    }
    pub fn name(&self) -> &str {
        match (&self.product.single, &self.product.sealed) {
            (Some(s), _) => &s.name,
            (_, Some(s)) => &s.name,
            _ => "(unknown product)",
        }
    }
    pub fn set(&self) -> &str {
        match (&self.product.single, &self.product.sealed) {
            (Some(s), _) => &s.set,
            (_, Some(s)) => &s.set,
            _ => "",
        }
    }
    pub fn is_sealed(&self) -> bool {
        self.product_type == "mtg_sealed"
    }
    /// "NM · Foil · EN", or just the language for sealed product.
    pub fn details(&self) -> String {
        match (&self.product.single, &self.product.sealed) {
            (Some(s), _) => {
                let finish = match s.finish_id.as_str() {
                    "NF" => "",
                    "FO" => " · Foil",
                    "EF" => " · Etched",
                    other => return format!("{} · {} · {}", s.condition_id, other, s.language_id),
                };
                let unique = if self.product.unique.is_some() { " · Unique" } else { "" };
                format!("{}{finish} · {}{unique}", s.condition_id, s.language_id)
            }
            (_, Some(s)) => format!("Sealed · {}", s.language_id),
            _ => String::new(),
        }
    }
    pub fn scryfall_id(&self) -> Option<&str> {
        self.product.single.as_ref()?.scryfall_id.as_deref()
    }
    pub fn collector_number(&self) -> &str {
        self.product.single.as_ref().map(|s| s.number.as_str()).unwrap_or("")
    }
}

#[derive(Deserialize)]
struct ListPage {
    inventory: Vec<InventoryItem>,
    pagination: Pagination,
}

#[derive(Deserialize)]
struct Pagination {
    total: f64,
    next_cursor: Option<String>,
}

fn describe(e: HttpError) -> String {
    match e.status {
        Some(401 | 403) => format!(
            "Mana Pool didn't accept the email and access token ({}). Check them in your Mana Pool \
             API integration settings.",
            e.message
        ),
        Some(code) => format!("Mana Pool answered {code}: {}", e.message),
        None => e.message,
    }
}

/// Every listing, following the cursor until the last page. `progress` is
/// called with (loaded so far, total) after each page.
pub fn fetch_inventory(creds: &Creds, mut progress: impl FnMut(usize, usize)) -> Result<Vec<InventoryItem>, String> {
    let mut all = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut url = format!("{API}/seller/inventory?limit={PAGE}");
        if let Some(c) = &cursor {
            url.push_str("&cursor=");
            url.push_str(&urlencoding::encode(c));
        }
        let page: ListPage = net::send_json("GET", &url, &creds.headers(), None).map_err(describe)?;
        let got = page.inventory.len();
        all.extend(page.inventory);
        progress(all.len(), page.pagination.total as usize);
        match page.pagination.next_cursor {
            // An empty page with a cursor would loop forever; stop instead.
            Some(c) if got > 0 => cursor = Some(c),
            _ => break,
        }
    }
    Ok(all)
}

/// One change to send. `None` leaves that field as it is on Mana Pool.
#[derive(Debug, Clone)]
pub struct Change {
    pub product_type: String,
    pub product_id: String,
    pub price_cents: Option<i64>,
    pub quantity: Option<i64>,
}

pub struct UpdateResult {
    /// The listings as Mana Pool now has them.
    pub updated: Vec<InventoryItem>,
    /// (product_type, product_id, reason) for each change Mana Pool refused.
    pub skipped: Vec<(String, String, String)>,
}

#[derive(Deserialize)]
struct BulkReply {
    inventory: Vec<InventoryItem>,
    skipped: Vec<Skipped>,
}

#[derive(Deserialize)]
struct Skipped {
    product_type: String,
    product_id: String,
    reason: String,
}

/// Send changes in batches of up to 2,000. If a batch fails outright, the
/// error says how many earlier batches had already gone through, since those
/// are live.
pub fn apply_changes(creds: &Creds, changes: &[Change]) -> Result<UpdateResult, String> {
    let mut result = UpdateResult { updated: Vec::new(), skipped: Vec::new() };
    for (i, chunk) in changes.chunks(BULK_MAX).enumerate() {
        let body = serde_json::Value::Array(
            chunk
                .iter()
                .map(|c| {
                    serde_json::json!({
                        "product_type": c.product_type,
                        "product_id": c.product_id,
                        "price_cents": c.price_cents,
                        "quantity": c.quantity,
                    })
                })
                .collect(),
        );
        let reply: BulkReply = net::send_json("POST", &format!("{API}/seller/inventory/product"), &creds.headers(), Some(&body))
            .map_err(|e| {
                let done = i * BULK_MAX;
                let msg = describe(e);
                if done == 0 {
                    msg
                } else {
                    format!("{msg}\n({done} changes in earlier batches were already applied.)")
                }
            })?;
        result.updated.extend(reply.inventory);
        result.skipped.extend(reply.skipped.into_iter().map(|s| (s.product_type, s.product_id, s.reason)));
    }
    Ok(result)
}

/// Mana Pool's market price for a card, in cents, by finish.
#[derive(Debug, Clone, Default)]
pub struct Market {
    pub normal: Option<i64>,
    pub foil: Option<i64>,
    pub etched: Option<i64>,
}

impl Market {
    /// For a finish code ("NF", "FO", "EF").
    pub fn for_finish(&self, finish: &str) -> Option<i64> {
        match finish {
            "FO" => self.foil,
            "EF" => self.etched,
            _ => self.normal,
        }
        .filter(|&c| c >= 1)
    }
}

/// `GET /products/singles` takes at most 100 Scryfall IDs.
const LOOKUP_MAX: usize = 100;

/// Market prices by Scryfall ID. IDs Mana Pool doesn't sell are left out.
/// It has no etched market price, so etched uses the lowest near-mint
/// etched listing.
pub fn market_prices(creds: &Creds, ids: &[String]) -> Result<std::collections::HashMap<String, Market>, String> {
    #[derive(Deserialize)]
    struct Reply {
        data: Vec<Found>,
    }
    #[derive(Deserialize)]
    struct Found {
        scryfall_id: Option<String>,
        price_market: Option<i64>,
        price_market_foil: Option<i64>,
        price_cents_nm_etched: Option<i64>,
    }
    let mut unique: Vec<&String> = ids.iter().collect();
    unique.sort();
    unique.dedup();
    let mut out = std::collections::HashMap::new();
    for chunk in unique.chunks(LOOKUP_MAX) {
        // Repeated, not comma-separated: Mana Pool answers 400 to "a,b".
        let query: Vec<String> = chunk.iter().map(|id| format!("scryfall_ids={}", urlencoding::encode(id))).collect();
        let url = format!("{API}/products/singles?{}", query.join("&"));
        let reply: Reply = net::send_json("GET", &url, &creds.headers(), None).map_err(describe)?;
        for f in reply.data {
            if let Some(id) = f.scryfall_id {
                let m = Market { normal: f.price_market, foil: f.price_market_foil, etched: f.price_cents_nm_etched };
                out.insert(id.to_lowercase(), m);
            }
        }
    }
    Ok(out)
}

/// A listing to create (or, if Mana Pool turns out to have it after all, to
/// set): `POST /seller/inventory/scryfall_id`.
#[derive(Debug, Clone, PartialEq)]
pub struct NewListing {
    pub scryfall_id: String,
    pub name: String,
    pub set: String,
    pub number: String,
    pub finish: String,
    pub condition: String,
    pub language: String,
    pub quantity: i64,
    pub price_cents: i64,
}

impl NewListing {
    /// "Sol Ring — C21 #263 · NM · Foil · EN"
    pub fn describe(&self) -> String {
        let finish = match self.finish.as_str() {
            "FO" => " · Foil",
            "EF" => " · Etched",
            _ => "",
        };
        format!("{} — {} #{} · {}{finish} · {}", self.name, self.set, self.number, self.condition, self.language)
    }
}

pub struct AddResult {
    pub created: Vec<InventoryItem>,
    /// (the listing, Mana Pool's reason) for each it refused.
    pub skipped: Vec<(String, String)>,
}

/// Creates the listings, in batches of up to 2,000. Quantity and price are
/// SET: on a listing that already exists, they replace what is there.
pub fn add_listings(creds: &Creds, listings: &[NewListing]) -> Result<AddResult, String> {
    #[derive(Deserialize)]
    struct Reply {
        inventory: Vec<InventoryItem>,
        skipped: Vec<Refused>,
    }
    #[derive(Deserialize)]
    struct Refused {
        scryfall_id: String,
        finish_id: String,
        condition_id: String,
        language_id: String,
        reason: String,
    }
    let mut result = AddResult { created: Vec::new(), skipped: Vec::new() };
    for (i, chunk) in listings.chunks(BULK_MAX).enumerate() {
        let body = serde_json::Value::Array(
            chunk
                .iter()
                .map(|l| {
                    serde_json::json!({
                        "scryfall_id": l.scryfall_id,
                        "language_id": l.language,
                        "finish_id": l.finish,
                        "condition_id": l.condition,
                        "price_cents": l.price_cents,
                        "quantity": l.quantity,
                    })
                })
                .collect(),
        );
        let reply: Reply = net::send_json("POST", &format!("{API}/seller/inventory/scryfall_id"), &creds.headers(), Some(&body))
            .map_err(|e| {
                let done = i * BULK_MAX;
                let msg = describe(e);
                if done == 0 {
                    msg
                } else {
                    format!("{msg}\n({done} new listings in earlier batches were already created.)")
                }
            })?;
        result.created.extend(reply.inventory);
        for s in reply.skipped {
            let which = chunk
                .iter()
                .find(|l| {
                    l.scryfall_id.eq_ignore_ascii_case(&s.scryfall_id)
                        && l.finish == s.finish_id
                        && l.condition == s.condition_id
                        && l.language == s.language_id
                })
                .map(|l| l.describe())
                .unwrap_or(s.scryfall_id);
            result.skipped.push((which, s.reason));
        }
    }
    Ok(result)
}

/// "5.25", "$5.25", "5" or "5.2" as cents. Parsed as text, not as a float,
/// so 0.29 can never become 28 cents.
pub fn parse_price(s: &str) -> Option<i64> {
    let s = s.trim().trim_start_matches('$').trim();
    let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
    if whole.is_empty() && frac.is_empty() {
        return None;
    }
    if !whole.chars().all(|c| c.is_ascii_digit()) || !frac.chars().all(|c| c.is_ascii_digit()) || frac.len() > 2 {
        return None;
    }
    let dollars: i64 = if whole.is_empty() { 0 } else { whole.parse().ok()? };
    let cents: i64 = format!("{frac:0<2}").parse().ok()?;
    dollars.checked_mul(100)?.checked_add(cents)
}

pub fn format_price(cents: i64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_parse_exactly() {
        assert_eq!(parse_price("5.25"), Some(525));
        assert_eq!(parse_price("$5.25"), Some(525));
        assert_eq!(parse_price(" 5 "), Some(500));
        assert_eq!(parse_price("5.2"), Some(520));
        assert_eq!(parse_price("0.29"), Some(29));
        assert_eq!(parse_price(".5"), Some(50));
        assert_eq!(parse_price("5."), Some(500));
        assert_eq!(parse_price("5.255"), None);
        assert_eq!(parse_price("-1"), None);
        assert_eq!(parse_price("abc"), None);
        assert_eq!(parse_price(""), None);
        assert_eq!(parse_price("."), None);
        assert_eq!(format_price(525), "$5.25");
        assert_eq!(format_price(7), "$0.07");
    }

    /// Shaped like the spec's inventoryItem schema, with a single and a sealed.
    #[test]
    fn reads_an_inventory_page() {
        let json = r#"{
          "inventory": [
            {"id":"a","product_type":"mtg_single","product_id":"p1","price_cents":525,"quantity":3,
             "effective_as_of":"2025-03-28T19:29:30.633842+00","custom_external_id":null,"pricing_anomaly":null,
             "product":{"type":"mtg_single","id":"p1","tcgplayer_sku":7526508,
               "single":{"scryfall_id":"s1","scryfall_ids":["s1"],"mtgjson_id":"m","tcgplayer_id":1,
                 "name":"Sol Ring","set":"C21","number":"263","language_id":"EN","condition_id":"NM","finish_id":"FO"},
               "unique":null,"sealed":null}},
            {"id":"b","product_type":"mtg_sealed","product_id":"p2","price_cents":12000,"quantity":1,
             "effective_as_of":"2025-03-28T19:29:30Z","custom_external_id":"x",
             "pricing_anomaly":{"anomaly_type":"high","ratio":3.1,"overage_cents":400},
             "product":{"type":"mtg_sealed","id":"p2","tcgplayer_sku":null,"single":null,"unique":null,
               "sealed":{"mtgjson_id":"m","tcgplayer_id":null,"name":"Bloomburrow Play Booster Box","set":"BLB","language_id":"EN"}}}
          ],
          "pagination":{"total":2,"returned":2,"offset":0,"limit":1000,"next_cursor":null}
        }"#;
        let page: ListPage = serde_json::from_str(json).unwrap();
        assert_eq!(page.inventory.len(), 2);
        let ring = &page.inventory[0];
        assert_eq!((ring.name(), ring.set(), ring.details().as_str()), ("Sol Ring", "C21", "NM · Foil · EN"));
        assert_eq!(ring.scryfall_id(), Some("s1"));
        let boxx = &page.inventory[1];
        assert!(boxx.is_sealed());
        assert_eq!(boxx.pricing_anomaly.as_ref().unwrap().anomaly_type, "high");
        assert!(page.pagination.next_cursor.is_none());
    }

    /// Needs MANAPOOL_EMAIL and MANAPOOL_ACCESS_TOKEN. Read-only.
    #[test]
    #[ignore]
    fn live_inventory_read() {
        let creds = Creds::from_env().expect("set MANAPOOL_EMAIL and MANAPOOL_ACCESS_TOKEN");
        let items = fetch_inventory(&creds, |_, _| {}).unwrap();
        println!("{} listings", items.len());
    }
}
