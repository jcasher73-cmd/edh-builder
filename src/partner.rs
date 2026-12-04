//! Two commanders: Partner, Partner with, Partner—(a group), Choose a
//! Background, and Doctor's companion.
//!
//! - *Partner*: any two commanders that both have plain Partner may lead a
//!   deck together (Thrasios and Tymna).
//! - *Partner with X*: this commander pairs with X only (Pir and Toothy).
//! - *Partner—Friends forever*, *—Character select*, *—Father & son*,
//!   *—Survivors*: pairs only within the same group (19 cards on
//!   2026-12-04; Friends forever was its own ability until Oracle folded it
//!   in).
//! - *Choose a Background*: the commander may have a Background (a legendary
//!   enchantment, not a commander in itself) as its second commander.
//! - *Doctor's companion*: pairs with a Time Lord Doctor, and a Doctor with
//!   any companion.
//!
//! Scryfall gives all the Partner kinds the plain "Partner" keyword (and
//! "Partner with" cards both), so the rules text tells them apart.
//!
//! The pair's colours together are the deck's identity, and the second one
//! counts toward the 100 (`deck::Partner`).

use crate::scryfall::{self, Card};

#[derive(Debug, Clone, PartialEq)]
pub enum Pairing {
    /// Any other commander with Partner.
    Partner,
    /// Only this one, by name.
    PartnerWith(String),
    /// Another with the same "Partner—" group: "Friends forever".
    PartnerGroup(String),
    /// Any Background.
    Background,
    /// It's a Doctor's companion: any Time Lord Doctor.
    Doctor,
    /// It's a Time Lord Doctor: any Doctor's companion.
    Companion,
}

/// How this commander can have a second one, if it can.
pub fn pairing(card: &Card) -> Option<Pairing> {
    let has = |k: &str| card.keywords.iter().any(|x| x.eq_ignore_ascii_case(k));
    let text = card.rules_text();
    if has("Partner with") {
        if let Some(name) = partner_with_name(&text) {
            return Some(Pairing::PartnerWith(name));
        }
    }
    if let Some(group) = partner_group(&text) {
        return Some(Pairing::PartnerGroup(group));
    }
    if has("Partner") {
        return Some(Pairing::Partner);
    }
    if text.to_lowercase().contains("choose a background") {
        return Some(Pairing::Background);
    }
    if has("Doctor's companion") || text.contains("Doctor's companion") {
        return Some(Pairing::Doctor);
    }
    if is_doctor(card.type_line.as_deref()) {
        return Some(Pairing::Companion);
    }
    None
}

/// "Partner—Friends forever (You can have two commanders if both have this
/// ability.)" gives "Friends forever".
fn partner_group(text: &str) -> Option<String> {
    let rest = &text[text.find("Partner—")? + "Partner—".len()..];
    let end = [rest.find(" ("), rest.find('\n')].into_iter().flatten().min().unwrap_or(rest.len());
    let group = rest[..end].trim();
    (!group.is_empty()).then(|| group.to_string())
}

/// A Time Lord Doctor (The Tenth Doctor), which a Doctor's companion may
/// lead a deck with.
pub fn is_doctor(type_line: Option<&str>) -> bool {
    type_line.is_some_and(|t| t.contains("Time Lord Doctor"))
}

/// Whether `other` is a card `pairing` allows (by its own text and type).
pub fn allows(pairing: &Pairing, other: &Card) -> bool {
    let has = |k: &str| other.keywords.iter().any(|x| x.eq_ignore_ascii_case(k));
    let text = other.rules_text();
    match pairing {
        Pairing::PartnerWith(name) => other.name == *name,
        Pairing::PartnerGroup(group) => partner_group(&text).as_deref() == Some(group.as_str()),
        Pairing::Partner => has("Partner") && !has("Partner with") && partner_group(&text).is_none(),
        Pairing::Background => is_background(other.type_line.as_deref()),
        Pairing::Doctor => is_doctor(other.type_line.as_deref()),
        Pairing::Companion => has("Doctor's companion") || text.contains("Doctor's companion"),
    }
}

/// What a deck's second commander is called: "Background", "Doctor" or
/// "Partner".
pub fn role(type_line: Option<&str>) -> &'static str {
    if is_background(type_line) {
        "Background"
    } else if is_doctor(type_line) {
        "Doctor"
    } else {
        "Partner"
    }
}

/// "Partner with Toothy, Imaginary Friend (When this creature enters, …)"
/// gives "Toothy, Imaginary Friend".
fn partner_with_name(text: &str) -> Option<String> {
    let rest = &text[text.find("Partner with ")? + "Partner with ".len()..];
    // The name runs to its reminder text or the end of the line.
    let end = [rest.find(" ("), rest.find('\n')].into_iter().flatten().min().unwrap_or(rest.len());
    let name = rest[..end].trim();
    (!name.is_empty()).then(|| name.to_string())
}

impl Pairing {
    /// What the second card is called on the page.
    pub fn noun(&self) -> &'static str {
        match self {
            Pairing::Background => "Background",
            Pairing::Doctor => "Doctor",
            Pairing::Companion => "companion",
            _ => "partner",
        }
    }

    /// One line on what this commander can pair with.
    pub fn about(&self, commander: &str) -> String {
        match self {
            Pairing::Partner => format!("{commander} has Partner: it can lead the deck with any other commander that has Partner."),
            Pairing::PartnerWith(name) => format!("{commander} has Partner with {name}: the two can lead the deck together."),
            Pairing::PartnerGroup(g) => format!("{commander} has Partner—{g}: it can lead the deck with another {g} commander."),
            Pairing::Background => {
                format!("{commander} can choose a Background: a Background enchantment as a second commander.")
            }
            Pairing::Doctor => format!("{commander} is a Doctor's companion: it can lead the deck with a Time Lord Doctor."),
            Pairing::Companion => format!("{commander} is a Doctor: it can lead the deck with a Doctor's companion."),
        }
    }

    /// The Scryfall search for the cards this commander may pair with, most
    /// played first. (Plain Partner leaves out the Partner— groups, which
    /// Scryfall also calls Partner.)
    pub fn query(&self, commander: &str) -> String {
        let me = commander.replace('"', "");
        let others = format!("is:commander legal:commander -!\"{me}\"");
        match self {
            Pairing::Partner => format!("{others} keyword:partner -keyword:\"partner with\" -o:\"partner—\""),
            Pairing::PartnerWith(name) => format!("legal:commander !\"{}\"", name.replace('"', "")),
            Pairing::PartnerGroup(g) => format!("{others} o:\"partner—{}\"", g.replace('"', "")),
            Pairing::Background => "t:background legal:commander".to_string(),
            Pairing::Doctor => format!("{others} t:\"time lord\" t:doctor"),
            Pairing::Companion => format!("{others} keyword:\"doctor's companion\""),
        }
    }
}

/// The cards `commander` may pair with (at most one page: 175, more than
/// there are of any kind on 2026-12-04: 76 Partners, 30 Backgrounds, 27
/// companions), checked against its rules once more.
pub async fn candidates(commander: &str, pairing: &Pairing) -> Result<Vec<Card>, String> {
    let mut cards = scryfall::search(&pairing.query(commander)).await?.data;
    cards.retain(|c| allows(pairing, c));
    Ok(cards)
}

/// Whether a card is a Background (it goes second on EDHREC's pair pages).
pub fn is_background(type_line: Option<&str>) -> bool {
    type_line.is_some_and(|t| t.contains("Background"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(name: &str, keywords: &[&str], text: &str) -> Card {
        serde_json::from_value(serde_json::json!({
            "id": "x", "name": name, "keywords": keywords, "oracle_text": text
        }))
        .unwrap()
    }

    #[test]
    fn kinds_of_pairing() {
        let pir = card(
            "Pir, Imaginative Rascal",
            &["Partner with", "Partner"],
            "Partner with Toothy, Imaginary Friend (When this creature enters, target player may put Toothy into \
             their hand from their library, then shuffle.)\nIf one or more counters would be put on a permanent…",
        );
        assert_eq!(pairing(&pir), Some(Pairing::PartnerWith("Toothy, Imaginary Friend".into())));
        let tymna = card("Tymna the Weaver", &["Lifelink", "Partner"], "Lifelink\nAt the beginning of…\nPartner");
        assert_eq!(pairing(&tymna), Some(Pairing::Partner));
        let wilson = card("Wilson, Refined Grizzly", &["Reach", "Trample", "Ward"], "Choose a Background (You can…)");
        assert_eq!(pairing(&wilson), Some(Pairing::Background));
        assert_eq!(pairing(&card("Atraxa, Praetors' Voice", &["Flying", "Proliferate"], "Flying")), None);
        // Partner with at the end of the text, with no reminder.
        assert_eq!(partner_with_name("Flying\nPartner with Rowan Kenrith").as_deref(), Some("Rowan Kenrith"));

        // Scryfall calls these plain Partner too: the text says which group.
        let wernog = card(
            "Wernog, Rider's Chaplain",
            &["Investigate", "Partner"],
            "When Wernog… investigate X times.\nPartner—Friends forever (You can have two commanders if both have this ability.)",
        );
        assert_eq!(pairing(&wernog), Some(Pairing::PartnerGroup("Friends forever".into())));
        assert!(!allows(&Pairing::Partner, &wernog), "not a partner for Thrasios");
        assert!(!allows(&pairing(&wernog).unwrap(), &tymna), "nor Tymna for it");
        let donatello = card("Donatello, the Brains", &["Partner"], "…\nPartner—Character select (You can…)");
        assert!(!allows(&pairing(&wernog).unwrap(), &donatello), "another group");
        assert!(allows(&Pairing::Partner, &tymna));

        let mut barbara = card("Barbara Wright", &["History Teacher", "Doctor's companion"], "Doctor's companion (You can…)");
        barbara.type_line = Some("Legendary Creature — Human Advisor".into());
        assert_eq!(pairing(&barbara), Some(Pairing::Doctor));
        let mut doctor = card("The Second Doctor", &["How Civil of You"], "Players have no maximum hand size.");
        doctor.type_line = Some("Legendary Creature — Time Lord Doctor".into());
        assert_eq!(pairing(&doctor), Some(Pairing::Companion));
        assert!(allows(&Pairing::Doctor, &doctor) && allows(&Pairing::Companion, &barbara));
        assert!(!allows(&Pairing::Doctor, &barbara), "a companion needs a Doctor, not another companion");
        assert_eq!(role(doctor.type_line.as_deref()), "Doctor");
    }

    #[test]
    fn candidate_searches() {
        let q = Pairing::Partner.query("Tymna the Weaver");
        assert!(q.contains("-!\"Tymna the Weaver\"") && q.contains("-o:\"partner—\""), "{q}");
        assert_eq!(Pairing::PartnerWith("Toothy, Imaginary Friend".into()).query("Pir"), "legal:commander !\"Toothy, Imaginary Friend\"");
        assert!(Pairing::PartnerGroup("Survivors".into()).query("X").ends_with("o:\"partner—Survivors\""));
        assert!(is_background(Some("Legendary Enchantment — Background")));
        assert!(!is_background(Some("Legendary Creature — Bear Warrior")));
    }

    /// Hits Scryfall: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_candidates() {
        let partners = scryfall::block(candidates("Tymna the Weaver", &Pairing::Partner)).unwrap();
        assert!(partners.iter().any(|c| c.name == "Thrasios, Triton Hero"));
        assert!(partners.iter().all(|c| c.name != "Tymna the Weaver" && !c.keywords.iter().any(|k| k == "Partner with")));
        let toothy = scryfall::block(candidates("Pir", &Pairing::PartnerWith("Toothy, Imaginary Friend".into()))).unwrap();
        assert_eq!(toothy.len(), 1);
        assert!(partners.iter().all(|c| partner_group(&c.rules_text()).is_none()), "no Friends forever and the like");
        let backgrounds = scryfall::block(candidates("Wilson", &Pairing::Background)).unwrap();
        assert!(backgrounds.len() >= 25 && backgrounds.iter().all(|c| is_background(c.type_line.as_deref())));
        let friends = scryfall::block(candidates("Wernog, Rider's Chaplain", &Pairing::PartnerGroup("Friends forever".into()))).unwrap();
        assert!(friends.len() >= 5 && friends.iter().all(|c| c.name != "Wernog, Rider's Chaplain"), "{friends:?}");
        let doctors = scryfall::block(candidates("Barbara Wright", &Pairing::Doctor)).unwrap();
        let companions = scryfall::block(candidates("The Second Doctor", &Pairing::Companion)).unwrap();
        assert!(doctors.len() >= 10 && companions.len() >= 10);
        println!(
            "{} partners, {} backgrounds, {} friends forever, {} Doctors, {} companions",
            partners.len(),
            backgrounds.len(),
            friends.len(),
            doctors.len(),
            companions.len()
        );
    }
}
