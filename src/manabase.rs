//! The Mana base window: tick lands into the deck by section.
//!
//! - Any-colour lands: Command Tower, Exotic Orchard, City of Brass and the
//!   like (offered to commanders of two or more colours, where "any colour"
//!   means something), and the creature-type lands Three Tree City, Cavern of
//!   Souls, Path of Ancestry... (offered to every commander). Each with a
//!   short note on what it does.
//! - Triomes: the ten three-colour lands from Ikoria and Streets of New
//!   Capenna, offered when all three colours fit the commander. The section
//!   is left out entirely for a commander with fewer than three colours.
//! - Shock lands: offered when both colours fit the commander. Left out
//!   entirely for a mono-colour or colourless commander.
//! - The other two-colour cycles, by the same rule: the original dual lands
//!   (as their Revised printings), Battlebond (bond) lands, fast lands, slow
//!   lands, check lands, battle (tango) lands and Verges.
//! - Fetch lands: offered when either colour they fetch is one of the
//!   commander's, so mono-green gets all four that find a Forest. (A fetch
//!   land has no colour identity of its own, so it is legal in any deck;
//!   this is about being useful, not legal.)
//! - Utility lands: EDHREC's ten most played for this commander.
//! - Mana rocks: the 20 most played in the commander's colours (not lands,
//!   but this is where the deck's mana is planned).
//!
//! With the Budget switch on, every section shows only cards under $1 (the
//! same rule as the Cards page); rocks and utility lands are then the most
//! played ones that are under $1, so the lists stay full where they can.
//!
//! Each box shows whether that land is in the deck; ticking adds it, unticking
//! removes it. Each card's price is beside it. The fixed lists are looked up on Scryfall in one request the
//! first time the window opens, for their pictures, types and colours.
//! All 115 names checked against Scryfall on 2026-11-29 (the cycles with
//! Scryfall's `is:dual`, `is:bondland`, `is:fastland`, ... and the Verges by
//! name).

use crate::deck::{self, Deck};
use crate::edhrec::{CardList, CardView};
use crate::scryfall::{self, Card};
use eframe::egui::{self, RichText};

pub const TRIOMES: [&str; 10] = [
    // Ikoria: Lair of Behemoths
    "Ketria Triome",
    "Indatha Triome",
    "Raugrin Triome",
    "Savai Triome",
    "Zagoth Triome",
    // Streets of New Capenna
    "Spara's Headquarters",
    "Raffine's Tower",
    "Xander's Lounge",
    "Ziatora's Proving Ground",
    "Jetmir's Garden",
];

pub const SHOCKS: [&str; 10] = [
    "Hallowed Fountain",
    "Watery Grave",
    "Blood Crypt",
    "Stomping Ground",
    "Temple Garden",
    "Godless Shrine",
    "Steam Vents",
    "Overgrown Tomb",
    "Sacred Foundry",
    "Breeding Pool",
];

/// The other two-colour land cycles, each shown like the shock lands: (section
/// title, what one is called, when it enters untapped, the ten lands).
pub const DUALS: [(&str, &str, &str, [&str; 10]); 7] = [
    (
        "Original dual lands",
        "original dual land",
        "Two basic land types, always untapped, no drawback (Revised prices shown).",
        ORIGINAL_DUALS,
    ),
    (
        "Battlebond lands",
        "Battlebond land",
        "Enter untapped if you have two or more opponents: always, in Commander.",
        [
            "Sea of Clouds",
            "Morphic Pool",
            "Luxury Suite",
            "Spire Garden",
            "Bountiful Promenade",
            "Vault of Champions",
            "Training Center",
            "Undergrowth Stadium",
            "Spectator Seating",
            "Rejuvenating Springs",
        ],
    ),
    (
        "Fast lands",
        "fast land",
        "Enter untapped if you control two or fewer other lands: best early.",
        [
            "Seachrome Coast",
            "Darkslick Shores",
            "Blackcleave Cliffs",
            "Copperline Gorge",
            "Razorverge Thicket",
            "Concealed Courtyard",
            "Spirebluff Canal",
            "Blooming Marsh",
            "Inspiring Vantage",
            "Botanical Sanctum",
        ],
    ),
    (
        "Slow lands",
        "slow land",
        "Enter untapped if you control two or more other lands: tapped early on.",
        [
            "Deserted Beach",
            "Shipwreck Marsh",
            "Haunted Ridge",
            "Rockfall Vale",
            "Overgrown Farmland",
            "Shattered Sanctum",
            "Stormcarved Coast",
            "Deathcap Glade",
            "Sundown Pass",
            "Dreamroot Cascade",
        ],
    ),
    (
        "Check lands",
        "check land",
        "Enter untapped if you control a land of either of their basic types.",
        [
            "Glacial Fortress",
            "Drowned Catacomb",
            "Dragonskull Summit",
            "Rootbound Crag",
            "Sunpetal Grove",
            "Isolated Chapel",
            "Sulfur Falls",
            "Woodland Cemetery",
            "Clifftop Retreat",
            "Hinterland Harbor",
        ],
    ),
    (
        "Battle lands (tango lands)",
        "battle land",
        "Two basic land types; enter untapped if you control two or more basic lands.",
        [
            "Prairie Stream",
            "Sunken Hollow",
            "Smoldering Marsh",
            "Cinder Glade",
            "Canopy Vista",
            "Eclipsed Steppe",
            "Scorched Geyser",
            "Vernal Fen",
            "Radiant Summit",
            "Sodden Verdure",
        ],
    ),
    (
        "Verge lands",
        "Verge",
        "Always untapped; the second colour only if you control one of two basic types.",
        [
            "Floodfarm Verge",
            "Gloomlake Verge",
            "Blazemire Verge",
            "Thornspire Verge",
            "Hushwood Verge",
            "Bleachbone Verge",
            "Riverpyre Verge",
            "Wastewood Verge",
            "Sunbillow Verge",
            "Willowrush Verge",
        ],
    ),
];

/// Alpha's ten, never reprinted on paper since Revised. Looked up as the
/// Revised printing: by name alone Scryfall gives the MTGO-only Vintage
/// Masters one, which has no paper price (Revised is also the cheapest
/// paper printing: Tundra $719 against Unlimited's $1,201 on 2026-11-29).
pub const ORIGINAL_DUALS: [&str; 10] = [
    "Tundra",
    "Underground Sea",
    "Badlands",
    "Taiga",
    "Savannah",
    "Scrubland",
    "Volcanic Island",
    "Bayou",
    "Plateau",
    "Tropical Island",
];

/// Each fetch land with the two colours of the basic land types it finds.
/// Lands that make any colour (or many): name, a short note, and whether it
/// needs a commander of two or more colours to be worth playing.
pub const ANY_COLOUR: [(&str, &str, bool); 15] = [
    ("Command Tower", "any colour in your commander's", true),
    ("Exotic Orchard", "a colour an opponent's lands could make", true),
    ("Path of Ancestry", "your commander's colours; scry on a creature of its type", true),
    ("Three Tree City", "as many of one colour as your creatures of a chosen type", false),
    ("Cavern of Souls", "any colour for creatures of a type, which can't be countered", false),
    ("Plaza of Heroes", "any colour for legendary spells", false),
    ("Unclaimed Territory", "any colour for creatures of a chosen type", false),
    ("Secluded Courtyard", "any colour for creatures of a type, or their abilities", false),
    ("City of Brass", "any colour, 1 damage each time", true),
    ("Mana Confluence", "any colour, 1 life each time", true),
    ("Forbidden Orchard", "any colour; an opponent gets a 1/1 Spirit", true),
    ("Spire of Industry", "any colour for 1 life, if you control an artifact", true),
    ("Ancient Ziggurat", "any colour, for creature spells only", true),
    ("Grand Coliseum", "enters tapped; any colour, 1 damage each time", true),
    ("Tarnished Citadel", "any colour, 3 damage each time", true),
];

pub const FETCHES: [(&str, [&str; 2]); 10] = [
    ("Flooded Strand", ["W", "U"]),
    ("Polluted Delta", ["U", "B"]),
    ("Bloodstained Mire", ["B", "R"]),
    ("Wooded Foothills", ["R", "G"]),
    ("Windswept Heath", ["G", "W"]),
    ("Marsh Flats", ["W", "B"]),
    ("Scalding Tarn", ["U", "R"]),
    ("Verdant Catacombs", ["B", "G"]),
    ("Arid Mesa", ["R", "W"]),
    ("Misty Rainforest", ["G", "U"]),
];

/// One of the fixed land types, for a list with no commander (the Card
/// list's Lands window): every land, whatever its colours.
pub struct LandType {
    pub title: &'static str,
    pub about: &'static str,
    /// Each land, with a short note on what it does where there is one.
    pub lands: Vec<(&'static str, Option<&'static str>)>,
}

/// The fixed land types in the Mana base window's order: any-colour,
/// triomes, shocks, the other two-colour cycles, fetches. (Pathways and
/// MDFCs come from a search; utility lands and rocks need a commander.)
pub fn land_types() -> Vec<LandType> {
    let plain = |names: &[&'static str]| names.iter().map(|n| (*n, None)).collect();
    let mut out = vec![
        LandType {
            title: "Any-colour lands",
            about: "Lands that make any colour, or several, and the creature-type lands.",
            lands: ANY_COLOUR.iter().map(|(n, note, _)| (*n, Some(*note))).collect(),
        },
        LandType { title: "Triomes", about: "Three basic land types; enter tapped; cycling.", lands: plain(&TRIOMES) },
        LandType { title: "Shock lands", about: "Enter untapped if you pay 2 life.", lands: plain(&SHOCKS) },
    ];
    out.extend(DUALS.iter().map(|(title, _, about, names)| LandType { title, about, lands: plain(names) }));
    out.push(LandType {
        title: "Fetch lands",
        about: "Pay 1 life, sacrifice: find a land of either basic type.",
        lands: FETCHES.iter().map(|(n, _)| (*n, None)).collect(),
    });
    out
}

const UTILITY_LIST: &str = "Utility Lands";
const UTILITY_COUNT: usize = 10;

pub enum Lands {
    NotLoaded,
    Loading,
    Loaded(Vec<Card>),
    Failed(String),
}

/// Each card's price by Scryfall id, as the deck panel would price it
/// (non-foil, at the chosen store); `None` if it isn't known.
pub type Price<'a> = &'a dyn Fn(&str) -> Option<f32>;

/// The Budget switch, when it's on: which cards may be shown (by Scryfall
/// id), and the line saying so.
pub struct Budget<'a> {
    pub keep: &'a dyn Fn(&str) -> bool,
    pub note: String,
}

pub enum Edit {
    Add { id: String, name: String, type_line: Option<String> },
    Remove(String),
    /// "Try again" after the Scryfall lookup failed.
    Reload,
    /// "Try again" after the MDFC search failed.
    ReloadMdfcs,
    /// "Try again" after the mana rock search failed.
    ReloadRocks,
    /// The land slider moved.
    LandTarget(u32),
    /// The "Fill the rest with basics automatically" box.
    AutoBasics(bool),
    /// Done: on to the next step, Build your deck.
    Done,
}

/// All 115 fixed lands from Scryfall, 75 per request (its limit): two requests.
pub async fn load() -> Result<Vec<Card>, String> {
    let identifiers: Vec<serde_json::Value> = ANY_COLOUR
        .iter()
        .map(|(name, _, _)| *name)
        .chain(TRIOMES.iter().copied())
        .chain(SHOCKS.iter().copied())
        .chain(DUALS.iter().flat_map(|d| d.3.iter()).copied())
        .chain(FETCHES.iter().map(|(name, _)| *name))
        .map(|name| {
            if ORIGINAL_DUALS.contains(&name) {
                serde_json::json!({ "name": name, "set": "3ed" })
            } else {
                serde_json::json!({ "name": name })
            }
        })
        .collect();
    let mut cards = Vec::new();
    for chunk in identifiers.chunks(75) {
        cards.extend(scryfall::collection(chunk.to_vec()).await?);
    }
    Ok(cards)
}

/// Modal double-faced cards with a land side (spell // land, and the
/// land // land Pathways) inside the commander's colour identity, most played
/// first. 60 exist as of 2026-11-29, well under one search page.
pub fn mdfc_query(identity: &[String]) -> String {
    let ci = if identity.is_empty() { "c".to_string() } else { identity.concat() };
    format!("is:mdfc t:land legal:commander id<={ci}")
}

pub async fn load_mdfcs(identity: &[String]) -> Result<Vec<Card>, String> {
    scryfall::search(&mdfc_query(identity)).await.map(|p| p.data)
}

/// The land search: any Commander-legal land in the commander's colours whose
/// name contains `text`, most played first. Quotes are dropped from `text`,
/// since it goes inside `name:"…"`.
pub fn land_query(identity: &[String], text: &str) -> String {
    let ci = if identity.is_empty() { "c".to_string() } else { identity.concat() };
    format!("t:land legal:commander id<={ci} name:\"{}\"", text.replace('"', ""))
}

pub async fn find_lands(identity: &[String], text: &str) -> Result<Vec<Card>, String> {
    scryfall::search(&land_query(identity, text)).await.map(|p| p.data)
}

/// Lands the search shows at most, of every one Scryfall finds.
const FOUND_COUNT: usize = 30;

/// What narrows the window's lists: the land search (lower case, trimmed)
/// and the Budget switch.
struct Filter {
    text: String,
    budget: bool,
}

impl Filter {
    /// Something is typed in the search.
    fn on(&self) -> bool {
        !self.text.is_empty()
    }

    fn hit(&self, name: &str) -> bool {
        !self.on() || name.to_lowercase().contains(&self.text)
    }

    /// A land type with nothing to show is left out entirely, header and
    /// all: while searching, or with Budget on (James, 2026-12-01: "nothing
    /// should be populated for land types that are out of budget, not even
    /// headers").
    fn hides(&self, items: &[Item]) -> bool {
        (self.on() || self.budget) && !items.iter().any(|i| self.hit(&i.name))
    }
}

const ROCK_COUNT: usize = 20;

/// Mana rocks inside the commander's colour identity, most played first
/// (Scryfall's `order=edhrec`, across all Commander decks in those colours,
/// not just this commander's). Scryfall Tagger's `mana-rock` tag also covers
/// sacrifice altars (Ashnod's, Phyrexian), which aren't what anyone means by
/// a rock, so they're left out. Checked 2026-11-29: about 190 for mono-green.
pub fn rocks_query(identity: &[String]) -> String {
    let ci = if identity.is_empty() { "c".to_string() } else { identity.concat() };
    format!("otag:mana-rock -otag:sacrifice-outlet t:artifact legal:commander id<={ci}")
}

/// Every rock in the colours, most played first (one page, about 190): the
/// window shows the first `ROCK_COUNT` that pass the Budget switch.
pub async fn load_rocks(identity: &[String]) -> Result<Vec<Card>, String> {
    scryfall::search(&rocks_query(identity)).await.map(|p| p.data)
}

/// The front face's card types: "Instant", "Creature", "Land".
fn front_types(type_line: &str) -> &str {
    let front = type_line.split(" // ").next().unwrap_or(type_line);
    front.split(" — ").next().unwrap_or(front).trim()
}

/// A land on both sides (the Pathways): its own section, apart from the
/// spell // land MDFCs (James, 2026-12-03), and counted as a land.
pub(crate) fn is_pathway(type_line: &str) -> bool {
    front_types(type_line) == "Land"
}

/// What a spell // land MDFC's front is: "Instant / land".
pub(crate) fn front_kind(type_line: &str) -> String {
    format!("{} / land", front_types(type_line))
}

/// "Sea Gate Restoration" for "Sea Gate Restoration // Sea Gate, Reborn":
/// the whole name doesn't fit a row (and once widened the window).
pub(crate) fn front_name(name: &str) -> &str {
    name.split(" // ").next().unwrap_or(name)
}

/// Every colour of the card is one of the commander's.
pub fn fits(card_identity: &[String], commander: &[String]) -> bool {
    card_identity.iter().all(|c| commander.contains(c))
}

/// Whether a section of lands with `colours` colours each can hold anything
/// for this commander; if not, the section isn't shown at all.
fn can_fit(colours: usize, commander: &[String]) -> bool {
    commander.len() >= colours
}

/// At least one of the fetch land's colours is one of the commander's.
pub fn fetch_fits(colours: &[&str; 2], commander: &[String]) -> bool {
    colours.iter().any(|c| commander.iter().any(|x| x == c))
}

/// EDHREC's utility lands for this commander that `keep` allows (the
/// Budget switch), most played first.
pub fn top_utility(lists: &[CardList], keep: &dyn Fn(&str) -> bool) -> Vec<CardView> {
    let mut lands: Vec<CardView> = lists
        .iter()
        .find(|l| l.header == UTILITY_LIST)
        .map(|l| l.cardviews.iter().filter(|cv| keep(&cv.id)).cloned().collect())
        .unwrap_or_default();
    lands.sort_by_key(|c| std::cmp::Reverse(c.num_decks));
    lands.truncate(UTILITY_COUNT);
    lands
}

struct Item {
    id: String,
    name: String,
    type_line: Option<String>,
    image: String,
    detail: Option<String>,
}

impl Item {
    fn from_card(c: &Card) -> Self {
        Item { id: c.id.clone(), name: c.name.clone(), type_line: c.type_line.clone(), image: c.image_url(), detail: None }
    }
}

/// The cards named in `names`, in that order, that pass `keep`.
fn pick(cards: &[Card], names: &[&str], keep: impl Fn(&Card) -> bool) -> Vec<Item> {
    names
        .iter()
        .filter_map(|n| cards.iter().find(|c| c.name == *n))
        .filter(|c| keep(c))
        .map(Item::from_card)
        .collect()
}

/// The window's contents. `utility` is `None` while EDHREC's data isn't
/// available for this commander (still loading, or no page).
pub fn show(
    ui: &mut egui::Ui,
    deck: &Deck,
    identity: &[String],
    lands: &Lands,
    mdfcs: &Lands,
    rocks: &Lands,
    utility: Option<&[CardView]>,
    budget: Option<Budget>,
    price: Price,
    find_text: &mut String,
    found: &Lands,
) -> Vec<Edit> {
    let mut edits = Vec::new();
    let keep = |id: &str| budget.as_ref().is_none_or(|b| (b.keep)(id));
    land_target(ui, deck, identity, &mut edits);
    if let Some(b) = &budget {
        ui.label(RichText::new(&b.note).color(crate::theme::info()));
    }
    ui.separator();
    ui.horizontal(|ui| {
        let clear = !find_text.is_empty();
        let width = ui.available_width() - if clear { 34.0 } else { 0.0 };
        crate::touch_keyboard::note(ui.add(
            egui::TextEdit::singleline(find_text).hint_text("🔍 Find a land by name").desired_width(width),
        ));
        if clear && ui.button("×").on_hover_text("Clear the search").clicked() {
            find_text.clear();
        }
    });
    let find = Filter { text: find_text.trim().to_lowercase(), budget: budget.is_some() };
    // Done, pinned under the lists: laid out before them so it keeps its
    // place at the bottom of the window while they scroll.
    egui::TopBottomPanel::bottom("mana-base-done")
        .frame(egui::Frame::none())
        .show_separator_line(true)
        .show_inside(ui, |ui| {
            ui.add_space(6.0);
            let green = crate::theme::step(6);
            let text = RichText::new("✔ Done  ›  Build your deck").size(17.0).strong().color(egui::Color32::WHITE);
            let button = egui::Button::new(text)
                .fill(green)
                .stroke(egui::Stroke::new(2.0_f32, crate::theme::mix(green, egui::Color32::WHITE, 0.45)))
                .rounding(8.0)
                .min_size(egui::vec2(ui.available_width(), 38.0));
            if ui.add(button).on_hover_text("Close Mana base and open step 5, Build your deck").clicked() {
                edits.push(Edit::Done);
            }
            ui.add_space(2.0);
        });
    // The lands already in the deck, so ticking one shows where it went:
    // beside the lists when there's room, folded above them on a phone.
    if ui.available_width() >= 520.0 {
        egui::SidePanel::right("mana-base-added")
            .frame(egui::Frame::none().inner_margin(egui::Margin { left: 8.0, ..Default::default() }))
            .resizable(false)
            .exact_width(200.0)
            .show_inside(ui, |ui| {
                ui.strong(added_title(deck));
                egui::ScrollArea::vertical()
                    .id_salt("mana-base-added")
                    .scroll_bar_visibility(NO_BAR)
                    .show(ui, |ui| added(ui, deck, &mut edits));
            });
    } else {
        egui::CollapsingHeader::new(added_title(deck)).id_salt("mana-base-added").show(ui, |ui| {
            egui::ScrollArea::vertical().max_height(160.0).scroll_bar_visibility(NO_BAR).show(ui, |ui| added(ui, deck, &mut edits))
        });
    }
    egui::ScrollArea::vertical().scroll_bar_visibility(NO_BAR).show(ui, |ui| {
        if find.on() {
            found_lands(ui, deck, &mut edits, found, &keep, price);
            ui.separator();
            ui.label(RichText::new("In the lists below:").weak());
        }
        match lands {
            Lands::NotLoaded | Lands::Loading => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Looking up lands on Scryfall…");
                });
            }
            Lands::Failed(e) => {
                ui.colored_label(crate::theme::error(), format!("Couldn't look up lands: {e}"));
                if ui.button("Try again").clicked() {
                    edits.push(Edit::Reload);
                }
            }
            Lands::Loaded(cards) => {
                let any_names: Vec<&str> =
                    ANY_COLOUR.iter().filter(|(_, _, multi)| !multi || can_fit(2, identity)).map(|(n, _, _)| *n).collect();
                let any: Vec<Item> = pick(cards, &any_names, |_| true)
                    .into_iter()
                    .filter(|i| keep(&i.id))
                    .map(|i| {
                        let note = ANY_COLOUR.iter().find(|(n, _, _)| *n == i.name).map(|(_, note, _)| note.to_string());
                        Item { detail: note, ..i }
                    })
                    .collect();
                let about = if can_fit(2, identity) {
                    "Lands that make any colour, or several."
                } else {
                    "Creature-type and legendary lands (the any-colour ones need a commander of two or more colours)."
                };
                section(ui, deck, &mut edits, &find, "Any-colour lands", about, &any, None, "", price);
                if can_fit(3, identity) {
                    let fit = pick(cards, &TRIOMES, |c| fits(&c.color_identity, identity));
                    let note = if fit.is_empty() {
                        "None fit: a triome needs all three of its colours in your commander's.".to_string()
                    } else {
                        String::new()
                    };
                    let triomes: Vec<Item> = fit.into_iter().filter(|i| keep(&i.id)).collect();
                    section(ui, deck, &mut edits, &find, "Triomes", "", &triomes, Some("Add all triomes"), &note, price);
                }
                if can_fit(2, identity) {
                    let fit = pick(cards, &SHOCKS, |c| fits(&c.color_identity, identity));
                    let note = if fit.is_empty() {
                        "None fit: a shock land needs both of its colours in your commander's.".to_string()
                    } else {
                        String::new()
                    };
                    let shocks: Vec<Item> = fit.into_iter().filter(|i| keep(&i.id)).collect();
                    let about = "Enter untapped if you pay 2 life.";
                    section(ui, deck, &mut edits, &find, "Shock lands", about, &shocks, Some("Add all shock lands"), &note, price);
                    for (title, noun, about, names) in &DUALS {
                        let fit = pick(cards, names, |c| fits(&c.color_identity, identity));
                        let note = if fit.is_empty() {
                            format!("None fit: a {noun} needs both of its colours in your commander's.")
                        } else {
                            String::new()
                        };
                        let items: Vec<Item> = fit.into_iter().filter(|i| keep(&i.id)).collect();
                        let all = format!("Add all {}", title.split(" (").next().unwrap_or(title).to_lowercase());
                        section(ui, deck, &mut edits, &find, title, about, &items, Some(&all), &note, price);
                    }
                }
                let fetch_names: Vec<&str> =
                    FETCHES.iter().filter(|(_, cols)| fetch_fits(cols, identity)).map(|(n, _)| *n).collect();
                let fit = pick(cards, &fetch_names, |_| true);
                let note = if fit.is_empty() {
                    "None fit: a colourless commander has no colour for a fetch land to find.".to_string()
                } else {
                    String::new()
                };
                let fetches: Vec<Item> = fit.into_iter().filter(|i| keep(&i.id)).collect();
                section(ui, deck, &mut edits, &find, "Fetch lands", "", &fetches, Some("Add all fetch lands"), &note, price);
            }
        }

        // Pathways and MDFCs come from one search, so they load together.
        match mdfcs {
            Lands::NotLoaded | Lands::Loading => {
                ui.strong("Pathways and MDFCs");
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Finding Pathways and MDFCs in your colours…");
                });
                ui.add_space(10.0);
            }
            Lands::Failed(e) => {
                ui.strong("Pathways and MDFCs");
                ui.colored_label(crate::theme::error(), format!("Couldn't find Pathways and MDFCs: {e}"));
                if ui.button("Try again").clicked() {
                    edits.push(Edit::ReloadMdfcs);
                }
                ui.add_space(10.0);
            }
            Lands::Loaded(cards) => {
                let (paths, spells): (Vec<&Card>, Vec<&Card>) = cards
                    .iter()
                    .filter(|c| keep(&c.id))
                    .partition(|c| c.type_line.as_deref().is_some_and(is_pathway));
                let paths: Vec<Item> = paths.into_iter().map(Item::from_card).collect();
                let spells: Vec<Item> = spells
                    .into_iter()
                    .map(|c| Item { detail: c.type_line.as_deref().map(front_kind), ..Item::from_card(c) })
                    .collect();
                let about = "A land on both sides: choose its colour as you play it. Counted as lands. Most played first.";
                let none = "None fit: every Pathway has two colours, both needed in your commander's.";
                section(ui, deck, &mut edits, &find, "Pathways", about, &paths, None, none, price);
                let about = "A spell on the front, a land on the back. Not counted as lands, since you'll often \
                             cast the spell. Most played first.";
                let none = "None fit: every MDFC with a land side has a colour.";
                section(ui, deck, &mut edits, &find, "MDFCs", about, &spells, None, none, price);
            }
        }

        match utility {
            None => {
                ui.strong("Utility lands");
                ui.label(RichText::new("EDHREC has no data for this commander, so there's no utility land list.").weak());
                ui.add_space(10.0);
            }
            // Budget already took out the ones over it (`top_utility`).
            Some([]) if budget.is_some() || find.on() => {}
            Some([]) => {
                ui.strong("Utility lands");
                ui.label(RichText::new("EDHREC lists no utility lands for this commander.").weak());
                ui.add_space(10.0);
            }
            Some(top) => {
                let items: Vec<Item> = top
                    .iter()
                    .map(|cv| Item {
                        id: cv.id.clone(),
                        name: cv.name.clone(),
                        // Some utility lands are also creatures or artifacts:
                        // let Scryfall say which.
                        type_line: None,
                        image: scryfall::image_url_for_id(&cv.id),
                        detail: Some(format!("in {:.0}% of decks", cv.inclusion() * 100.0)),
                    })
                    .collect();
                let about = format!("The top {} for this commander on EDHREC.", items.len());
                section(ui, deck, &mut edits, &find, "Utility lands", &about, &items, None, "", price);
            }
        }

        match rocks {
            Lands::NotLoaded | Lands::Loading => {
                ui.strong("Mana rocks");
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Finding mana rocks in your colours…");
                });
            }
            Lands::Failed(e) => {
                ui.strong("Mana rocks");
                ui.colored_label(crate::theme::error(), format!("Couldn't find mana rocks: {e}"));
                if ui.button("Try again").clicked() {
                    edits.push(Edit::ReloadRocks);
                }
            }
            Lands::Loaded(cards) => {
                let items: Vec<Item> =
                    cards.iter().filter(|c| keep(&c.id)).take(ROCK_COUNT).map(Item::from_card).collect();
                let about = format!(
                    "The top {} for your colours: most played across all Commander decks that can use them, \
                     not just this commander's.",
                    items.len()
                );
                section(ui, deck, &mut edits, &find, "Mana rocks", &about, &items, None, "", price);
            }
        }
    });
    edits
}

/// The window's scroll areas show no bar (James, 2026-12-03); the wheel, a
/// drag or a swipe still scrolls them.
pub(crate) const NO_BAR: egui::scroll_area::ScrollBarVisibility = egui::scroll_area::ScrollBarVisibility::AlwaysHidden;

/// The total-lands slider, how far the deck is from it, and the fill button.
fn land_target(ui: &mut egui::Ui, deck: &Deck, identity: &[String], edits: &mut Vec<Edit>) {
    let mut target = deck.land_target();
    ui.horizontal(|ui| {
        ui.strong("Total lands");
        let slider = egui::Slider::new(&mut target, deck::LAND_TARGET_MIN..=deck::LAND_TARGET_MAX);
        if ui.add(slider).changed() {
            edits.push(Edit::LandTarget(target));
        }
    });

    let have = deck.land_count();
    let mut status = match have.cmp(&target) {
        std::cmp::Ordering::Less => format!("Lands in deck: {have} of {target}, {} to go", target - have),
        std::cmp::Ordering::Equal => format!("Lands in deck: {have} of {target}, done"),
        std::cmp::Ordering::Greater => format!("Lands in deck: {have} of {target}, {} over", have - target),
    };
    let spell_lands = deck.spell_land_count();
    if spell_lands > 0 {
        status.push_str(&format!(" (+{spell_lands} spell/land MDFC{})", if spell_lands == 1 { "" } else { "s" }));
    }
    ui.label(status).on_hover_text(
        "Spell/land MDFCs aren't counted as lands, since you'll often cast the spell side. \
         Pathways are lands on both sides, so they are counted.",
    );

    let mut auto = deck.auto_basics;
    let hint = format!(
        "Keeps the basics at {target} minus your other lands, split evenly across {}. \
         Turn off to set basics by hand in the deck panel.",
        deck::basics_for(identity).join(", ")
    );
    if ui.checkbox(&mut auto, "Fill the rest with basics automatically").on_hover_text(hint).changed() {
        edits.push(Edit::AutoBasics(auto));
    }
}

fn section(
    ui: &mut egui::Ui,
    deck: &Deck,
    edits: &mut Vec<Edit>,
    find: &Filter,
    title: &str,
    about: &str,
    items: &[Item],
    all_label: Option<&str>,
    empty_note: &str,
    price: Price,
) {
    // (`empty_note` explains an empty section: nothing fits, or nothing that
    // fits is under budget.)
    // While searching, only the matches; searching or on a budget, a
    // section with nothing to show isn't drawn at all.
    if find.hides(items) {
        return;
    }
    let shown: Vec<&Item> = items.iter().filter(|i| find.hit(&i.name)).collect();
    // Each land type folds: click its name to see the cards (James,
    // 2026-12-03). How many are in the deck shows on the closed header, and
    // a search opens every type with a match.
    let in_deck = items.iter().filter(|i| deck.contains(&i.name)).count();
    let header = if items.is_empty() {
        RichText::new(title).strong()
    } else if in_deck > 0 {
        RichText::new(format!("{title}   ({in_deck} of {} in deck)", items.len())).strong()
    } else {
        RichText::new(format!("{title}   ({})", items.len())).strong()
    };
    egui::CollapsingHeader::new(header).id_salt(title).open(find.on().then_some(true)).show(ui, |ui| {
        if !about.is_empty() {
            ui.label(RichText::new(about).weak());
        }
        if items.is_empty() {
            ui.label(RichText::new(empty_note).weak());
            return;
        }
        if let Some(label) = all_label.filter(|_| !find.on()) {
            let mut all = items.iter().all(|i| deck.contains(&i.name));
            if ui.checkbox(&mut all, format!("{label} ({})", items.len())).changed() {
                for i in items {
                    match (all, deck.contains(&i.name)) {
                        (true, false) => edits.push(add(i)),
                        (false, true) => edits.push(Edit::Remove(i.name.clone())),
                        _ => {}
                    }
                }
            }
        }
        rows(ui, deck, edits, &shown, price);
    });
    ui.add_space(4.0);
}

fn rows(ui: &mut egui::Ui, deck: &Deck, edits: &mut Vec<Edit>, items: &[&Item], price: Price) {
    for &i in items {
        // Wrapped, so a long row breaks onto a second line instead of
        // widening the window.
        ui.horizontal_wrapped(|ui| {
            let mut on = deck.contains(&i.name);
            let image = i.image.clone();
            let full = i.name.clone();
            let resp = ui.checkbox(&mut on, front_name(&i.name)).on_hover_ui(move |ui| {
                ui.label(&full);
                ui.add(egui::Image::new(image.as_str()).max_width(240.0));
            });
            if resp.changed() {
                edits.push(if on { add(i) } else { Edit::Remove(i.name.clone()) });
            }
            match price(&i.id) {
                Some(p) => ui.label(format!("${p:.2}")),
                None => ui.label(RichText::new("?").weak()).on_hover_text("No price known (yet)"),
            };
            if let Some(d) = &i.detail {
                ui.label(RichText::new(d).weak());
            }
        });
    }
}

/// "Lands in your deck (37 / 38)": the side list's heading.
fn added_title(deck: &Deck) -> String {
    format!("Lands in your deck ({} / {})", deck.land_count(), deck.land_target())
}

/// The deck's lands (MDFCs with a land side too), in the order added,
/// each with × to take it out; then the basics, which the land total
/// and the deck panel look after.
fn added(ui: &mut egui::Ui, deck: &Deck, edits: &mut Vec<Edit>) {
    let lands = deck.cards.iter().filter(|c| c.type_line.as_deref().is_some_and(|t| t.contains("Land")));
    let mut any = false;
    for c in lands {
        any = true;
        ui.horizontal(|ui| {
            if ui.small_button("×").on_hover_text("Take it out of the deck").clicked() {
                edits.push(Edit::Remove(c.name.clone()));
            }
            // Front face only, and cut short to the column: a whole MDFC
            // name here pushed the window wider (the bug of 2026-12-03).
            ui.add(egui::Label::new(front_name(&c.name)).truncate()).on_hover_text(&c.name);
        });
    }
    let basics: u32 = deck.basics.values().sum();
    if basics > 0 {
        let each: Vec<String> = deck.basics.iter().map(|(name, n)| format!("{name} {n}")).collect();
        ui.label(RichText::new(format!("Basics: {}", each.join(", "))).weak());
    }
    if !any && basics == 0 {
        ui.label(RichText::new("None yet: tick lands to add them.").weak());
    }
}

/// The search's own results: every land in the colours, from Scryfall.
fn found_lands(
    ui: &mut egui::Ui,
    deck: &Deck,
    edits: &mut Vec<Edit>,
    found: &Lands,
    keep: &dyn Fn(&str) -> bool,
    price: Price,
) {
    ui.strong("Every land in your colours");
    match found {
        Lands::NotLoaded | Lands::Loading => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Searching Scryfall…");
            });
        }
        Lands::Failed(e) => {
            ui.colored_label(crate::theme::error(), format!("Couldn't search: {e}"));
        }
        Lands::Loaded(cards) => {
            let items: Vec<Item> =
                cards.iter().filter(|c| keep(&c.id)).take(FOUND_COUNT).map(Item::from_card).collect();
            if items.is_empty() {
                ui.label(RichText::new("No land in your colours by that name.").weak());
            } else {
                let shown: Vec<&Item> = items.iter().collect();
                rows(ui, deck, edits, &shown, price);
                if cards.len() > FOUND_COUNT {
                    ui.label(RichText::new(format!("The {FOUND_COUNT} most played; type more to narrow it.")).weak());
                }
            }
        }
    }
}

fn add(i: &Item) -> Edit {
    Edit::Add { id: i.id.clone(), name: i.name.clone(), type_line: i.type_line.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> Vec<String> {
        s.chars().map(|c| c.to_string()).collect()
    }

    /// Hits Scryfall, so it's opt-in: `cargo test -- --ignored`.
    /// Catches a misspelt name or a change to Scryfall's collection endpoint.
    #[test]
    #[ignore]
    fn live_lands_all_found() {
        let cards = scryfall::block(load()).unwrap();
        assert_eq!(cards.len(), 115, "found: {:?}", cards.iter().map(|c| &c.name).collect::<Vec<_>>());
        let atraxa = id("WUBG");
        let n = |names: &[&str]| pick(&cards, names, |c| fits(&c.color_identity, &atraxa)).len();
        assert_eq!(n(&TRIOMES), 4, "Atraxa: Indatha, Zagoth, Spara's HQ, Raffine's Tower");
        for (name, _, _) in ANY_COLOUR {
            let c = cards.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("{name} not found"));
            assert!(c.color_identity.is_empty(), "{name} has a colour identity, so can't go in every deck");
        }
        assert_eq!(n(&SHOCKS), 6, "Atraxa: every pair of W, U, B, G");
        for (title, _, _, names) in &DUALS {
            assert_eq!(n(names), 6, "{title}: one per pair of W, U, B, G");
        }
        // The duals are the paper Revised printings, priced.
        for name in ORIGINAL_DUALS {
            let c = cards.iter().find(|c| c.name == name).unwrap();
            assert_eq!(c.set, "3ed", "{name}");
            assert!(c.prices.for_finish("nonfoil").is_some(), "{name} has no price");
        }
    }

    #[test]
    fn land_search() {
        // Quotes would end Scryfall's name:"…" early.
        assert_eq!(land_query(&id("WU"), "urza\"s"), "t:land legal:commander id<=WU name:\"urzas\"");
        assert_eq!(land_query(&[], "tower"), "t:land legal:commander id<=c name:\"tower\"");
        let find = Filter { text: "tower".into(), budget: false };
        assert!(find.hit("Command Tower") && !find.hit("Hallowed Fountain"));
        // Nothing typed: everything shows.
        assert!(Filter { text: String::new(), budget: true }.hit("Hallowed Fountain"));
    }

    #[test]
    fn empty_land_types_hidden_on_a_budget() {
        let item = |name: &str| Item {
            id: String::new(),
            name: name.into(),
            type_line: None,
            image: String::new(),
            detail: None,
        };
        let none: Vec<Item> = Vec::new();
        let plain = Filter { text: String::new(), budget: false };
        let budget = Filter { text: String::new(), budget: true };
        // Budget off: an empty type still shows (its "None fit" note).
        assert!(!plain.hides(&none));
        // Budget on: everything over budget means no header either.
        assert!(budget.hides(&none));
        assert!(!budget.hides(&[item("Command Tower")]));
        // Searching hides a type with no match, budget or not.
        let find = Filter { text: "fountain".into(), budget: false };
        assert!(find.hides(&[item("Command Tower")]));
        assert!(!find.hides(&[item("Hallowed Fountain")]));
    }

    #[test]
    fn mdfc_query_and_labels() {
        assert_eq!(mdfc_query(&id("WUBG")), "is:mdfc t:land legal:commander id<=WUBG");
        assert_eq!(mdfc_query(&[]), "is:mdfc t:land legal:commander id<=c");
        assert_eq!(front_kind("Sorcery // Land"), "Sorcery / land");
        assert_eq!(front_kind("Creature — Elf Druid // Land"), "Creature / land");
        assert!(is_pathway("Land // Land") && !is_pathway("Sorcery // Land"));
        assert_eq!(front_name("Hengegate Pathway // Mistgate Pathway"), "Hengegate Pathway");
        assert_eq!(front_name("Command Tower"), "Command Tower");
    }

    /// Hits Scryfall: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_mdfcs_fit_identity() {
        let green = scryfall::block(load_mdfcs(&id("G"))).unwrap();
        assert!(green.len() >= 8, "only {}", green.len());
        assert!(green.iter().all(|c| fits(&c.color_identity, &id("G"))));
    }

    fn card(id: &str, name: &str, type_line: &str) -> Card {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": name, "type_line": type_line, "color_identity": ["U"]
        }))
        .unwrap()
    }

    /// Lays the window out headless at its usual 640 px, with long MDFC
    /// names in the deck and in an open list, and returns its width.
    fn window_width(find: &str) -> f32 {
        let mdfcs = Lands::Loaded(vec![
            card("1", "Sea Gate Restoration // Sea Gate, Reborn", "Sorcery // Land"),
            card("2", "Agadeem's Awakening // Agadeem, the Undercrypt", "Sorcery // Land"),
            card("3", "Hengegate Pathway // Mistgate Pathway", "Land // Land"),
        ]);
        let mut deck = Deck::new("c", "Cmd");
        deck.add("1", "Sea Gate Restoration // Sea Gate, Reborn", Some("Sorcery // Land".into()));
        deck.add("2", "Agadeem's Awakening // Agadeem, the Undercrypt", Some("Sorcery // Land".into()));
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0))),
            ..Default::default()
        };
        let mut width = 0.0;
        let mut text = find.to_string();
        for _ in 0..4 {
            let _ = ctx.run(input.clone(), |ctx| {
                let r = egui::Window::new("Mana base").default_width(640.0).default_height(560.0).show(ctx, |ui| {
                    crate::theme::card_text(ui);
                    show(
                        ui,
                        &deck,
                        &id("WUBG"),
                        &Lands::Loaded(Vec::new()),
                        &mdfcs,
                        &Lands::Loaded(Vec::new()),
                        Some(&[]),
                        None,
                        &|_: &str| Some(1.25),
                        &mut text,
                        &Lands::Loaded(Vec::new()),
                    )
                });
                width = r.map(|r| r.response.rect.width()).unwrap_or_default();
            });
        }
        width
    }

    /// Adding an MDFC used to push the window wider than it was opened
    /// (James, 2026-12-03): its long "front // back" name didn't fit the
    /// 200 px list of lands in the deck, nor a row of the lists.
    #[test]
    fn long_mdfc_names_dont_widen_the_window() {
        for find in ["", "gate"] {
            let w = window_width(find);
            assert!(w <= 660.0, "window grew to {w} px (search {find:?})");
        }
    }

    #[test]
    fn rocks_query_uses_identity() {
        assert_eq!(
            rocks_query(&id("WUBG")),
            "otag:mana-rock -otag:sacrifice-outlet t:artifact legal:commander id<=WUBG"
        );
        assert!(rocks_query(&[]).ends_with("id<=c"));
    }

    /// Hits Scryfall: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_rocks_fit_identity() {
        let rocks = scryfall::block(load_rocks(&id("BG"))).unwrap();
        assert!(rocks.len() > 100, "the whole page: {}", rocks.len());
        assert_eq!(rocks[0].name, "Sol Ring");
        assert!(rocks.iter().all(|c| fits(&c.color_identity, &id("BG"))));
        // The sacrifice altars are out (Altar of the Pantheon, a real rock, stays).
        assert!(!rocks.iter().any(|c| c.name == "Ashnod's Altar" || c.name == "Phyrexian Altar"));
    }

    #[test]
    fn colour_fits() {
        assert!(fits(&id("BGU"), &id("WUBG")), "Zagoth Triome in Atraxa");
        assert!(!fits(&id("BRW"), &id("WUBG")), "Savai Triome needs red");
        assert!(fits(&id("UW"), &id("WU")));
        assert!(!fits(&id("UW"), &id("W")), "a shock land never fits a mono-colour commander");
    }

    #[test]
    fn fetches_need_one_shared_colour() {
        let strand = &FETCHES[0].1; // Flooded Strand, W/U
        assert!(fetch_fits(strand, &id("W")));
        assert!(fetch_fits(strand, &id("UR")));
        assert!(!fetch_fits(strand, &id("BRG")));
        assert!(!fetch_fits(strand, &[]), "colourless");
        // Mono-green: the four fetches that find a Forest.
        let mut green: Vec<&str> =
            FETCHES.iter().filter(|(_, c)| fetch_fits(c, &id("G"))).map(|(n, _)| *n).collect();
        green.sort();
        assert_eq!(green, ["Misty Rainforest", "Verdant Catacombs", "Windswept Heath", "Wooded Foothills"]);
    }

    #[test]
    fn sections_hidden_when_nothing_can_fit() {
        // Mono-colour: no shock lands or triomes section at all.
        assert!(!can_fit(2, &id("G")));
        assert!(!can_fit(3, &id("G")));
        assert!(!can_fit(2, &[]), "colourless");
        // Two colours: shocks, but no triomes.
        assert!(can_fit(2, &id("BG")));
        assert!(!can_fit(3, &id("BG")));
        // Three or more: both.
        assert!(can_fit(3, &id("BRG")));
        assert!(can_fit(3, &id("WUBG")));
    }

    #[test]
    fn utility_is_most_played_first_and_capped() {
        let cv = |name: &str, n: u32| CardView {
            id: name.into(),
            name: name.into(),
            synergy: 0.0,
            num_decks: n,
            potential_decks: 100,
            url: String::new(),
        };
        let lists = vec![
            CardList { header: "Lands".into(), cardviews: vec![cv("Command Tower", 99)] },
            CardList { header: UTILITY_LIST.into(), cardviews: (1..=12).map(|n| cv(&format!("L{n}"), n)).collect() },
        ];
        let top = top_utility(&lists, &|_| true);
        assert_eq!(top.len(), 10);
        assert_eq!(top[0].name, "L12");
        assert_eq!(top[9].name, "L3");
        assert!(top_utility(&lists[..1], &|_| true).is_empty());
        // Budget: the cut to 10 comes after, so the list stays full.
        let cheap = top_utility(&lists, &|id| id != "L12" && id != "L11");
        assert_eq!(cheap.len(), 10);
        assert_eq!(cheap[0].name, "L10");
        assert_eq!(cheap[9].name, "L1");
    }
}
