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
    /// Commander pages' side panels; `taglinks` is the commander's themes.
    /// Left as JSON: other pages' panels have other shapes, and a mismatch
    /// there mustn't break reading their card lists.
    #[serde(default)]
    panels: serde_json::Value,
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
    /// The page it links to, on lists of themes: "/tags/tokens".
    #[serde(default)]
    pub url: String,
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
#[cfg(test)]
pub async fn commander_lists(name: &str) -> Result<Option<Vec<CardList>>, String> {
    Ok(commander_page(name, None).await?.map(|p| p.lists))
}

/// A commander's EDHREC page: its card lists, and the themes its decks are
/// sorted into.
#[derive(Debug, Clone)]
pub struct CommanderPage {
    pub lists: Vec<CardList>,
    /// Most decks first (76 for Syr Konrad on 2026-12-04, from 440 decks
    /// down to 1).
    pub themes: Vec<Theme>,
}

/// The commander's page, or with `theme` (a theme's slug, "self-mill") the
/// page for just that theme's decks: the same lists, from those decks only.
/// Both carry the commander's full list of themes. `Ok(None)` when EDHREC has
/// no such page.
pub async fn commander_page(name: &str, theme: Option<&str>) -> Result<Option<CommanderPage>, String> {
    page_at(&slug(name), theme).await
}

/// The page at `commanders/<page>`, or `None` if EDHREC has none or it
/// lists no cards. EDHREC answers some names with
/// `{"redirect": "/commanders/<its page>"}` instead (a pair named in the
/// other order, checked 2026-12-04), which is followed, once.
async fn page_at(page: &str, theme: Option<&str>) -> Result<Option<CommanderPage>, String> {
    let url = |path: &str| match theme {
        Some(t) => format!("https://json.edhrec.com/pages{path}/{t}.json"),
        None => format!("https://json.edhrec.com/pages{path}.json"),
    };
    let Some(mut json) = net::get_json::<serde_json::Value>(&url(&format!("/commanders/{page}"))).await? else {
        return Ok(None);
    };
    if let Some(to) = json.get("redirect").and_then(|r| r.as_str()).map(str::to_string) {
        let Some(again) = net::get_json::<serde_json::Value>(&url(&to)).await? else { return Ok(None) };
        json = again;
    }
    let Ok(page) = serde_json::from_value::<Page>(json) else { return Ok(None) };
    let lists = page.container.json_dict.cardlists;
    if lists.is_empty() {
        return Ok(None);
    }
    Ok(Some(CommanderPage { themes: taglinks(&page.panels), lists }))
}

/// The two ways a pair's page could be named, EDHREC's own first: two
/// partners' names in alphabetical order ("thrasios-triton-hero-tymna-the-
/// weaver"), a commander and its Background commander first
/// ("wilson-refined-grizzly-raised-by-giants"). Checked 2026-12-04. The
/// other order redirects to it, so it's only a fallback.
pub fn pair_pages(commander: &str, partner: &str, background: bool) -> [String; 2] {
    let (a, b) = (slug(commander), slug(partner));
    if background || a <= b {
        [format!("{a}-{b}"), format!("{b}-{a}")]
    } else {
        [format!("{b}-{a}"), format!("{a}-{b}")]
    }
}

/// A deck's EDHREC page: with a partner (`background`: it's a Background),
/// the pair's own page, from the decks that play those two together; failing
/// that, or without one, the commander's own.
pub async fn page_for(
    commander: &str,
    partner: Option<(&str, bool)>,
    theme: Option<&str>,
) -> Result<Option<CommanderPage>, String> {
    if let Some((p, background)) = partner {
        for page in pair_pages(commander, p, background) {
            if let Some(found) = page_at(&page, theme).await? {
                return Ok(Some(found));
            }
        }
    }
    commander_page(commander, theme).await
}

/// `panels.taglinks`: `{"value": "Self-Mill", "slug": "self-mill", "count": 194}`.
fn taglinks(panels: &serde_json::Value) -> Vec<Theme> {
    let Some(list) = panels.get("taglinks").and_then(|t| t.as_array()) else { return Vec::new() };
    let mut themes: Vec<Theme> = list
        .iter()
        .filter_map(|t| {
            Some(Theme {
                name: t.get("value")?.as_str()?.to_string(),
                slug: t.get("slug")?.as_str()?.to_string(),
                decks: t.get("count").and_then(|c| c.as_u64()).unwrap_or(0) as u32,
            })
        })
        .collect();
    themes.sort_by_key(|t| std::cmp::Reverse(t.decks));
    themes
}

/// A deck theme EDHREC tracks ("Tokens", "+1/+1 Counters", "Aristocrats").
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub name: String,
    /// Its page name: "tokens", "plus-1-plus-1-counters".
    pub slug: String,
    /// How many decks EDHREC has with it.
    pub decks: u32,
}

/// Every theme, most decks first (421 on 2026-11-29). One request, ~80 KB.
pub async fn themes() -> Result<Vec<Theme>, String> {
    let page = net::get_json::<Page>("https://json.edhrec.com/pages/tags.json")
        .await?
        .ok_or("EDHREC has no list of themes")?;
    let list = page.container.json_dict.cardlists.into_iter().next().map(|l| l.cardviews).unwrap_or_default();
    Ok(list
        .into_iter()
        .filter_map(|cv| {
            let slug = cv.url.strip_prefix("/tags/")?.to_string();
            Some(Theme { name: cv.name, slug, decks: cv.num_decks })
        })
        .collect())
}

/// EDHREC's name for a colour identity ("golgari", "mono-green",
/// "witch-maw", "colorless"), from its letters in any order. All 32 checked
/// on theme pages, 2026-11-29.
pub fn colour_slug(letters: &str) -> &'static str {
    let has = |c: char| letters.contains(c);
    let key: String = "WUBRG".chars().filter(|c| has(*c)).collect();
    match key.as_str() {
        "" => "colorless",
        "W" => "mono-white",
        "U" => "mono-blue",
        "B" => "mono-black",
        "R" => "mono-red",
        "G" => "mono-green",
        "WU" => "azorius",
        "UB" => "dimir",
        "BR" => "rakdos",
        "RG" => "gruul",
        "WG" => "selesnya",
        "WB" => "orzhov",
        "UR" => "izzet",
        "BG" => "golgari",
        "WR" => "boros",
        "UG" => "simic",
        "WUB" => "esper",
        "UBR" => "grixis",
        "BRG" => "jund",
        "WRG" => "naya",
        "WUG" => "bant",
        "WBG" => "abzan",
        "URG" => "temur",
        "WBR" => "mardu",
        "WUR" => "jeskai",
        "UBG" => "sultai",
        "WUBR" => "yore-tiller",
        "UBRG" => "glint-eye",
        "WBRG" => "dune-brood",
        "WURG" => "ink-treader",
        "WUBG" => "witch-maw",
        _ => "five-color",
    }
}

/// The commanders EDHREC lists for a theme (its top commanders, then new
/// ones; about 30), in one colour identity or across all. Names only.
pub async fn theme_commanders(theme: &str, colours: Option<&str>) -> Result<Vec<String>, String> {
    let url = match colours {
        Some(c) => format!("https://json.edhrec.com/pages/tags/{theme}/{c}.json"),
        None => format!("https://json.edhrec.com/pages/tags/{theme}.json"),
    };
    let Some(page) = net::get_json::<Page>(&url).await? else { return Ok(Vec::new()) };
    let mut names: Vec<String> = Vec::new();
    for list in page.container.json_dict.cardlists.iter().filter(|l| l.header.contains("Commanders")) {
        for cv in &list.cardviews {
            if !names.contains(&cv.name) {
                names.push(cv.name.clone());
            }
        }
    }
    Ok(names)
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

    #[test]
    fn colour_slugs() {
        use super::colour_slug;
        assert_eq!(colour_slug("BG"), "golgari");
        assert_eq!(colour_slug("GB"), "golgari", "any order");
        assert_eq!(colour_slug(""), "colorless");
        assert_eq!(colour_slug("G"), "mono-green");
        assert_eq!(colour_slug("WUBG"), "witch-maw");
        assert_eq!(colour_slug("WUBRG"), "five-color");
    }

    /// Hits EDHREC: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_themes() {
        use super::{theme_commanders, themes};
        let all = crate::scryfall::block(themes()).unwrap();
        assert!(all.len() > 300, "{}", all.len());
        assert_eq!(all[0].slug, "tokens");
        let golgari = crate::scryfall::block(theme_commanders("tokens", Some("golgari"))).unwrap();
        assert!(golgari.len() >= 10, "{golgari:?}");
        let any = crate::scryfall::block(theme_commanders("aristocrats", None)).unwrap();
        assert!(any.len() >= 20, "{any:?}");
    }

    #[test]
    fn pair_page_names() {
        use super::pair_pages;
        let [first, _] = pair_pages("Tymna the Weaver", "Thrasios, Triton Hero", false);
        assert_eq!(first, "thrasios-triton-hero-tymna-the-weaver", "partners: alphabetical");
        let [first, second] = pair_pages("Wilson, Refined Grizzly", "Raised by Giants", true);
        assert_eq!(first, "wilson-refined-grizzly-raised-by-giants", "a Background goes second");
        assert_eq!(second, "raised-by-giants-wilson-refined-grizzly");
    }

    /// Hits EDHREC: `cargo test -- --ignored`. Both kinds of pair have a
    /// page, whichever commander was picked first.
    #[test]
    #[ignore]
    fn live_pair_pages() {
        for (a, b, bg) in [
            ("Tymna the Weaver", "Thrasios, Triton Hero", false),
            ("Pir, Imaginative Rascal", "Toothy, Imaginary Friend", false),
            ("Wilson, Refined Grizzly", "Raised by Giants", true),
        ] {
            // Both orders reach the page: EDHREC's own, and the other by its
            // redirect. A theme of the pair's has a page in EDHREC's order
            // (the other order's theme pages don't redirect, 2026-12-04).
            let [first, second] = super::pair_pages(a, b, bg);
            let pair = crate::scryfall::block(super::page_at(&first, None)).unwrap().expect(&first);
            let other = crate::scryfall::block(super::page_at(&second, None)).unwrap().expect(&second);
            assert_eq!(pair.lists.len(), other.lists.len());
            let theme = &pair.themes[0].slug;
            let themed = crate::scryfall::block(super::page_at(&first, Some(theme))).unwrap();
            assert!(themed.is_some(), "{first}/{theme}");
            println!("{first}: {} lists, {} themes", pair.lists.len(), pair.themes.len());
        }
    }

    #[test]
    fn reads_a_commanders_themes() {
        let panels = serde_json::json!({ "taglinks": [
            { "value": "Reanimator", "slug": "reanimator", "count": 345 },
            { "value": "Mill", "slug": "mill", "count": 440 },
            { "slug": "broken" },
        ]});
        let themes = super::taglinks(&panels);
        assert_eq!(themes.len(), 2, "one without a name is skipped");
        assert_eq!((themes[0].slug.as_str(), themes[0].decks), ("mill", 440), "most decks first");
        assert!(super::taglinks(&serde_json::Value::Null).is_empty());
    }

    /// Hits EDHREC: `cargo test -- --ignored`. A theme's page for a commander
    /// has its own lists and the same themes.
    #[test]
    #[ignore]
    fn live_commander_theme() {
        let all = crate::scryfall::block(super::commander_page("Syr Konrad, the Grim", None)).unwrap().unwrap();
        let mill = crate::scryfall::block(super::commander_page("Syr Konrad, the Grim", Some("self-mill"))).unwrap().unwrap();
        assert!(all.themes.len() > 20, "{} themes", all.themes.len());
        assert_eq!(all.themes.len(), mill.themes.len());
        let top = |p: &super::CommanderPage| p.lists.iter().find(|l| l.header == "Top Cards").map(|l| l.cardviews[0].name.clone());
        println!("themes {}: top card {:?}, self-mill's {:?}", all.themes.len(), top(&all), top(&mill));
        assert!(mill.lists.iter().map(|l| l.cardviews.len()).sum::<usize>() > 50);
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
