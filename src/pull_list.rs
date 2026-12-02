//! A pull list from the Discord stock bot (`/deck` → Generate pull list),
//! read back so the cards on it can come off your Mana Pool inventory.
//!
//! Columns are found by their header, so a list that Excel re-saved or
//! reordered still reads. Rows are matched to listings by Scryfall ID (the
//! bot writes it since 2026-12-01), or by Set Code + Collector Number on an
//! older list without one; then finish, condition and language must agree,
//! since those are separate listings on Mana Pool.
//!
//! Nothing here touches Mana Pool: it only works out new quantities for the
//! inventory tab to put in front of you for review.

use crate::manapool::InventoryItem;
use std::collections::HashMap;

/// One row of the pull list, in Mana Pool's codes ("FO", "LP", "EN").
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
}

impl Row {
    /// "Sol Ring (C21 #263, Foil, NM, EN)" for the report.
    pub fn describe(&self) -> String {
        format!("{} ({} #{}, {}, {}, {})", self.name, self.set, self.number, self.finish, self.condition, self.language)
    }
}

/// What a pull list or a deck (`deck_link`) comes to against the live
/// inventory. Everything but `take` is a line for the report.
#[derive(Debug, Default)]
pub struct Outcome {
    /// (index into the items, copies to take off), one per listing; rows for
    /// the same listing are added together.
    pub take: Vec<(usize, i64)>,
    /// Nothing of yours to take.
    pub not_found: Vec<String>,
    /// Wants more than you have. A pull list's row is then left alone (it
    /// named a listing, so the list and the store disagree); a deck takes
    /// what there is.
    pub short: Vec<String>,
    /// A pull list row matching more than one listing (shouldn't happen:
    /// kept so it can't happen silently). Left alone.
    pub ambiguous: Vec<String>,
    /// A deck's card taken from another printing or finish than its own.
    pub swapped: Vec<String>,
    /// Left alone on purpose (basic lands).
    pub skipped: Vec<String>,
}

/// Reads the CSV text. Errors name what's missing, so a wrong file says so.
pub fn parse(text: &str) -> Result<Vec<Row>, String> {
    let records = records(text.trim_start_matches('\u{feff}'));
    let Some((header, body)) = records.split_first() else { return Err("The file is empty.".into()) };
    let col = |name: &str| header.iter().position(|h| h.trim().eq_ignore_ascii_case(name));
    let need = |name: &str| col(name).ok_or_else(|| format!("No \"{name}\" column: is this a pull list from the stock bot?"));
    let (qty, name, set, number) = (need("Quantity")?, need("Card Name")?, need("Set Code")?, need("Collector Number")?);
    let (finish, condition, language, id) =
        (col("Foil / Non Foil"), col("Condition"), col("Language"), col("Scryfall ID"));

    let mut rows = Vec::new();
    for (i, r) in body.iter().enumerate() {
        let get = |c: Option<usize>| c.and_then(|c| r.get(c)).map(|s| s.trim()).unwrap_or("");
        if r.iter().all(|f| f.trim().is_empty()) {
            continue;
        }
        let quantity = get(Some(qty))
            .parse::<i64>()
            .ok()
            .filter(|&q| q > 0)
            .ok_or_else(|| format!("Row {}: \"{}\" isn't a quantity.", i + 2, get(Some(qty))))?;
        rows.push(Row {
            quantity,
            name: get(Some(name)).to_string(),
            set: get(Some(set)).to_uppercase(),
            number: get(Some(number)).to_string(),
            finish: finish_code(get(finish)),
            condition: condition_code(get(condition)),
            language: language_code(get(language)),
            scryfall_id: Some(get(id).to_lowercase()).filter(|s| !s.is_empty()),
        });
    }
    if rows.is_empty() {
        return Err("The file has a header but no cards.".into());
    }
    Ok(rows)
}

/// Matches the rows to `items` (your live inventory).
pub fn match_rows(rows: &[Row], items: &[InventoryItem]) -> Outcome {
    let mut out = Outcome::default();
    let mut wanted: HashMap<usize, i64> = HashMap::new();
    let mut order = Vec::new();
    for row in rows {
        let hits: Vec<usize> = items
            .iter()
            .enumerate()
            .filter(|(_, it)| {
                let Some(s) = &it.product.single else { return false };
                let same_card = match &row.scryfall_id {
                    Some(id) => s.scryfall_id.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(id)),
                    None => s.set.eq_ignore_ascii_case(&row.set) && s.number == row.number,
                };
                same_card
                    && s.finish_id.eq_ignore_ascii_case(&row.finish)
                    && s.condition_id.eq_ignore_ascii_case(&row.condition)
                    && s.language_id.eq_ignore_ascii_case(&row.language)
            })
            .map(|(i, _)| i)
            .collect();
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
                "{} — {} {}: the list wants {want}, you have {}; left alone",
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

/// The bot writes names ("Etched Foil"), Scryfall "nonfoil"/"etched"; Mana
/// Pool uses codes. A code passes through, so a hand-edited "FO" works too.
pub(crate) fn finish_code(s: &str) -> String {
    match s.to_lowercase().as_str() {
        "" | "non foil" | "nonfoil" | "non-foil" | "normal" => "NF".into(),
        "foil" => "FO".into(),
        "etched foil" | "etched" => "EF".into(),
        _ => s.to_uppercase(),
    }
}

fn condition_code(s: &str) -> String {
    match s.to_lowercase().as_str() {
        "" | "near mint" => "NM".into(),
        "lightly played" => "LP".into(),
        "moderately played" => "MP".into(),
        "heavily played" => "HP".into(),
        "damaged" => "DMG".into(),
        _ => s.to_uppercase(),
    }
}

fn language_code(s: &str) -> String {
    match s.to_lowercase().as_str() {
        "" | "english" => "EN".into(),
        "japanese" => "JA".into(),
        "german" => "DE".into(),
        "french" => "FR".into(),
        "italian" => "IT".into(),
        "spanish" => "ES".into(),
        "portuguese" => "PT".into(),
        "russian" => "RU".into(),
        "korean" => "KO".into(),
        "chinese (simplified)" => "ZHS".into(),
        "chinese (traditional)" => "ZHT".into(),
        _ => s.to_uppercase(),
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
            }]
        );
    }

    #[test]
    fn wrong_file_says_so() {
        assert!(parse("Name,Count\nSol Ring,1\n").unwrap_err().contains("Quantity"));
        assert!(parse(HEAD).unwrap_err().contains("no cards"));
        let bad = format!("{HEAD}two,Sol Ring,,,Foil,Near Mint,,English,C21,263,$1.00,x\r\n");
        assert!(parse(&bad).unwrap_err().contains("Row 2"));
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

    /// A real pull list ($PULL_TEST_IN, from the stock bot's `live_pull_list`)
    /// against the real inventory. Read-only: prints what Review would show.
    #[test]
    #[ignore]
    fn live_pull_list_matches() {
        let creds = crate::manapool::Creds::from_env().expect("MANAPOOL_EMAIL / MANAPOOL_ACCESS_TOKEN");
        let items = crate::manapool::fetch_inventory(&creds, |_, _| {}).unwrap();
        let text = std::fs::read_to_string(std::env::var("PULL_TEST_IN").unwrap()).unwrap();
        let rows = parse(&text).unwrap();
        let out = match_rows(&rows, &items);
        println!(
            "{} rows, {} with a Scryfall ID: {} listings to lower, {} short, {} not found, {} ambiguous",
            rows.len(),
            rows.iter().filter(|r| r.scryfall_id.is_some()).count(),
            out.take.len(),
            out.short.len(),
            out.not_found.len(),
            out.ambiguous.len()
        );
        for r in &out.not_found {
            println!("not found: {r}");
        }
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
}
