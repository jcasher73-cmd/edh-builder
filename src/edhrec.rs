//! EDHREC: what real Commander decks play. It has no official API; this reads
//! the same JSON its own website loads, so the shape can change without notice.
//! Shape checked against json.edhrec.com on 2026-11-21.
//!
//! "Synergy" is EDHREC's measure of how much more often a card shows up in
//! this commander's decks than in other decks of the same colours. High
//! synergy = it's there because of the commander, not just because it's good.

use crate::net;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct Page {
    container: Container,
}

#[derive(Debug, Deserialize)]
struct Container {
    json_dict: JsonDict,
}

#[derive(Debug, Deserialize)]
struct JsonDict {
    #[serde(default)]
    cardlists: Vec<CardList>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CardList {
    pub header: String,
    #[serde(default)]
    pub cardviews: Vec<CardView>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CardView {
    /// A Scryfall card id.
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub synergy: f32,
    #[serde(default)]
    pub num_decks: u32,
    #[serde(default)]
    pub potential_decks: u32,
}

impl CardView {
    /// Share of this commander's decks that play the card.
    pub fn inclusion(&self) -> f32 {
        if self.potential_decks == 0 {
            0.0
        } else {
            self.num_decks as f32 / self.potential_decks as f32
        }
    }
}

/// EDHREC's URL name for a commander: "Atraxa, Praetors' Voice" becomes
/// "atraxa-praetors-voice". Double-faced cards use the front face's name.
pub fn slug(name: &str) -> String {
    let front = name.split(" // ").next().unwrap_or(name);
    let mut out = String::new();
    for c in front.to_lowercase().chars() {
        let c = match c {
            'á' | 'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            other => other,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if (c == ' ' || c == '-') && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

#[derive(Debug, Deserialize)]
struct CardPage {
    container: CardContainer,
}

#[derive(Debug, Deserialize)]
struct CardContainer {
    json_dict: CardDict,
}

#[derive(Debug, Deserialize)]
struct CardDict {
    card: CardInfo,
}

#[derive(Debug, Deserialize)]
struct CardInfo {
    #[serde(default)]
    salt: f32,
}

/// EDHREC's salt score for a card: how much players dislike facing it, the
/// average of user votes from 0 (not at all) to 4 (very). Read from the
/// card's own page (about 150 KB), as commander pages don't carry it. A card
/// EDHREC has no page for counts as 0. Checked on 2026-11-29: Sol Ring 1.59,
/// Cyclonic Rift 2.35, Llanowar Elves 0.25.
pub async fn card_salt(name: &str) -> Result<f32, String> {
    let url = format!("https://json.edhrec.com/pages/cards/{}.json", slug(name));
    Ok(net::get_json::<CardPage>(&url).await?.map(|p| p.container.json_dict.card.salt).unwrap_or(0.0))
}

/// `Ok(None)` when EDHREC has no page for this commander (new or rarely played).
pub async fn commander_lists(name: &str) -> Result<Option<Vec<CardList>>, String> {
    let url = format!("https://json.edhrec.com/pages/commanders/{}.json", slug(name));
    Ok(net::get_json::<Page>(&url).await?.map(|p| p.container.json_dict.cardlists))
}

#[cfg(test)]
mod tests {
    use super::slug;

    #[test]
    fn slugs() {
        assert_eq!(slug("Atraxa, Praetors' Voice"), "atraxa-praetors-voice");
        assert_eq!(slug("Kenrith, the Returned King"), "kenrith-the-returned-king");
        assert_eq!(slug("Lim-Dûl the Necromancer"), "lim-dul-the-necromancer");
        assert_eq!(slug("Esika, Chieftain of the Wild // Esika's Chariot"), "esika-chieftain-of-the-wild");
    }

    /// Hits EDHREC: `cargo test -- --ignored`. Catches its card pages changing.
    #[test]
    #[ignore]
    fn live_salt() {
        let rift = crate::scryfall::block(super::card_salt("Cyclonic Rift")).unwrap();
        assert!(rift > 1.5, "Cyclonic Rift salt {rift}");
        // Double-faced: the page is under the front face's name.
        let esika = crate::scryfall::block(super::card_salt("Esika, God of the Tree // The Prismatic Bridge")).unwrap();
        assert!(esika > 0.0, "Esika salt {esika}");
        println!("Cyclonic Rift {rift:.2}, Esika {esika:.2}");
    }

    /// Hits the real site, so it's opt-in: `cargo test -- --ignored`.
    /// Catches EDHREC changing its JSON shape.
    #[test]
    #[ignore]
    fn live_edhrec_page() {
        let lists = crate::scryfall::block(super::commander_lists("Syr Konrad, the Grim")).unwrap().expect("page exists");
        let cards: usize = lists.iter().map(|l| l.cardviews.len()).sum();
        assert!(cards > 50, "only {cards} cards");
        assert!(lists.iter().flat_map(|l| &l.cardviews).all(|c| c.id.len() == 36));
        for l in &lists {
            let top = l.cardviews.iter().max_by(|a, b| a.synergy.total_cmp(&b.synergy)).unwrap();
            println!("{:<20} {:>3} cards, top synergy: {} {:+.0}%", l.header, l.cardviews.len(), top.name, top.synergy * 100.0);
        }
    }
}
