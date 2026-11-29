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
    #[serde(default)]
    pub released_at: String,
    /// What this printing was made in: "nonfoil", "foil", "etched".
    #[serde(default)]
    pub finishes: Vec<String>,
    /// On Wizards' Game Changers list (limits it to Commander brackets 3+).
    /// Scryfall keeps this current; 53 cards on 2026-11-29.
    #[serde(default)]
    pub game_changer: bool,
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
}

/// One card by its Scryfall id. `Ok(None)` if Scryfall doesn't know the id.
pub fn card(id: &str) -> Result<Option<Card>, String> {
    net::get_json(&format!("{API}/cards/{}", urlencoding::encode(id)))
}

/// Every paper printing of a card, newest first. One page holds 175, more
/// than any non-basic card has (Sol Ring: 140 on 2026-11-29).
pub fn printings(name: &str) -> Result<Vec<Card>, String> {
    let q = format!("!\"{name}\" unique:prints -is:digital");
    let url = format!("{API}/cards/search?q={}&order=released&dir=desc", urlencoding::encode(&q));
    Ok(net::get_json::<SearchPage>(&url)?.unwrap_or_default().data)
}

/// One page (up to 175 cards), most-played first.
pub fn search(query: &str) -> Result<SearchPage, String> {
    let url = format!("{API}/cards/search?q={}&order=edhrec", urlencoding::encode(query));
    Ok(net::get_json(&url)?.unwrap_or_default())
}
