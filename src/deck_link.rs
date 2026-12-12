//! What "Add or remove cards… → Remove" accepts when pasted (a chosen or
//! dropped file is always a spreadsheet, `sheet`), and how a deck's cards
//! are picked from your listings.
//!
//! Accepted (all read-only until you press Apply in Review):
//! - a pull list CSV from the Discord stock bot: exact listings (`sheet`);
//! - an Archidekt link (`archidekt.com/decks/<id>`), read from
//!   `archidekt.com/api/decks/<id>/`; cards in categories the deck leaves out
//!   (Maybeboard, Sideboard...) are left out here too;
//! - a Moxfield link (`moxfield.com/decks/<id>`), read from
//!   `api2.moxfield.com/v3/decks/all/<id>`: the commanders, companions and
//!   mainboard. Moxfield's API isn't documented for outside use: it worked
//!   on 2026-12-01 and may stop without warning;
//! - an EDH Builder link: a public link (`#pub=`, read from the site's
//!   server) or a share link (`#deck=`, the deck is in the link itself);
//! - a pasted list, in anything the deck importer reads (Moxfield text or
//!   CSV, Archidekt's export, `1 Sol Ring`...).
//!
//! A deck says which card and usually which printing and finish, but never
//! the condition or language, so it can't name one listing the way a pull
//! list does. Each card is taken from (James's choice, 2026-12-01): your
//! copies of the deck's exact printing and finish, cheapest first; then any
//! other copy of the same card, cheapest first. Every swap to another
//! printing is listed, and Review shows each listing before anything is
//! sent. Basic lands are left alone, and so are one-of-a-kind listings
//! (graded, signed, altered), which are never a "cheapest copy".

use crate::importer::{self, Ident, Wanted, WantedCard};
use crate::manapool::InventoryItem;
use crate::sheet::{self, Outcome};
use crate::{account, net};
use serde_json::Value;
use std::collections::HashSet;

/// What was pasted.
pub enum Source {
    PullList(Vec<sheet::Row>),
    Deck(Link),
}

/// A deck to look up before it can be matched.
pub enum Link {
    Archidekt(String),
    Moxfield(String),
    Public(String),
    Pasted(Wanted),
}

/// One card the deck holds, looked up on Scryfall.
#[derive(Debug, Clone)]
pub struct Want {
    pub name: String,
    pub id: String,
    pub set: String,
    pub number: String,
    /// "nonfoil", "foil" or "etched".
    pub finish: &'static str,
    pub copies: u32,
    pub basic: bool,
}

/// A deck, ready to match: where it came from, its cards, and what
/// couldn't be looked up.
#[derive(Debug, Clone)]
pub struct DeckWants {
    pub label: String,
    pub cards: Vec<Want>,
    /// Basic lands the list kept apart from its cards (EDH Builder decks).
    pub basics: u32,
    pub unknown: Vec<String>,
}

/// Works out what was pasted. Nothing is fetched yet.
pub fn read(text: &str) -> Result<Source, String> {
    let t = text.trim().trim_start_matches('\u{feff}').trim();
    if t.is_empty() {
        return Err("Paste a pull list, a deck link or a deck list first.".into());
    }
    let first = t.lines().next().unwrap_or("");
    if first.contains("Set Code") && first.contains("Collector Number") {
        return sheet::parse(t).map(Source::PullList);
    }
    let id_char = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if let Some(id) = after(t, "archidekt.com/decks/", |c| c.is_ascii_digit()) {
        return Ok(Source::Deck(Link::Archidekt(id)));
    }
    if let Some(id) = after(t, "moxfield.com/decks/", id_char) {
        return Ok(Source::Deck(Link::Moxfield(id)));
    }
    if let Some(id) = after(t, "#pub=", id_char) {
        return Ok(Source::Deck(Link::Public(id)));
    }
    importer::parse(t).map(|w| Source::Deck(Link::Pasted(w)))
}

/// The id that follows `key` in `t`, if any.
fn after(t: &str, key: &str, ok: impl Fn(char) -> bool) -> Option<String> {
    let i = t.find(key)? + key.len();
    let id: String = t[i..].chars().take_while(|&c| ok(c)).collect();
    (!id.is_empty()).then_some(id)
}

/// Fetches the deck (if it's a link) and looks its cards up on Scryfall.
pub async fn fetch(link: Link) -> Result<DeckWants, String> {
    let (label, wanted) = match link {
        Link::Archidekt(id) => {
            let v: Value = net::get_json(&format!("https://archidekt.com/api/decks/{id}/"))
                .await
                .map_err(|e| format!("Archidekt didn't answer: {e}"))?
                .ok_or("That Archidekt deck wasn't found. Is it private?")?;
            (format!("Archidekt deck \"{}\"", v["name"].as_str().unwrap_or(&id)), archidekt(&v)?)
        }
        Link::Moxfield(id) => {
            let v: Value = net::get_json(&format!("https://api2.moxfield.com/v3/decks/all/{id}"))
                .await
                .map_err(|e| format!("Moxfield didn't answer: {e}"))?
                .ok_or("That Moxfield deck wasn't found. Is it private?")?;
            (format!("Moxfield deck \"{}\"", v["name"].as_str().unwrap_or(&id)), moxfield(&v)?)
        }
        Link::Public(id) => {
            let (deck, owner, _) = account::public_deck(id).await?;
            (format!("{owner}'s {} deck", deck.commander_name), from_deck(&deck))
        }
        Link::Pasted(w) => ("The pasted deck".to_string(), w),
    };
    let basics: u32 = wanted.basics.values().sum();
    let r = importer::resolve(wanted).await?;
    let marked = r.commander.iter().map(|(c, f)| (c, *f, 1));
    let cards = marked
        .chain(r.cards.iter().map(|(c, f, n)| (c, *f, *n)))
        .map(|(c, finish, copies)| Want {
            name: c.name.clone(),
            id: c.id.clone(),
            set: c.set.to_uppercase(),
            number: c.collector_number.clone(),
            finish,
            copies,
            basic: c.type_line.as_deref().is_some_and(|t| t.contains("Basic")),
        })
        .collect();
    Ok(DeckWants { label, cards, basics, unknown: r.not_found })
}

fn finish(s: &str) -> &'static str {
    match s.to_lowercase().as_str() {
        "foil" => "foil",
        "etched" => "etched",
        _ => "nonfoil",
    }
}

fn card(id: Option<&str>, name: Option<&str>, finish: &'static str, copies: u64) -> Option<WantedCard> {
    let ident = match (id, name) {
        (Some(id), _) if !id.is_empty() => Ident::Id(id.to_string()),
        (_, Some(n)) if !n.is_empty() => Ident::Name(n.to_string()),
        _ => return None,
    };
    Some(WantedCard { ident, finish, copies: copies.clamp(1, 999) as u32 })
}

/// Archidekt's deck JSON: each card's Scryfall id is `card.uid`.
fn archidekt(v: &Value) -> Result<Wanted, String> {
    let left_out: HashSet<&str> = v["categories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["includedInDeck"] == Value::Bool(false))
        .filter_map(|c| c["name"].as_str())
        .collect();
    let mut w = Wanted::default();
    for c in v["cards"].as_array().ok_or("Archidekt sent no cards.")? {
        let cats: Vec<&str> = c["categories"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
        if cats.iter().any(|x| left_out.contains(x)) {
            continue;
        }
        let f = match c["modifier"].as_str() {
            Some("Foil") => "foil",
            Some("Etched") => "etched",
            _ => "nonfoil",
        };
        let name = c["card"]["oracleCard"]["name"].as_str();
        w.cards.extend(card(c["card"]["uid"].as_str(), name, f, c["quantity"].as_u64().unwrap_or(1)));
    }
    Ok(w)
}

/// Moxfield's deck JSON: boards → cards → {quantity, finish, card}.
fn moxfield(v: &Value) -> Result<Wanted, String> {
    let mut w = Wanted::default();
    for board in ["commanders", "companions", "mainboard"] {
        let Some(cards) = v["boards"][board]["cards"].as_object() else { continue };
        for e in cards.values() {
            let f = finish(e["finish"].as_str().unwrap_or(""));
            w.cards.extend(card(e["card"]["scryfall_id"].as_str(), e["card"]["name"].as_str(), f, e["quantity"].as_u64().unwrap_or(1)));
        }
    }
    if w.cards.is_empty() {
        return Err("Moxfield sent no cards.".into());
    }
    Ok(w)
}

/// An EDH Builder deck: the commander and any partner or Background, then
/// each card's own printing.
fn from_deck(d: &crate::deck::Deck) -> Wanted {
    let mut w = Wanted::default();
    w.cards.extend(card(Some(&d.commander_id), Some(&d.commander_name), "nonfoil", 1));
    if let Some(p) = &d.partner {
        w.cards.extend(card(Some(&p.id), Some(&p.name), "nonfoil", 1));
    }
    for c in &d.cards {
        w.cards.extend(card(Some(&c.id), Some(&c.name), finish(c.finish()), c.copies as u64));
    }
    w.basics = d.basics.clone();
    w
}

/// "Sol Ring", "Tergrid, God of Fright" (a two-faced card's front), lower-cased.
fn front(name: &str) -> String {
    name.split(" // ").next().unwrap_or(name).trim().to_lowercase()
}

/// Picks the listings each card comes from (see the module doc).
pub fn match_deck(d: &DeckWants, items: &[InventoryItem]) -> Outcome {
    let mut left: Vec<i64> = items.iter().map(|it| it.quantity.max(0)).collect();
    let mut out = Outcome::default();
    let mut basics = d.basics;
    for w in &d.cards {
        if w.basic {
            basics += w.copies;
            continue;
        }
        let code = sheet::finish_code(w.finish);
        let name = front(&w.name);
        let usable = |i: usize| left[i] > 0 && items[i].product.unique.is_none();
        let single = |i: usize| items[i].product.single.as_ref();
        let by_price = |v: &mut Vec<usize>| v.sort_by_key(|&i| (items[i].price_cents, i));
        let mut exact: Vec<usize> = (0..items.len())
            .filter(|&i| usable(i))
            .filter(|&i| {
                single(i).is_some_and(|s| {
                    s.scryfall_id.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(&w.id)) && s.finish_id == code
                })
            })
            .collect();
        let mut other: Vec<usize> = (0..items.len())
            .filter(|&i| usable(i) && !exact.contains(&i))
            .filter(|&i| single(i).is_some_and(|s| front(&s.name) == name))
            .collect();
        by_price(&mut exact);
        by_price(&mut other);

        let want = w.copies as i64;
        let mut need = want;
        let mut swaps = Vec::new();
        for (swap, i) in exact.iter().map(|&i| (false, i)).chain(other.iter().map(|&i| (true, i))) {
            if need == 0 {
                break;
            }
            let n = need.min(left[i]);
            left[i] -= n;
            need -= n;
            if swap {
                let it = &items[i];
                swaps.push(format!("{} #{} {}", it.set(), it.collector_number(), it.details()));
            }
        }
        let got = want - need;
        let deck_has = format!("{} #{}{}", w.set, w.number, if w.finish == "nonfoil" { String::new() } else { format!(" {}", w.finish) });
        if got == 0 {
            out.not_found.push(format!("{want} × {} ({deck_has}): none in stock", w.name));
        } else if need > 0 {
            out.short.push(format!("{}: the deck has {want}, you had {got}; taking {got}", w.name));
        }
        if !swaps.is_empty() {
            out.swapped.push(format!("{}: deck has {deck_has}; taking {}", w.name, swaps.join(" + ")));
        }
    }
    out.take = (0..items.len())
        .filter(|&i| left[i] < items[i].quantity.max(0))
        .map(|i| (i, items[i].quantity - left[i]))
        .collect();
    if basics > 0 {
        out.skipped.push(format!("{basics} basic land{} left alone", if basics == 1 { "" } else { "s" }));
    }
    for u in &d.unknown {
        out.not_found.push(format!("{u}: not found on Scryfall"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manapool::{Product, Single};

    fn item(id: &str, scryfall: &str, name: &str, finish: &str, cond: &str, price: i64, qty: i64) -> InventoryItem {
        InventoryItem {
            product_type: "mtg_single".into(),
            product_id: id.into(),
            product: Product {
                single: Some(Single {
                    scryfall_id: Some(scryfall.into()),
                    name: name.into(),
                    set: "SET".into(),
                    number: "1".into(),
                    language_id: "EN".into(),
                    condition_id: cond.into(),
                    finish_id: finish.into(),
                }),
                sealed: None,
                unique: None,
            },
            price_cents: price,
            quantity: qty,
            pricing_anomaly: None,
        }
    }

    fn want(name: &str, id: &str, finish: &'static str, copies: u32) -> Want {
        Want { name: name.into(), id: id.into(), set: "C21".into(), number: "263".into(), finish, copies, basic: false }
    }

    fn deck(cards: Vec<Want>) -> DeckWants {
        DeckWants { label: "test".into(), cards, basics: 0, unknown: vec![] }
    }

    #[test]
    fn reads_what_was_pasted() {
        assert!(matches!(read("https://archidekt.com/decks/28894295/atraxa"), Ok(Source::Deck(Link::Archidekt(id))) if id == "28894295"));
        assert!(matches!(read("https://moxfield.com/decks/3cWSYzA3wESpJ5rEsus6Gg"), Ok(Source::Deck(Link::Moxfield(id))) if id == "3cWSYzA3wESpJ5rEsus6Gg"));
        assert!(matches!(read("https://mtgjim.com/edh/#pub=Ab12_x"), Ok(Source::Deck(Link::Public(id))) if id == "Ab12_x"));
        assert!(matches!(read("1 Sol Ring\n1 Arcane Signet"), Ok(Source::Deck(Link::Pasted(_)))));
        let csv = "Quantity,Card Name,Set Code,Collector Number\n1,Sol Ring,C21,263\n";
        assert!(matches!(read(csv), Ok(Source::PullList(rows)) if rows.len() == 1));
        assert!(read("   ").is_err());
    }

    #[test]
    fn exact_printing_first_then_cheapest_other_copy() {
        let items = vec![
            item("nm", "sol", "Sol Ring", "NF", "NM", 300, 1),
            item("lp", "sol", "Sol Ring", "NF", "LP", 200, 1),  // same printing, cheaper: first
            item("foil", "sol", "Sol Ring", "FO", "NM", 900, 5), // the deck asks non-foil
            item("cmr", "sol2", "Sol Ring", "NF", "NM", 100, 5), // other printing: after the exact ones
        ];
        let out = match_deck(&deck(vec![want("Sol Ring", "sol", "nonfoil", 3)]), &items);
        assert_eq!(out.take, vec![(0, 1), (1, 1), (3, 1)]);
        assert_eq!(out.swapped.len(), 1, "{:?}", out.swapped);
        assert!(out.short.is_empty() && out.not_found.is_empty());
    }

    #[test]
    fn short_missing_basics_and_unique() {
        let mut graded = item("g", "rift", "Cyclonic Rift", "NF", "NM", 100, 1);
        graded.product.unique = Some(serde_json::json!({}));
        let items = vec![
            item("tutor", "dt", "Demonic Tutor", "NF", "NM", 3000, 1),
            graded,
            item("tergrid", "tg", "Tergrid, God of Fright // Tergrid's Lantern", "NF", "NM", 500, 1),
        ];
        let mut swamp = want("Swamp", "sw", "nonfoil", 10);
        swamp.basic = true;
        let d = deck(vec![
            want("Demonic Tutor", "dt", "nonfoil", 2),
            want("Cyclonic Rift", "rift", "nonfoil", 1),
            want("Tergrid, God of Fright", "other", "nonfoil", 1),
            swamp,
        ]);
        let out = match_deck(&d, &items);
        assert_eq!(out.take, vec![(0, 1), (2, 1)]);
        assert_eq!(out.short.len(), 1);
        assert!(out.not_found[0].starts_with("1 × Cyclonic Rift"), "graded copy isn't a 'cheapest copy'");
        assert_eq!(out.skipped, vec!["10 basic lands left alone".to_string()]);
    }

    /// Real Archidekt and Moxfield decks, looked up on Scryfall and matched
    /// against the real inventory. Read-only: prints what Review would get.
    #[test]
    #[ignore]
    fn live_links() {
        let creds = crate::manapool::Creds::from_env().expect("MANAPOOL_EMAIL / MANAPOOL_ACCESS_TOKEN");
        let items = crate::manapool::fetch_inventory(&creds, |_, _| {}).unwrap();
        for link in [
            "https://archidekt.com/decks/28894295/",
            "https://moxfield.com/decks/3cWSYzA3wESpJ5rEsus6Gg",
            &std::env::var("PUB_TEST_LINK").unwrap_or_default(),
        ] {
            if link.is_empty() {
                continue;
            }
            let Ok(Source::Deck(l)) = read(link) else { panic!("{link}") };
            let d = crate::scryfall::block(fetch(l)).unwrap();
            let n: u32 = d.cards.iter().map(|c| c.copies).sum();
            let out = match_deck(&d, &items);
            let taken: i64 = out.take.iter().map(|(_, n)| n).sum();
            println!(
                "{}: {} entries, {n} cards, {} unknown | take {taken} from {} listings; {} swapped, {} short, {} none, {:?}",
                d.label,
                d.cards.len(),
                d.unknown.len(),
                out.take.len(),
                out.swapped.len(),
                out.short.len(),
                out.not_found.len(),
                out.skipped
            );
            for s in out.swapped.iter().take(3) {
                println!("  swapped: {s}");
            }
            for &(i, k) in out.take.iter().take(3) {
                let it = &items[i];
                println!("  take {k} of {} {} #{} {} (${})", it.name(), it.set(), it.collector_number(), it.details(), it.price_cents);
            }
            // Plus the basics an EDH Builder deck keeps apart from its cards.
            assert!(n + d.basics >= 90, "{n} + {}", d.basics);
            assert!(out.take.iter().all(|&(i, k)| k >= 1 && k <= items[i].quantity));
        }
    }
}
