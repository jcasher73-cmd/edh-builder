//! The deck being built: one commander, the cards added to it, and basic lands.
//!
//! Commander is singleton (one copy of each card except basic lands), so the
//! deck holds each card once and basics as counts. A full deck is exactly 100
//! cards, commander included.
//!
//! Each commander has its own deck, saved as JSON under
//! `%APPDATA%\EDH Builder\decks\` after every change, and loaded again when
//! that commander is picked. Outside the project folder on purpose, so decks
//! never end up in git.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const DECK_SIZE: u32 = 100;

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
}

impl DeckCard {
    pub fn group(&self) -> &'static str {
        self.type_line.as_deref().map(group_for).unwrap_or("Other")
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
}

impl Deck {
    pub fn new(commander_id: &str, commander_name: &str) -> Self {
        Self {
            commander_id: commander_id.to_string(),
            commander_name: commander_name.to_string(),
            ..Default::default()
        }
    }

    /// Commander + cards + basics.
    pub fn count(&self) -> u32 {
        1 + self.cards.len() as u32 + self.basics.values().sum::<u32>()
    }

    /// Cards are matched by name, not id: two printings of one card are still
    /// the same card for the singleton rule.
    pub fn contains(&self, name: &str) -> bool {
        name == self.commander_name || self.cards.iter().any(|c| c.name == name)
    }

    /// Adds the card unless it's already in. Returns whether it was added.
    pub fn add(&mut self, id: &str, name: &str, type_line: Option<String>) -> bool {
        if self.contains(name) {
            return false;
        }
        self.cards.push(DeckCard { id: id.to_string(), name: name.to_string(), type_line });
        true
    }

    pub fn remove(&mut self, name: &str) {
        self.cards.retain(|c| c.name != name);
    }

    pub fn set_type_line(&mut self, name: &str, type_line: String) {
        for c in self.cards.iter_mut().filter(|c| c.name == name) {
            c.type_line = Some(type_line.clone());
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
        std::fs::read_to_string(file_for(commander_name))
            .ok()
            .and_then(|s| serde_json::from_str::<Deck>(&s).ok())
            .filter(|d| d.commander_id == commander_id || d.commander_name == commander_name)
            .unwrap_or_else(|| Deck::new(commander_id, commander_name))
    }

    pub fn save(&self) -> Result<(), String> {
        let path = file_for(&self.commander_name);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("couldn't make {}: {e}", dir.display()))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        // Write a temporary file and rename it over the old one, so a crash
        // mid-write can't leave a half-written deck.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(|e| format!("couldn't save {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &path).map_err(|e| format!("couldn't save {}: {e}", path.display()))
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

fn decks_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("EDH Builder").join("decks")
}

fn file_for(commander_name: &str) -> PathBuf {
    decks_dir().join(format!("{}.json", crate::edhrec::slug(commander_name)))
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
