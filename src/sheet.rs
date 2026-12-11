//! A spreadsheet of cards (CSV or Excel) to add to or take off your Mana Pool
//! inventory: the Discord stock bot's pull list, a collection app's export,
//! or one typed up by hand.
//!
//! Columns are found by their header, under any of the usual names
//! ("Quantity" / "Qty" / "Count", "Set Code" / "Set" / "Edition", ...), so a
//! sheet that Excel re-saved or reordered still reads. A row names its card
//! by Scryfall ID, or by set code + collector number, or by card name +
//! collector number (+ set name, to choose between printings that share a
//! number: TCGplayer's scan export, which names sets its own way); finish,
//! condition and language default to non-foil, NM and English, and must agree
//! with a listing to match it, since those are separate listings on Mana Pool.
//!
//! Nothing here writes to Mana Pool: it works out what should change, for
//! the inventory tab to put in front of you for review.

use crate::manapool::{InventoryItem, Market, NewListing};
use std::collections::HashMap;

/// One row of the sheet, in Mana Pool's codes ("FO", "LP", "EN").
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub quantity: i64,
    pub name: String,
    pub set: String,
    pub number: String,
    pub finish: String,
    pub condition: String,
    pub language: String,
    pub scryfall_id: Option<String>,
    /// As the sheet wrote it ("Commander: FINAL FANTASY"). Only used to find
    /// a row that has no set code.
    pub set_name: String,
    /// The sheet's own price for one copy, if it has a price column. Never
    /// what a card is listed at (that's Mana Pool's market price): only a
    /// check that the row was placed on the right printing (`far_apart`).
    pub price_cents: Option<i64>,
}

impl Row {
    /// "Sol Ring (C21 #263, Foil, NM, EN)" for the report.
    pub fn describe(&self) -> String {
        let name = if self.name.is_empty() { "?" } else { &self.name };
        let set = if self.set.is_empty() { &self.set_name } else { &self.set };
        format!("{name} ({set} #{}, {}, {}, {})", self.number, self.finish, self.condition, self.language)
    }

    /// The listing it names: card, finish, condition, language. Never a
    /// one-of-a-kind (graded, signed, altered) listing.
    fn matches(&self, it: &InventoryItem) -> bool {
        let Some(s) = &it.product.single else { return false };
        let same_card = match &self.scryfall_id {
            Some(id) => s.scryfall_id.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(id)),
            None => s.set.eq_ignore_ascii_case(&self.set) && s.number == self.number,
        };
        same_card
            && it.product.unique.is_none()
            && s.finish_id.eq_ignore_ascii_case(&self.finish)
            && s.condition_id.eq_ignore_ascii_case(&self.condition)
            && s.language_id.eq_ignore_ascii_case(&self.language)
    }
}

/// What a sheet or a deck (`deck_link`) comes to against the live
/// inventory, for taking cards off. Everything but `take` is a line for the
/// report.
#[derive(Debug, Default)]
pub struct Outcome {
    /// (index into the items, copies to take off), one per listing; rows for
    /// the same listing are added together.
    pub take: Vec<(usize, i64)>,
    /// Nothing of yours to take.
    pub not_found: Vec<String>,
    /// Wants more than you have. A sheet's row is then left alone (it named
    /// a listing, so the sheet and the store disagree); a deck takes what
    /// there is.
    pub short: Vec<String>,
    /// A row matching more than one listing (shouldn't happen: kept so it
    /// can't happen silently). Left alone.
    pub ambiguous: Vec<String>,
    /// A deck's card taken from another printing or finish than its own.
    pub swapped: Vec<String>,
    /// Left alone on purpose (basic lands).
    pub skipped: Vec<String>,
}

/// What a sheet comes to against the live inventory, for adding cards.
#[derive(Debug, Default)]
pub struct AddPlan {
    /// (index into the items, copies to add): listings you already have,
    /// even at quantity 0, which keep their price.
    pub raise: Vec<(usize, i64)>,
    /// Listings to create, at Mana Pool's market price.
    pub new: Vec<NewListing>,
    /// New cards Mana Pool has no market price for: not added.
    pub no_price: Vec<String>,
    /// Rows whose set and number Scryfall didn't know (no Scryfall ID).
    pub unknown: Vec<String>,
    pub ambiguous: Vec<String>,
    /// Rows whose own price is far from the market price of the printing
    /// they were placed on: likely the wrong printing, so not added.
    pub doubtful: Vec<String>,
}

/// Reads a dropped or chosen file: Excel (.xlsx, .xlsm, .xls, .ods; the
/// first sheet) or CSV text.
pub fn read_file(name: &str, bytes: &[u8]) -> Result<Vec<Row>, String> {
    let lower = name.to_lowercase();
    let excel = [".xlsx", ".xlsm", ".xlsb", ".xls", ".ods"].iter().any(|e| lower.ends_with(e))
        // A zip (xlsx/ods) or an old binary .xls, whatever it's called.
        || bytes.starts_with(b"PK\x03\x04")
        || bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]);
    if excel {
        return from_records(excel_records(bytes)?);
    }
    parse(&String::from_utf8_lossy(bytes))
}

/// Reads CSV text.
pub fn parse(text: &str) -> Result<Vec<Row>, String> {
    from_records(records(text.trim_start_matches('\u{feff}')))
}

fn excel_records(bytes: &[u8]) -> Result<Vec<Vec<String>>, String> {
    use calamine::Reader;
    let mut book = calamine::open_workbook_auto_from_rs(std::io::Cursor::new(bytes.to_vec()))
        .map_err(|e| format!("Couldn't open the spreadsheet: {e}"))?;
    let range = book
        .worksheet_range_at(0)
        .ok_or("The spreadsheet has no sheets.")?
        .map_err(|e| format!("Couldn't read the spreadsheet's first sheet: {e}"))?;
    // Excel keeps 263 as the number 263.0; Display writes it "263".
    Ok(range.rows().map(|r| r.iter().map(|c| c.to_string()).collect()).collect())
}

/// Each column's accepted headers, compared lower-case with only letters
/// and digits kept ("Foil / Non Foil" is "foilnonfoil").
const QTY: &[&str] = &["quantity", "qty", "count", "amount", "copies"];
const NAME: &[&str] = &["cardname", "name", "card", "productname"];
const SET: &[&str] = &["setcode", "set", "edition", "editioncode"];
const NUMBER: &[&str] = &["collectornumber", "cardnumber", "number", "collectorno", "cn", "no"];
const FINISH: &[&str] = &["foilnonfoil", "finish", "foil", "printing"];
const CONDITION: &[&str] = &["condition", "cond"];
const LANGUAGE: &[&str] = &["language", "lang"];
const SCRYFALL: &[&str] = &["scryfallid", "scryfalluuid", "scryfall"];
const SET_NAME: &[&str] = &["setname", "editionname", "expansion"];
const PRICE: &[&str] = &["listingprice", "priceeach", "price"];

/// "#" reads as "number", so TCGplayer's "Card #" is a card number, not a card.
fn squash(s: &str) -> String {
    s.replace('#', "number").chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase()
}

fn from_records(records: Vec<Vec<String>>) -> Result<Vec<Row>, String> {
    if records.iter().all(|r| r.iter().all(|f| f.trim().is_empty())) {
        return Err("The file is empty.".into());
    }
    // The header is the first row with a quantity column; a title row or two
    // above it is fine.
    let find = |header: &[String], names: &[&str]| names.iter().find_map(|n| header.iter().position(|h| squash(h) == *n));
    let Some(head_at) = records.iter().take(10).position(|r| find(r, QTY).is_some()) else {
        return Err("No Quantity column (or Qty / Count): is this a spreadsheet of cards?".into());
    };
    let header = &records[head_at];
    let col = |names: &[&str]| find(header, names);
    let (qty, name, set, number) = (col(QTY).expect("found above"), col(NAME), col(SET), col(NUMBER));
    let (finish, condition, language, id) = (col(FINISH), col(CONDITION), col(LANGUAGE), col(SCRYFALL));
    let (set_name, price) = (col(SET_NAME), col(PRICE));
    if id.is_none() && (number.is_none() || (set.is_none() && name.is_none())) {
        return Err(
            "The sheet needs a Scryfall ID column, or a Collector Number column with Set Code or Card \
             Name, to know which printing each card is."
                .into(),
        );
    }

    let mut rows = Vec::new();
    for (i, r) in records.iter().enumerate().skip(head_at + 1) {
        let line = i + 1;
        let get = |c: Option<usize>| c.and_then(|c| r.get(c)).map(|s| s.trim()).unwrap_or("");
        if r.iter().all(|f| f.trim().is_empty()) {
            continue;
        }
        let quantity = get(Some(qty))
            .parse::<i64>()
            .ok()
            .filter(|q| (0..=99_999).contains(q))
            .ok_or_else(|| format!("Row {line}: \"{}\" isn't a quantity.", get(Some(qty))))?;
        if quantity == 0 {
            continue;
        }
        let scryfall_id = Some(get(id).to_lowercase()).filter(|s| !s.is_empty());
        let (set_code, num) = (get(set).to_uppercase(), get(number).to_string());
        // A named card with no number is kept: it can't be placed, and is
        // listed as such, rather than stopping the other rows.
        if scryfall_id.is_none() && (set_code.is_empty() || num.is_empty()) && get(name).is_empty() {
            return Err(format!("Row {line}: no Scryfall ID, and no collector number with a set code or card name."));
        }
        // TCGplayer writes "Near Mint Foil" in Condition and has no finish column.
        let cond_raw = get(condition).to_lowercase();
        let (cond_raw, foil_in_condition) = match cond_raw.strip_suffix(" foil") {
            Some(c) => (c.to_string(), true),
            None => (cond_raw, false),
        };
        let finish_raw = get(finish);
        let finish = if finish_raw.is_empty() && foil_in_condition { "FO".to_string() } else { finish_code(finish_raw) };
        let row = Row {
            quantity,
            name: get(name).to_string(),
            set: set_code,
            number: num,
            finish,
            condition: condition_code(&cond_raw),
            language: language_code(get(language)),
            scryfall_id,
            set_name: get(set_name).to_string(),
            price_cents: cents(get(price)),
        };
        for (what, value, allowed) in
            [("finish", &row.finish, FINISHES), ("condition", &row.condition, CONDITIONS), ("language", &row.language, LANGUAGES)]
        {
            if !allowed.contains(&value.as_str()) {
                return Err(format!("Row {line}: {what} \"{value}\" isn't one Mana Pool knows ({}).", allowed.join(", ")));
            }
        }
        rows.push(row);
    }
    if rows.is_empty() {
        return Err("The file has a header but no cards.".into());
    }
    Ok(rows)
}

/// "$12.50", "1,234.5" or "0.9" in cents; nothing for a blank or odd cell.
fn cents(s: &str) -> Option<i64> {
    let dollars: f64 = s.trim().trim_start_matches('$').replace(',', "").parse().ok()?;
    (dollars > 0.0 && dollars < 1_000_000.0).then(|| (dollars * 100.0).round() as i64)
}

/// A sheet price and a market price too far apart to be the same printing:
/// more than three times and more than $5. TCGplayer numbers some promos its
/// own way, and its "MagicFest Counterspell #2" ($4) lands on Scryfall's
/// Counterspell #2, a $91 convention promo (2026-12-11).
fn far_apart(sheet: i64, market: i64) -> bool {
    let (lo, hi) = (sheet.min(market), sheet.max(market));
    hi > 3 * lo && hi - lo > 500
}

/// Mana Pool's codes (its OpenAPI spec, read 2026-12-02).
const FINISHES: &[&str] = &["NF", "FO", "EF"];
const CONDITIONS: &[&str] = &["NM", "LP", "MP", "HP", "DMG"];
const LANGUAGES: &[&str] =
    &["EN", "JA", "FR", "IT", "DE", "ES", "AR", "CS", "CT", "EL", "HE", "KO", "LA", "PH", "PT", "RU", "SA", "QYA", "DW", "TLH"];

/// Matches the rows to `items` (your live inventory), to take cards off.
pub fn match_rows(rows: &[Row], items: &[InventoryItem]) -> Outcome {
    let mut out = Outcome::default();
    let mut wanted: HashMap<usize, i64> = HashMap::new();
    let mut order = Vec::new();
    for row in rows {
        let hits: Vec<usize> = items.iter().enumerate().filter(|(_, it)| row.matches(it)).map(|(i, _)| i).collect();
        match hits[..] {
            [] => out.not_found.push(format!("{} × {}", row.quantity, row.describe())),
            [i] => {
                if !wanted.contains_key(&i) {
                    order.push(i);
                }
                *wanted.entry(i).or_default() += row.quantity;
            }
            _ => out.ambiguous.push(format!("{} × {}", row.quantity, row.describe())),
        }
    }
    for i in order {
        let want = wanted[&i];
        let it = &items[i];
        if want > it.quantity {
            out.short.push(format!(
                "{} — {} {}: the sheet wants {want}, you have {}; left alone",
                it.name(),
                it.set(),
                it.details(),
                it.quantity
            ));
        } else {
            out.take.push((i, want));
        }
    }
    out
}

/// Works out an add: rows for a listing you have raise its quantity; the
/// rest become new listings at `market` price. Rows should have been through
/// `resolve`: those still without a Scryfall ID are reported, not added.
pub fn plan_adds(rows: &[Row], items: &[InventoryItem], market: &HashMap<String, Market>) -> AddPlan {
    let mut plan = AddPlan::default();
    let mut raise: HashMap<usize, i64> = HashMap::new();
    let mut raise_order = Vec::new();
    // (scryfall id, finish, condition, language) -> index into plan.new
    let mut new_at: HashMap<(String, String, String, String), usize> = HashMap::new();
    for row in rows {
        let Some(id) = &row.scryfall_id else {
            plan.unknown.push(format!("{} × {}", row.quantity, row.describe()));
            continue;
        };
        let market_cents = market.get(id).and_then(|m| m.for_finish(&row.finish));
        if let (Some(sheet), Some(mkt)) = (row.price_cents, market_cents) {
            if far_apart(sheet, mkt) {
                plan.doubtful.push(format!(
                    "{} × {}: the sheet says ${:.2}, Mana Pool's market ${:.2}",
                    row.quantity,
                    row.describe(),
                    sheet as f64 / 100.0,
                    mkt as f64 / 100.0
                ));
                continue;
            }
        }
        let hits: Vec<usize> = items.iter().enumerate().filter(|(_, it)| row.matches(it)).map(|(i, _)| i).collect();
        match hits[..] {
            [i] => {
                if !raise.contains_key(&i) {
                    raise_order.push(i);
                }
                *raise.entry(i).or_default() += row.quantity;
            }
            [] => {
                let key = (id.clone(), row.finish.clone(), row.condition.clone(), row.language.clone());
                if let Some(&n) = new_at.get(&key) {
                    plan.new[n].quantity += row.quantity;
                    continue;
                }
                match market_cents {
                    Some(price_cents) => {
                        new_at.insert(key, plan.new.len());
                        plan.new.push(NewListing {
                            scryfall_id: id.clone(),
                            name: row.name.clone(),
                            set: row.set.clone(),
                            number: row.number.clone(),
                            finish: row.finish.clone(),
                            condition: row.condition.clone(),
                            language: row.language.clone(),
                            quantity: row.quantity,
                            price_cents,
                        });
                    }
                    None => plan.no_price.push(format!("{} × {}", row.quantity, row.describe())),
                }
            }
            _ => plan.ambiguous.push(format!("{} × {}", row.quantity, row.describe())),
        }
    }
    plan.raise = raise_order.into_iter().map(|i| (i, raise[&i])).collect();
    plan
}

/// Fills in what Scryfall knows: the Scryfall ID of rows that only had set +
/// collector number, and the name, set and number of rows that only had an
/// ID. Rows it can't place keep no ID.
pub async fn resolve(rows: &mut [Row]) -> Result<(), String> {
    let by_number_key = |set: &str, number: &str| format!("{}#{}", set.to_lowercase(), number);
    let mut wanted: Vec<serde_json::Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for r in rows.iter() {
        let (key, ident) = match &r.scryfall_id {
            Some(id) if r.name.is_empty() || r.set.is_empty() => (id.clone(), serde_json::json!({ "id": id })),
            Some(_) => continue,
            // Left to `resolve_by_name`.
            None if r.set.is_empty() || r.number.is_empty() => continue,
            None => (
                by_number_key(&r.set, &r.number),
                serde_json::json!({ "set": r.set.to_lowercase(), "collector_number": r.number }),
            ),
        };
        if seen.insert(key) {
            wanted.push(ident);
        }
    }
    let mut by_id = HashMap::new();
    let mut by_number = HashMap::new();
    for chunk in wanted.chunks(75) {
        for c in crate::scryfall::collection(chunk.to_vec()).await? {
            by_number.insert(by_number_key(&c.set, &c.collector_number), c.clone());
            by_id.insert(c.id.clone(), c);
        }
    }
    for r in rows.iter_mut() {
        let card = match &r.scryfall_id {
            Some(id) => by_id.get(id),
            None => by_number.get(&by_number_key(&r.set, &r.number)),
        };
        if let Some(c) = card {
            r.scryfall_id = Some(c.id.clone());
            if r.name.is_empty() {
                r.name = c.name.clone();
            }
            if r.set.is_empty() {
                r.set = c.set.to_uppercase();
                r.number = c.collector_number.clone();
            }
        }
    }
    resolve_by_name(rows).await
}

/// Rows with a card name and collector number but no set code: every
/// printing of each name is fetched, and the row takes the one with its
/// number (see `pick`).
async fn resolve_by_name(rows: &mut [Row]) -> Result<(), String> {
    let lost = |r: &Row| r.scryfall_id.is_none() && r.set.is_empty() && !r.name.is_empty();
    let mut names: Vec<String> = rows.iter().filter(|r| lost(r)).flat_map(|r| name_guesses(&r.name)).collect();
    names.sort();
    names.dedup();
    let mut printings: HashMap<String, Vec<crate::scryfall::Card>> = HashMap::new();
    for chunk in names.chunks(crate::scryfall::PRINTINGS_BATCH) {
        for c in crate::scryfall::printings_of(chunk).await? {
            // A double-faced card is asked for, and may be written, by its front face.
            let front = name_key(c.name.split(" // ").next().unwrap_or(&c.name));
            if front != name_key(&c.name) {
                printings.entry(front).or_default().push(c.clone());
            }
            printings.entry(name_key(&c.name)).or_default().push(c);
        }
    }
    for r in rows.iter_mut().filter(|r| lost(r)) {
        let found = name_guesses(&r.name).iter().find_map(|n| printings.get(&name_key(n)).and_then(|cands| pick(r, cands)));
        if let Some(c) = found {
            r.scryfall_id = Some(c.id.clone());
            r.set = c.set.to_uppercase();
            r.number = c.collector_number.clone();
        }
    }
    Ok(())
}

/// The card's name without what TCGplayer adds in brackets after it:
/// "Meek Attack (0388) (Showcase)" is Meek Attack.
fn base_name(name: &str) -> &str {
    let mut name = name.trim();
    while let Some(at) = name.strip_suffix(')').and_then(|s| s.rfind(" (")) {
        name = name[..at].trim_end();
    }
    name
}

/// What to look a row's name up as: its base name, and for TCGplayer's
/// "Paradise Chocobo - Birds of Paradise" (a printed name, then the card's
/// own) the part after the dash as well.
fn name_guesses(name: &str) -> Vec<String> {
    let base = base_name(name);
    let mut out = vec![base.to_string()];
    if let Some((_, own)) = base.rsplit_once(" - ") {
        out.push(own.trim().to_string());
    }
    out
}

/// A name to compare: lower case, accents off ("Lórien" is written
/// "Lorien", "Nazgûl" "Nazgul").
fn name_key(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            _ => c,
        })
        .collect()
}

/// The printing a row means, among `cands` (every printing of its name): the
/// one with its collector number, and its finish where that narrows it. If a
/// number is shared (a promo or The List reprint numbered as the original),
/// the set name decides; a tie is left unplaced rather than guessed.
fn pick<'a>(row: &Row, cands: &'a [crate::scryfall::Card]) -> Option<&'a crate::scryfall::Card> {
    let num = |n: &str| n.trim().trim_start_matches('0').to_lowercase();
    let finish = match row.finish.as_str() {
        "FO" => "foil",
        "EF" => "etched",
        _ => "nonfoil",
    };
    let same: Vec<&crate::scryfall::Card> = cands.iter().filter(|c| num(&c.collector_number) == num(&row.number)).collect();
    let fits: Vec<&crate::scryfall::Card> = same.iter().copied().filter(|c| c.finishes.iter().any(|f| f == finish)).collect();
    let pool = if fits.is_empty() { same } else { fits };
    if pool.len() <= 1 {
        return pool.first().copied();
    }
    let want = set_words(&row.set_name);
    let mut scored: Vec<(u32, &crate::scryfall::Card)> = pool.into_iter().map(|c| (likeness(&want, &set_words(&c.set_name)), c)).collect();
    scored.sort_by_key(|s| std::cmp::Reverse(s.0));
    (scored[0].0 > scored[1].0).then_some(scored[0].1)
}

/// A set name as words to compare, with TCGplayer's ways of naming sets
/// smoothed out: "Commander: FINAL FANTASY" and Scryfall's "Final Fantasy
/// Commander" are the same words; "Promo Pack: X" is "X Promos";
/// "Universes Beyond:", "Eternal-Legal" and "(M11)" are dropped.
fn set_words(name: &str) -> std::collections::BTreeSet<String> {
    let lower = name.to_lowercase();
    let mut kept = String::new();
    let mut depth = 0;
    for c in lower.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ if depth == 0 => kept.push(if c.is_alphanumeric() { c } else { ' ' }),
            _ => {}
        }
    }
    kept.split_whitespace()
        .filter(|w| !matches!(*w, "universes" | "beyond" | "eternal" | "legal" | "pack" | "the" | "of" | "and"))
        .map(|w| w.strip_suffix('s').filter(|_| w.len() > 3).unwrap_or(w).to_string())
        .collect()
}

/// How alike two sets of words are, 0 to 1000.
fn likeness(a: &std::collections::BTreeSet<String>, b: &std::collections::BTreeSet<String>) -> u32 {
    let both = a.intersection(b).count() as u32;
    let total = (a.len() + b.len()) as u32;
    (2000 * both).checked_div(total).unwrap_or(0)
}

/// RFC 4180 records: quoted fields may hold commas, "" and line breaks.
fn records(text: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                out.push(std::mem::take(&mut row));
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        out.push(row);
    }
    out
}

/// The bot writes names ("Etched Foil"), Scryfall and collection apps
/// "nonfoil"/"etched", a plain Foil column "Yes"/"No"; Mana Pool uses codes.
/// A code passes through, so a hand-typed "FO" works too.
pub(crate) fn finish_code(s: &str) -> String {
    match s.to_lowercase().replace(['_', '-'], " ").trim() {
        "" | "non foil" | "nonfoil" | "normal" | "no" | "n" | "false" | "0" => "NF".into(),
        "foil" | "yes" | "y" | "true" | "1" => "FO".into(),
        "etched foil" | "etched" | "foil etched" => "EF".into(),
        _ => s.trim().to_uppercase(),
    }
}

fn condition_code(s: &str) -> String {
    match s.to_lowercase().replace(['_', '-'], " ").trim() {
        "" | "near mint" | "mint" => "NM".into(),
        "lightly played" | "light played" | "excellent" | "ex" => "LP".into(),
        "moderately played" | "played" | "good" | "gd" => "MP".into(),
        "heavily played" | "poor" => "HP".into(),
        "damaged" => "DMG".into(),
        _ => s.trim().to_uppercase(),
    }
}

fn language_code(s: &str) -> String {
    match s.to_lowercase().replace(['_', '-'], " ").trim() {
        "" | "english" => "EN".into(),
        "japanese" | "jp" => "JA".into(),
        "german" => "DE".into(),
        "french" => "FR".into(),
        "italian" => "IT".into(),
        "spanish" | "sp" => "ES".into(),
        "portuguese" | "portuguese (brazil)" => "PT".into(),
        "russian" => "RU".into(),
        "korean" | "kr" => "KO".into(),
        // Mana Pool's CS / CT are Scryfall's zhs / zht.
        "chinese (simplified)" | "chinese simplified" | "simplified chinese" | "zhs" | "zh hans" => "CS".into(),
        "chinese (traditional)" | "chinese traditional" | "traditional chinese" | "zht" | "zh hant" => "CT".into(),
        "phyrexian" => "PH".into(),
        _ => s.trim().to_uppercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manapool::{InventoryItem, Product, Single};

    fn item(id: &str, scryfall: &str, set: &str, num: &str, finish: &str, cond: &str, qty: i64) -> InventoryItem {
        InventoryItem {
            product_type: "mtg_single".into(),
            product_id: id.into(),
            product: Product {
                single: Some(Single {
                    scryfall_id: Some(scryfall.into()),
                    name: "Card".into(),
                    set: set.into(),
                    number: num.into(),
                    language_id: "EN".into(),
                    condition_id: cond.into(),
                    finish_id: finish.into(),
                }),
                sealed: None,
                unique: None,
            },
            price_cents: 100,
            quantity: qty,
            pricing_anomaly: None,
        }
    }

    const HEAD: &str = "\u{feff}Quantity,Card Name,Set Name,Color Identity,Foil / Non Foil,Condition,\
                        Extended Art/Borderless,Language,Set Code,Collector Number,Price Each,Scryfall ID\r\n";

    #[test]
    fn reads_the_bots_csv() {
        let text = format!(
            "{HEAD}2,\"Atraxa, Praetors' Voice\",Double Masters 2022,WUBG,Foil,Lightly Played,Extended Art,English,2x2,190,$12.50,ABC\r\n"
        );
        let rows = parse(&text).unwrap();
        assert_eq!(
            rows,
            vec![Row {
                quantity: 2,
                name: "Atraxa, Praetors' Voice".into(),
                set: "2X2".into(),
                number: "190".into(),
                finish: "FO".into(),
                condition: "LP".into(),
                language: "EN".into(),
                scryfall_id: Some("abc".into()),
                set_name: "Double Masters 2022".into(),
                price_cents: Some(1250),
            }]
        );
    }

    /// Manabox's export: other header names, snake_case values, lower-case
    /// language codes.
    #[test]
    fn reads_a_collection_app_export() {
        let text = "Name,Set code,Set name,Collector number,Foil,Rarity,Quantity,ManaBox ID,Scryfall ID,\
                    Purchase price,Misprint,Altered,Condition,Language,Purchase price currency\n\
                    Sol Ring,C21,Commander 2021,263,foil,uncommon,3,1,abc,1.0,false,false,lightly_played,ja,USD\n";
        let r = &parse(text).unwrap()[0];
        assert_eq!((r.quantity, r.finish.as_str(), r.condition.as_str(), r.language.as_str()), (3, "FO", "LP", "JA"));
        assert_eq!(r.scryfall_id.as_deref(), Some("abc"));
    }

    /// TCGplayer puts the finish in Condition; a title row above the header
    /// and a 0 row are both fine.
    #[test]
    fn foil_in_condition_title_row_and_zero() {
        let text = "My cards,,,\nQty,Set,Number,Condition\n1,mh3,10,Near Mint Foil\n0,mh3,11,Near Mint\n";
        let rows = parse(text).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].set.as_str(), rows[0].finish.as_str(), rows[0].condition.as_str()), ("MH3", "FO", "NM"));
    }

    #[test]
    fn wrong_file_says_so() {
        assert!(parse("Name,Card\nSol Ring,1\n").unwrap_err().contains("Quantity"));
        assert!(parse("Quantity,Card Name\n1,Sol Ring\n").unwrap_err().contains("Scryfall ID"));
        assert!(parse("Quantity,Collector Number\n1,12\n").unwrap_err().contains("Scryfall ID"));
        assert!(parse(HEAD).unwrap_err().contains("no cards"));
        let bad = format!("{HEAD}two,Sol Ring,,,Foil,Near Mint,,English,C21,263,$1.00,x\r\n");
        assert!(parse(&bad).unwrap_err().contains("Row 2"));
        let cond = format!("{HEAD}1,Sol Ring,,,Foil,Like New,,English,C21,263,$1.00,x\r\n");
        assert!(parse(&cond).unwrap_err().contains("condition \"LIKE NEW\""), "{:?}", parse(&cond));
        assert!(read_file("cards.xlsx", b"not a zip").unwrap_err().contains("spreadsheet"));
        assert_eq!(read_file("cards.csv", b"Qty,Scryfall ID\n2,abc\n").unwrap()[0].quantity, 2);
    }

    /// TCGplayer's scan export ("Scan & Identify - Matched to Catalog"): no
    /// set code or Scryfall ID, so rows go by name + number + set name.
    #[test]
    fn reads_a_scan_export() {
        let text = "Card Name,Card #,Condition,Printing,Language,Rarity,Listing Price,Qty,Import Sequence,Bin,Set Name,TCGplayer ID\n\
                    \"Urza, Powerstone Prodigy\",69,Near Mint,Foil,English,Uncommon,0.57,1,3,Bin2,The Brothers' War,6668001\n\
                    Emissary Escort (EOE Bundle),399,Near Mint,Normal,English,Promo,0.52,2,2,Bin2,Unique and Miscellaneous Promos,8811922\n";
        let rows = parse(text).unwrap();
        assert_eq!(rows.len(), 2);
        let r = &rows[0];
        assert_eq!((r.name.as_str(), r.number.as_str(), r.set.as_str()), ("Urza, Powerstone Prodigy", "69", ""));
        assert_eq!((r.finish.as_str(), r.condition.as_str(), r.set_name.as_str()), ("FO", "NM", "The Brothers' War"));
        assert_eq!((rows[1].quantity, rows[1].finish.as_str()), (2, "NF"));
        assert_eq!((rows[0].price_cents, rows[1].price_cents), (Some(57), Some(52)));
        assert_eq!(base_name(&rows[1].name), "Emissary Escort");
        assert_eq!(base_name("Sol Ring"), "Sol Ring");
        assert_eq!(base_name("Meek Attack (0388) (Showcase)"), "Meek Attack");
        assert_eq!(name_guesses("Paradise Chocobo - Birds of Paradise (Borderless)"), ["Paradise Chocobo - Birds of Paradise", "Birds of Paradise"]);
        assert_eq!(name_key("Nazgûl"), name_key("Nazgul"));
        assert_eq!(name_key("Lórien Revealed"), "lorien revealed");
    }

    fn printing(id: &str, set_name: &str, number: &str, finishes: &[&str]) -> crate::scryfall::Card {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": "Card", "set": id, "set_name": set_name, "collector_number": number, "finishes": finishes,
        }))
        .unwrap()
    }

    #[test]
    fn picks_the_printing_by_number_finish_then_set_name() {
        let row = |number: &str, finish: &str, set_name: &str| Row {
            quantity: 1,
            name: "Card".into(),
            set: String::new(),
            number: number.into(),
            finish: finish.into(),
            condition: "NM".into(),
            language: "EN".into(),
            scryfall_id: None,
            set_name: set_name.into(),
            price_cents: None,
        };
        let cands = [
            printing("fin", "Final Fantasy Commander", "12", &["nonfoil", "foil"]),
            printing("plst", "The List", "12", &["nonfoil"]),
            printing("dmr", "Dominaria Remastered", "65", &["nonfoil", "foil"]),
            printing("sld", "Secret Lair Drop", "7", &["foil"]),
            printing("slp", "Secret Lair Promo", "7", &["foil"]),
        ];
        let id = |r: &Row| pick(r, &cands).map(|c| c.id.as_str());
        assert_eq!(id(&row("065", "NF", "")), Some("dmr"), "leading zeros");
        assert_eq!(id(&row("12", "FO", "anything")), Some("fin"), "only one has a foil");
        assert_eq!(id(&row("12", "NF", "Commander: FINAL FANTASY")), Some("fin"));
        assert_eq!(id(&row("12", "NF", "The List Reprints")), Some("plst"));
        assert_eq!(id(&row("7", "FO", "Secret Lair Drop Series")), Some("sld"));
        assert_eq!(id(&row("7", "FO", "Something Else")), None, "a tie is left alone");
        assert_eq!(id(&row("99", "NF", "")), None);
    }

    /// A real .xlsx, written by Python's openpyxl: numbers stored as numbers,
    /// as Excel does.
    #[test]
    fn reads_an_excel_file() {
        let rows = read_file("x", include_bytes!("../tests/cards.xlsx")).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].quantity, rows[0].set.as_str(), rows[0].number.as_str()), (2, "C21", "263"));
        assert_eq!((rows[1].finish.as_str(), rows[1].condition.as_str()), ("FO", "LP"));
    }

    #[test]
    fn matches_by_scryfall_id_and_finish_condition() {
        let items = vec![
            item("a", "sol", "C21", "263", "NF", "NM", 5),
            item("b", "sol", "C21", "263", "FO", "NM", 1), // same card, foil: another listing
            item("c", "sol", "C21", "263", "NF", "LP", 2), // same card, played
            item("d", "rift", "MM3", "35", "NF", "NM", 1),
        ];
        let text = format!(
            "{HEAD}2,Sol Ring,Commander 2021,,Non Foil,Near Mint,,English,C21,263,$1,sol\r\n\
             1,Sol Ring,Commander 2021,,Non Foil,Near Mint,,English,C21,263,$1,sol\r\n\
             2,Sol Ring,Commander 2021,,Foil,Near Mint,,English,C21,263,$3,sol\r\n\
             1,Cyclonic Rift,,,Non Foil,Near Mint,,English,MM3,35,$20,rift\r\n\
             1,Demonic Tutor,,,Non Foil,Near Mint,,English,UMA,93,$30,tutor\r\n"
        );
        let out = match_rows(&parse(&text).unwrap(), &items);
        // Two rows for one listing add up; the foil asks for 2 of 1.
        assert_eq!(out.take, vec![(0, 3), (3, 1)]);
        assert_eq!(out.short.len(), 1);
        assert!(out.short[0].contains("wants 2, you have 1"), "{:?}", out.short);
        assert_eq!(out.not_found.len(), 1);
        assert!(out.not_found[0].starts_with("1 × Demonic Tutor"), "{:?}", out.not_found);
        assert!(out.ambiguous.is_empty());
    }

    #[test]
    fn older_list_without_scryfall_id_uses_set_and_number() {
        let items = vec![item("a", "sol", "C21", "263", "NF", "NM", 5), item("b", "sol2", "CMR", "472", "NF", "NM", 5)];
        let text = "Quantity,Card Name,Foil / Non Foil,Condition,Language,Set Code,Collector Number\n\
                    1,Sol Ring,Non Foil,Near Mint,English,cmr,472\n";
        let out = match_rows(&parse(text).unwrap(), &items);
        assert_eq!(out.take, vec![(1, 1)]);
    }

    #[test]
    fn adds_raise_what_you_have_and_list_the_rest_at_market() {
        let items = vec![item("a", "sol", "C21", "263", "NF", "NM", 0), item("b", "rift", "MM3", "35", "NF", "NM", 2)];
        let market: HashMap<String, Market> = [
            ("sol".to_string(), Market { normal: Some(150), foil: Some(400), etched: None }),
            ("bolt".to_string(), Market { normal: Some(90), foil: None, etched: None }),
        ]
        .into_iter()
        .collect();
        let text = "Quantity,Card Name,Foil,Scryfall ID\n\
                    2,Sol Ring,No,sol\n\
                    1,Sol Ring,Yes,sol\n\
                    1,Sol Ring,Yes,sol\n\
                    3,Cyclonic Rift,No,rift\n\
                    1,Lightning Bolt,Yes,bolt\n";
        let mut rows = parse(text).unwrap();
        rows.push(Row { scryfall_id: None, ..rows[0].clone() });
        let plan = plan_adds(&rows, &items, &market);
        // The out-of-stock listing you already have is raised, not duplicated.
        assert_eq!(plan.raise, vec![(0, 2), (1, 3)]);
        assert_eq!(plan.new.len(), 1);
        let foil = &plan.new[0];
        assert_eq!((foil.scryfall_id.as_str(), foil.finish.as_str(), foil.quantity, foil.price_cents), ("sol", "FO", 2, 400));
        assert_eq!(plan.no_price.len(), 1, "a foil Bolt has no foil market price");
        assert_eq!(plan.unknown.len(), 1);
    }

    /// A row placed on a printing whose market price is nothing like the
    /// sheet's is held back, not listed or raised.
    #[test]
    fn a_price_far_from_market_holds_the_row_back() {
        let items = vec![item("a", "sol", "C21", "263", "NF", "NM", 1)];
        let market: HashMap<String, Market> = [
            ("sol".to_string(), Market { normal: Some(150), foil: None, etched: None }),
            ("cs".to_string(), Market { normal: None, foil: Some(9128), etched: None }),
            ("bolt".to_string(), Market { normal: Some(900), foil: None, etched: None }),
        ]
        .into_iter()
        .collect();
        let text = "Quantity,Card Name,Foil,Scryfall ID,Listing Price\n\
                    1,Sol Ring,No,sol,$40.00\n\
                    3,Counterspell,Yes,cs,4.23\n\
                    1,Lightning Bolt,No,bolt,4.00\n\
                    1,Lightning Bolt,No,bolt,\n";
        let plan = plan_adds(&parse(text).unwrap(), &items, &market);
        assert_eq!(plan.doubtful.len(), 2, "{:?}", plan.doubtful);
        assert!(plan.doubtful[1].contains("$4.23") && plan.doubtful[1].contains("$91.28"), "{:?}", plan.doubtful);
        assert!(plan.raise.is_empty());
        // $4 against $9 is close enough; no price, no check.
        assert_eq!(plan.new.len(), 1);
        assert_eq!(plan.new[0].quantity, 2);
        assert!(!far_apart(100, 350) && far_apart(100, 700) && far_apart(2000, 600) && !far_apart(400, 1000));
    }

    /// A real spreadsheet ($SHEET_TEST_IN, .csv or .xlsx) against the real
    /// inventory and market. Read-only: prints what Review would show.
    #[test]
    #[ignore]
    fn live_sheet() {
        let creds = crate::manapool::Creds::from_env().expect("MANAPOOL_EMAIL / MANAPOOL_ACCESS_TOKEN");
        let path = std::env::var("SHEET_TEST_IN").unwrap();
        let mut rows = read_file(&path, &std::fs::read(&path).unwrap()).unwrap();
        crate::scryfall::block(resolve(&mut rows)).unwrap();
        let items = crate::manapool::fetch_inventory(&creds, |_, _| {}).unwrap();
        let ids: Vec<String> = rows.iter().filter_map(|r| r.scryfall_id.clone()).collect();
        let market = crate::manapool::market_prices(&creds, &ids).unwrap();
        let remove = match_rows(&rows, &items);
        let add = plan_adds(&rows, &items, &market);
        println!(
            "{} rows. Remove: {} listings, {} short, {} not found. Add: {} raised, {} new, {} no price, {} unknown",
            rows.len(),
            remove.take.len(),
            remove.short.len(),
            remove.not_found.len(),
            add.raise.len(),
            add.new.len(),
            add.no_price.len(),
            add.unknown.len()
        );
        for n in &add.new {
            println!(
                "new: {} × {} {} #{} {} {} {} at {}",
                n.quantity, n.name, n.set, n.number, n.finish, n.condition, n.language, n.price_cents
            );
        }
        for line in add
            .unknown
            .iter()
            .map(|l| ("unknown", l))
            .chain(add.no_price.iter().map(|l| ("no price", l)))
            .chain(add.doubtful.iter().map(|l| ("doubtful", l)))
        {
            println!("{}: {}", line.0, line.1);
        }
        assert!(remove.ambiguous.is_empty() && add.ambiguous.is_empty());
    }
}
