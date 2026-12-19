//! Scryfall: the card database. Search syntax reference:
//! https://scryfall.com/docs/syntax

use crate::net;
use serde::Deserialize;

const API: &str = "https://api.scryfall.com";

#[derive(Debug, Clone, Deserialize)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub type_line: Option<String>,
    pub mana_cost: Option<String>,
    pub oracle_text: Option<String>,
    #[serde(default)]
    pub color_identity: Vec<String>,
    image_uris: Option<ImageUris>,
    card_faces: Option<Vec<Face>>,
    pub edhrec_rank: Option<u32>,
    #[serde(default)]
    pub prices: Prices,
    /// Mana value (of the front face, for a double-faced card).
    #[serde(default)]
    pub cmc: f32,
    /// Colours of mana it can make ("W", "U", "B", "R", "G", "C"). Scryfall
    /// leaves the field out for cards that make none; an Option also copes
    /// if it ever sends `null`, which a plain Vec would choke on.
    #[serde(default)]
    pub produced_mana: Option<Vec<String>>,
    /// Which printing this is: set code ("cmm"), set name, number in the set.
    #[serde(default)]
    pub set: String,
    #[serde(default)]
    pub set_name: String,
    #[serde(default)]
    pub collector_number: String,
    /// "common", "uncommon", "rare", "mythic", "special" or "bonus".
    #[serde(default)]
    pub rarity: String,
    #[serde(default)]
    pub released_at: String,
    /// What this printing was made in: "nonfoil", "foil", "etched".
    #[serde(default)]
    pub finishes: Vec<String>,
    /// On Wizards' Game Changers list (limits it to Commander brackets 3+).
    /// Scryfall keeps this current; 53 cards on 2026-11-29.
    #[serde(default)]
    pub game_changer: bool,
    /// Its keyword abilities: "Flying", "Partner", "Partner with" (a card
    /// with Partner with has both).
    #[serde(default)]
    pub keywords: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Face {
    name: String,
    mana_cost: Option<String>,
    oracle_text: Option<String>,
    image_uris: Option<ImageUris>,
}

#[derive(Debug, Clone, Deserialize)]
struct ImageUris {
    normal: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Prices {
    pub usd: Option<String>,
    pub usd_foil: Option<String>,
    pub usd_etched: Option<String>,
}

impl Card {
    /// Double-faced cards keep their images and text on each face rather than
    /// on the card itself, so fall back to the faces.
    pub fn image_url(&self) -> String {
        self.image_uris
            .as_ref()
            .or_else(|| self.card_faces.as_ref()?.first()?.image_uris.as_ref())
            .map(|u| u.normal.clone())
            .unwrap_or_else(|| image_url_for_id(&self.id))
    }

    pub fn mana_cost(&self) -> String {
        match (&self.mana_cost, &self.card_faces) {
            (Some(c), _) if !c.is_empty() => c.clone(),
            (_, Some(faces)) => faces.first().and_then(|f| f.mana_cost.clone()).unwrap_or_default(),
            _ => String::new(),
        }
    }

    pub fn rules_text(&self) -> String {
        if let Some(t) = &self.oracle_text {
            return t.clone();
        }
        self.card_faces
            .iter()
            .flatten()
            .map(|f| format!("{}\n{}", f.name, f.oracle_text.clone().unwrap_or_default()))
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

/// Scryfall's image server lays files out by id, so any card's front image can
/// be shown from its id alone, without an API call. EDHREC ids are Scryfall ids.
pub fn image_url_for_id(id: &str) -> String {
    let mut chars = id.chars();
    match (chars.next(), chars.next()) {
        (Some(a), Some(b)) => format!("https://cards.scryfall.io/normal/front/{a}/{b}/{id}.jpg"),
        _ => String::new(),
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct SearchPage {
    #[serde(default)]
    pub total_cards: u32,
    #[serde(default)]
    pub data: Vec<Card>,
    #[serde(default)]
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub next_page: Option<String>,
}

impl Prices {
    /// The USD price for a finish ("nonfoil", "foil", "etched"), if Scryfall
    /// has one. Scryfall's USD prices are TCGplayer market prices.
    pub fn for_finish(&self, finish: &str) -> Option<f32> {
        let s = match finish {
            "foil" => &self.usd_foil,
            "etched" => &self.usd_etched,
            _ => &self.usd,
        };
        s.as_deref()?.parse().ok()
    }
}

/// Many cards by Scryfall id, 75 per request (Scryfall's limit), so a whole
/// deck takes two requests. Ids Scryfall doesn't know are left out.
pub async fn cards_by_id(ids: &[String]) -> Result<Vec<Card>, String> {
    let mut out = Vec::new();
    for chunk in ids.chunks(75) {
        let identifiers: Vec<serde_json::Value> = chunk.iter().map(|id| serde_json::json!({ "id": id })).collect();
        out.extend(collection(identifiers).await?);
    }
    Ok(out)
}

/// Scryfall's `/cards/collection`: up to 75 cards in one request, each named
/// by an identifier object (`{"id": ...}` or `{"name": ...}`). Ones it
/// doesn't know are left out.
pub async fn collection(identifiers: Vec<serde_json::Value>) -> Result<Vec<Card>, String> {
    #[derive(Deserialize)]
    struct Reply {
        #[serde(default)]
        data: Vec<Card>,
    }
    let body = serde_json::json!({ "identifiers": identifiers });
    let reply: Reply = net::post_json(&format!("{API}/cards/collection"), &body).await?;
    Ok(reply.data)
}

/// Names asked about per tag search: 30 keeps the address under about 2 KB
/// while halving the searches (Scryfall allows 2 a second).
const TAG_BATCH: usize = 30;

/// Which of `names` carry a Scryfall Tagger function tag (`otag:ramp`,
/// `otag:board-wipe`, ...): crowd-sourced labels for what a card does.
/// Asked `TAG_BATCH` names at a time. Only exact name matches count: `!"Swords to
/// Plowshares"` also finds the double-faced "Emeritus of Truce // Swords to
/// Plowshares" (2026-11-29), which isn't the card in the deck.
pub async fn names_with_tag(tag: &str, names: &[String]) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    for chunk in names.chunks(TAG_BATCH) {
        let list: Vec<String> = chunk.iter().map(|n| format!("!\"{}\"", n.replace('"', ""))).collect();
        let q = format!("otag:{tag} ({})", list.join(" or "));
        let page = search(&q).await?;
        found.extend(page.data.into_iter().map(|c| c.name).filter(|n| chunk.contains(n)));
    }
    Ok(found)
}

/// A card's picture by name, for cards the deck holds no id for (basics).
/// Scryfall answers with a redirect to the image.
pub fn image_url_for_name(name: &str) -> String {
    format!("{API}/cards/named?exact={}&format=image&version=normal", urlencoding::encode(name))
}

/// Scryfall's forgiving name lookup (`/cards/named?fuzzy=`): copes with a
/// missing word or a small slip ("jac bel" is Jace Beleren). `Ok(None)` if
/// nothing matches, or the name could be several cards.
pub async fn named_fuzzy(name: &str) -> Result<Option<Card>, String> {
    net::get_json(&format!("{API}/cards/named?fuzzy={}", urlencoding::encode(name))).await
}

/// Every card name Scryfall knows (`/catalog/card-names`, about 33,000 and
/// 700 KB), for correcting typos the fuzzy lookup misses.
pub async fn card_names() -> Result<Vec<String>, String> {
    #[derive(Deserialize)]
    struct Catalog {
        #[serde(default)]
        data: Vec<String>,
    }
    Ok(net::get_json::<Catalog>(&format!("{API}/catalog/card-names")).await?.map(|c| c.data).unwrap_or_default())
}

/// One official ruling or Scryfall note on a card: how it works, including
/// where its wording has been corrected since printing.
#[derive(Debug, Clone, Deserialize)]
pub struct Ruling {
    /// "wotc" (Wizards of the Coast) or "scryfall".
    #[serde(default)]
    pub source: String,
    /// "2020-11-10".
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub comment: String,
}

/// A card's rulings (`/cards/{id}/rulings`), oldest first as Scryfall gives
/// them. Rulings belong to the card, not the printing, so any id will do.
pub async fn rulings(id: &str) -> Result<Vec<Ruling>, String> {
    #[derive(Deserialize)]
    struct Reply {
        #[serde(default)]
        data: Vec<Ruling>,
    }
    let url = format!("{API}/cards/{}/rulings", urlencoding::encode(id));
    Ok(net::get_json::<Reply>(&url).await?.map(|r| r.data).unwrap_or_default())
}

/// One card by its Scryfall id. `Ok(None)` if Scryfall doesn't know the id.
pub async fn card(id: &str) -> Result<Option<Card>, String> {
    net::get_json(&format!("{API}/cards/{}", urlencoding::encode(id))).await
}

/// Every paper printing of a card, newest first. One page holds 175, more
/// than any non-basic card has (Sol Ring: 140 on 2026-11-29).
pub async fn printings(name: &str) -> Result<Vec<Card>, String> {
    let q = format!("!\"{name}\" unique:prints -is:digital");
    let url = format!("{API}/cards/search?q={}&order=released&dir=desc", urlencoding::encode(&q));
    Ok(net::get_json::<SearchPage>(&url).await?.unwrap_or_default().data)
}

/// Names asked about per `printings_of` search. The answer runs to a few
/// pages (a card has about eight printings), but 2,000 names take a minute
/// rather than the quarter hour one search each would at 2 a second.
#[cfg(not(target_arch = "wasm32"))]
pub const PRINTINGS_BATCH: usize = 30;

/// Every paper printing of each of `names` (at most `PRINTINGS_BATCH`),
/// promos and Secret Lairs included, all pages.
#[cfg(not(target_arch = "wasm32"))]
pub async fn printings_of(names: &[String]) -> Result<Vec<Card>, String> {
    let list: Vec<String> = names.iter().map(|n| format!("!\"{}\"", n.replace('"', ""))).collect();
    let q = format!("({}) unique:prints include:extras game:paper", list.join(" or "));
    let mut url = Some(format!("{API}/cards/search?q={}", urlencoding::encode(&q)));
    let mut out = Vec::new();
    while let Some(u) = url.take() {
        let page = net::get_json::<SearchPage>(&u).await?.unwrap_or_default();
        out.extend(page.data);
        url = page.next_page;
    }
    Ok(out)
}

/// A set, as Scryfall's `/sets` lists it.
#[derive(Debug, Clone, Deserialize)]
pub struct Set {
    /// "mkm", "ltr"...
    pub code: String,
    pub name: String,
    /// "expansion", "core", "commander", "masters", "promo", "token"...
    #[serde(default)]
    pub set_type: String,
    #[serde(default)]
    pub released_at: String,
    /// Every printing in the set, variants included.
    #[serde(default)]
    pub card_count: u32,
    /// The highest number printed on the cards ("123/281"): the main set.
    pub printed_size: Option<u32>,
    #[serde(default)]
    pub digital: bool,
}

#[derive(Deserialize)]
struct SetList {
    data: Vec<Set>,
}

/// Every paper set with cards, newest first, leaving out tokens, art cards,
/// minigames and the like (no one collects a playset of those by number).
pub async fn sets() -> Result<Vec<Set>, String> {
    let list = net::get_json::<SetList>(&format!("{API}/sets")).await?.ok_or("Scryfall has no set list")?;
    const SKIP: [&str; 4] = ["token", "memorabilia", "minigame", "alchemy"];
    Ok(list.data.into_iter().filter(|s| !s.digital && s.card_count > 0 && !SKIP.contains(&s.set_type.as_str())).collect())
}

/// Every printing in a set, by collector number: variants (showcase,
/// borderless, extended art) included, all pages. `progress` is told the
/// cards so far and the total after each page.
pub async fn set_cards(code: &str, mut progress: impl FnMut(usize, u32)) -> Result<Vec<Card>, String> {
    let q = format!("e:{code} unique:prints include:extras");
    let mut url = Some(format!("{API}/cards/search?q={}&order=set&dir=asc", urlencoding::encode(&q)));
    let mut out = Vec::new();
    while let Some(u) = url.take() {
        let page = net::get_json::<SearchPage>(&u).await?.unwrap_or_default();
        out.extend(page.data);
        progress(out.len(), page.total_cards);
        url = page.next_page;
    }
    Ok(out)
}

/// One page (up to 175 cards), most-played first.
pub async fn search(query: &str) -> Result<SearchPage, String> {
    let url = format!("{API}/cards/search?q={}&order=edhrec", urlencoding::encode(query));
    Ok(net::get_json(&url).await?.unwrap_or_default())
}

/// The commander search box's predictions: the query for commanders with a
/// word in their name starting with what's typed ("konr" and "syr kon" both
/// find Syr Konrad, the Grim). `None` for text that isn't a plain name (two
/// letters at least; Scryfall syntax like `o:tokens` is left alone).
pub fn commander_name_query(text: &str) -> Option<String> {
    let text = text.trim().to_lowercase();
    let plain = |c: char| c.is_alphanumeric() || matches!(c, ' ' | ',' | '\'' | '-');
    if text.chars().filter(|c| c.is_alphanumeric()).count() < 2 || !text.chars().all(plain) {
        return None;
    }
    // A space in the name pattern would end it; any one character stands in.
    let pattern: String = text.split_whitespace().collect::<Vec<_>>().join(".");
    Some(format!("is:commander legal:commander name:/\\b{pattern}/"))
}

/// How many predictions the commander search box shows.
pub const PREDICTIONS: usize = 8;

/// The commander search box's predictions for `text`, most played first.
pub async fn commander_predictions(text: &str) -> Result<Vec<Card>, String> {
    let Some(q) = commander_name_query(text) else { return Ok(Vec::new()) };
    let mut cards = search(&q).await?.data;
    cards.truncate(PREDICTIONS);
    Ok(cards)
}

/// One random card matching `query`, chosen by Scryfall from every match (not
/// just the first page). `Ok(None)` if nothing matches.
pub async fn random(query: &str) -> Result<Option<Card>, String> {
    net::get_json(&format!("{API}/cards/random?q={}", urlencoding::encode(query))).await
}

/// Commanders revealed but not out yet (James, 2026-12-11): Scryfall marks a
/// card not legal until its release date, so these are the ones released on
/// or after `today` (YYYY-MM-DD) that aren't legal. Promos and reprints of
/// legal commanders are legal already, so they aren't here.
pub fn upcoming_commanders_query(today: &str) -> String {
    format!("is:commander -legal:commander date>={today}")
}

/// The upcoming commanders, soonest release first.
pub async fn upcoming_commanders(today: &str) -> Result<Vec<Card>, String> {
    let q = upcoming_commanders_query(today);
    let url = format!("{API}/cards/search?q={}&order=released&dir=asc", urlencoding::encode(&q));
    Ok(net::get_json::<SearchPage>(&url).await?.unwrap_or_default().data)
}

/// "YYYY-MM-DD" for a time in ms since 1970 (UTC).
pub fn date_from_ms(ms: u64) -> String {
    // Howard Hinnant's days-to-civil.
    let z = (ms / 86_400_000) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// "2027-02-05" as "5 Feb 2027"; anything else as it is.
pub fn pretty_date(date: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let parts: Vec<&str> = date.split('-').collect();
    match parts[..] {
        [y, m, d] => match (m.parse::<usize>(), d.parse::<u32>()) {
            (Ok(m @ 1..=12), Ok(d)) => format!("{d} {} {y}", MONTHS[m - 1]),
            _ => date.to_string(),
        },
        _ => date.to_string(),
    }
}

/// Runs an async lookup to the end, for tests on the desktop.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub fn block<T>(f: impl std::future::Future<Output = T>) -> T {
    pollster::block_on(f)
}

#[cfg(test)]
mod tests {
    #[test]
    fn commander_name_queries() {
        use super::commander_name_query as q;
        assert_eq!(q("Konr").as_deref(), Some("is:commander legal:commander name:/\\bkonr/"));
        assert_eq!(q("  syr   kon ").as_deref(), Some("is:commander legal:commander name:/\\bsyr.kon/"));
        assert_eq!(q("Praetors' V").as_deref(), Some("is:commander legal:commander name:/\\bpraetors'.v/"));
        assert_eq!(q("a"), None, "too short");
        assert_eq!(q("o:tokens"), None, "Scryfall syntax");
        assert_eq!(q("t:dragon c>=2"), None);
    }

    /// Hits Scryfall: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_commander_predictions() {
        let found = super::block(super::commander_predictions("syr kon")).unwrap();
        assert_eq!(found.first().map(|c| c.name.as_str()), Some("Syr Konrad, the Grim"));
        let many = super::block(super::commander_predictions("at")).unwrap();
        assert_eq!(many.len(), super::PREDICTIONS);
    }

    #[test]
    fn dates() {
        assert_eq!(super::date_from_ms(0), "1970-01-01");
        assert_eq!(super::date_from_ms(951_782_400_000), "2000-02-29");
        assert_eq!(super::date_from_ms(1_796_947_200_000 + 86_399_999), "2026-12-11");
        assert_eq!(super::pretty_date("2027-02-05"), "5 Feb 2027");
        assert_eq!(super::pretty_date("soon"), "soon");
    }

    /// Hits Scryfall: `cargo test -- --ignored`. Every upcoming commander is
    /// not legal yet, and comes out today or later, soonest first.
    #[test]
    #[ignore]
    fn live_upcoming_commanders() {
        let today = super::date_from_ms(crate::deck::now_ms());
        let cards = super::block(super::upcoming_commanders(&today)).unwrap();
        println!("{} upcoming: {:?}", cards.len(), cards.iter().map(|c| (&c.released_at, &c.name)).collect::<Vec<_>>());
        assert!(cards.iter().all(|c| c.released_at >= today));
        assert!(cards.windows(2).all(|w| w[0].released_at <= w[1].released_at));
    }

    /// Hits Scryfall: `cargo test -- --ignored`. The random pick obeys the
    /// query, and a query nothing matches gives `None`, not an error.
    #[test]
    #[ignore]
    fn live_random_commander() {
        let card = super::block(super::random("is:commander legal:commander id=G")).unwrap().unwrap();
        assert_eq!(card.color_identity, ["G"], "{}", card.name);
        assert!(super::block(super::random("is:commander legal:commander id=G t:goblin o:qqqqzz")).unwrap().is_none());
    }

    /// Hits Scryfall: `cargo test -- --ignored`. 100 ids takes two requests
    /// (75 + 25), so this checks the batching as well as the prices.
    #[test]
    #[ignore]
    fn live_cards_by_id_in_batches() {
        let page = super::block(super::search("legal:commander")).unwrap();
        let ids: Vec<String> = page.data.iter().take(100).map(|c| c.id.clone()).collect();
        assert_eq!(ids.len(), 100);
        let cards = super::block(super::cards_by_id(&ids)).unwrap();
        assert_eq!(cards.len(), 100);
        let priced = cards.iter().filter(|c| c.prices.for_finish("nonfoil").is_some()).count();
        assert!(priced > 80, "only {priced} of 100 have a price");
        println!("{priced} of 100 priced; first: {} ${:?}", cards[0].name, cards[0].prices.for_finish("nonfoil"));
    }
}
