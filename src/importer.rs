//! Import: a pasted deck list (Moxfield text or CSV, Archidekt, plain
//! `1 Sol Ring`, MTGO/Arena with section headers) or a share link, turned
//! into a deck.
//!
//! Three steps: `parse` reads the text into a `Wanted` list (no network);
//! `resolve` looks every card up on Scryfall (`/cards/collection`, 75 at a
//! time: by id, else by set and number, else by name, falling back to the
//! name if a printing isn't found); `build` makes the `Deck`.
//!
//! Share links carry the deck in the address after `#deck=`, packed as
//! bytes and base64url-encoded, so nothing is stored on a server: about
//! 2,300 characters for a full deck. Layout, version 1:
//! version (1) | commander id (16) | land target (1) | flags (1: bit 0 =
//! automatic basics, bit 1 = the first card is the partner) | basic kinds
//! (1) then (index into `deck::BASICS`, count) each | then each card: id
//! (16) + finish (0 non-foil, 1 foil, 2 etched). A card with several copies
//! (Relentless Rats) is written once per copy, so links stay version 1 and
//! older copies of the app still read them (keeping one).
//!
//! The partner or Background (2026-12-12; until then links left it out) is
//! the first card, marked by flag bit 1. An older copy of the app ignores the
//! bit and reads it as a card of the 99, where its importer usually picks it
//! out as the partner anyway; this one takes the marked card even when the
//! deck has another card that could pair with the commander.

use crate::deck::{self, Deck};
use crate::scryfall::{self, Card};
use std::collections::BTreeMap;

/// Where the web version lives; share links point here.
pub const SITE: &str = "https://mtgjim.com/edh/";
const LINK_KEY: &str = "#deck=";

/// How the list names a card.
#[derive(Debug, Clone, PartialEq)]
pub enum Ident {
    Id(String),
    Printing { name: String, set: String, number: String },
    Name(String),
}

impl Ident {
    fn name(&self) -> Option<&str> {
        match self {
            Ident::Id(_) => None,
            Ident::Printing { name, .. } | Ident::Name(name) => Some(name),
        }
    }

    fn label(&self) -> String {
        match self {
            Ident::Id(id) => format!("card id {id}"),
            Ident::Printing { name, set, number } => format!("{name} ({} {number})", set.to_uppercase()),
            Ident::Name(n) => n.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WantedCard {
    pub ident: Ident,
    /// "nonfoil", "foil" or "etched".
    pub finish: &'static str,
    /// How many the list asks for. Cut to what the card allows in `build`:
    /// one, except Relentless Rats and the like (`deck::copy_limit`).
    pub copies: u32,
}

/// A parsed list, before anything is looked up.
#[derive(Debug, Default, PartialEq)]
pub struct Wanted {
    /// Marked as the commander by the list (a "Commander" section, Archidekt's
    /// `[Commander]`, or a share link). If none, `build` picks one.
    pub commander: Option<WantedCard>,
    /// The commander's partner or Background, as a share link marks it.
    /// Lists don't mark one: `build` picks it out of the cards.
    pub partner: Option<WantedCard>,
    pub cards: Vec<WantedCard>,
    pub basics: BTreeMap<String, u32>,
    pub land_target: Option<u32>,
    pub auto_basics: Option<bool>,
}

// ---------------------------------------------------------------- parsing

/// Reads a pasted list or share link. Errors only if nothing at all could
/// be read.
pub fn parse(text: &str) -> Result<Wanted, String> {
    let text = text.trim();
    if let Some(i) = text.find(LINK_KEY) {
        let code: String = text[i + LINK_KEY.len()..].chars().take_while(|c| !c.is_whitespace()).collect();
        return decode_link(&code);
    }
    let first = text.lines().next().unwrap_or("");
    let w = if first.contains("Count") && first.contains("Name") && first.contains(',') {
        parse_csv(text)?
    } else {
        parse_lines(text)
    };
    if w.commander.is_none() && w.cards.is_empty() && w.basics.is_empty() {
        return Err("No cards found. Paste one card a line, like \"1 Sol Ring\", or a share link.".into());
    }
    Ok(w)
}

fn basic_name(name: &str) -> Option<&'static str> {
    deck::BASICS.iter().map(|(_, n)| *n).find(|n| n.eq_ignore_ascii_case(name))
}

/// Adds a card to the list, basics into their own count.
fn put(w: &mut Wanted, count: u32, card: WantedCard, commander: bool) {
    if commander && w.commander.is_none() {
        w.commander = Some(card);
        return;
    }
    if let Some(b) = card.ident.name().and_then(basic_name) {
        *w.basics.entry(b.to_string()).or_default() += count;
        return;
    }
    // The same card again adds to its count. Commander is singleton, so
    // `build` keeps one copy unless the card's text allows more.
    match w.cards.iter_mut().find(|c| c.ident == card.ident) {
        Some(c) => c.copies = c.copies.saturating_add(count),
        None => w.cards.push(WantedCard { copies: count, ..card }),
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Section {
    Main,
    Commander,
    Skip,
}

/// A section heading on its own line: "Commander", "Deck", "SIDEBOARD:",
/// "// Maybeboard", "Mainboard (99)".
fn heading(line: &str) -> Option<Section> {
    let t = line.trim_start_matches('/').trim().trim_end_matches(':');
    let word = t.split(|c: char| c == '(' || c == ':').next().unwrap_or("").trim().to_lowercase();
    match word.as_str() {
        "commander" | "commanders" => Some(Section::Commander),
        "deck" | "main" | "mainboard" | "main deck" | "companion" => Some(Section::Main),
        "sideboard" | "maybeboard" | "maybe" | "considering" | "tokens" | "attractions" | "stickers" => {
            Some(Section::Skip)
        }
        _ => None,
    }
}

fn parse_lines(text: &str) -> Wanted {
    let mut w = Wanted::default();
    let mut section = Section::Main;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(s) = heading(line) {
            section = s;
            continue;
        }
        if line.starts_with("//") || line.starts_with('#') || section == Section::Skip {
            continue;
        }
        if let Some((count, card, marked)) = parse_line(line) {
            put(&mut w, count, card, marked || section == Section::Commander);
        }
    }
    w
}

/// One line: `[count[x]] name [(SET) [number]] [*F*|*E*|*A*]... [[Category]] [#tag]...`
/// Returns the count, the card, and whether it's marked as the commander.
fn parse_line(line: &str) -> Option<(u32, WantedCard, bool)> {
    let mut rest = line;
    // Count: "1", "1x" or "1 x".
    let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    let mut count = 1;
    if digits > 0 {
        let after = &rest[digits..];
        let after = after.strip_prefix(['x', 'X']).unwrap_or(after);
        if after.starts_with(' ') || after.is_empty() {
            count = rest[..digits].parse().ok()?;
            rest = after.trim_start();
        }
    }

    // Archidekt categories: "[Ramp]", "[Commander{top}]", "[Maybeboard{noDeck}]".
    let mut commander = false;
    if let Some(open) = rest.find(" [") {
        let cats = &rest[open + 2..];
        let cats = &cats[..cats.find(']').unwrap_or(cats.len())];
        let lower = cats.to_lowercase();
        if lower.contains("nodeck") || lower.contains("maybeboard") || lower.contains("sideboard") {
            return None;
        }
        commander = lower.split(',').any(|c| c.trim().starts_with("commander"));
        rest = &rest[..open];
    }
    // Moxfield tags and Archidekt colour labels: " #tag", " ^Have,#37d67a^".
    for cut in [" #", " ^"] {
        if let Some(i) = rest.find(cut) {
            rest = &rest[..i];
        }
    }
    // Finish markers.
    let mut finish = "nonfoil";
    for (marker, f) in [("*F*", "foil"), ("*E*", "etched"), ("*A*", "")] {
        if let Some(i) = rest.find(marker) {
            if !f.is_empty() {
                finish = f;
            }
            rest = rest[..i].trim_end();
        }
    }
    let rest = rest.trim();

    // "(SET) number" at the end. The set is a short code in brackets.
    let ident = match rest.rfind(" (") {
        Some(i) if rest[i + 2..].contains(')') => {
            let close = i + 2 + rest[i + 2..].find(')').unwrap();
            let set = &rest[i + 2..close];
            let number = rest[close + 1..].trim();
            let looks_like_set = (2..=6).contains(&set.len()) && set.chars().all(|c| c.is_ascii_alphanumeric());
            let name = rest[..i].trim().to_string();
            if !looks_like_set {
                Ident::Name(rest.to_string())
            } else if number.is_empty() || number.contains(' ') {
                Ident::Name(name)
            } else {
                Ident::Printing { name, set: set.to_lowercase(), number: number.to_string() }
            }
        }
        _ => Ident::Name(rest.to_string()),
    };
    if ident.name().is_some_and(str::is_empty) {
        return None;
    }
    Some((count, WantedCard { ident, finish, copies: count }, commander))
}

/// Splits one CSV row, honouring quotes.
fn csv_row(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                out.last_mut().unwrap().push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(String::new()),
            _ => out.last_mut().unwrap().push(c),
        }
    }
    out
}

/// Moxfield's CSV (and anything with Count and Name columns).
fn parse_csv(text: &str) -> Result<Wanted, String> {
    let mut lines = text.lines();
    let header = csv_row(lines.next().unwrap_or(""));
    let col = |name: &str| header.iter().position(|h| h.trim().eq_ignore_ascii_case(name));
    let (Some(c_count), Some(c_name)) = (col("Count"), col("Name")) else {
        return Err("The CSV has no Count and Name columns.".into());
    };
    let c_set = col("Edition").or_else(|| col("Set Code")).or_else(|| col("Set"));
    let c_num = col("Collector Number");
    let c_foil = col("Foil");
    let c_tags = col("Tags");
    let mut w = Wanted::default();
    for line in lines.filter(|l| !l.trim().is_empty()) {
        let row = csv_row(line);
        let get = |c: Option<usize>| c.and_then(|i| row.get(i)).map(|s| s.trim()).unwrap_or("");
        let name = get(Some(c_name)).to_string();
        if name.is_empty() {
            continue;
        }
        let count = get(Some(c_count)).parse().unwrap_or(1);
        let (set, number) = (get(c_set).to_lowercase(), get(c_num).to_string());
        let ident = if !set.is_empty() && !number.is_empty() {
            Ident::Printing { name, set, number }
        } else {
            Ident::Name(name)
        };
        let finish = match get(c_foil).to_lowercase().as_str() {
            "foil" | "true" | "yes" => "foil",
            "etched" => "etched",
            _ => "nonfoil",
        };
        let commander = get(c_tags).to_lowercase().contains("commander");
        put(&mut w, count, WantedCard { ident, finish, copies: count }, commander);
    }
    Ok(w)
}

// ------------------------------------------------------------ share links

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn b64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 3);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..=chunk.len() {
            out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let vals: Vec<u32> =
        s.bytes().map(|c| B64.iter().position(|b| *b == c).map(|p| p as u32)).collect::<Option<_>>()?;
    let mut out = Vec::with_capacity(vals.len() * 3 / 4);
    for chunk in vals.chunks(4) {
        if chunk.len() < 2 {
            return None;
        }
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, v)| n | (v << (18 - 6 * i)));
        for i in 0..chunk.len() - 1 {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    Some(out)
}

fn id_bytes(id: &str) -> Option<[u8; 16]> {
    let hex: String = id.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

fn id_string(b: &[u8]) -> String {
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// The deck as a link that opens it in the web version.
pub fn share_link(deck: &Deck) -> String {
    let mut b = vec![1u8];
    b.extend(id_bytes(&deck.commander_id).unwrap_or_default());
    b.push(deck.land_target() as u8);
    let partner = deck.partner.as_ref().and_then(|p| id_bytes(&p.id));
    b.push(u8::from(deck.auto_basics) | u8::from(partner.is_some()) << 1);
    let basics: Vec<(u8, u8)> = deck
        .basics
        .iter()
        .filter_map(|(name, n)| {
            let i = deck::BASICS.iter().position(|(_, b)| b == name)?;
            Some((i as u8, (*n).min(255) as u8))
        })
        .collect();
    b.push(basics.len() as u8);
    for (i, n) in basics {
        b.extend([i, n]);
    }
    // The partner first, so flag bit 1 can point at it.
    if let Some(id) = partner {
        b.extend(id);
        b.push(0);
    }
    for c in &deck.cards {
        let Some(id) = id_bytes(&c.id) else { continue };
        for _ in 0..c.copies {
            b.extend(id);
            b.push(match c.finish() {
                "foil" => 1,
                "etched" => 2,
                _ => 0,
            });
        }
    }
    format!("{SITE}{LINK_KEY}{}", b64_encode(&b))
}

fn decode_link(code: &str) -> Result<Wanted, String> {
    let bad = || "That share link is damaged or incomplete (was all of it copied?).".to_string();
    let b = b64_decode(code).ok_or_else(bad)?;
    if b.first() != Some(&1) {
        return Err("That share link is from a newer version of the app; reload the page.".into());
    }
    if b.len() < 20 {
        return Err(bad());
    }
    let mut w = Wanted {
        commander: Some(WantedCard { ident: Ident::Id(id_string(&b[1..17])), finish: "nonfoil", copies: 1 }),
        land_target: Some(u32::from(b[17])),
        auto_basics: Some(b[18] & 1 == 1),
        ..Default::default()
    };
    let kinds = usize::from(b[19]);
    let mut at = 20;
    for _ in 0..kinds {
        let (i, n) = (*b.get(at).ok_or_else(bad)?, *b.get(at + 1).ok_or_else(bad)?);
        let (_, name) = deck::BASICS.get(usize::from(i)).ok_or_else(bad)?;
        w.basics.insert(name.to_string(), u32::from(n));
        at += 2;
    }
    let cards = &b[at..];
    if cards.len() % 17 != 0 {
        return Err(bad());
    }
    let has_partner = b[18] & 2 == 2;
    if has_partner && cards.is_empty() {
        return Err(bad());
    }
    for (k, rec) in cards.chunks(17).enumerate() {
        let finish = match rec[16] {
            1 => "foil",
            2 => "etched",
            _ => "nonfoil",
        };
        let card = WantedCard { ident: Ident::Id(id_string(&rec[..16])), finish, copies: 1 };
        if k == 0 && has_partner {
            w.partner = Some(card);
        } else {
            // A repeated record is another copy of the same card.
            put(&mut w, 1, card, false);
        }
    }
    Ok(w)
}

// -------------------------------------------------------------- resolving

/// The list with every card looked up.
pub struct Resolved {
    pub commander: Option<(Card, &'static str)>,
    /// Each card, its finish and how many copies the list asked for. A marked
    /// partner is the first of them, like any second commander in a list.
    pub cards: Vec<(Card, &'static str, u32)>,
    /// The name of the card a share link marks as the partner, if found.
    pub partner: Option<String>,
    pub basics: BTreeMap<String, u32>,
    pub land_target: Option<u32>,
    pub auto_basics: Option<bool>,
    /// What Scryfall didn't know, as the list wrote it.
    pub not_found: Vec<String>,
}

fn identifier(ident: &Ident) -> serde_json::Value {
    match ident {
        Ident::Id(id) => serde_json::json!({ "id": id }),
        Ident::Printing { set, number, .. } => serde_json::json!({ "set": set, "collector_number": number }),
        Ident::Name(n) => serde_json::json!({ "name": n }),
    }
}

/// Whether Scryfall's card is the one the list asked for. Names match on the
/// front face too: lists often write "Bala Ged Recovery" for the MDFC. And
/// the other way: MTGJSON (the precons) writes a meld card as "Gisela, the
/// Broken Blade // Brisela, Voice of Nightmares", Scryfall as its front alone.
fn matches(ident: &Ident, card: &Card) -> bool {
    let front = |s: &str| s.split(" // ").next().unwrap_or("").to_string();
    let name_ok = |n: &str| {
        card.name.eq_ignore_ascii_case(n)
            || front(&card.name).eq_ignore_ascii_case(n)
            || (n.contains(" // ") && card.name.eq_ignore_ascii_case(&front(n)))
    };
    match ident {
        Ident::Id(id) => card.id == *id,
        // The name must agree too: a wrong number would otherwise quietly
        // bring in a different card (CMM 400 is Myr Sire, not Sol Ring).
        Ident::Printing { set, number, name } => {
            card.set == *set && card.collector_number == *number && name_ok(name)
        }
        Ident::Name(n) => name_ok(n),
    }
}

/// Looks up `idents` in batches of 75. Returns each one's card, if found.
async fn look_up(idents: &[Ident]) -> Result<Vec<Option<Card>>, String> {
    let mut out = Vec::with_capacity(idents.len());
    for chunk in idents.chunks(75) {
        let found = scryfall::collection(chunk.iter().map(identifier).collect()).await?;
        out.extend(chunk.iter().map(|i| found.iter().find(|c| matches(i, c)).cloned()));
    }
    Ok(out)
}

pub async fn resolve(w: Wanted) -> Result<Resolved, String> {
    let wanted: Vec<WantedCard> =
        w.commander.iter().cloned().chain(w.partner.iter().cloned()).chain(w.cards.iter().cloned()).collect();
    // Where the marked partner sits in `wanted`: right after the commander.
    let partner_at = w.partner.is_some().then_some(usize::from(w.commander.is_some()));
    let idents: Vec<Ident> = wanted.iter().map(|c| c.ident.clone()).collect();
    let mut found = look_up(&idents).await?;
    // A printing Scryfall doesn't know (a typo'd number, a set code another
    // site spells differently): try the name alone.
    let retry: Vec<usize> = (0..wanted.len())
        .filter(|i| found[*i].is_none() && matches!(wanted[*i].ident, Ident::Printing { .. }))
        .collect();
    if !retry.is_empty() {
        let by_name: Vec<Ident> =
            retry.iter().map(|i| Ident::Name(wanted[*i].ident.name().unwrap_or("").to_string())).collect();
        for (i, card) in retry.iter().zip(look_up(&by_name).await?) {
            found[*i] = card;
        }
    }
    let mut not_found = Vec::new();
    let mut commander = None;
    let mut partner = None;
    let mut cards: Vec<(Card, &'static str, u32)> = Vec::new();
    for (i, (want, card)) in wanted.iter().zip(found).enumerate() {
        match card {
            // The marked commander, if any, is the first one asked for.
            Some(c) if i == 0 && w.commander.is_some() => commander = Some((c, want.finish)),
            Some(c) => {
                if partner_at == Some(i) {
                    partner = Some(c.name.clone());
                }
                cards.push((c, want.finish, want.copies));
            }
            None => not_found.push(want.ident.label()),
        }
    }
    Ok(Resolved {
        commander,
        cards,
        partner,
        basics: w.basics,
        land_target: w.land_target,
        auto_basics: w.auto_basics,
        not_found,
    })
}

// ------------------------------------------------------------ card lists

/// A pasted list for the Card list page. Not a deck: any number of copies,
/// no commander, basics are cards like any other.
pub struct ListImport {
    /// Each card found and how many the list asked for.
    pub cards: Vec<(Card, u32)>,
    /// Typos put right: (as the list wrote it, the card it was taken to be).
    pub corrected: Vec<(String, String)>,
    /// Lines that matched no card, as "count name", ready to fix and paste again.
    pub not_found: Vec<String>,
}

/// Reads a pasted list and finds every card: exactly first (as `resolve`),
/// then, for names that missed, Scryfall's fuzzy lookup, then the nearest
/// name in Scryfall's catalogue.
pub async fn resolve_list(text: &str) -> Result<ListImport, String> {
    let mut w = parse(text)?;
    let mut wanted: Vec<WantedCard> =
        w.commander.take().into_iter().chain(w.partner.take()).chain(std::mem::take(&mut w.cards)).collect();
    for (name, copies) in std::mem::take(&mut w.basics) {
        wanted.push(WantedCard { ident: Ident::Name(name), finish: "nonfoil", copies });
    }
    let idents: Vec<Ident> = wanted.iter().map(|c| c.ident.clone()).collect();
    let mut found = look_up(&idents).await?;
    // A printing Scryfall doesn't know: the name alone.
    let retry: Vec<usize> =
        (0..wanted.len()).filter(|i| found[*i].is_none() && matches!(wanted[*i].ident, Ident::Printing { .. })).collect();
    if !retry.is_empty() {
        let by_name: Vec<Ident> =
            retry.iter().map(|i| Ident::Name(wanted[*i].ident.name().unwrap_or("").to_string())).collect();
        for (i, card) in retry.iter().zip(look_up(&by_name).await?) {
            found[*i] = card;
        }
    }

    let mut out = ListImport { cards: Vec::new(), corrected: Vec::new(), not_found: Vec::new() };
    let mut catalogue: Option<Vec<String>> = None;
    for (want, card) in wanted.iter().zip(found) {
        if let Some(c) = card {
            out.cards.push((c, want.copies));
            continue;
        }
        let fixed = match want.ident.name() {
            Some(name) => correct(name, &mut catalogue).await?,
            None => None,
        };
        match fixed {
            Some(c) => {
                out.corrected.push((want.ident.name().unwrap_or("").to_string(), c.name.clone()));
                out.cards.push((c, want.copies));
            }
            None => out.not_found.push(format!("{} {}", want.copies, want.ident.label())),
        }
    }
    Ok(out)
}

/// The card a misspelt name most likely meant, if any. `catalogue` is
/// fetched the first time it's needed and kept for the rest of the list.
async fn correct(name: &str, catalogue: &mut Option<Vec<String>>) -> Result<Option<Card>, String> {
    if name.chars().filter(|c| c.is_alphanumeric()).count() < 3 {
        return Ok(None);
    }
    if let Some(c) = scryfall::named_fuzzy(name).await? {
        return Ok(Some(c));
    }
    if catalogue.is_none() {
        *catalogue = Some(scryfall::card_names().await?);
    }
    let Some(best) = nearest_name(name, catalogue.as_deref().unwrap_or_default()) else { return Ok(None) };
    let found = scryfall::collection(vec![serde_json::json!({ "name": best })]).await?;
    Ok(found.into_iter().next())
}

/// Letters and digits only, lower case: "Praetors' Voice" and "praetors voice" agree.
fn squash(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Edit distance (insertions, deletions, substitutions, and two letters
/// swapped counting as one), stopping early once it passes `limit`.
fn distance(a: &[char], b: &[char], limit: usize) -> Option<usize> {
    if a.len().abs_diff(b.len()) > limit {
        return None;
    }
    let mut prev2: Vec<usize> = vec![0; b.len() + 1];
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                cur[j] = cur[j].min(prev2[j - 2] + 1);
            }
        }
        if cur.iter().min().copied().unwrap_or(0) > limit {
            return None;
        }
        prev2 = std::mem::replace(&mut prev, cur);
    }
    Some(prev[b.len()]).filter(|d| *d <= limit)
}

/// The catalogue name closest to `name`: within one slip per four letters
/// (at least one), comparing a double-faced card's front face too. None if
/// nothing is that close, or two different cards are equally close.
///
/// Names sharing a front face are one card: the catalogue has both "Sol Ring"
/// and "Sol Ring // Sol Ring" (a double-sided printing, 2026-12-10), and the
/// plain name is the one wanted.
fn nearest_name(name: &str, catalogue: &[String]) -> Option<String> {
    let want: Vec<char> = squash(name).chars().collect();
    let limit = (want.len() / 4).max(1);
    // (distance, front face, full name)
    let mut best: Option<(usize, &str, &String)> = None;
    let mut tied = false;
    for full in catalogue {
        let front = full.split(" // ").next().unwrap_or(full);
        let d = [full.as_str(), front]
            .iter()
            .filter_map(|n| distance(&want, &squash(n).chars().collect::<Vec<_>>(), limit))
            .min();
        let Some(d) = d else { continue };
        match best {
            Some((b, f, n)) if d == b && f == front => {
                if full.len() < n.len() {
                    best = Some((d, front, full));
                }
            }
            Some((b, _, _)) if d == b => tied = true,
            Some((b, _, _)) if d > b => {}
            _ => {
                best = Some((d, front, full));
                tied = false;
            }
        }
    }
    if tied { None } else { best.map(|(_, _, n)| n.clone()) }
}

/// Could lead a Commander deck: a legendary creature, or a card that says
/// it can be your commander.
pub fn can_be_commander(c: &Card) -> bool {
    let t = c.type_line.as_deref().unwrap_or("");
    let front = t.split(" // ").next().unwrap_or(t);
    (front.contains("Legendary") && front.contains("Creature"))
        || c.oracle_text.as_deref().is_some_and(|o| o.contains("can be your commander"))
}

/// Every card that could be the commander: the marked one first, then any
/// in the list that qualify, in list order.
pub fn commander_choices(r: &Resolved) -> Vec<Card> {
    let mut out: Vec<Card> = r.commander.iter().map(|(c, _)| c.clone()).collect();
    out.extend(r.cards.iter().map(|(c, _, _)| c).filter(|c| can_be_commander(c)).cloned());
    out
}

/// The deck, with `commander` leading it (taken out of the 99 if it's there).
/// Each card keeps as many copies as the list had and its text allows.
pub fn build(r: &Resolved, commander: &Card) -> Deck {
    let mut d = Deck::new(&commander.id, &commander.name);
    let marked = r.commander.iter().map(|(c, f)| (c, *f, 1));
    for (c, finish, copies) in marked.chain(r.cards.iter().map(|(c, f, n)| (c, *f, *n))) {
        if c.name == commander.name {
            continue;
        }
        if d.add(&c.id, &c.name, c.type_line.clone()) {
            d.set_printing(&c.name, &c.id, &c.set, &c.collector_number, &c.finishes);
            if c.finishes.iter().any(|f| f == finish) {
                d.set_finish(&c.name, finish);
            }
            d.set_max_copies(&c.name, deck::copy_limit(&c.rules_text()));
            d.change_copies(&c.name, copies.min(999) as i32 - 1);
        } else {
            // Another printing of a card already in: more copies of it.
            d.change_copies(&c.name, copies.min(999) as i32);
        }
    }
    d.basics = r.basics.clone();
    // A list with its own basics keeps them as they are; one without gets
    // them filled in to the land total.
    d.auto_basics = r.auto_basics.unwrap_or(r.basics.is_empty());
    // A second commander in the list (Moxfield and Archidekt put both in
    // the command zone; plain lists just list it; share links mark it)
    // becomes the deck's partner rather than one of its 99.
    if let Some(p) = pick_partner(r, commander) {
        d.remove(&p.name);
        d.partner = Some(deck::Partner::from_card(p));
    }
    if let Some(t) = r.land_target {
        d.set_land_target(t);
    } else if !d.auto_basics {
        d.set_land_target(d.land_count());
    }
    d
}

/// The card in an imported list that is `commander`'s second commander: its
/// Partner with card wherever it is; otherwise the one card it may pair
/// with (another with Partner, or the same Partner— group, a Background, a
/// Doctor or a Doctor's companion). Two or more such cards: none, as it
/// can't be told which leads the deck. A share link's marked partner wins,
/// if it may pair with `commander` (another commander may have been picked).
pub fn pick_partner<'a>(r: &'a Resolved, commander: &Card) -> Option<&'a Card> {
    use crate::partner::{allows, is_background, pairing, Pairing};
    let pairing = pairing(commander)?;
    let fits = |c: &&Card| allows(&pairing, c) && (is_background(c.type_line.as_deref()) || can_be_commander(c));
    let listed = || r.commander.iter().map(|(c, _)| c).chain(r.cards.iter().map(|(c, _, _)| c));
    let marked = r.partner.as_deref().and_then(|n| listed().find(|c| c.name == n && c.name != commander.name));
    if let Some(p) = marked.filter(fits) {
        return Some(p);
    }
    let mut found = listed().filter(|c| c.name != commander.name).filter(fits);
    let first = found.next()?;
    (matches!(pairing, Pairing::PartnerWith(_)) || found.next().is_none()).then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A looked-up card, as Scryfall would send it.
    fn scry(name: &str, type_line: &str, keywords: &[&str], text: &str, identity: &[&str]) -> Card {
        serde_json::from_value(serde_json::json!({
            "id": format!("id-{name}"), "name": name, "type_line": type_line, "keywords": keywords,
            "oracle_text": text, "color_identity": identity,
        }))
        .unwrap()
    }

    fn resolved(commander: Card, cards: Vec<Card>) -> Resolved {
        Resolved {
            commander: Some((commander, "nonfoil")),
            cards: cards.into_iter().map(|c| (c, "nonfoil", 1)).collect(),
            partner: None,
            basics: BTreeMap::new(),
            land_target: None,
            auto_basics: None,
            not_found: Vec::new(),
        }
    }

    /// An imported list's second commander becomes the deck's partner: it
    /// leaves the 99, counts toward the 100, and adds its colours.
    #[test]
    fn imported_partner_leaves_the_99() {
        let creature = "Legendary Creature — Human";
        let tymna = scry("Tymna the Weaver", creature, &["Partner"], "Partner", &["W", "B"]);
        let thrasios = scry("Thrasios, Triton Hero", creature, &["Partner"], "Partner", &["U", "G"]);
        let ring = scry("Sol Ring", "Artifact", &[], "{T}: Add {C}{C}.", &[]);
        let r = resolved(tymna.clone(), vec![thrasios, ring.clone()]);
        let d = build(&r, &tymna);
        assert_eq!(d.partner.as_ref().map(|p| p.name.as_str()), Some("Thrasios, Triton Hero"));
        assert!(d.card("Thrasios, Triton Hero").is_none(), "not in the 99 as well");
        assert!(d.contains("Thrasios, Triton Hero"), "but the deck has it, so it isn't suggested");
        assert_eq!(d.count(), 3, "two commanders and Sol Ring");
        assert_eq!(d.identity(&tymna.color_identity), ["W", "U", "B", "G"]);

        // Two cards that could be its partner: neither is guessed.
        let kraum = scry("Kraum, Ludevic's Opus", creature, &["Partner"], "Partner", &["U", "R"]);
        let thrasios = scry("Thrasios, Triton Hero", creature, &["Partner"], "Partner", &["U", "G"]);
        let mut two = resolved(tymna.clone(), vec![thrasios.clone(), kraum.clone()]);
        assert!(pick_partner(&two, &tymna).is_none());
        // Unless a share link marked one: that one, and the other stays in the 99.
        two.partner = Some("Kraum, Ludevic's Opus".into());
        let d = build(&two, &tymna);
        assert_eq!(d.partner.as_ref().map(|p| p.name.as_str()), Some("Kraum, Ludevic's Opus"));
        assert!(d.card("Thrasios, Triton Hero").is_some());
        // A marked card that can't pair with the commander picked stays a card.
        let wilson = scry("Wilson, Refined Grizzly", "Legendary Creature — Bear", &["Ward"], "Choose a Background", &["G"]);
        let mut odd = resolved(wilson.clone(), vec![kraum]);
        odd.partner = Some("Kraum, Ludevic's Opus".into());
        let d = build(&odd, &wilson);
        assert!(d.partner.is_none());
        assert!(d.card("Kraum, Ludevic's Opus").is_some());

        // A commander without Partner keeps a Partner card in the 99.
        let atraxa = scry("Atraxa, Praetors' Voice", creature, &["Flying"], "Flying", &["W", "U", "B", "G"]);
        let r = resolved(atraxa.clone(), vec![tymna, ring]);
        assert!(build(&r, &atraxa).partner.is_none());
    }

    #[test]
    fn imported_background_and_partner_with() {
        let wilson = scry("Wilson, Refined Grizzly", "Legendary Creature — Bear", &["Ward"], "Choose a Background", &["G"]);
        let giants = scry("Raised by Giants", "Legendary Enchantment — Background", &[], "", &["G"]);
        let d = build(&resolved(wilson.clone(), vec![giants]), &wilson);
        assert_eq!(d.partner.as_ref().map(|p| p.name.as_str()), Some("Raised by Giants"));

        let pir = scry(
            "Pir, Imaginative Rascal",
            "Legendary Creature — Human",
            &["Partner with", "Partner"],
            "Partner with Toothy, Imaginary Friend (When this…)",
            &["G"],
        );
        let toothy = scry("Toothy, Imaginary Friend", "Legendary Creature — Illusion", &["Partner with", "Partner"], "", &["U"]);
        let d = build(&resolved(pir.clone(), vec![toothy]), &pir);
        assert_eq!(d.partner.as_ref().map(|p| p.name.as_str()), Some("Toothy, Imaginary Friend"));
    }

    fn card(name: &str) -> WantedCard {
        WantedCard { ident: Ident::Name(name.into()), finish: "nonfoil", copies: 1 }
    }

    #[test]
    fn moxfield_text_lines() {
        let w = parse("1 Sol Ring (CMM) 400 *F*\n1x Arcane Signet\n3 Forest\n1 Bala Ged Recovery (ZNR) 180 #Land").unwrap();
        assert_eq!(
            w.cards[0],
            WantedCard {
                ident: Ident::Printing { name: "Sol Ring".into(), set: "cmm".into(), number: "400".into() },
                finish: "foil",
                copies: 1,
            }
        );
        assert_eq!(w.cards[1], card("Arcane Signet"));
        assert_eq!(w.basics["Forest"], 3);
        assert!(matches!(&w.cards[2].ident, Ident::Printing { number, .. } if number == "180"));
        assert_eq!(w.commander, None);
    }

    #[test]
    fn archidekt_commander_and_maybeboard() {
        let w = parse(
            "1x Atraxa, Praetors' Voice (c16) 28 [Commander{top}]\n\
             1x Sol Ring (cmm) 400 *E* [Ramp] ^Have,#37d67a^\n\
             1x Not In Deck (abc) 1 [Maybeboard{noDeck}{noPrice}]",
        )
        .unwrap();
        assert!(matches!(&w.commander, Some(WantedCard { ident: Ident::Printing { name, .. }, .. }) if name == "Atraxa, Praetors' Voice"));
        assert_eq!(w.cards.len(), 1);
        assert_eq!(w.cards[0].finish, "etched");
    }

    #[test]
    fn sections() {
        let w = parse("Commander\n1 Atraxa, Praetors' Voice\n\nDeck\n1 Sol Ring\n\nSideboard\n1 Lightning Bolt").unwrap();
        assert_eq!(w.commander, Some(card("Atraxa, Praetors' Voice")));
        assert_eq!(w.cards, vec![card("Sol Ring")]);
    }

    /// Counts are kept (and added up when a card is listed twice); `build`
    /// cuts them to what each card allows.
    #[test]
    fn several_copies_in_a_list() {
        let w = parse("30 Relentless Rats\n2 Sol Ring\n4x Nazgûl\n6 Nazgûl\n1 Sol Ring").unwrap();
        let got: Vec<(Option<&str>, u32)> = w.cards.iter().map(|c| (c.ident.name(), c.copies)).collect();
        assert_eq!(got, [(Some("Relentless Rats"), 30), (Some("Sol Ring"), 3), (Some("Nazgûl"), 10)]);

        let scry = |name: &str, text: &str| -> Card {
            serde_json::from_value(serde_json::json!({
                "id": format!("id-{name}"), "name": name, "oracle_text": text, "type_line": "Creature"
            }))
            .unwrap()
        };
        let r = Resolved {
            commander: None,
            cards: vec![
                (scry("Relentless Rats", "A deck can have any number of cards named Relentless Rats."), "nonfoil", 30),
                (scry("Sol Ring", "{T}: Add {C}{C}."), "nonfoil", 3),
                (scry("Nazgûl", "A deck can have up to nine cards named Nazgûl."), "nonfoil", 10),
            ],
            partner: None,
            basics: BTreeMap::new(),
            land_target: None,
            auto_basics: None,
            not_found: vec![],
        };
        let d = build(&r, &scry("Cmd", ""));
        assert_eq!((d.copies("Relentless Rats"), d.copies("Sol Ring"), d.copies("Nazgûl")), (30, 1, 9));
        assert_eq!(d.count(), 1 + 30 + 1 + 9);
    }

    #[test]
    fn names_with_brackets_and_no_count() {
        let w = parse("Erase (Not the Urza's Legacy One)\nSol Ring").unwrap();
        assert_eq!(w.cards, vec![card("Erase (Not the Urza's Legacy One)"), card("Sol Ring")]);
    }

    #[test]
    fn moxfield_csv() {
        let w = parse(
            "Count,Tradelist Count,Name,Edition,Condition,Language,Foil,Tags,Last Modified,Collector Number,Alter,Proxy,Purchase Price\n\
             1,0,\"Atraxa, Praetors' Voice\",c16,Near Mint,English,,,,28,False,False,\n\
             1,0,Sol Ring,cmm,Near Mint,English,foil,,,400,False,False,\n\
             12,0,Forest,,Near Mint,English,,,,,False,False,",
        )
        .unwrap();
        assert!(matches!(&w.cards[0].ident, Ident::Printing { name, .. } if name == "Atraxa, Praetors' Voice"));
        assert_eq!(w.cards[1].finish, "foil");
        assert_eq!(w.basics["Forest"], 12);
    }

    #[test]
    fn link_round_trip() {
        let mut d = Deck::new("e4a9d3c5-7b1a-4d2e-9f00-0123456789ab", "Cmd");
        d.add("1d4e8c2b-0000-4000-8000-00000000000a", "A", None);
        d.add("2d4e8c2b-0000-4000-8000-00000000000b", "B", None);
        d.set_finish("B", "etched");
        d.set_max_copies("B", deck::ANY);
        d.change_copies("B", 11);
        d.change_basic("Swamp", 17);
        d.change_basic("Forest", 18);
        d.auto_basics = false;
        d.set_land_target(37);
        let link = share_link(&d);
        assert!(link.starts_with("https://mtgjim.com/edh/#deck="));
        let w = parse(&format!("look: {link} ")).unwrap();
        assert_eq!(w.commander.unwrap().ident, Ident::Id(d.commander_id.clone()));
        assert_eq!(w.cards[0].ident, Ident::Id("1d4e8c2b-0000-4000-8000-00000000000a".into()));
        assert_eq!(w.cards[1].finish, "etched");
        assert_eq!((w.cards.len(), w.cards[0].copies, w.cards[1].copies), (2, 1, 12), "B's 12 copies");
        assert_eq!(w.basics["Swamp"], 17);
        assert_eq!(w.basics["Forest"], 18);
        assert_eq!(w.land_target, Some(37));
        assert_eq!(w.auto_basics, Some(false));
        assert_eq!(w.partner, None);
        // A full deck stays a manageable length.
        assert!(b64_encode(&[0u8; 20 + 99 * 17]).len() < 2300);
        assert!(parse("https://mtgjim.com/edh/#deck=AQ").is_err());
    }

    /// The partner rides in the link, marked by flag bit 1 as the first card
    /// (it used to be left out).
    #[test]
    fn link_keeps_the_partner() {
        let mut d = Deck::new("21e27b91-c7f1-4709-aa0d-8b5d81b22a0a", "Thrasios, Triton Hero");
        d.add("fc817e07-c1f3-469f-9cf7-0945dea7400f", "Sol Ring", None);
        d.partner = Some(deck::Partner {
            id: "3f6a1e2b-0000-4000-8000-0000000000aa".into(),
            name: "Tymna the Weaver".into(),
            ..Default::default()
        });
        let link = share_link(&d);
        let w = parse(&link).unwrap();
        assert_eq!(w.partner.map(|p| p.ident), Some(Ident::Id("3f6a1e2b-0000-4000-8000-0000000000aa".into())));
        assert_eq!(w.cards.len(), 1, "the partner isn't one of the 99 as well");
        assert_eq!(w.cards[0].ident, Ident::Id("fc817e07-c1f3-469f-9cf7-0945dea7400f".into()));
        assert_eq!(w.auto_basics, Some(d.auto_basics), "bit 0 untouched");

        // Read the way an older copy of the app (or Card Mastering) does,
        // ignoring bit 1: still a valid link, the partner one more card.
        let code = &link[link.find(LINK_KEY).unwrap() + LINK_KEY.len()..];
        let b = b64_decode(code).unwrap();
        assert_eq!(b[0], 1, "still version 1");
        assert_eq!(b[18] & 2, 2);
        assert_eq!((b.len() - 20 - 2 * usize::from(b[19])) % 17, 0);

        // Links made before this change still read, with no partner.
        let old = "AdDTPVI9KEY1uYVR4SYoklkZAAEBAliyYBHhA0XEolOQD05rLusA"; // Atraxa, 2 Island, Sol Ring
        let w = parse(&format!("{SITE}{LINK_KEY}{old}")).unwrap();
        assert_eq!((w.partner, w.cards.len(), w.basics["Island"]), (None, 1, 2));
        // Bit 1 set but no cards: damaged.
        let mut b = b64_decode(old).unwrap();
        b.truncate(22);
        b[18] |= 2;
        assert!(parse(&format!("{LINK_KEY}{}", b64_encode(&b))).is_err());
    }

    #[test]
    fn base64_lengths() {
        for n in 0..10 {
            let bytes: Vec<u8> = (0..n).map(|i: u8| i.wrapping_mul(97).wrapping_add(200)).collect();
            assert_eq!(b64_decode(&b64_encode(&bytes)).unwrap(), bytes, "{n} bytes");
        }
    }

    #[test]
    fn nearest_name_puts_typos_right() {
        let cat: Vec<String> = ["Sol Ring", "Soul Ring", "Lightning Bolt", "Lightning Bolt Spirit", "Atraxa, Praetors' Voice",
            "Bala Ged Recovery // Bala Ged Sanctuary", "Counterspell", "Sol Ring // Sol Ring"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let near = |n: &str| nearest_name(n, &cat);
        assert_eq!(near("Lightning Blot").as_deref(), Some("Lightning Bolt")); // swapped letters
        assert_eq!(near("Lighning Bolt").as_deref(), Some("Lightning Bolt")); // a letter missing
        assert_eq!(near("atraxa praetors voice").as_deref(), Some("Atraxa, Praetors' Voice")); // case, punctuation
        assert_eq!(near("Bala Ged Recovry").as_deref(), Some("Bala Ged Recovery // Bala Ged Sanctuary")); // front face
        assert_eq!(near("Counterspel").as_deref(), Some("Counterspell"));
        assert_eq!(near("Sol Rng").as_deref(), Some("Sol Ring"));
        assert_eq!(near("Sol Rnig").as_deref(), Some("Sol Ring")); // not tied with "Sol Ring // Sol Ring"
        assert_eq!(near("Sool Ring"), None); // one slip from both Sol Ring and Soul Ring
        assert_eq!(near("Totally Made Up"), None);
    }

    #[test]
    fn distance_counts_a_swap_once() {
        let c = |s: &str| s.chars().collect::<Vec<_>>();
        assert_eq!(distance(&c("bolt"), &c("blot"), 2), Some(1));
        assert_eq!(distance(&c("bolt"), &c("bolt"), 0), Some(0));
        assert_eq!(distance(&c("bolt"), &c("xxxx"), 2), None);
        assert_eq!(distance(&c("ab"), &c("abcdef"), 2), None);
    }

    /// Hits Scryfall: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_resolve_list() {
        let r = scryfall::block(resolve_list(
            "4 Lightning Bolt\n4x Lightning Bolt\n12 Mountain\n2 Sol Rnig\n1 Counterspel\n3 Lightnig Bolt\n\
             1 Atraxa, Praetors Voice\n2 Zzqx Wwvvq Unreal\n1 Arcane Signet (zzz) 999",
        ))
        .unwrap();
        let got: Vec<(&str, u32)> = r.cards.iter().map(|(c, n)| (c.name.as_str(), *n)).collect();
        assert!(got.contains(&("Lightning Bolt", 8)), "{got:?}"); // repeated lines add up
        assert!(got.contains(&("Mountain", 12)), "{got:?}"); // basics are cards here
        assert!(got.contains(&("Sol Ring", 2)), "{got:?}");
        assert!(got.contains(&("Counterspell", 1)), "{got:?}");
        assert!(got.contains(&("Lightning Bolt", 3)), "{got:?}");
        assert!(got.contains(&("Atraxa, Praetors' Voice", 1)), "{got:?}");
        assert!(got.contains(&("Arcane Signet", 1)), "{got:?}");
        let fixed: Vec<&str> = r.corrected.iter().map(|(w, _)| w.as_str()).collect();
        assert!(fixed.contains(&"Sol Rnig") && fixed.contains(&"Counterspel") && fixed.contains(&"Lightnig Bolt"), "{fixed:?}");
        assert_eq!(r.not_found, ["2 Zzqx Wwvvq Unreal"]);
    }

    /// Hits Scryfall: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_resolve() {
        let w = parse(
            "1x Atraxa, Praetors' Voice (c16) 28 [Commander{top}]\n1 Sol Ring (cmm) 400 *F*\n\
             1 Bala Ged Recovery\n1 Arcane Signet (zzz) 999\n1 Not A Real Card\n10 Forest",
        )
        .unwrap();
        let r = scryfall::block(resolve(w)).unwrap();
        assert_eq!(r.commander.as_ref().unwrap().0.name, "Atraxa, Praetors' Voice");
        let names: Vec<&str> = r.cards.iter().map(|(c, _, _)| c.name.as_str()).collect();
        assert_eq!(names, ["Sol Ring", "Bala Ged Recovery // Bala Ged Sanctuary", "Arcane Signet"]);
        assert_eq!(r.not_found, ["Not A Real Card"]);
        let d = build(&r, &r.commander.as_ref().unwrap().0);
        assert_eq!(d.cards[0].finish(), "foil");
        assert_eq!(d.basics["Forest"], 10);
        assert!(!d.auto_basics);

        // Round trip through a share link: same commander, cards, finishes.
        let again = scryfall::block(resolve(parse(&share_link(&d)).unwrap())).unwrap();
        let d2 = build(&again, &again.commander.as_ref().unwrap().0);
        assert_eq!(d2.commander_name, "Atraxa, Praetors' Voice");
        let cards = |d: &Deck| d.cards.iter().map(|c| (c.name.clone(), c.id.clone(), c.finish().to_string())).collect::<Vec<_>>();
        assert_eq!(cards(&d2), cards(&d));
        assert_eq!(d2.basics, d.basics);
        assert!(again.not_found.is_empty());
    }
}
