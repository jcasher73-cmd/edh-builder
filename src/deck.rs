//! The deck being built: one commander, the cards added to it, and basic lands.
//!
//! Commander is singleton (one copy of each card except basic lands), so the
//! deck holds each card once and basics as counts. A full deck is exactly 100
//! cards, commander included.
//!
//! The exception is a card whose own text lifts the rule: "A deck can have any
//! number of cards named Relentless Rats" (also Tempest Hawk, Dragon's
//! Approach, Shadowborn Apostle...) or "up to nine cards named Nazgûl" (Seven
//! Dwarves: seven). Such a card is still one entry, with `copies` saying how
//! many; `max_copies` is read from its rules text by `copy_limit`.
//!
//! Each commander has its own deck, saved as JSON after every change (key
//! `decks/<commander>.json`, see `storage`: on the desktop
//! `%APPDATA%\EDH Builder\decks\`, in a browser its local storage), and
//! loaded again when that commander is picked. Outside the project folder on
//! purpose, so decks never end up in git.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const DECK_SIZE: u32 = 100;

/// The Mana base window's land slider: its range and where a new deck starts.
pub const LAND_TARGET_MIN: u32 = 25;
pub const LAND_TARGET_MAX: u32 = 45;
pub const LAND_TARGET_DEFAULT: u32 = 38;

/// The basic land for each colour, plus Wastes for colourless commanders.
pub const BASICS: [(&str, &str); 6] = [
    ("W", "Plains"),
    ("U", "Island"),
    ("B", "Swamp"),
    ("R", "Mountain"),
    ("G", "Forest"),
    ("C", "Wastes"),
];

/// Display order of the type groups in the deck panel.
pub const GROUPS: [&str; 9] = [
    "Creatures",
    "Planeswalkers",
    "Battles",
    "Instants",
    "Sorceries",
    "Artifacts",
    "Enchantments",
    "Lands",
    "Other",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeckCard {
    /// Scryfall id of the printing it was added from (for its picture).
    pub id: String,
    pub name: String,
    /// Filled in from Scryfall shortly after the card is added; `None` until
    /// then, or if that lookup failed.
    #[serde(default)]
    pub type_line: Option<String>,
    /// Mana value; `None` until looked up (decks saved before the Stats
    /// window existed have none, and get it on their next opening).
    #[serde(default)]
    pub cmc: Option<f32>,
    /// Front-face mana cost, e.g. "{2}{W}{U}".
    #[serde(default)]
    pub mana_cost: Option<String>,
    /// Colours of mana it makes.
    #[serde(default)]
    pub produced_mana: Vec<String>,
    /// The printing `id` points at: set code and number, e.g. "cmm", "400".
    #[serde(default)]
    pub set: Option<String>,
    #[serde(default)]
    pub collector_number: Option<String>,
    /// "nonfoil", "foil" or "etched". `None` = non-foil.
    #[serde(default)]
    pub finish: Option<String>,
    /// On the Game Changers list. `None` until looked up.
    #[serde(default)]
    pub game_changer: Option<bool>,
    /// EDHREC salt score, 0 to 4. `None` until looked up.
    #[serde(default)]
    pub salt: Option<f32>,
    /// What the card does, for the deckbuilding template: any of "ramp",
    /// "draw", "removal", "wipe" (from Scryfall Tagger). `None` until looked up.
    #[serde(default)]
    pub roles: Option<Vec<String>>,
    /// How many of it are in the deck. Only above 1 for a card that allows
    /// it (see `max_copies`). Left out of the file when 1.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub copies: u32,
    /// How many its rules text allows: `None` = the usual one, `ANY` = no
    /// limit. Filled in from Scryfall along with the details, and for decks
    /// saved before this existed, when the deck is opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_copies: Option<u32>,
}

/// `max_copies` for "any number of cards named ...".
pub const ANY: u32 = u32::MAX;

fn one() -> u32 {
    1
}

fn is_one(n: &u32) -> bool {
    *n == 1
}

/// How many copies a card's rules text allows in one deck: 1 for nearly every
/// card, `ANY` for "A deck can have any number of cards named ...", 9 for
/// "A deck can have up to nine cards named Nazgûl".
pub fn copy_limit(rules_text: &str) -> u32 {
    let t = rules_text.to_lowercase();
    if t.contains("a deck can have any number of cards named") {
        return ANY;
    }
    let Some(i) = t.find("a deck can have up to ") else { return 1 };
    let word = t[i + "a deck can have up to ".len()..].split_whitespace().next().unwrap_or("");
    const WORDS: [&str; 19] = [
        "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen",
        "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen", "twenty",
    ];
    word.parse()
        .ok()
        .or_else(|| WORDS.iter().position(|w| *w == word).map(|p| p as u32 + 2))
        .unwrap_or(1)
}

/// What's looked up on Scryfall for each card after it's added.
#[derive(Debug, Clone)]
pub struct Details {
    pub type_line: Option<String>,
    pub cmc: f32,
    pub mana_cost: String,
    pub produced_mana: Vec<String>,
    pub set: String,
    pub collector_number: String,
    pub game_changer: bool,
    /// From its rules text: see `copy_limit`.
    pub max_copies: u32,
}

impl DeckCard {
    /// How many copies the deck may hold.
    pub fn limit(&self) -> u32 {
        self.max_copies.unwrap_or(1).max(1)
    }

    /// Allowed more than one copy.
    pub fn is_multi(&self) -> bool {
        self.limit() > 1
    }

    /// Something still to look up (cards saved by an older version of the app
    /// lack the newer fields, and get them on the deck's next opening).
    pub fn needs_details(&self) -> bool {
        // Salt isn't here: it's only looked up with the salt & power checks on
        // (`App::load_salt`).
        self.cmc.is_none() || self.game_changer.is_none()
    }

    pub fn is_game_changer(&self) -> bool {
        self.game_changer == Some(true)
    }

    pub fn finish(&self) -> &str {
        self.finish.as_deref().unwrap_or("nonfoil")
    }

    /// "CMM 400", or "" until the printing is known.
    pub fn printing_label(&self) -> String {
        match (&self.set, &self.collector_number) {
            (Some(s), Some(n)) => format!("{} {n}", s.to_uppercase()),
            (Some(s), None) => s.to_uppercase(),
            _ => String::new(),
        }
    }

    pub fn group(&self) -> &'static str {
        self.type_line.as_deref().map(group_for).unwrap_or("Other")
    }

    /// A land on its front face, so land creatures (Dryad Arbor) count too.
    /// Unknown until its type has been looked up.
    pub fn is_land(&self) -> bool {
        self.type_line.as_deref().is_some_and(|t| {
            let front = t.split(" // ").next().unwrap_or(t);
            front.split(" — ").next().unwrap_or(front).split_whitespace().any(|w| w == "Land")
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Deck {
    pub commander_id: String,
    pub commander_name: String,
    #[serde(default)]
    pub cards: Vec<DeckCard>,
    /// Basic land name -> how many.
    #[serde(default)]
    pub basics: BTreeMap<String, u32>,
    /// How many lands the deck is aiming for (the Mana base slider).
    /// `None` = never set: `LAND_TARGET_DEFAULT`.
    #[serde(default)]
    pub land_target: Option<u32>,
    /// Basics are kept at (land target - other lands), split evenly across
    /// the commander's colours. Off: basics are set by hand.
    #[serde(default = "yes")]
    pub auto_basics: bool,
    /// The commander's EDHREC salt score. `None` until looked up.
    #[serde(default)]
    pub commander_salt: Option<f32>,
    /// This deck's template targets. `None` = the Command Zone's numbers.
    #[serde(default)]
    pub template: Option<crate::template::Targets>,
    /// The deck's EDHREC theme, (name, slug): ("Self-Mill", "self-mill").
    /// Its suggestions come from that theme's decks for the commander.
    /// `None`: from all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<(String, String)>,
    /// The second commander: a partner (for a commander with Partner or
    /// Partner with) or a Background (for one that says "Choose a
    /// Background"). It's in the command zone, counts toward the 100, and
    /// its colours add to the deck's. The deck is still kept under the first
    /// commander's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partner: Option<Partner>,
    /// When it was last saved (ms since 1970), so between this browser and
    /// the account the newer copy wins. 0: saved before this existed.
    #[serde(default)]
    pub saved_at: u64,
}

/// A deck's second commander, with what the deck needs of it kept in the
/// deck's own file, so exports and stats don't have to look it up.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Partner {
    /// Scryfall id of the printing (for its picture).
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color_identity: Vec<String>,
    #[serde(default)]
    pub type_line: Option<String>,
    #[serde(default)]
    pub set: Option<String>,
    #[serde(default)]
    pub collector_number: Option<String>,
    #[serde(default)]
    pub game_changer: bool,
    #[serde(default)]
    pub mana_cost: Option<String>,
    #[serde(default)]
    pub cmc: f32,
}

impl Partner {
    pub fn from_card(c: &crate::scryfall::Card) -> Self {
        Partner {
            id: c.id.clone(),
            name: c.name.clone(),
            color_identity: c.color_identity.clone(),
            type_line: c.type_line.clone(),
            set: (!c.set.is_empty()).then(|| c.set.clone()),
            collector_number: (!c.collector_number.is_empty()).then(|| c.collector_number.clone()),
            game_changer: c.game_changer,
            mana_cost: Some(c.mana_cost()).filter(|m| !m.is_empty()),
            cmc: c.cmc,
        }
    }

    /// "SET 123", as the deck's cards show their printing.
    pub fn printing_label(&self) -> String {
        match (&self.set, &self.collector_number) {
            (Some(s), Some(n)) => format!("{} {n}", s.to_uppercase()),
            _ => String::new(),
        }
    }
}

/// Colour identities joined, in WUBRG order: a commander and its partner.
pub fn identity_union(a: &[String], b: &[String]) -> Vec<String> {
    ["W", "U", "B", "R", "G"].into_iter().filter(|c| a.iter().chain(b).any(|x| x == c)).map(String::from).collect()
}

/// Now, in ms since 1970.
pub fn now_ms() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() as u64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
    }
}

fn yes() -> bool {
    true
}

impl Deck {
    pub fn new(commander_id: &str, commander_name: &str) -> Self {
        Self {
            commander_id: commander_id.to_string(),
            commander_name: commander_name.to_string(),
            auto_basics: true,
            ..Default::default()
        }
    }

    /// Commander (and partner) + cards (each with its copies) + basics.
    pub fn count(&self) -> u32 {
        self.commanders() + self.cards.iter().map(|c| c.copies).sum::<u32>() + self.basics.values().sum::<u32>()
    }

    /// 1, or 2 with a partner or Background.
    pub fn commanders(&self) -> u32 {
        1 + u32::from(self.partner.is_some())
    }

    /// The deck's colour identity: the commander's, with its partner's.
    pub fn identity(&self, commander: &[String]) -> Vec<String> {
        identity_union(commander, self.partner.as_ref().map_or(&[][..], |p| &p.color_identity[..]))
    }

    /// The deck's entry for a card, if it's in.
    pub fn card(&self, name: &str) -> Option<&DeckCard> {
        self.cards.iter().find(|c| c.name == name)
    }

    /// Copies of a card in the deck (0: not in it).
    #[cfg(test)]
    pub fn copies(&self, name: &str) -> u32 {
        self.cards.iter().find(|c| c.name == name).map_or(0, |c| c.copies)
    }

    /// One more or one fewer of a card that allows several, within 1 and its
    /// limit. (Taking the last one out is `remove`.)
    pub fn change_copies(&mut self, name: &str, delta: i32) {
        for c in self.cards.iter_mut().filter(|c| c.name == name) {
            c.copies = (c.copies as i64 + i64::from(delta)).clamp(1, i64::from(c.limit())) as u32;
        }
    }

    /// Sets a card's copy limit, from its rules text. Copies above a lower
    /// limit are taken out.
    pub fn set_max_copies(&mut self, name: &str, max: u32) {
        for c in self.cards.iter_mut().filter(|c| c.name == name) {
            c.max_copies = (max > 1).then_some(max);
            c.copies = c.copies.clamp(1, c.limit());
        }
    }

    /// Cards are matched by name, not id: two printings of one card are still
    /// the same card for the singleton rule.
    pub fn contains(&self, name: &str) -> bool {
        name == self.commander_name
            || self.partner.as_ref().is_some_and(|p| p.name == name)
            || self.cards.iter().any(|c| c.name == name)
    }

    /// Adds the card unless it's already in. Returns whether it was added.
    pub fn add(&mut self, id: &str, name: &str, type_line: Option<String>) -> bool {
        if self.contains(name) {
            return false;
        }
        self.cards.push(DeckCard {
            id: id.to_string(),
            name: name.to_string(),
            type_line,
            cmc: None,
            mana_cost: None,
            produced_mana: Vec::new(),
            set: None,
            collector_number: None,
            finish: None,
            game_changer: None,
            salt: None,
            roles: None,
            copies: 1,
            max_copies: None,
        });
        true
    }

    pub fn set_roles(&mut self, name: &str, roles: Vec<String>) {
        for c in self.cards.iter_mut().filter(|c| c.name == name) {
            c.roles = Some(roles.clone());
        }
    }

    pub fn set_salt(&mut self, name: &str, salt: f32) {
        for c in self.cards.iter_mut().filter(|c| c.name == name) {
            c.salt = Some(salt);
        }
    }

    /// Switches a card to another printing. If its finish wasn't made in
    /// that printing, it takes the first that was (non-foil if possible).
    pub fn set_printing(&mut self, name: &str, id: &str, set: &str, number: &str, finishes: &[String]) {
        for c in self.cards.iter_mut().filter(|c| c.name == name) {
            c.id = id.to_string();
            c.set = Some(set.to_string());
            c.collector_number = Some(number.to_string());
            if !finishes.is_empty() && !finishes.iter().any(|f| f == c.finish()) {
                let pick = if finishes.iter().any(|f| f == "nonfoil") { "nonfoil" } else { finishes[0].as_str() };
                c.finish = Some(pick.to_string());
            }
        }
    }

    pub fn set_finish(&mut self, name: &str, finish: &str) {
        for c in self.cards.iter_mut().filter(|c| c.name == name) {
            c.finish = Some(finish.to_string());
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.cards.retain(|c| c.name != name);
    }

    pub fn set_details(&mut self, name: &str, d: &Details) {
        for c in self.cards.iter_mut().filter(|c| c.name == name) {
            if d.type_line.is_some() {
                c.type_line = d.type_line.clone();
            }
            c.cmc = Some(d.cmc);
            c.mana_cost = Some(d.mana_cost.clone());
            c.produced_mana = d.produced_mana.clone();
            c.game_changer = Some(d.game_changer);
            c.max_copies = (d.max_copies > 1).then_some(d.max_copies);
            c.copies = c.copies.clamp(1, c.limit());
            // Only fill the printing in; never undo one picked by hand.
            if c.set.is_none() {
                c.set = Some(d.set.clone());
                c.collector_number = Some(d.collector_number.clone());
            }
        }
    }

    pub fn basic(&self, land: &str) -> u32 {
        self.basics.get(land).copied().unwrap_or(0)
    }

    pub fn change_basic(&mut self, land: &str, delta: i32) {
        let n = (self.basic(land) as i32 + delta).max(0) as u32;
        if n == 0 {
            self.basics.remove(land);
        } else {
            self.basics.insert(land.to_string(), n);
        }
    }

    /// Lands in the deck: land cards plus basics. The commander never counts
    /// (it's a creature or planeswalker).
    pub fn land_count(&self) -> u32 {
        self.cards.iter().filter(|c| c.is_land()).map(|c| c.copies).sum::<u32>() + self.basics.values().sum::<u32>()
    }

    /// Spell-on-the-front, land-on-the-back cards (Bala Ged Recovery). Not in
    /// `land_count`, since they're cast as spells, but worth showing next to
    /// it: many players count them as about half a land.
    pub fn spell_land_count(&self) -> u32 {
        self.cards
            .iter()
            .filter(|c| {
                !c.is_land()
                    && c.type_line.as_deref().is_some_and(|t| {
                        t.split(" // ").nth(1).is_some_and(|back| back.split_whitespace().any(|w| w == "Land"))
                    })
            })
            .map(|c| c.copies)
            .sum()
    }

    pub fn land_target(&self) -> u32 {
        self.land_target.unwrap_or(LAND_TARGET_DEFAULT)
    }

    pub fn set_land_target(&mut self, n: u32) {
        self.land_target = Some(n.clamp(LAND_TARGET_MIN, LAND_TARGET_MAX));
    }

    /// With `auto_basics` on, sets the basics to exactly what's needed to
    /// reach `land_target`: (target - other lands), split evenly across
    /// `lands` (the commander's basic types), any odd ones going to the first
    /// in the list. Basics of other types are removed. None if the other lands
    /// already reach the target. Run after every change to the deck.
    pub fn rebalance_basics(&mut self, lands: &[&str]) {
        if !self.auto_basics || lands.is_empty() {
            return;
        }
        let others = self.land_count() - self.basics.values().sum::<u32>();
        let want = self.land_target().saturating_sub(others);
        let (each, extra) = (want / lands.len() as u32, want as usize % lands.len());
        self.basics.clear();
        for (i, land) in lands.iter().enumerate() {
            let n = each + u32::from(i < extra);
            if n > 0 {
                self.basics.insert(land.to_string(), n);
            }
        }
    }

    /// Cards in `GROUPS` order, alphabetical within each group. Empty groups
    /// are left out.
    pub fn grouped(&self) -> Vec<(&'static str, Vec<&DeckCard>)> {
        GROUPS
            .iter()
            .filter_map(|g| {
                let mut cards: Vec<&DeckCard> = self.cards.iter().filter(|c| c.group() == *g).collect();
                cards.sort_by(|a, b| a.name.cmp(&b.name));
                (!cards.is_empty()).then_some((*g, cards))
            })
            .collect()
    }

    pub fn load(commander_id: &str, commander_name: &str) -> Self {
        crate::storage::read(&key_for(commander_name))
            .and_then(|b| serde_json::from_slice::<Deck>(&b).ok())
            .filter(|d| d.commander_id == commander_id || d.commander_name == commander_name)
            .unwrap_or_else(|| Deck::new(commander_id, commander_name))
    }

    /// Saves it in this browser, stamped with the time.
    pub fn save(&mut self) -> Result<(), String> {
        self.saved_at = now_ms();
        self.save_as_is()
    }

    /// Saves it without changing `saved_at`: a copy from the account,
    /// which keeps the time it was really saved.
    pub fn save_as_is(&self) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        crate::storage::write(&key_for(&self.commander_name), &json)
    }

    /// Its name in the account and in this browser: the commander's slug.
    pub fn slug(&self) -> String {
        crate::edhrec::slug(&self.commander_name)
    }

    /// Every deck saved in this browser (share-link backups aside).
    pub fn all_saved() -> Vec<Deck> {
        crate::storage::keys("decks/")
            .iter()
            .filter(|k| k.ends_with(".json") && !k.ends_with(".before-share.json"))
            .filter_map(|k| serde_json::from_slice::<Deck>(&crate::storage::read(k)?).ok())
            .collect()
    }

    /// Removes this commander's deck from this browser.
    pub fn delete_saved(commander_name: &str) {
        crate::storage::remove(&key_for(commander_name));
    }

    /// Kept aside when a share link replaces this deck, so it can be put
    /// back. One per commander: the latest replaced deck.
    pub fn save_backup(&self) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        crate::storage::write(&backup_key_for(&self.commander_name), &json)
    }

    pub fn load_backup(commander_name: &str) -> Option<Deck> {
        crate::storage::read(&backup_key_for(commander_name)).and_then(|b| serde_json::from_slice(&b).ok())
    }

    /// The same cards, copies and basics (printings and foils aside).
    pub fn same_cards(&self, other: &Deck) -> bool {
        fn names(d: &Deck) -> Vec<(&str, u32)> {
            let mut v: Vec<(&str, u32)> = d.cards.iter().map(|c| (c.name.as_str(), c.copies)).collect();
            v.sort_unstable();
            v
        }
        names(self) == names(other) && self.basics == other.basics
    }
}

/// The basics that may go in a deck with this colour identity.
pub fn basics_for(identity: &[String]) -> Vec<&'static str> {
    if identity.is_empty() {
        return vec!["Wastes"];
    }
    BASICS
        .iter()
        .filter(|(letter, _)| identity.iter().any(|c| c == letter))
        .map(|(_, land)| *land)
        .collect()
}

/// The group a card sorts into, from its type line. Uses the front face of a
/// double-faced card, and checks creature first so an artifact creature or a
/// land creature counts as a creature.
pub fn group_for(type_line: &str) -> &'static str {
    let front = type_line.split(" // ").next().unwrap_or(type_line);
    let types = front.split(" — ").next().unwrap_or(front);
    for (word, group) in [
        ("Creature", "Creatures"),
        ("Planeswalker", "Planeswalkers"),
        ("Battle", "Battles"),
        ("Instant", "Instants"),
        ("Sorcery", "Sorceries"),
        ("Artifact", "Artifacts"),
        ("Enchantment", "Enchantments"),
        ("Land", "Lands"),
    ] {
        if types.split_whitespace().any(|w| w == word) {
            return group;
        }
    }
    "Other"
}

/// Same names as the files the desktop app has always written, so existing
/// decks keep loading.
fn key_for(commander_name: &str) -> String {
    format!("decks/{}.json", crate::edhrec::slug(commander_name))
}

fn backup_key_for(commander_name: &str) -> String {
    format!("decks/{}.before-share.json", crate::edhrec::slug(commander_name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups() {
        assert_eq!(group_for("Legendary Creature — Elf Druid"), "Creatures");
        assert_eq!(group_for("Artifact Creature — Golem"), "Creatures");
        assert_eq!(group_for("Land Creature — Forest Dryad"), "Creatures");
        assert_eq!(group_for("Artifact"), "Artifacts");
        assert_eq!(group_for("Legendary Enchantment — Saga"), "Enchantments");
        assert_eq!(group_for("Instant // Land"), "Instants");
        assert_eq!(group_for("Land"), "Lands");
        assert_eq!(group_for("Kindred Sorcery — Elf"), "Sorceries");
        // "Creature" in the subtype part must not count.
        assert_eq!(group_for("Enchantment — Aura"), "Enchantments");
        assert_eq!(group_for("Conspiracy"), "Other");
    }

    #[test]
    fn singleton_and_count() {
        let mut d = Deck::new("cmd", "Atraxa, Praetors' Voice");
        assert_eq!(d.count(), 1);
        assert!(d.add("a", "Sol Ring", None));
        assert!(!d.add("b", "Sol Ring", None), "second printing of the same card");
        assert!(!d.add("cmd", "Atraxa, Praetors' Voice", None), "the commander itself");
        d.change_basic("Forest", 3);
        d.change_basic("Forest", -1);
        d.change_basic("Island", -1);
        assert_eq!(d.basic("Forest"), 2);
        assert_eq!(d.basic("Island"), 0);
        assert_eq!(d.count(), 1 + 1 + 2);
        d.remove("Sol Ring");
        assert_eq!(d.count(), 3);
    }

    /// Scryfall's `o:"deck can have"` found 15 cards on 2026-12-01: twelve
    /// "any number", Nazgûl (nine), Seven Dwarves (seven), and Once More with
    /// Feeling's "only one". Their lines as Scryfall words them that day.
    #[test]
    fn copy_limits_from_rules_text() {
        assert_eq!(copy_limit("This creature gets +1/+1 for each other creature on the battlefield named Relentless Rats.\nA deck can have any number of cards named Relentless Rats."), ANY);
        assert_eq!(copy_limit("Flying\nWhenever this creature deals combat damage to a player, you may search your library for a card named Tempest Hawk, reveal it, put it into your hand, then shuffle.\nA deck can have any number of cards named Tempest Hawk."), ANY);
        assert_eq!(copy_limit("Dragon's Approach deals 3 damage to each opponent. You may exile this spell and four cards named Dragon's Approach from your graveyard. If you do, search your library for a Dragon creature card, put it onto the battlefield, then shuffle.\nA deck can have any number of cards named Dragon's Approach."), ANY);
        assert_eq!(copy_limit("A deck can have up to nine cards named Nazgûl."), 9);
        assert_eq!(copy_limit("This creature gets +1/+1 for each other creature named Seven Dwarves you control.\nA deck can have up to seven cards named Seven Dwarves."), 7);
        assert_eq!(copy_limit("DCI ruling — A deck can have only one card named Once More with Feeling."), 1);
        assert_eq!(copy_limit("{T}: Add {C}{C}."), 1);
        assert_eq!(copy_limit(""), 1);
    }

    #[test]
    fn several_copies() {
        let mut d = Deck::new("c", "Cmd");
        d.add("r", "Relentless Rats", Some("Creature — Rat".into()));
        d.add("s", "Sol Ring", Some("Artifact".into()));
        // Not known yet to allow more: stays at one.
        d.change_copies("Relentless Rats", 1);
        assert_eq!(d.copies("Relentless Rats"), 1);

        d.set_max_copies("Relentless Rats", ANY);
        d.change_copies("Relentless Rats", 29);
        assert!(!d.add("r", "Relentless Rats", None), "add doesn't make a second entry");
        assert_eq!((d.copies("Relentless Rats"), d.cards.len(), d.count()), (30, 2, 1 + 30 + 1));
        d.change_copies("Relentless Rats", -100);
        assert_eq!(d.copies("Relentless Rats"), 1, "− stops at one; removing is separate");

        // A singleton card never goes past one.
        d.change_copies("Sol Ring", 1);
        assert_eq!(d.copies("Sol Ring"), 1);

        // Nazgûl: nine at most, and a lower limit trims what's there.
        d.add("n", "Nazgûl", None);
        d.set_max_copies("Nazgûl", 9);
        d.change_copies("Nazgûl", 20);
        assert_eq!(d.copies("Nazgûl"), 9);
        d.set_max_copies("Nazgûl", 1);
        assert_eq!(d.copies("Nazgûl"), 1);

        // Copies of a land count as lands.
        d.add("w", "Many Lands", Some("Land".into()));
        d.set_max_copies("Many Lands", ANY);
        d.change_copies("Many Lands", 4);
        assert_eq!(d.land_count(), 5);

        // Saved files: "copies" only when it's more than one, and older files
        // without it read as one.
        let json = serde_json::to_string(&d).unwrap();
        assert_eq!(json.matches("\"copies\"").count(), 1, "{json}");
        let back: Deck = serde_json::from_str(&json).unwrap();
        assert_eq!(back.count(), d.count());
        assert!(back.same_cards(&d));
        let mut fewer = back.clone();
        fewer.change_copies("Many Lands", -1);
        assert!(!fewer.same_cards(&d), "copies count as a difference");
    }

    #[test]
    fn land_count_and_fill() {
        let mut d = Deck::new("c", "Cmd");
        assert_eq!(d.land_target(), LAND_TARGET_DEFAULT);
        d.add("1", "Command Tower", Some("Land".into()));
        d.add("2", "Dryad Arbor", Some("Land Creature — Forest Dryad".into()));
        d.add("3", "Sol Ring", Some("Artifact".into()));
        d.add("4", "Not looked up yet", None);
        // "Land" in a subtype or the back face doesn't make a land.
        d.add("5", "Spell // Land", Some("Instant // Land".into()));
        assert_eq!(d.land_count(), 2);
        assert_eq!(d.spell_land_count(), 1, "Spell // Land");
        d.add("6", "A Pathway // B Pathway", Some("Land // Land".into()));
        assert_eq!((d.land_count(), d.spell_land_count()), (3, 1), "a pathway is a land, not a spell/land");
        d.remove("A Pathway // B Pathway");

        d.set_land_target(10);
        assert_eq!(d.land_target(), LAND_TARGET_MIN, "clamped to the slider");
    }

    #[test]
    fn basics_fill_the_rest_evenly() {
        let wub = ["Plains", "Island", "Swamp"];
        let basics = |d: &Deck| (d.basic("Plains"), d.basic("Island"), d.basic("Swamp"));
        let mut d = Deck::new("c", "Cmd");
        assert!(d.auto_basics);
        d.rebalance_basics(&wub);
        assert_eq!(basics(&d), (13, 13, 12), "38, the odd ones to the first in the list");
        assert_eq!(d.land_count(), 38);

        // Each land picked takes one basic's place.
        d.add("1", "Command Tower", Some("Land".into()));
        d.add("2", "Watery Grave", Some("Land — Island Swamp".into()));
        d.add("3", "Sol Ring", Some("Artifact".into()));
        d.rebalance_basics(&wub);
        assert_eq!(basics(&d), (12, 12, 12));
        assert_eq!(d.land_count(), 38);

        // Slider down, then a hand-added Forest: both corrected.
        d.set_land_target(29);
        d.change_basic("Forest", 4);
        d.rebalance_basics(&wub);
        assert_eq!((basics(&d), d.basic("Forest")), ((9, 9, 9), 0));

        // Other lands past the target: no basics at all.
        d.set_land_target(LAND_TARGET_MIN);
        for i in 0..30 {
            d.add(&format!("l{i}"), &format!("Land {i}"), Some("Land".into()));
        }
        d.rebalance_basics(&wub);
        assert_eq!(basics(&d), (0, 0, 0));

        // Off: hands off the basics.
        d.auto_basics = false;
        d.change_basic("Island", 5);
        d.rebalance_basics(&wub);
        assert_eq!(d.basic("Island"), 5);
    }

    #[test]
    fn printing_and_finish() {
        let mut d = Deck::new("c", "Cmd");
        d.add("old-id", "Sol Ring", None);
        assert_eq!(d.cards[0].finish(), "nonfoil");
        assert_eq!(d.cards[0].printing_label(), "");

        let f = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        d.set_printing("Sol Ring", "trc-id", "trc", "499", &f(&["nonfoil", "foil"]));
        d.set_finish("Sol Ring", "foil");
        assert_eq!((d.cards[0].id.as_str(), d.cards[0].printing_label()), ("trc-id", "TRC 499".to_string()));
        assert_eq!(d.cards[0].finish(), "foil");

        // Foil exists here too: kept.
        d.set_printing("Sol Ring", "sld-id", "sld", "2132", &f(&["foil"]));
        assert_eq!(d.cards[0].finish(), "foil");
        // Non-foil only: switched.
        d.set_printing("Sol Ring", "fdc-id", "fdc", "286", &f(&["nonfoil"]));
        assert_eq!(d.cards[0].finish(), "nonfoil");
        // Etched only, from non-foil: the one there is.
        d.set_printing("Sol Ring", "e-id", "cmr", "472", &f(&["etched"]));
        assert_eq!(d.cards[0].finish(), "etched");

        // A later details lookup doesn't undo the pick.
        let details = Details {
            type_line: Some("Artifact".into()),
            cmc: 1.0,
            mana_cost: "{1}".into(),
            produced_mana: vec![],
            set: "c21".into(),
            collector_number: "1".into(),
            game_changer: false,
            max_copies: 1,
        };
        d.set_details("Sol Ring", &details);
        assert_eq!(d.cards[0].printing_label(), "CMR 472");
    }

    #[test]
    fn old_saved_decks_get_auto_basics() {
        let d: Deck = serde_json::from_str(r#"{"commander_id":"c","commander_name":"Cmd"}"#).unwrap();
        assert!(d.auto_basics);
        assert_eq!(d.land_target(), 38);
    }

    #[test]
    fn basics_follow_identity() {
        let id = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(basics_for(&id(&["W", "B", "G", "U"])), ["Plains", "Island", "Swamp", "Forest"]);
        assert_eq!(basics_for(&[]), ["Wastes"]);
    }

    #[test]
    fn grouped_order() {
        let mut d = Deck::new("c", "Cmd");
        d.add("1", "Zebra", Some("Creature — Horse".into()));
        d.add("2", "Island Fish", Some("Land".into()));
        d.add("3", "Apple", Some("Creature — Food".into()));
        d.add("4", "Mystery", None);
        let g = d.grouped();
        let names: Vec<(&str, Vec<&str>)> =
            g.iter().map(|(n, cs)| (*n, cs.iter().map(|c| c.name.as_str()).collect())).collect();
        assert_eq!(
            names,
            [("Creatures", vec!["Apple", "Zebra"]), ("Lands", vec!["Island Fish"]), ("Other", vec!["Mystery"])]
        );
    }
}
