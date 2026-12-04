//! The Share window: the deck as text or a file other sites can import.
//!
//! - Moxfield CSV: Moxfield's own collection CSV columns (Count, Name,
//!   Edition, Collector Number, Foil, ...). Foil is "foil", "etched" or empty.
//! - Moxfield text: one card a line, `1 Sol Ring (CMM) 410`, with `*F*` for
//!   foil and `*E*` for etched, the format its Bulk Edit box takes.
//! - Archidekt: `1x Sol Ring (cmm) 410 [Ramp]`, the commander tagged
//!   `[Commander{top}]` so Archidekt puts it in the command zone.
//! - Plain list: `1 Sol Ring`, which nearly every deck site, EDHREC and chat
//!   understand.
//! - Share link: the whole deck packed into a mtgjim.com/edh/ address, so a
//!   friend opens it straight into the builder (see `importer`).
//! - Deck image: every card's picture in one JPEG (see `deckimage`).
//! - TCGplayer Mass Entry, Card Kingdom's Deck Builder, Mana Pool's mass
//!   entry: `1 Sol Ring`, for buying the deck; basics left out by default
//!   since most people have them.
//!
//! Each card is written at the printing and finish picked for it; a card
//! whose printing isn't known yet is written by name only. Basics have no
//! printing in the app, so they're always by name.

use crate::deck::Deck;
use crate::deckimage::{self, Made};
use crate::scryfall::Card;
use eframe::egui::{self, RichText};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    MoxfieldCsv,
    MoxfieldText,
    Archidekt,
    Plain,
    Link,
    Image,
    TcgPlayer,
    CardKingdom,
    ManaPool,
}

impl Format {
    /// The window's rows: deck sites, sharing with friends, buying.
    pub const ROWS: [(&'static str, &'static [Format]); 3] = [
        ("Deck sites", &[Format::MoxfieldCsv, Format::MoxfieldText, Format::Archidekt, Format::Plain]),
        ("Friends", &[Format::Link, Format::Image]),
        ("Buy it", &[Format::TcgPlayer, Format::CardKingdom, Format::ManaPool]),
    ];

    pub fn label(self) -> &'static str {
        match self {
            Format::MoxfieldCsv => "Moxfield CSV",
            Format::MoxfieldText => "Moxfield text",
            Format::Archidekt => "Archidekt",
            Format::Plain => "Plain list",
            Format::Link => "Share link",
            Format::Image => "Deck image",
            Format::TcgPlayer => "TCGplayer",
            Format::CardKingdom => "Card Kingdom",
            Format::ManaPool => "Mana Pool",
        }
    }

    fn explain(self) -> &'static str {
        match self {
            Format::MoxfieldCsv => {
                "A .csv file in Moxfield's format, with each card's set, number and foil. \
                 Upload it in Moxfield's import."
            }
            Format::MoxfieldText => {
                "Paste into Moxfield's Bulk Edit (or a new deck's import box). Keeps set, number and foil. \
                 The commander is the first line (its partner or Background the second): in Bulk Edit, move \
                 them to the Commanders board."
            }
            Format::Archidekt => {
                "Paste into Archidekt's import. Keeps set, number, foil, and each card's template \
                 category; the commander (and any partner or Background) lands in the command zone."
            }
            Format::Plain => "Card names only, commander first. Works almost anywhere: EDHREC, TappedOut, MTGGoldfish, chat.",
            Format::Link => {
                "A link that opens this deck in the web version (mtgjim.com/edh), commander, printings, \
                 foils and basics included. Nothing is uploaded: the deck is in the link itself."
            }
            Format::Image => {
                "One picture of every card, ten across, commander first, for posting in Discord. \
                 Takes 10-15 s to download the card images."
            }
            Format::TcgPlayer => {
                "Opens TCGplayer's Mass Entry with the deck filled in, to add to your cart; \
                 it picks the cheapest printing of each card."
            }
            Format::CardKingdom => {
                "Paste into Card Kingdom's Deck Builder (cardkingdom.com/builder), then Add Items to Cart."
            }
            Format::ManaPool => "Opens Mana Pool with the deck ready to add to your cart.",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Format::MoxfieldCsv => "csv",
            Format::Image => "jpg",
            _ => "txt",
        }
    }

    /// Whether "Leave out basic lands" starts ticked.
    pub fn skip_basics_by_default(self) -> bool {
        matches!(self, Format::TcgPlayer | Format::CardKingdom | Format::ManaPool)
    }

    /// The link and the picture always hold the whole deck.
    fn has_basics_option(self) -> bool {
        !matches!(self, Format::Link | Format::Image)
    }
}

/// One line's worth: everything any format needs about a card.
struct Line {
    count: u32,
    name: String,
    set: Option<String>,
    number: Option<String>,
    /// "foil" or "etched"; `None` for non-foil.
    finish: Option<&'static str>,
    /// Archidekt category.
    category: String,
}

fn lines(deck: &Deck, commander: &Card, skip_basics: bool) -> Vec<Line> {
    let mut out = vec![Line {
        count: 1,
        name: commander.name.clone(),
        set: Some(commander.set.clone()),
        number: Some(commander.collector_number.clone()),
        finish: None,
        category: "Commander{top}".into(),
    }];
    // A partner or Background: the second line, in the command zone too.
    if let Some(p) = &deck.partner {
        out.push(Line {
            count: 1,
            name: p.name.clone(),
            set: p.set.clone(),
            number: p.collector_number.clone(),
            finish: None,
            category: "Commander{top}".into(),
        });
    }
    for (_, cards) in deck.grouped() {
        for c in cards {
            let category = match crate::template::primary(c.roles.as_ref()) {
                _ if c.is_land() => "Land",
                Some(cat) => cat.label(),
                None => c.group(),
            };
            out.push(Line {
                count: 1,
                name: c.name.clone(),
                set: c.set.clone(),
                number: c.collector_number.clone(),
                finish: match c.finish() {
                    "foil" => Some("foil"),
                    "etched" => Some("etched"),
                    _ => None,
                },
                category: category.into(),
            });
        }
    }
    if !skip_basics {
        for (name, n) in &deck.basics {
            out.push(Line { count: *n, name: name.clone(), set: None, number: None, finish: None, category: "Land".into() });
        }
    }
    out
}

/// A CSV field, quoted when it holds a comma, quote or line break.
fn csv(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

pub fn render(format: Format, deck: &Deck, commander: &Card, skip_basics: bool) -> String {
    let ls = lines(deck, commander, skip_basics);
    let mut out = String::new();
    match format {
        Format::MoxfieldCsv => {
            out.push_str(
                "Count,Tradelist Count,Name,Edition,Condition,Language,Foil,Tags,Last Modified,\
                 Collector Number,Alter,Proxy,Purchase Price\n",
            );
            for l in &ls {
                let row = [
                    l.count.to_string(),
                    "0".into(),
                    csv(&l.name),
                    l.set.as_deref().unwrap_or("").to_lowercase(),
                    "Near Mint".into(),
                    "English".into(),
                    l.finish.unwrap_or("").into(),
                    String::new(),
                    String::new(),
                    csv(l.number.as_deref().unwrap_or("")),
                    "False".into(),
                    "False".into(),
                    String::new(),
                ];
                out.push_str(&row.join(","));
                out.push('\n');
            }
        }
        Format::MoxfieldText | Format::Archidekt => {
            let archidekt = format == Format::Archidekt;
            for l in &ls {
                out.push_str(&l.count.to_string());
                if archidekt {
                    out.push('x');
                }
                out.push(' ');
                out.push_str(&l.name);
                if let Some(set) = &l.set {
                    let set = if archidekt { set.to_lowercase() } else { set.to_uppercase() };
                    out.push_str(&format!(" ({set})"));
                    if let Some(n) = &l.number {
                        out.push_str(&format!(" {n}"));
                    }
                }
                match l.finish {
                    Some("foil") => out.push_str(" *F*"),
                    Some("etched") => out.push_str(" *E*"),
                    _ => {}
                }
                if archidekt {
                    out.push_str(&format!(" [{}]", l.category));
                }
                out.push('\n');
            }
        }
        Format::Link => out = crate::importer::share_link(deck),
        Format::Image => {}
        Format::Plain | Format::TcgPlayer | Format::CardKingdom | Format::ManaPool => {
            for l in &ls {
                out.push_str(&format!("{} {}\n", l.count, l.name));
            }
        }
    }
    out
}

/// A link that opens the list in the store's cart, for the buying formats
/// that take one (James, 2026-12-03). Card Kingdom has no such link.
/// - Mana Pool: `manapool.com/add-deck?deck=` + the list in base64, the
///   link its own API hands out (`buy_url` in its OpenAPI spec's
///   deckCreateResponse, read 2026-12-02).
/// - TCGplayer: Mass Entry with the list in `c`, lines joined by `||`.
pub fn cart_url(format: Format, text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    match format {
        Format::ManaPool => {
            Some(format!("https://manapool.com/add-deck?deck={}", urlencoding::encode(&base64(lines.join("\n").as_bytes()))))
        }
        Format::TcgPlayer => {
            Some(format!("https://www.tcgplayer.com/massentry?productline=Magic&c={}", urlencoding::encode(&lines.join("||"))))
        }
        _ => None,
    }
}

/// Standard base64 with padding (not the share link's URL-safe kind).
fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// "atraxa-praetors-voice-moxfield.csv"
pub fn file_name(format: Format, commander: &str) -> String {
    let mut slug = String::new();
    for ch in commander.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    let kind = match format {
        Format::MoxfieldCsv | Format::MoxfieldText => "moxfield",
        Format::Archidekt => "archidekt",
        Format::Plain | Format::Link => "list",
        Format::Image => "deck",
        Format::TcgPlayer => "tcgplayer",
        Format::CardKingdom => "cardkingdom",
        Format::ManaPool => "manapool",
    };
    format!("{slug}-{kind}.{}", format.extension())
}

/// Saves the text as a file: a download in the browser, the Downloads
/// folder on the desktop. Returns what to tell the user.
pub fn save(name: &str, bytes: &[u8]) -> Result<String, String> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).ok_or("no home folder")?;
        let dir = std::path::PathBuf::from(home).join("Downloads");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(name);
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        Ok(format!("Saved to {}", path.display()))
    }
    #[cfg(target_arch = "wasm32")]
    {
        use eframe::wasm_bindgen::JsCast;
        let fail = |e: eframe::wasm_bindgen::JsValue| format!("{e:?}");
        let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
        let props = web_sys::BlobPropertyBag::new();
        props.set_type(match name.rsplit('.').next() {
            Some("csv") => "text/csv",
            Some("jpg") => "image/jpeg",
            _ => "text/plain",
        });
        let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &props).map_err(fail)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(fail)?;
        let document = web_sys::window().and_then(|w| w.document()).ok_or("no document")?;
        let a: web_sys::HtmlAnchorElement = document.create_element("a").map_err(fail)?.dyn_into().map_err(|_| "no link")?;
        a.set_href(&url);
        a.set_download(name);
        a.click();
        let _ = web_sys::Url::revoke_object_url(&url);
        Ok(format!("Downloaded {name}"))
    }
}

/// The window's state, kept between frames.
pub struct State {
    pub format: Format,
    pub skip_basics: bool,
    /// What happened on the last Copy / Save.
    pub status: Option<Result<String, String>>,
    /// The deck picture: being made (images fetched so far, of how many),
    /// and where the background task leaves the result.
    image_progress: Option<(Arc<AtomicUsize>, usize)>,
    image_slot: Arc<Mutex<Option<Result<Made, String>>>>,
    image: Option<Result<Made, String>>,
}

impl Default for State {
    fn default() -> Self {
        State {
            format: Format::MoxfieldCsv,
            skip_basics: false,
            status: None,
            image_progress: None,
            image_slot: Arc::default(),
            image: None,
        }
    }
}

impl State {
    /// Forgets a picture made for another deck or before a change.
    pub fn deck_changed(&mut self) {
        if self.image_progress.is_none() {
            self.image = None;
        }
    }
}

pub fn show(ui: &mut egui::Ui, state: &mut State, deck: &Deck, commander: &Card) {
    egui::Grid::new("share-formats").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        for (row, formats) in Format::ROWS {
            ui.label(RichText::new(row).strong());
            ui.horizontal_wrapped(|ui| {
                for &f in formats {
                    if ui.selectable_label(state.format == f, f.label()).clicked() && state.format != f {
                        state.format = f;
                        state.skip_basics = f.skip_basics_by_default();
                        state.status = None;
                    }
                }
            });
            ui.end_row();
        }
    });
    ui.add_space(4.0);
    ui.label(RichText::new(state.format.explain()).weak());
    if state.format == Format::Image {
        image_panel(ui, state, deck, commander);
        return;
    }
    if state.format.has_basics_option() && ui.checkbox(&mut state.skip_basics, "Leave out basic lands").changed() {
        state.status = None;
    }

    let text = render(state.format, deck, commander, state.skip_basics);
    let name = file_name(state.format, &commander.name);
    if let Some(url) = cart_url(state.format, &text) {
        let store = state.format.label();
        let button = egui::Button::new(
            RichText::new(format!("🛒 Open a cart on {store}")).size(16.0).strong().color(egui::Color32::WHITE),
        )
        .fill(crate::theme::step(6))
        .rounding(6.0);
        let hint = format!("Opens {store} in a new tab with this list ready to add to your cart");
        if ui.add(button).on_hover_text(hint).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
        ui.label(RichText::new("Or copy the list below and paste it in yourself.").weak());
    }
    ui.horizontal(|ui| {
        if ui.button("📋 Copy").clicked() {
            ui.ctx().copy_text(text.clone());
            state.status = Some(Ok("Copied".into()));
        }
        if state.format != Format::Link && ui.button("💾 Save file").on_hover_text(&name).clicked() {
            state.status = Some(save(&name, text.as_bytes()));
        }
        match &state.status {
            Some(Ok(m)) => {
                ui.colored_label(crate::theme::good(), m);
            }
            Some(Err(e)) => {
                ui.colored_label(crate::theme::error(), format!("Couldn't save: {e}"));
            }
            None => {}
        }
    });
    let unknown = deck.cards.iter().filter(|c| c.set.is_none()).count();
    if unknown > 0 && matches!(state.format, Format::MoxfieldCsv | Format::MoxfieldText | Format::Archidekt) {
        ui.label(
            RichText::new(format!("{unknown} card(s) are still being looked up, so they're listed by name only for now."))
                .weak(),
        );
    }
    if state.format == Format::Link {
        ui.label(RichText::new(format!("{} characters.", text.len())).weak());
    }
    ui.separator();
    let mut preview = text.as_str();
    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
        ui.add(egui::TextEdit::multiline(&mut preview).code_editor().desired_width(f32::INFINITY));
    });
}

/// Deck image: make it (in the background), then save it.
fn image_panel(ui: &mut egui::Ui, state: &mut State, deck: &Deck, commander: &Card) {
    // Collect a finished picture.
    if let Some(made) = state.image_slot.lock().ok().and_then(|mut s| s.take()) {
        state.image = Some(made);
        state.image_progress = None;
    }
    if let Some((done, total)) = &state.image_progress {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!("Fetching card images: {} of {total}…", done.load(Ordering::Relaxed)));
        });
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        return;
    }
    let urls = deckimage::tiles(deck, commander);
    let label = if state.image.is_some() { "Make it again" } else { "Make deck image" };
    let mut make = false;
    ui.horizontal(|ui| {
        make = ui.button(format!("🖼 {label}")).on_hover_text(format!("{} card images", urls.len())).clicked();
        if let Some(Ok(made)) = &state.image {
            let name = file_name(Format::Image, &commander.name);
            if ui.button("💾 Save image").on_hover_text(&name).clicked() {
                state.status = Some(save(&name, &made.jpeg));
            }
        }
    });
    match &state.image {
        Some(Ok(made)) => {
            let mb = made.jpeg.len() as f32 / 1_048_576.0;
            let mut line = format!("Ready: {mb:.1} MB JPEG.");
            if made.missing > 0 {
                line.push_str(&format!(" {} card image(s) couldn't be fetched and are blank.", made.missing));
            }
            ui.label(line);
        }
        Some(Err(e)) => {
            ui.colored_label(crate::theme::error(), format!("Couldn't make the picture: {e}"));
        }
        None => {}
    }
    match &state.status {
        Some(Ok(m)) => {
            ui.colored_label(crate::theme::good(), m);
        }
        Some(Err(e)) => {
            ui.colored_label(crate::theme::error(), format!("Couldn't save: {e}"));
        }
        None => {}
    }
    if make {
        let done = Arc::new(AtomicUsize::new(0));
        state.image_progress = Some((done.clone(), urls.len()));
        state.image = None;
        state.status = None;
        let (slot, ctx) = (state.image_slot.clone(), ui.ctx().clone());
        crate::net::spawn(async move {
            let made = deckimage::make(urls, done).await;
            if let Ok(mut s) = slot.lock() {
                *s = Some(made);
            }
            ctx.request_repaint();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commander() -> Card {
        serde_json::from_value(serde_json::json!({
            "id": "c", "name": "Atraxa, Praetors' Voice", "type_line": "Legendary Creature",
            "set": "c16", "collector_number": "28"
        }))
        .unwrap()
    }

    fn deck() -> Deck {
        let mut d = Deck::new("c", "Atraxa, Praetors' Voice");
        d.add("sr", "Sol Ring", Some("Artifact".into()));
        d.set_printing("Sol Ring", "sr", "cmm", "410", &["nonfoil".into(), "foil".into()]);
        d.set_finish("Sol Ring", "foil");
        d.set_roles("Sol Ring", vec!["ramp".into()]);
        d.add("x", "Not Looked Up", None);
        d.change_basic("Forest", 3);
        d
    }

    #[test]
    fn moxfield_text() {
        let t = render(Format::MoxfieldText, &deck(), &commander(), false);
        assert_eq!(t, "1 Atraxa, Praetors' Voice (C16) 28\n1 Sol Ring (CMM) 410 *F*\n1 Not Looked Up\n3 Forest\n");
    }

    #[test]
    fn archidekt_marks_commander_and_categories() {
        let t = render(Format::Archidekt, &deck(), &commander(), false);
        let lines: Vec<&str> = t.lines().collect();
        assert_eq!(lines[0], "1x Atraxa, Praetors' Voice (c16) 28 [Commander{top}]");
        assert_eq!(lines[1], "1x Sol Ring (cmm) 410 *F* [Ramp]");
    }

    #[test]
    fn csv_quotes_commas_and_has_moxfield_headers() {
        let t = render(Format::MoxfieldCsv, &deck(), &commander(), true);
        let lines: Vec<&str> = t.lines().collect();
        assert!(lines[0].starts_with("Count,Tradelist Count,Name,Edition,"));
        assert_eq!(lines[1], "1,0,\"Atraxa, Praetors' Voice\",c16,Near Mint,English,,,,28,False,False,");
        assert_eq!(lines[2], "1,0,Sol Ring,cmm,Near Mint,English,foil,,,410,False,False,");
        assert_eq!(lines.len(), 4, "basics left out");
        // Every row has as many fields as the header (no stray commas).
        let cols = lines[0].split(',').count();
        assert!(lines[2..].iter().all(|l| l.split(',').count() == cols));
    }

    /// Mana Pool's own example `buy_url` decodes to this list.
    #[test]
    fn cart_links() {
        let list = "1 Fireball\n1 Lightning Bolt\n7 Forest\n";
        assert_eq!(
            cart_url(Format::ManaPool, list).unwrap(),
            "https://manapool.com/add-deck?deck=MSBGaXJlYmFsbAoxIExpZ2h0bmluZyBCb2x0CjcgRm9yZXN0"
        );
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(
            cart_url(Format::TcgPlayer, "1 Sol Ring\n1 Lim-Dûl's Vault\n").unwrap(),
            "https://www.tcgplayer.com/massentry?productline=Magic&c=1%20Sol%20Ring%7C%7C1%20Lim-D%C3%BBl%27s%20Vault"
        );
        assert_eq!(cart_url(Format::CardKingdom, list), None);
    }

    #[test]
    fn plain_and_tcgplayer() {
        assert_eq!(
            render(Format::TcgPlayer, &deck(), &commander(), true),
            "1 Atraxa, Praetors' Voice\n1 Sol Ring\n1 Not Looked Up\n"
        );
        assert!(render(Format::Plain, &deck(), &commander(), false).ends_with("3 Forest\n"));
    }

    #[test]
    fn file_names() {
        assert_eq!(file_name(Format::MoxfieldCsv, "Atraxa, Praetors' Voice"), "atraxa-praetors-voice-moxfield.csv");
        assert_eq!(file_name(Format::TcgPlayer, "Lim-Dûl the Necromancer"), "lim-d-l-the-necromancer-tcgplayer.txt");
    }
}
