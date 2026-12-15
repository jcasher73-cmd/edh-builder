//! Deck stats: mana curve, average mana value, and colour distribution.
//!
//! The curve and average cover the 99's non-land cards (lands and the
//! commander left out, as most deck sites do). A spell-on-the-front MDFC is
//! counted as its spell. Colour distribution sets the coloured mana symbols in
//! those cards' costs (demand) beside the lands that make each colour
//! (supply), basics included.

use crate::deck::{Deck, BASICS};
use crate::manabase::FETCHES;
use crate::scryfall::Prices;
use eframe::egui::{self, Color32, RichText};
use std::collections::HashMap;

const COLOURS: [(&str, &str); 5] = [("W", "White"), ("U", "Blue"), ("B", "Black"), ("R", "Red"), ("G", "Green")];

/// Curve buckets: mana value 0 to 6, then 7 and up.
const BUCKETS: usize = 8;

#[derive(Debug, Default, PartialEq)]
pub struct Stats {
    pub curve: [u32; BUCKETS],
    /// Non-land cards counted in the curve.
    pub spells: u32,
    pub average: Option<f32>,
    /// Coloured symbols in costs, per colour (W U B R G).
    pub pips: [u32; 5],
    /// Lands that can make each colour (W U B R G), basics included.
    pub sources: [u32; 5],
    /// Cards still waiting for their Scryfall details.
    pub pending: u32,
    /// Game Changers in the deck, commander first if it is one.
    pub game_changers: Vec<String>,
    /// Permanent Fast Mana cards in the deck (see `PERMANENT_FAST_MANA`).
    pub fast_mana: Vec<String>,
    /// Sum of EDHREC salt scores, commander included.
    pub salt_total: f32,
    /// Cards with a salt score so far, commander included.
    pub salt_cards: u32,
    /// The five saltiest cards, saltiest first.
    pub saltiest: Vec<(String, f32)>,
    /// Cards still waiting for their salt score.
    pub salt_pending: u32,
}

/// The deck's price: each card at the printing and finish chosen for it,
/// commander included, basic lands left out.
#[derive(Debug, Default, PartialEq)]
pub struct Price {
    pub total: f32,
    /// The five most expensive cards, dearest first.
    pub dearest: Vec<(String, f32)>,
    /// Cards the store has no price for in the chosen finish.
    pub unpriced: Vec<String>,
    /// Cards whose prices haven't arrived yet.
    pub loading: u32,
}

/// One card's price from whichever store is chosen.
pub enum Lookup {
    /// Not arrived yet.
    Loading,
    /// The store has none for this printing in this finish.
    NoPrice,
    Usd(f32),
}

/// TCGplayer prices (from Scryfall) by card id: `id` is a printing, so this
/// is the chosen printing's price. Missing = still being fetched.
pub fn tcgplayer_lookup(prices: &HashMap<String, Prices>, id: &str, finish: &str) -> Lookup {
    match prices.get(id) {
        None => Lookup::Loading,
        Some(pr) => pr.for_finish(finish).map_or(Lookup::NoPrice, Lookup::Usd),
    }
}

/// `lookup(card id, finish)` gives each card's price from the chosen store.
pub fn price(deck: &Deck, lookup: impl Fn(&str, &str) -> Lookup) -> Price {
    let mut p = Price::default();
    let mut priced: Vec<(String, f32)> = Vec::new();
    let commander = (deck.commander_name.as_str(), deck.commander_id.as_str(), "nonfoil", 1);
    let partner = deck.partner.iter().map(|p| (p.name.as_str(), p.id.as_str(), "nonfoil", 1));
    let cards = deck.cards.iter().map(|c| (c.name.as_str(), c.id.as_str(), c.finish(), c.copies));
    for (name, id, finish, copies) in std::iter::once(commander).chain(partner).chain(cards) {
        match lookup(id, finish) {
            Lookup::Loading => p.loading += 1,
            Lookup::NoPrice => p.unpriced.push(name.to_string()),
            // Several copies: priced, and listed among the dearest, together.
            Lookup::Usd(usd) if copies > 1 => priced.push((format!("{name} ×{copies}"), usd * copies as f32)),
            Lookup::Usd(usd) => priced.push((name.to_string(), usd)),
        }
    }
    p.total = priced.iter().map(|(_, usd)| usd).sum();
    priced.sort_by(|a, b| b.1.total_cmp(&a.1));
    priced.truncate(5);
    p.dearest = priced;
    p
}

/// The Permanent Fast Mana Game Changers (Wizards' Commander Brackets Beta
/// Update, 2026-12-14). Scryfall's `game_changer` flag doesn't say which
/// category a card is in, so this one is kept here: Bracket 3 allows none of
/// them, Bracket 4 up to three. Sol Ring isn't one.
pub const PERMANENT_FAST_MANA: [&str; 12] = [
    "Ancient Tomb",
    "Chrome Mox",
    "Gaea's Cradle",
    "Gemstone Caverns",
    "Grim Monolith",
    "Lion's Eye Diamond",
    "Mana Vault",
    "Mishra's Workshop",
    "Mox Amber",
    "Mox Diamond",
    "Mox Opal",
    "Serra's Sanctum",
];

/// Whether `name` is on the Permanent Fast Mana list. Case is ignored.
pub fn is_fast_mana(name: &str) -> bool {
    PERMANENT_FAST_MANA.iter().any(|f| f.eq_ignore_ascii_case(name.trim()))
}

/// The lowest Commander bracket a deck's Game Changers allow, as of the
/// 2026-12-14 update: 1 (any bracket) with none, 3 (Clash) with up to three
/// and no Permanent Fast Mana, 4 (High-Power) with up to six and at most three
/// Permanent Fast Mana, 5 (Unlimited) beyond that. `fast`: Permanent Fast
/// Mana cards in the deck.
pub fn min_bracket(game_changers: usize, fast: usize) -> u8 {
    if game_changers > 6 || fast > 3 {
        5
    } else if game_changers > 3 || fast > 0 {
        4
    } else if game_changers > 0 {
        3
    } else {
        1
    }
}

/// The badge's short bracket text.
fn bracket_label(bracket: u8) -> &'static str {
    match bracket {
        1 | 2 => "any bracket",
        3 => "Bracket 3+ (Clash)",
        4 => "Bracket 4+ (High-Power)",
        _ => "Bracket 5 (Unlimited)",
    }
}

/// The Game Changer badge's colours, (background, text), by the lowest
/// bracket the deck fits: white for any, yellow for 3, orange for 4, red for
/// 5. Fixed colours rather than the scheme's, as asked (James, 2026-12-01);
/// the count and bracket are written on it too, so it doesn't rest on colour.
pub fn game_changer_colours(bracket: u8) -> (Color32, Color32) {
    match bracket {
        1 | 2 => (Color32::WHITE, Color32::from_rgb(30, 30, 30)),
        3 => (Color32::from_rgb(250, 214, 50), Color32::from_rgb(30, 30, 30)),
        4 => (Color32::from_rgb(240, 140, 30), Color32::from_rgb(30, 30, 30)),
        _ => (Color32::from_rgb(200, 40, 40), Color32::WHITE),
    }
}

/// "Game Changers: 2" on its colour, the bracket note on hover. `fast`:
/// Permanent Fast Mana cards. `pending`: cards whose Game Changer status
/// isn't looked up yet.
pub fn game_changer_badge(ui: &mut egui::Ui, n: usize, fast: usize, pending: usize) -> egui::Response {
    let bracket = min_bracket(n, fast);
    let (fill, text) = game_changer_colours(bracket);
    let fast_text = if fast > 0 { format!(" ({fast} fast mana)") } else { String::new() };
    let label = RichText::new(format!("Game Changers: {n}{fast_text}  ·  {}", bracket_label(bracket)))
        .strong()
        .color(text);
    let frame = egui::Frame::none()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0_f32, Color32::from_gray(120)))
        .rounding(6.0)
        .inner_margin(egui::Margin::symmetric(8.0, 3.0));
    let hint = if pending > 0 {
        format!("{} ({pending} card(s) still being checked)", bracket_note(n, fast))
    } else {
        bracket_note(n, fast)
    };
    frame.show(ui, |ui| ui.label(label)).response.on_hover_text(hint)
}

/// What a deck's Game Changers mean for the Commander brackets (2026-12-14):
/// none in Brackets 1-2 (Exhibition, Battlecruiser), up to three in Bracket
/// 3 (Clash) with no Permanent Fast Mana, up to six in Bracket 4 (High-Power)
/// with at most three Permanent Fast Mana, any in Bracket 5 (Unlimited).
pub fn bracket_note(game_changers: usize, fast: usize) -> String {
    match min_bracket(game_changers, fast) {
        1 | 2 => "No Game Changers: fine for any bracket, from 1 (Exhibition) and 2 (Battlecruiser) up.".into(),
        3 => "Bracket 3 (Clash) or higher: Brackets 1-2 allow no Game Changers; Bracket 3 allows up to 3, \
              none of them Permanent Fast Mana."
            .into(),
        4 if game_changers <= 3 => "Bracket 4 (High-Power) or higher: Bracket 3 allows no Permanent Fast Mana \
                                    Game Changers; Bracket 4 allows up to 3 of them."
            .into(),
        4 => "Bracket 4 (High-Power) or higher: Bracket 3 allows at most 3 Game Changers; Bracket 4 allows up \
              to 6, at most 3 of them Permanent Fast Mana."
            .into(),
        _ => format!(
            "Bracket 5 (Unlimited): Bracket 4 allows at most 6 Game Changers and 3 Permanent Fast Mana; \
             this deck has {game_changers} and {fast}."
        ),
    }
}

/// Coloured symbols in a mana cost. A hybrid symbol ({W/U}) counts for both
/// colours, a Phyrexian one ({G/P}) for its colour; generic and colourless
/// symbols aren't colours.
pub fn pips(cost: &str) -> [u32; 5] {
    let mut out = [0; 5];
    for symbol in cost.split('{').skip(1) {
        let symbol = symbol.split('}').next().unwrap_or("");
        for part in symbol.split('/') {
            if let Some(i) = COLOURS.iter().position(|(c, _)| *c == part) {
                out[i] += 1;
            }
        }
    }
    out
}

/// `commander_gc`: whether the commander itself is a Game Changer.
pub fn compute(deck: &Deck, commander_gc: bool) -> Stats {
    let mut s = Stats::default();
    let mut total_mv = 0.0;

    if commander_gc {
        s.game_changers.push(deck.commander_name.clone());
    }
    if let Some(p) = deck.partner.as_ref().filter(|p| p.game_changer) {
        s.game_changers.push(p.name.clone());
    }
    let mut salts: Vec<(String, f32)> = Vec::new();
    match deck.commander_salt {
        Some(x) => salts.push((deck.commander_name.clone(), x)),
        None => s.salt_pending += 1,
    }
    for c in &deck.cards {
        match c.salt {
            Some(x) => salts.push((c.name.clone(), x)),
            None => s.salt_pending += 1,
        }
        if c.is_game_changer() {
            s.game_changers.push(c.name.clone());
        }
        if is_fast_mana(&c.name) {
            s.fast_mana.push(c.name.clone());
        }
    }
    s.salt_cards = salts.len() as u32;
    s.salt_total = salts.iter().map(|(_, x)| x).sum();
    salts.sort_by(|a, b| b.1.total_cmp(&a.1));
    salts.truncate(5);
    s.saltiest = salts;

    for c in &deck.cards {
        let Some(mv) = c.cmc else {
            s.pending += 1;
            continue;
        };
        if c.is_land() {
            // A fetch land makes no mana itself, but finds a land that does.
            let fetched = FETCHES.iter().find(|(n, _)| *n == c.name).map(|(_, cols)| cols.to_vec());
            let makes: Vec<&str> = match &fetched {
                Some(cols) => cols.clone(),
                None => c.produced_mana.iter().map(String::as_str).collect(),
            };
            for (i, (letter, _)) in COLOURS.iter().enumerate() {
                if makes.contains(letter) {
                    s.sources[i] += c.copies;
                }
            }
        } else {
            s.spells += c.copies;
            total_mv += mv * c.copies as f32;
            s.curve[(mv.floor() as usize).min(BUCKETS - 1)] += c.copies;
            for (i, n) in pips(c.mana_cost.as_deref().unwrap_or("")).into_iter().enumerate() {
                s.pips[i] += n * c.copies;
            }
        }
    }
    for (letter, land) in BASICS {
        if let Some(i) = COLOURS.iter().position(|(c, _)| *c == letter) {
            s.sources[i] += deck.basic(land);
        }
    }
    s.average = (s.spells > 0).then(|| total_mv / s.spells as f32);
    s
}

/// The Stats window's contents. Only the commander's colours are listed.
/// What the Price section says about where its numbers come from.
pub struct PriceNote<'a> {
    pub store: &'a str,
    /// What the number means at that store.
    pub explain: &'a str,
    /// "as of" stamp, for the stores that publish one.
    pub as_of: Option<&'a str>,
    /// Shown instead of a total if the store's list couldn't be loaded.
    pub error: Option<&'a str>,
}

/// `checks`: the salt & power checks are on. Off, their sections are a
/// button instead; returns true when it's clicked.
pub fn show(
    ui: &mut egui::Ui,
    deck: &Deck,
    identity: &[String],
    commander_gc: bool,
    checks: bool,
    p: &Price,
    note: &PriceNote,
) -> bool {
    let s = compute(deck, commander_gc);
    let mut switch_on = false;

    let waiting = if checks { s.pending.max(s.salt_pending) } else { s.pending };
    if waiting > 0 && checks {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!(
                "Salt & power loading in the background for {waiting} card{}: keep working, they fill in over time.",
                if waiting == 1 { "" } else { "s" }
            ));
        });
    } else if waiting > 0 {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!("Looking up {waiting} card{} on Scryfall…", if waiting == 1 { "" } else { "s" }));
        });
    }
    egui::ScrollArea::vertical().show(ui, |ui| {
        price_section(ui, p, note);
        ui.add_space(12.0);
        sections(ui, &s, identity, checks, &mut switch_on);
    });
    switch_on
}

fn price_section(ui: &mut egui::Ui, p: &Price, note: &PriceNote) {
    ui.heading(format!("Price at {}", note.store));
    if let Some(e) = note.error {
        ui.colored_label(crate::theme::error(), format!("Couldn't load {}'s prices: {e}", note.store));
        return;
    }
    ui.label(RichText::new(format!("${:.2}", p.total)).size(28.0).strong());
    if p.loading > 0 {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!("Fetching prices for {} card{}…", p.loading, if p.loading == 1 { "" } else { "s" }));
        });
    }
    if !p.dearest.is_empty() {
        ui.strong("Most expensive");
        egui::Grid::new("dearest").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
            for (name, usd) in &p.dearest {
                ui.label(name);
                ui.label(format!("${usd:.2}"));
                ui.end_row();
            }
        });
    }
    if !p.unpriced.is_empty() {
        ui.label(format!("No price at {} (not in the total): {}", note.store, p.unpriced.join(", ")));
    }
    let as_of = note.as_of.map(|d| format!(" Price list as of {d}.")).unwrap_or_default();
    ui.label(
        RichText::new(format!(
            "Each card at the version and finish you picked, commander included, basic lands not. \
             US dollars. {}{as_of}",
            note.explain
        ))
        .weak(),
    );
}

fn sections(ui: &mut egui::Ui, s: &Stats, identity: &[String], checks: bool, switch_on: &mut bool) {

    ui.heading("Average mana value");
    match s.average {
        Some(avg) => {
            ui.label(RichText::new(format!("{avg:.2}")).size(28.0).strong());
            ui.label(RichText::new(format!("across {} non-land cards (commander not included)", s.spells)).weak());
        }
        None => {
            ui.label(RichText::new("No non-land cards yet.").weak());
        }
    }
    ui.add_space(12.0);

    ui.heading("Mana curve");
    curve_chart(ui, &s.curve);
    ui.add_space(12.0);

    ui.heading("Colours");
    ui.label(
        RichText::new("Symbols: coloured mana symbols in your spells' costs. Lands: lands that can make that colour.")
            .weak(),
    );
    let shown: Vec<(usize, &str, &str)> = COLOURS
        .iter()
        .enumerate()
        .filter(|(_, (c, _))| identity.iter().any(|x| x == c))
        .map(|(i, (c, name))| (i, *c, *name))
        .collect();
    if shown.is_empty() {
        ui.label(RichText::new("A colourless commander: no colours to show.").weak());
    } else {
        colour_grid(ui, s, &shown);
    }
    ui.add_space(12.0);

    if !checks {
        ui.heading("Salt & power");
        ui.label(
            "Game Changers (the deck's Commander bracket), the Challenge rating and EDHREC salt scores are off, so building stays fast. \
             Switch them on and they load in the background while you keep working, filling in over time.",
        );
        if ui.button("⚖ Check salt & power").clicked() {
            *switch_on = true;
        }
        return;
    }

    ui.heading("Game Changers");
    ui.label(RichText::new(s.game_changers.len().to_string()).size(28.0).strong());
    ui.label(bracket_note(s.game_changers.len(), s.fast_mana.len()));
    for name in &s.game_changers {
        if is_fast_mana(name) {
            ui.label(format!("• {name} (Permanent Fast Mana)"));
        } else {
            ui.label(format!("• {name}"));
        }
    }
    // Fast mana Scryfall doesn't flag as a Game Changer yet (the list changed
    // on 2026-12-14): still listed, since it still limits the bracket.
    for name in s.fast_mana.iter().filter(|n| !s.game_changers.contains(n)) {
        ui.label(format!("• {name} (Permanent Fast Mana)"));
    }
    ui.label(
        RichText::new(
            "Game Changers are Wizards' list of cards that limit a deck's Commander bracket (updated 2026-12-14). \
             Brackets have other rules too: no mass land denial below Bracket 5, and no two-card combos or \
             more than one extra turn below Bracket 4. This counts only Game Changers and Permanent Fast Mana.",
        )
        .weak(),
    );
    ui.add_space(12.0);

    ui.heading("Salt");
    ui.label(RichText::new(format!("{:.1}", s.salt_total)).size(28.0).strong());
    if s.salt_cards > 0 {
        ui.label(format!(
            "total across {} cards, commander included · {:.2} per card on average",
            s.salt_cards,
            s.salt_total / s.salt_cards as f32
        ));
    }
    if !s.saltiest.is_empty() {
        ui.strong("Saltiest cards");
        egui::Grid::new("saltiest").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
            for (name, salt) in &s.saltiest {
                ui.label(name);
                ui.label(format!("{salt:.2}"));
                ui.end_row();
            }
        });
    }
    ui.label(
        RichText::new(
            "EDHREC's salt score: how much players dislike playing against a card, from 0 (not at all) to 4 \
             (very), averaged from user votes. The deck's total is the sum of every card's score.",
        )
        .weak(),
    );
}

fn colour_grid(ui: &mut egui::Ui, s: &Stats, shown: &[(usize, &str, &str)]) {
    let total_pips: u32 = s.pips.iter().sum();
    egui::Grid::new("colour-stats").striped(true).num_columns(4).spacing([16.0, 6.0]).show(ui, |ui| {
        ui.label("");
        ui.strong("Symbols");
        ui.strong("");
        ui.strong("Lands");
        ui.end_row();
        for &(i, letter, name) in shown {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 5.5, crate::pip_colour(letter));
                ui.label(name);
            });
            let share = if total_pips == 0 { 0.0 } else { s.pips[i] as f32 / total_pips as f32 };
            ui.label(format!("{} ({:.0}%)", s.pips[i], share * 100.0));
            share_bar(ui, share, crate::pip_colour(letter));
            ui.label(s.sources[i].to_string());
            ui.end_row();
        }
    });
}

/// Vertical bars for mana values 0..6 and 7+, count above each bar.
fn curve_chart(ui: &mut egui::Ui, curve: &[u32; BUCKETS]) {
    let width = ui.available_width().clamp(240.0, 480.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 150.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let text = ui.visuals().text_color();
    let bar = ui.visuals().selection.bg_fill;
    let max = curve.iter().copied().max().unwrap_or(0).max(1) as f32;
    let label_h = 18.0;
    let slot = rect.width() / BUCKETS as f32;
    let chart_h = rect.height() - 2.0 * label_h;
    for (i, &n) in curve.iter().enumerate() {
        let x0 = rect.left() + i as f32 * slot + slot * 0.15;
        let x1 = x0 + slot * 0.7;
        let base = rect.bottom() - label_h;
        let h = chart_h * n as f32 / max;
        painter.rect_filled(egui::Rect::from_min_max(egui::pos2(x0, base - h), egui::pos2(x1, base)), 3.0, bar);
        let mid = (x0 + x1) / 2.0;
        let font = egui::FontId::proportional(13.0);
        if n > 0 {
            painter.text(egui::pos2(mid, base - h - 2.0), egui::Align2::CENTER_BOTTOM, n.to_string(), font.clone(), text);
        }
        let label = if i == BUCKETS - 1 { "7+".to_string() } else { i.to_string() };
        painter.text(egui::pos2(mid, rect.bottom()), egui::Align2::CENTER_BOTTOM, label, font, text);
    }
}

fn share_bar(ui: &mut egui::Ui, share: f32, colour: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(120.0, 10.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
    let mut filled = rect;
    filled.set_width(rect.width() * share.clamp(0.0, 1.0));
    painter.rect_filled(filled, 3.0, colour);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deck::{Deck, Details};

    #[test]
    fn game_changer_badge_colours() {
        let colour = |n, fast| game_changer_colours(min_bracket(n, fast)).0;
        assert_eq!(colour(0, 0), Color32::WHITE);
        for n in 1..=3 {
            assert_eq!(colour(n, 0), Color32::from_rgb(250, 214, 50), "{n}: yellow");
        }
        for n in 4..=6 {
            assert_eq!(colour(n, 0), Color32::from_rgb(240, 140, 30), "{n}: orange");
        }
        assert_eq!(colour(1, 1), Color32::from_rgb(240, 140, 30), "fast mana: orange");
        assert_eq!(colour(7, 0), Color32::from_rgb(200, 40, 40));
        assert_eq!(colour(4, 4), Color32::from_rgb(200, 40, 40));
    }

    #[test]
    fn brackets_from_game_changers_and_fast_mana() {
        assert_eq!(min_bracket(0, 0), 1);
        assert_eq!(min_bracket(3, 0), 3);
        assert_eq!(min_bracket(1, 1), 4, "Bracket 3 allows no Permanent Fast Mana");
        assert_eq!(min_bracket(4, 0), 4);
        assert_eq!(min_bracket(6, 3), 4);
        assert_eq!(min_bracket(7, 0), 5, "Bracket 4 allows at most 6");
        assert_eq!(min_bracket(4, 4), 5, "Bracket 4 allows at most 3 fast mana");
        // Fast mana Scryfall doesn't flag yet still limits the bracket.
        assert_eq!(min_bracket(0, 1), 4);
    }

    #[test]
    fn fast_mana_list() {
        assert_eq!(PERMANENT_FAST_MANA.len(), 12);
        assert!(is_fast_mana("Mox Opal"));
        assert!(is_fast_mana("gaea's cradle"));
        assert!(is_fast_mana(" Ancient Tomb "));
        assert!(!is_fast_mana("Sol Ring"), "every deck gets a Sol Ring");
        assert!(!is_fast_mana("Mana Crypt"), "banned, not a Game Changer");
    }

    #[test]
    fn counts_pips() {
        assert_eq!(pips("{2}{W}{U}"), [1, 1, 0, 0, 0]);
        assert_eq!(pips("{B}{B}{B}"), [0, 0, 3, 0, 0]);
        assert_eq!(pips("{W/U}{G/P}{2/R}{C}{X}"), [1, 1, 0, 1, 1]);
        assert_eq!(pips(""), [0; 5]);
    }

    fn add(d: &mut Deck, name: &str, type_line: &str, cmc: f32, cost: &str, makes: &[&str]) {
        add_gc(d, name, type_line, cmc, cost, makes, false);
    }

    fn add_gc(d: &mut Deck, name: &str, type_line: &str, cmc: f32, cost: &str, makes: &[&str], gc: bool) {
        d.add(name, name, None);
        d.set_details(
            name,
            &Details {
                type_line: Some(type_line.into()),
                cmc,
                mana_cost: cost.into(),
                produced_mana: makes.iter().map(|s| s.to_string()).collect(),
                set: String::new(),
                collector_number: String::new(),
                game_changer: gc,
                max_copies: 1,
            },
        );
    }

    #[test]
    fn price_by_printing_and_finish() {
        let pr = |usd: Option<&str>, foil: Option<&str>| Prices {
            usd: usd.map(String::from),
            usd_foil: foil.map(String::from),
            usd_etched: None,
        };
        let mut d = Deck::new("cmd-id", "Cmd");
        d.add("ring", "Sol Ring", None);
        d.add("rift", "Cyclonic Rift", None);
        d.add("odd", "Promo Thing", None);
        d.add("new", "Just Added", None);
        d.set_finish("Cyclonic Rift", "foil");
        d.set_finish("Promo Thing", "etched");
        d.change_basic("Island", 30);
        let prices: HashMap<String, Prices> = [
            ("cmd-id", pr(Some("4.00"), None)),
            ("ring", pr(Some("1.50"), Some("9.00"))),
            ("rift", pr(Some("20.00"), Some("35.25"))),
            ("odd", pr(Some("2.00"), None)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();

        let p = price(&d, |id, finish| tcgplayer_lookup(&prices, id, finish));
        assert!((p.total - (4.0 + 1.5 + 35.25)).abs() < 1e-4, "{}", p.total);
        assert_eq!(p.dearest[0], ("Cyclonic Rift".to_string(), 35.25), "the foil price");
        assert_eq!(p.unpriced, ["Promo Thing"], "no etched price");
        assert_eq!(p.loading, 1, "Just Added");
    }

    #[test]
    fn game_changers_and_salt() {
        let mut d = Deck::new("c", "Cmd");
        add_gc(&mut d, "Cyclonic Rift", "Instant", 2.0, "{1}{U}", &[], true);
        add_gc(&mut d, "Rhystic Study", "Enchantment", 3.0, "{2}{U}", &[], true);
        add(&mut d, "Llanowar Elves", "Creature — Elf Druid", 1.0, "{G}", &["G"]);
        d.set_salt("Cyclonic Rift", 2.35);
        d.set_salt("Rhystic Study", 2.8);
        d.set_salt("Llanowar Elves", 0.25);

        let s = compute(&d, false);
        assert_eq!(s.game_changers, ["Cyclonic Rift", "Rhystic Study"]);
        assert_eq!(s.salt_pending, 1, "the commander's salt isn't known yet");
        assert_eq!(s.salt_cards, 3);
        assert!((s.salt_total - 5.4).abs() < 1e-4);
        assert_eq!(s.saltiest[0].0, "Rhystic Study");

        d.commander_salt = Some(1.0);
        let s = compute(&d, true);
        assert_eq!(s.game_changers, ["Cmd", "Cyclonic Rift", "Rhystic Study"], "commander counts, listed first");
        assert_eq!((s.salt_cards, s.salt_pending), (4, 0));
        assert!((s.salt_total - 6.4).abs() < 1e-4);

        assert!(s.fast_mana.is_empty());

        assert!(bracket_note(0, 0).starts_with("No Game Changers"));
        assert!(bracket_note(3, 0).starts_with("Bracket 3 (Clash)"));
        assert!(bracket_note(2, 1).starts_with("Bracket 4 (High-Power)"));
        assert!(bracket_note(2, 1).contains("no Permanent Fast Mana"));
        assert!(bracket_note(4, 0).starts_with("Bracket 4 (High-Power)"));
        assert!(bracket_note(7, 0).starts_with("Bracket 5 (Unlimited)"));
    }

    #[test]
    fn fast_mana_in_deck() {
        let mut d = Deck::new("c", "Cmd");
        add_gc(&mut d, "Mox Diamond", "Artifact", 0.0, "{0}", &["W", "U", "B", "R", "G"], true);
        // Flagged once Scryfall catches up with the 2026-12-14 list.
        add(&mut d, "Mox Opal", "Legendary Artifact", 0.0, "{0}", &["W", "U", "B", "R", "G"]);
        add_gc(&mut d, "Rhystic Study", "Enchantment", 3.0, "{2}{U}", &[], true);
        add(&mut d, "Sol Ring", "Artifact", 1.0, "{1}", &["C"]);

        let s = compute(&d, false);
        assert_eq!(s.game_changers, ["Mox Diamond", "Rhystic Study"]);
        assert_eq!(s.fast_mana, ["Mox Diamond", "Mox Opal"]);
        assert_eq!(min_bracket(s.game_changers.len(), s.fast_mana.len()), 4);
    }

    #[test]
    fn curve_average_and_colours() {
        let mut d = Deck::new("c", "Cmd");
        d.auto_basics = false;
        add(&mut d, "Sol Ring", "Artifact", 1.0, "{1}", &["C"]);
        add(&mut d, "Counterspell", "Instant", 2.0, "{U}{U}", &[]);
        add(&mut d, "Big Thing", "Creature — Eldrazi", 10.0, "{10}", &[]);
        add(&mut d, "Bala Ged Recovery // Bala Ged Sanctuary", "Sorcery // Land", 3.0, "{2}{G}", &["G"]);
        add(&mut d, "Breeding Pool", "Land — Forest Island", 0.0, "", &["G", "U"]);
        add(&mut d, "Misty Rainforest", "Land", 0.0, "", &[]);
        d.add("x", "Not looked up", None);
        d.change_basic("Island", 3);

        let s = compute(&d, false);
        assert_eq!(s.pending, 1);
        assert_eq!(s.spells, 4, "Sol Ring, Counterspell, Big Thing, the MDFC");
        assert_eq!(s.curve, [0, 1, 1, 1, 0, 0, 0, 1]);
        assert_eq!(s.average, Some(4.0));
        assert_eq!(s.pips, [0, 2, 0, 0, 1]);
        // Blue: Breeding Pool, Misty Rainforest (fetches an Island), 3 Islands.
        // Green: Breeding Pool, Misty Rainforest.
        assert_eq!(s.sources, [0, 5, 0, 0, 2]);
    }

    #[test]
    fn empty_deck() {
        let s = compute(&Deck::new("c", "Cmd"), false);
        assert_eq!(s.average, None);
        assert_eq!(s.curve, [0; BUCKETS]);
    }
}
