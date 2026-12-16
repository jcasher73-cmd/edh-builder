//! Import from a deck's web address (2026-12-16): paste the link and the
//! deck comes in, each card as the printing and finish the site keeps.
//!
//! - Archidekt (`archidekt.com/decks/<id>`): its API,
//!   `archidekt.com/api/decks/<id>/`. Cards in categories the deck leaves out
//!   (Maybeboard, Sideboard...) are left out; the Commander category is the
//!   commander. Each card's Scryfall ID, set and number.
//! - Moxfield (`moxfield.com/decks/<id>`): `api2.moxfield.com/v3/decks/all/<id>`,
//!   the commanders and mainboard. Moxfield's API isn't documented for outside
//!   use and often refuses other sites; then the error says to paste
//!   Moxfield's export instead.
//! - EDHREC: a deck (`edhrec.com/deckpreview/<id>`), read from the deck's page
//!   (the list is in the page's data); or a commander's page
//!   (`edhrec.com/commanders/<name>`, `/average-decks/<name>`), which brings
//!   in its average deck from `json.edhrec.com`. EDHREC names cards only.
//! - An EDH Builder public link (`#pub=`), from this site's server.
//!   (Share links, `#deck=`, are read by `importer::parse`.)
//!
//! Archidekt, Moxfield and EDHREC's deck pages don't let a page on another
//! site read them, so in the browser they're fetched through this site's own
//! server (`api/?a=deck_page`, which only ever asks those three for a deck).
//! EDHREC's JSON and the public link are read directly.

use crate::importer::{Ident, Wanted, WantedCard};
use crate::{account, deck, net};
use serde_json::Value;
use std::collections::HashSet;

/// A deck's web address, read.
#[derive(Debug, PartialEq)]
pub enum Link {
    Archidekt(String),
    Moxfield(String),
    EdhrecDeck(String),
    EdhrecAverage(String),
    Public(String),
}

/// The id that follows `key` in `t`, if any.
fn after(t: &str, key: &str, ok: impl Fn(char) -> bool) -> Option<String> {
    let i = t.find(key)? + key.len();
    let id: String = t[i..].chars().take_while(|&c| ok(c)).collect();
    (!id.is_empty()).then_some(id)
}

/// Whether the text is a deck's web address and which. `None`: not a web
/// address at all (a list, or a share link, which `importer::parse` reads).
/// An address this can't read is an error saying what to do instead.
pub fn read(text: &str) -> Option<Result<Link, String>> {
    let t = text.trim();
    if t.contains("#deck=") || t.contains(char::is_whitespace) {
        return None;
    }
    let lower = t.to_lowercase();
    let id_char = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if let Some(id) = after(t, "#pub=", id_char) {
        return Some(Ok(Link::Public(id)));
    }
    let web = lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("www.");
    let known = ["archidekt.com/", "moxfield.com/", "edhrec.com/"].iter().any(|d| lower.contains(d));
    if !web && !known {
        return None;
    }
    if let Some(id) = after(&lower, "archidekt.com/decks/", |c| c.is_ascii_digit()) {
        return Some(Ok(Link::Archidekt(id)));
    }
    if let Some(i) = lower.find("moxfield.com/decks/") {
        // Moxfield's ids are case-sensitive: take it from the text as written.
        if let Some(id) = after(&t[i..], "/decks/", id_char) {
            return Some(Ok(Link::Moxfield(id)));
        }
    }
    if let Some(i) = lower.find("edhrec.com/deckpreview/") {
        if let Some(id) = after(&t[i..], "/deckpreview/", id_char) {
            return Some(Ok(Link::EdhrecDeck(id)));
        }
    }
    for key in ["edhrec.com/commanders/", "edhrec.com/average-decks/"] {
        if let Some(slug) = after(&lower, key, id_char) {
            return Some(Ok(Link::EdhrecAverage(slug)));
        }
    }
    let host = lower.split("://").last().unwrap_or("").split('/').next().unwrap_or("").trim_start_matches("www.");
    Some(Err(format!(
        "Links from {} can't be read here. Export the deck there as text or CSV, then paste it or open the \
         file. Archidekt, Moxfield and EDHREC links work.",
        if host.is_empty() { "that site" } else { host }
    )))
}

/// A page fetched through this site's server: the page's text.
async fn through_server(site: &str, id: &str) -> Result<String, String> {
    let v = net::api(&format!("a=deck_page&site={site}&id={}", urlencoding::encode(id)), None).await?;
    v["body"].as_str().map(str::to_string).ok_or_else(|| "the server gave an unexpected reply".to_string())
}

/// Fetches the deck the link names: its title and cards, not yet looked up.
pub async fn fetch(link: Link) -> Result<(String, Wanted), String> {
    match link {
        Link::Archidekt(id) => {
            let body = through_server("archidekt", &id).await.map_err(|e| format!("Couldn't read the Archidekt deck: {e}"))?;
            let v: Value = serde_json::from_str(&body).map_err(|_| "Archidekt sent something unexpected.")?;
            Ok((format!("Archidekt: {}", v["name"].as_str().unwrap_or(&id)), archidekt(&v)?))
        }
        Link::Moxfield(id) => {
            let body = through_server("moxfield", &id).await.map_err(|e| {
                format!(
                    "Moxfield wouldn't send the deck ({e}). Moxfield often refuses other sites: in Moxfield, \
                     open the deck, choose More → Export, copy the text and paste it here."
                )
            })?;
            let v: Value = serde_json::from_str(&body).map_err(|_| "Moxfield sent something unexpected.")?;
            Ok((format!("Moxfield: {}", v["name"].as_str().unwrap_or(&id)), moxfield(&v)?))
        }
        Link::EdhrecDeck(id) => {
            let body = through_server("edhrec", &id).await.map_err(|e| format!("Couldn't read the EDHREC deck: {e}"))?;
            Ok((format!("EDHREC deck {id}"), edhrec_deck(&body)?))
        }
        Link::EdhrecAverage(slug) => {
            let v: Value = net::get_json(&format!("https://json.edhrec.com/pages/average-decks/{slug}.json"))
                .await
                .map_err(|e| format!("EDHREC didn't answer: {e}"))?
                .ok_or("EDHREC has no average deck for that commander.")?;
            let title = v["header"].as_str().unwrap_or("EDHREC average deck").to_string();
            Ok((title, edhrec_average(&v)?))
        }
        Link::Public(id) => {
            let (d, owner, _) = account::public_deck(id).await?;
            Ok((format!("{owner}'s {} deck", d.commander_name), from_deck(&d)))
        }
    }
}

/// Adds a card: basics to their count, else to the cards (or as the
/// commander), a repeat adding to its copies. `alt` is the same card by
/// printing, if Scryfall doesn't know the ID.
fn add(w: &mut Wanted, ident: Ident, alt: Option<Ident>, finish: &'static str, copies: u32, commander: bool) {
    let copies = copies.clamp(1, 999);
    let name = match (&ident, &alt) {
        (Ident::Name(n), _) | (_, Some(Ident::Printing { name: n, .. } | Ident::Name(n))) => Some(n.as_str()),
        _ => None,
    };
    if let Some(b) = name.and_then(|n| deck::BASICS.iter().map(|(_, b)| *b).find(|b| b.eq_ignore_ascii_case(n))) {
        if !commander {
            *w.basics.entry(b.to_string()).or_default() += copies;
            return;
        }
    }
    if let Some(alt) = alt {
        if !w.fallback.iter().any(|(i, _)| *i == ident) {
            w.fallback.push((ident.clone(), alt));
        }
    }
    let card = WantedCard { ident, finish, copies };
    if commander && w.commander.is_none() {
        w.commander = Some(card);
        return;
    }
    match w.cards.iter_mut().find(|c| c.ident == card.ident) {
        Some(c) => c.copies = c.copies.saturating_add(copies),
        None => w.cards.push(card),
    }
}

/// A card by Scryfall ID (with its printing to fall back on), else printing, else name.
fn ident(id: Option<&str>, name: Option<&str>, set: Option<&str>, number: Option<&str>) -> Option<(Ident, Option<Ident>)> {
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    let by_sheet = match (name, set.filter(|s| !s.is_empty()), number.filter(|n| !n.is_empty())) {
        (Some(n), Some(s), Some(c)) => {
            Some(Ident::Printing { name: n.to_string(), set: s.to_lowercase(), number: c.to_string() })
        }
        (Some(n), _, _) => Some(Ident::Name(n.to_string())),
        _ => None,
    };
    match id.map(str::trim).filter(|i| i.len() == 36) {
        Some(i) => Some((Ident::Id(i.to_lowercase()), by_sheet)),
        None => by_sheet.map(|b| (b, None)),
    }
}

fn finish_of(s: &str) -> &'static str {
    // Moxfield writes "nonFoil": not a foil.
    let s = s.to_lowercase().replace(['-', '_', ' '], "");
    if s.contains("etch") {
        "etched"
    } else if s.contains("nonfoil") {
        "nonfoil"
    } else if s.contains("foil") {
        "foil"
    } else {
        "nonfoil"
    }
}

/// Archidekt's deck JSON: cards → {quantity, modifier, categories, card:
/// {uid, collectorNumber, edition: {editioncode}, oracleCard: {name}}}.
fn archidekt(v: &Value) -> Result<Wanted, String> {
    let cats = v["categories"].as_array().cloned().unwrap_or_default();
    let left_out: HashSet<&str> =
        cats.iter().filter(|c| c["includedInDeck"] == Value::Bool(false)).filter_map(|c| c["name"].as_str()).collect();
    let premier: HashSet<&str> =
        cats.iter().filter(|c| c["isPremier"] == Value::Bool(true)).filter_map(|c| c["name"].as_str()).collect();
    let mut w = Wanted::default();
    let mut commanders = Vec::new();
    for c in v["cards"].as_array().ok_or("Archidekt sent no cards.")? {
        let names: Vec<&str> = c["categories"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
        if names.iter().any(|x| left_out.contains(x)) {
            continue;
        }
        let commander = names.iter().any(|x| x.eq_ignore_ascii_case("commander") || premier.contains(x));
        let card = &c["card"];
        let Some((id, alt)) = ident(
            card["uid"].as_str(),
            card["oracleCard"]["name"].as_str(),
            card["edition"]["editioncode"].as_str(),
            card["collectorNumber"].as_str(),
        ) else {
            continue;
        };
        let entry = (id, alt, finish_of(c["modifier"].as_str().unwrap_or("")), c["quantity"].as_u64().unwrap_or(1) as u32);
        if commander {
            commanders.push(entry);
        } else {
            add(&mut w, entry.0, entry.1, entry.2, entry.3, false);
        }
    }
    // The first commander is the commander; a second (a partner) joins the
    // cards, where `build` picks it out.
    for (i, (id, alt, f, n)) in commanders.into_iter().enumerate() {
        add(&mut w, id, alt, f, n, i == 0);
    }
    if w.commander.is_none() && w.cards.is_empty() {
        return Err("Archidekt sent no cards.".into());
    }
    Ok(w)
}

/// Moxfield's deck JSON: boards → {commanders, mainboard} → cards → {quantity,
/// finish, card: {scryfall_id, name, set, cn}}.
fn moxfield(v: &Value) -> Result<Wanted, String> {
    let mut w = Wanted::default();
    for board in ["commanders", "mainboard"] {
        let Some(cards) = v["boards"][board]["cards"].as_object() else { continue };
        for e in cards.values() {
            let card = &e["card"];
            let Some((id, alt)) =
                ident(card["scryfall_id"].as_str(), card["name"].as_str(), card["set"].as_str(), card["cn"].as_str())
            else {
                continue;
            };
            let f = finish_of(e["finish"].as_str().unwrap_or(""));
            add(&mut w, id, alt, f, e["quantity"].as_u64().unwrap_or(1) as u32, board == "commanders");
        }
    }
    if w.commander.is_none() && w.cards.is_empty() {
        return Err("Moxfield sent no cards.".into());
    }
    Ok(w)
}

/// EDHREC's deck page: its data travels in `self.__next_f.push([1,"…"])`
/// scripts (Next.js); joined, it holds `"decklist":{… "recs":[{name, count,
/// role}]}`. Checked against edhrec.com on 2026-12-16.
fn edhrec_deck(html: &str) -> Result<Wanted, String> {
    let mut data = String::new();
    let key = "self.__next_f.push(";
    let mut rest = html;
    while let Some(i) = rest.find(key) {
        rest = &rest[i + key.len()..];
        let mut it = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
        if let Some(Ok(Value::Array(a))) = it.next() {
            if let Some(s) = a.get(1).and_then(Value::as_str) {
                data.push_str(s);
            }
        }
    }
    let unexpected = "EDHREC's page didn't have the deck where it used to. Copy the list from EDHREC and paste it.";
    let at = data.find("\"decklist\":").ok_or(unexpected)?;
    let start = at + data[at..].find('{').ok_or(unexpected)?;
    let list: Value = serde_json::Deserializer::from_str(&data[start..])
        .into_iter::<Value>()
        .next()
        .and_then(Result::ok)
        .ok_or(unexpected)?;
    let mut w = Wanted::default();
    for r in list["recs"].as_array().ok_or(unexpected)? {
        let Some(name) = r["name"].as_str().filter(|n| !n.is_empty()) else { continue };
        let commander = r["role"].as_str() == Some("commander") || r["category"].as_str() == Some("type-commander");
        let n = r["count"].as_u64().unwrap_or(1) as u32;
        add(&mut w, Ident::Name(name.to_string()), None, "nonfoil", n, commander);
    }
    if w.commander.is_none() && w.cards.is_empty() {
        return Err(unexpected.into());
    }
    Ok(w)
}

/// EDHREC's average deck: deck → {commander: [name], cards: {type: [[name, count]]}}.
fn edhrec_average(v: &Value) -> Result<Wanted, String> {
    let d = &v["deck"];
    let mut w = Wanted::default();
    for (i, c) in d["commander"].as_array().into_iter().flatten().filter_map(Value::as_str).enumerate() {
        add(&mut w, Ident::Name(c.to_string()), None, "nonfoil", 1, i == 0);
    }
    for list in d["cards"].as_object().into_iter().flat_map(|m| m.values()) {
        for e in list.as_array().into_iter().flatten() {
            let Some(name) = e[0].as_str() else { continue };
            add(&mut w, Ident::Name(name.to_string()), None, "nonfoil", e[1].as_u64().unwrap_or(1) as u32, false);
        }
    }
    if w.cards.is_empty() {
        return Err("EDHREC sent no cards for that commander.".into());
    }
    Ok(w)
}

/// An EDH Builder deck: the commander, any partner, each card's printing.
fn from_deck(d: &deck::Deck) -> Wanted {
    let mut w = Wanted::default();
    add(&mut w, Ident::Id(d.commander_id.clone()), None, "nonfoil", 1, true);
    if let Some(p) = &d.partner {
        add(&mut w, Ident::Id(p.id.clone()), None, "nonfoil", 1, false);
    }
    for c in &d.cards {
        add(&mut w, Ident::Id(c.id.clone()), None, finish_of(c.finish()), c.copies as u32, false);
    }
    w.basics = d.basics.clone();
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_deck_addresses() {
        assert_eq!(read("https://archidekt.com/decks/123456/my_deck"), Some(Ok(Link::Archidekt("123456".into()))));
        assert_eq!(read("  https://www.moxfield.com/decks/Ab-C_9xYz  "), Some(Ok(Link::Moxfield("Ab-C_9xYz".into()))));
        assert_eq!(
            read("https://edhrec.com/deckpreview/cjduNjOnRBxlmefI21FSFA"),
            Some(Ok(Link::EdhrecDeck("cjduNjOnRBxlmefI21FSFA".into())))
        );
        assert_eq!(
            read("https://edhrec.com/commanders/atraxa-praetors-voice"),
            Some(Ok(Link::EdhrecAverage("atraxa-praetors-voice".into())))
        );
        assert_eq!(
            read("edhrec.com/average-decks/atraxa-praetors-voice"),
            Some(Ok(Link::EdhrecAverage("atraxa-praetors-voice".into())))
        );
        assert_eq!(read("https://mtgjim.com/edh/#pub=Ab12_x"), Some(Ok(Link::Public("Ab12_x".into()))));
        assert!(matches!(read("https://tappedout.net/mtg-decks/x/"), Some(Err(e)) if e.contains("tappedout.net")));
        // Not addresses: a list, a card name, a share link.
        assert_eq!(read("1 Sol Ring\n1 Command Tower"), None);
        assert_eq!(read("Sol"), None);
        assert_eq!(read("https://mtgjim.com/edh/#deck=AQ"), None);
    }

    #[test]
    fn archidekt_json() {
        let v: Value = serde_json::from_str(
            r#"{"name":"Test","categories":[{"name":"Commander","includedInDeck":true,"isPremier":true},
                {"name":"Maybeboard","includedInDeck":false,"isPremier":false},{"name":"Ramp","includedInDeck":true}],
              "cards":[
                {"quantity":1,"modifier":"Foil","categories":["Commander"],"card":{"uid":"c34ae834-775e-447a-a330-0270c227c667",
                  "collectorNumber":"28","edition":{"editioncode":"c16"},"oracleCard":{"name":"Atraxa, Praetors' Voice"}}},
                {"quantity":1,"modifier":"Etched","categories":["Ramp"],"card":{"uid":"46ca0b66-a000-4483-b916-f5b89e710244",
                  "collectorNumber":"410","edition":{"editioncode":"cmm"},"oracleCard":{"name":"Sol Ring"}}},
                {"quantity":1,"modifier":"Normal","categories":["Maybeboard"],"card":{"uid":"x","oracleCard":{"name":"Opt"}}},
                {"quantity":9,"modifier":"Normal","categories":["Land"],"card":{"uid":"0e3ab3b7-6f2c-4d67-9c5a-1e0b4d1f9a10",
                  "collectorNumber":"300","edition":{"editioncode":"fdn"},"oracleCard":{"name":"Island"}}}]}"#,
        )
        .unwrap();
        let w = archidekt(&v).unwrap();
        let cmd = w.commander.unwrap();
        assert_eq!(cmd.ident, Ident::Id("c34ae834-775e-447a-a330-0270c227c667".into()));
        assert_eq!(cmd.finish, "foil");
        assert_eq!(w.cards.len(), 1);
        assert_eq!(w.cards[0].finish, "etched");
        assert_eq!(
            w.fallback.iter().find(|(i, _)| *i == w.cards[0].ident).map(|(_, a)| a.clone()),
            Some(Ident::Printing { name: "Sol Ring".into(), set: "cmm".into(), number: "410".into() })
        );
        assert_eq!(w.basics["Island"], 9);
    }

    #[test]
    fn moxfield_json() {
        let v: Value = serde_json::from_str(
            r#"{"name":"Mox","boards":{
                "commanders":{"cards":{"a":{"quantity":1,"finish":"nonFoil","card":{"scryfall_id":"c34ae834-775e-447a-a330-0270c227c667","name":"Atraxa, Praetors' Voice","set":"c16","cn":"28"}}}},
                "mainboard":{"cards":{"b":{"quantity":1,"finish":"foil","card":{"scryfall_id":"46ca0b66-a000-4483-b916-f5b89e710244","name":"Sol Ring","set":"cmm","cn":"410"}}}},
                "maybeboard":{"cards":{"c":{"quantity":1,"finish":"nonFoil","card":{"scryfall_id":"x","name":"Opt"}}}}}}"#,
        )
        .unwrap();
        let w = moxfield(&v).unwrap();
        assert_eq!(w.commander.unwrap().finish, "nonfoil");
        assert_eq!(w.cards.len(), 1);
        assert_eq!(w.cards[0].finish, "foil");
    }

    #[test]
    fn edhrec_deck_page() {
        let recs = r#"{"decklist":{"categories":[],"recs":[{"category":"type-commander","count":1,"role":"commander","name":"Atraxa, Praetors' Voice"},{"category":"type-instant","count":1,"name":"Swat"},{"category":"type-land","count":5,"name":"Island"}]}}"#;
        let html = format!(
            "<html><script>self.__next_f.push([1,{}])</script><script>self.__next_f.push([1,\"tail\"])</script></html>",
            serde_json::to_string(&format!("1b:[\"$\",\"$L3f\",null,{{\"page\":{recs}}}]")).unwrap()
        );
        let w = edhrec_deck(&html).unwrap();
        assert_eq!(w.commander.unwrap().ident, Ident::Name("Atraxa, Praetors' Voice".into()));
        assert_eq!(w.cards, vec![WantedCard { ident: Ident::Name("Swat".into()), finish: "nonfoil", copies: 1 }]);
        assert_eq!(w.basics["Island"], 5);
        assert!(edhrec_deck("<html>nothing</html>").is_err());
    }

    #[test]
    fn edhrec_average_json() {
        let v: Value = serde_json::from_str(
            r#"{"header":"Average Deck for Atraxa","deck":{"commander":["Atraxa, Praetors' Voice"],
               "cards":{"Artifact":[["Arcane Signet",1]],"Land":[["Forest",4],["Command Tower",1]]}}}"#,
        )
        .unwrap();
        let w = edhrec_average(&v).unwrap();
        assert!(w.commander.is_some());
        assert_eq!(w.cards.len(), 2);
        assert_eq!(w.basics["Forest"], 4);
    }
}
