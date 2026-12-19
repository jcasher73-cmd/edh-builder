//! What's My Precon Missing? (2026-12-19): pick a Commander precon, paste
//! or open the cards you have, and see what the deck still needs.
//!
//! Both lists go through the importer's `parse` (no network), so a card list
//! can be anything Import reads: plain or Moxfield/Arena text, or a CSV from
//! ManaBox, Moxfield, Archidekt, Deckbox, TCGplayer, Mana Pool and the like.
//! Cards are matched by name (front face, ignoring case and accents), or with
//! "Match exact printing" by name, set code and collector number. The answer:
//! what's missing (copy it, or send it to a Mana Pool or TCGplayer cart),
//! what you have, and what in your list isn't in the precon.
//!
//! The choice of deck, the pasted list and the options are kept on this
//! device (`precon-missing.json`).

use crate::importer::{self, Ident, Wanted};
use crate::precons::{self, Precon};
use crate::{deck, identity_pips, is_narrow, pick, share, storage, theme, touch_keyboard, App, Msg};
use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const KEY: &str = "precon-missing.json";

/// One line of an answer: "1 Sol Ring (C21) 263".
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub name: String,
    pub set: String,
    pub number: String,
    pub count: u32,
    pub commander: bool,
}

#[derive(Default, Debug)]
pub struct Report {
    pub missing: Vec<Line>,
    pub have: Vec<Line>,
    /// In your list but not in the precon.
    pub extra: Vec<Line>,
    /// The precon's cards counted (without basics when they're ignored).
    pub total: u32,
}

impl Report {
    pub fn missing_count(&self) -> u32 {
        self.missing.iter().map(|l| l.count).sum()
    }
}

/// Lowercase, without accents, front face only: "Võx" and "vox" match, and
/// "Virtue of Persistence // Locthwain Scorn" matches "Virtue of Persistence".
pub fn fold(name: &str) -> String {
    let front = name.split(" // ").next().unwrap_or(name);
    let mut out = String::with_capacity(front.len());
    for c in front.trim().chars().flat_map(char::to_lowercase) {
        out.push(match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'è' | 'é' | 'ê' | 'ë' | 'ē' => 'e',
            'ì' | 'í' | 'î' | 'ï' | 'ī' => 'i',
            'ñ' | 'ń' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => 'o',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' => 'u',
            'ý' | 'ÿ' => 'y',
            'š' => 's',
            'ž' => 'z',
            '’' | '‘' => '\'',
            c => c,
        });
    }
    out
}

fn is_basic(key: &str) -> bool {
    let k = key.strip_prefix("snow-covered ").unwrap_or(key);
    deck::BASICS.iter().any(|(_, n)| n.eq_ignore_ascii_case(k))
}

/// Every card a parsed list names: (name, set, number, count). A card the
/// list names only by Scryfall ID uses the name the sheet gave beside it.
pub(crate) fn entries(w: &Wanted) -> Vec<(String, String, String, u32)> {
    let mut out = Vec::new();
    let cards = w.commander.iter().chain(w.partner.iter()).chain(w.cards.iter());
    for c in cards {
        let ident = match &c.ident {
            Ident::Id(_) => w.alternative(&c.ident).unwrap_or(&c.ident),
            i => i,
        };
        match ident {
            Ident::Printing { name, set, number } => out.push((name.clone(), set.clone(), number.clone(), c.copies)),
            Ident::Name(name) => out.push((name.clone(), String::new(), String::new(), c.copies)),
            Ident::Id(_) => {}
        }
    }
    for (name, n) in &w.basics {
        out.push((name.clone(), String::new(), String::new(), *n));
    }
    out
}

/// A collector number to compare: lowercase, without leading zeros ("007" is "7").
pub(crate) fn number_key(number: &str) -> String {
    let n = number.trim().to_lowercase();
    let n = n.trim_start_matches('0');
    if n.is_empty() {
        "0".into()
    } else {
        n.to_string()
    }
}

fn printing_key(name: &str, set: &str, number: &str) -> (String, String, String) {
    (fold(name), set.trim().to_lowercase(), number_key(number))
}

/// The difference between a precon and a card list.
pub fn compare(precon: &Precon, mine: &Wanted, ignore_basics: bool, exact: bool) -> Report {
    let deck = importer::parse(&precon.list).unwrap_or_default();
    let commanders: Vec<String> = precon.commanders.iter().map(|c| fold(c)).collect();
    let mine = entries(mine);

    let mut by_name: HashMap<String, u32> = HashMap::new();
    let mut by_printing: HashMap<(String, String, String), u32> = HashMap::new();
    for (name, set, number, n) in &mine {
        *by_name.entry(fold(name)).or_default() += n;
        if !set.is_empty() {
            *by_printing.entry(printing_key(name, set, number)).or_default() += n;
        }
    }

    let mut report = Report::default();
    let mut in_precon = std::collections::HashSet::new();
    for (name, set, number, count) in entries(&deck) {
        let key = fold(&name);
        in_precon.insert(key.clone());
        if ignore_basics && is_basic(&key) {
            continue;
        }
        report.total += count;
        // Each card you have counts once: two lines of the precon can't both
        // use the same copy.
        // Basics come without a printing (the importer counts them by name),
        // so they match by name even when printings must match.
        let pool = if exact && !set.is_empty() { by_printing.get_mut(&printing_key(&name, &set, &number)) } else { by_name.get_mut(&key) };
        let got = pool.map_or(0, |n| {
            let g = (*n).min(count);
            *n -= g;
            g
        });
        let line = |count| Line {
            name: name.clone(),
            set: set.clone(),
            number: number.clone(),
            count,
            commander: commanders.contains(&key),
        };
        if got > 0 {
            report.have.push(line(got));
        }
        if count > got {
            report.missing.push(line(count - got));
        }
    }

    let mut extra: Vec<Line> = Vec::new();
    for (name, set, number, n) in mine {
        let key = fold(&name);
        if in_precon.contains(&key) || (ignore_basics && is_basic(&key)) {
            continue;
        }
        match extra.iter_mut().find(|l| fold(&l.name) == key) {
            Some(l) => l.count += n,
            None => extra.push(Line { name, set, number, count: n, commander: false }),
        }
    }
    report.extra = extra;

    let order = |a: &Line, b: &Line| b.commander.cmp(&a.commander).then_with(|| a.name.cmp(&b.name));
    report.missing.sort_by(order);
    report.have.sort_by(order);
    report.extra.sort_by(order);
    report
}

/// "1 Sol Ring" a line, or with the printing: "1 Sol Ring (C21) 263".
pub fn text(lines: &[Line], printings: bool) -> String {
    lines
        .iter()
        .map(|l| {
            if printings && !l.set.is_empty() {
                format!("{} {} ({}) {}", l.count, l.name, l.set.to_uppercase(), l.number)
            } else {
                format!("{} {}", l.count, l.name)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What's kept between visits.
#[derive(Serialize, Deserialize)]
struct Saved {
    deck: Option<String>,
    mine: String,
    by_commander: bool,
    ignore_basics: bool,
    exact: bool,
}

pub struct State {
    /// The chosen precon, by name.
    pub deck: Option<String>,
    pub filter: String,
    pub by_commander: bool,
    pub mine: String,
    /// The file the list came from, if it was opened.
    pub file: Option<String>,
    pub ignore_basics: bool,
    pub exact: bool,
    /// The answer for the current deck, list and options; None when any changed.
    report: Option<Report>,
    /// On a phone: the precon list is showing.
    pub picking: bool,
    copied: Option<&'static str>,
}

impl State {
    pub fn new() -> Self {
        let saved: Option<Saved> = storage::read(KEY).and_then(|b| serde_json::from_slice(&b).ok());
        let s = saved.unwrap_or(Saved { deck: None, mine: String::new(), by_commander: false, ignore_basics: true, exact: false });
        State {
            picking: s.deck.is_none(),
            deck: s.deck,
            filter: String::new(),
            by_commander: s.by_commander,
            mine: s.mine,
            file: None,
            ignore_basics: s.ignore_basics,
            exact: s.exact,
            report: None,
            copied: None,
        }
    }

    fn changed(&mut self) {
        self.report = None;
        self.copied = None;
        let s = Saved {
            deck: self.deck.clone(),
            mine: self.mine.clone(),
            by_commander: self.by_commander,
            ignore_basics: self.ignore_basics,
            exact: self.exact,
        };
        if let Ok(bytes) = serde_json::to_vec(&s) {
            let _ = storage::write(KEY, &bytes);
        }
    }

    pub fn open_file(&mut self, name: String, bytes: Vec<u8>) {
        self.mine = pick::file_text(&bytes);
        self.file = Some(name);
        self.changed();
    }
}

/// One row of the precon list: a deck, or (by commander) one commander of one.
struct Row<'a> {
    precon: &'a Precon,
    top: String,
    sub: String,
}

impl App {
    pub(crate) fn missing_page(&mut self, ctx: &egui::Context) {
        self.load_precons(ctx);
        // A file dropped anywhere on the page is the card list.
        if !self.import_open {
            if let Some((name, bytes)) = dropped_file(ctx) {
                self.missing.open_file(name, bytes);
            }
        }
        if is_narrow(ctx) {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let m = &mut self.missing;
                    ui.selectable_value(&mut m.picking, true, RichText::new("📦 Precon").size(16.0));
                    ui.add_enabled_ui(m.deck.is_some(), |ui| {
                        ui.selectable_value(&mut m.picking, false, RichText::new("🔍 What's missing").size(16.0));
                    });
                });
                ui.separator();
                if self.missing.picking || self.missing.deck.is_none() {
                    if self.precon_picker(ui, f32::INFINITY) {
                        self.missing.picking = false;
                    }
                } else {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.missing_body(ui));
                }
            });
        } else {
            egui::SidePanel::left("precon-pick").default_width(340.0).resizable(true).show(ctx, |ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("1. Pick a precon").size(18.0).strong());
                self.precon_picker(ui, f32::INFINITY);
            });
            egui::CentralPanel::default().show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.missing_body(ui));
            });
        }
    }

    /// Starts fetching the precon list, once.
    pub(crate) fn load_precons(&mut self, ctx: &egui::Context) {
        if matches!(self.precons, precons::State::NotLoaded) {
            self.precons = precons::State::Loading;
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            crate::net::spawn(async move {
                let _ = tx.send(Msg::Precons(precons::load().await));
                ctx.request_repaint();
            });
        }
    }

    /// By deck / By commander, the search and the list. True when a deck was picked.
    fn precon_picker(&mut self, ui: &mut egui::Ui, height: f32) -> bool {
        let decks = match &self.precons {
            precons::State::NotLoaded | precons::State::Loading => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Loading the precon list…");
                });
                return false;
            }
            precons::State::Failed(e) => {
                ui.colored_label(theme::error(), format!("Couldn't load the precon list: {e}"));
                return false;
            }
            precons::State::Loaded(d) => d,
        };
        let m = &mut self.missing;
        let mut changed = false;
        ui.horizontal(|ui| {
            changed |= ui.selectable_value(&mut m.by_commander, false, RichText::new("By deck").size(15.0)).changed();
            changed |= ui.selectable_value(&mut m.by_commander, true, RichText::new("By commander").size(15.0)).changed();
        });
        ui.horizontal(|ui| {
            let clear = !m.filter.is_empty();
            let width = ui.available_width() - if clear { 34.0 } else { 0.0 };
            let hint = if m.by_commander { "🔍 Commander name" } else { "🔍 Deck, commander, set or year" };
            touch_keyboard::note(ui.add(egui::TextEdit::singleline(&mut m.filter).hint_text(hint).desired_width(width)));
            if clear && ui.button("×").on_hover_text("Clear the search").clicked() {
                m.filter.clear();
            }
        });
        let words: Vec<String> = fold(&m.filter).split_whitespace().map(String::from).collect();
        let year = |p: &Precon| p.date.get(..4).unwrap_or("").to_string();
        let mut rows: Vec<Row> = if m.by_commander {
            let mut r: Vec<Row> = decks
                .iter()
                .flat_map(|p| {
                    p.commanders.iter().map(move |c| Row {
                        precon: p,
                        top: c.clone(),
                        sub: format!("{} · {} {}", p.name, p.set, year(p)),
                    })
                })
                .collect();
            r.sort_by(|a, b| fold(&a.top).cmp(&fold(&b.top)).then_with(|| b.precon.date.cmp(&a.precon.date)));
            r
        } else {
            decks
                .iter()
                .map(|p| Row {
                    precon: p,
                    top: p.name.clone(),
                    sub: format!("{} · {} {}", p.commanders.join(" & "), p.set, year(p)),
                })
                .collect()
        };
        rows.retain(|r| {
            let hay = if m.by_commander {
                fold(&r.top)
            } else {
                fold(&format!("{} {} {} {}", r.precon.name, r.precon.commanders.join(" "), r.precon.set, year(r.precon)))
            };
            words.iter().all(|w| hay.contains(w.as_str()))
        });
        let what = if m.by_commander { "commanders" } else { "precons" };
        ui.label(RichText::new(format!("{} {what}", rows.len())).weak());
        let mut picked = None;
        egui::ScrollArea::vertical().max_height(height).auto_shrink([false, false]).show(ui, |ui| {
            if rows.is_empty() {
                ui.label(RichText::new("No precon matches that search.").weak());
            }
            for r in &rows {
                let on = m.deck.as_deref() == Some(r.precon.name.as_str());
                ui.horizontal(|ui| {
                    // Long deck names wrap rather than run off a phone.
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    let identity: Vec<String> = r.precon.colours.chars().map(String::from).collect();
                    identity_pips(ui, &identity);
                    if ui.selectable_label(on, RichText::new(&r.top).strong()).clicked() {
                        picked = Some(r.precon.name.clone());
                    }
                });
                ui.add(egui::Label::new(RichText::new(&r.sub).weak()).wrap());
                ui.add_space(4.0);
            }
        });
        if changed {
            m.changed();
        }
        match picked {
            Some(name) => {
                m.deck = Some(name);
                m.changed();
                true
            }
            None => false,
        }
    }

    /// Your cards, the options and the answer.
    fn missing_body(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.label(RichText::new("What's My Precon Missing?").size(24.0).strong());
        ui.label(RichText::new("Pick a Commander precon, add the cards you have, and see what the deck still needs.").weak());
        ui.add_space(8.0);

        ui.label(RichText::new("2. Add your cards").size(18.0).strong());
        let tx = self.tx.clone();
        let mut changed = cards_box(ui, "missing-mine", &mut self.missing.mine, &mut self.missing.file, move |name, bytes| {
            let _ = tx.send(Msg::MissingFile { name, bytes });
        });
        ui.horizontal_wrapped(|ui| {
            changed |= ui.checkbox(&mut self.missing.ignore_basics, "Ignore basic lands").changed();
            changed |= ui
                .checkbox(&mut self.missing.exact, "Match exact printing")
                .on_hover_text("A card counts only if its set code and collector number match the precon's")
                .changed();
        });
        if changed {
            self.missing.changed();
        }
        ui.add_space(10.0);

        let precons::State::Loaded(decks) = &self.precons else { return };
        let Some(precon) = self.missing.deck.as_ref().and_then(|n| decks.iter().find(|p| &p.name == n)) else {
            ui.label(RichText::new("Pick a precon to compare your cards with.").weak());
            return;
        };
        let m = &mut self.missing;
        if m.report.is_none() {
            let mine = importer::parse(&m.mine).unwrap_or_default();
            m.report = Some(compare(precon, &mine, m.ignore_basics, m.exact));
        }
        let Some(report) = &m.report else { return };
        ui.separator();
        let missing = report.missing_count();
        let have = report.total - missing;
        let extra: u32 = report.extra.iter().map(|l| l.count).sum();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(missing.to_string()).size(48.0).strong().color(theme::error()));
            ui.vertical(|ui| {
                ui.label(RichText::new(if missing == 1 { "card missing" } else { "cards missing" }).size(16.0).strong());
                ui.label(RichText::new(&precon.name).size(18.0).strong());
                let basics = if m.ignore_basics { " without basic lands" } else { "" };
                ui.label(
                    RichText::new(format!(
                        "{} · {} {} · {} cards{basics}",
                        precon.commanders.join(" & "),
                        precon.set,
                        precon.date.get(..4).unwrap_or(""),
                        report.total
                    ))
                    .weak(),
                );
            });
        });
        // Have, then missing, as one bar.
        let width = ui.available_width().min(640.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 16.0), egui::Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 4.0, theme::error());
        if report.total > 0 && have > 0 {
            let mut h = rect;
            h.set_width(rect.width() * have as f32 / report.total as f32);
            p.rect_filled(h, 4.0, theme::info());
        }
        ui.label(format!("You have {have} · Missing {missing} · Not in this precon {extra}"));
        if m.mine.trim().is_empty() {
            ui.label(RichText::new("Add your cards above to compare. Until then, the whole precon shows as missing.").weak());
        }
        ui.add_space(8.0);

        let copied = &mut m.copied;
        let missing_lines = &report.missing;
        let mut col_missing = |ui: &mut egui::Ui| {
            ui.label(RichText::new(format!("Missing ({missing})")).size(17.0).strong().color(theme::error()));
            let has = !missing_lines.is_empty();
            ui.horizontal_wrapped(|ui| {
                for (key, label, printings, hint) in [
                    ("plain", "📋 Copy", false, "\"1 Sol Ring\" a line"),
                    ("print", "📋 Copy with printings", true, "\"1 Sol Ring (C21) 263\" a line"),
                ] {
                    let label = if *copied == Some(key) { "✔ Copied" } else { label };
                    if ui.add_enabled(has, egui::Button::new(label)).on_hover_text(hint).clicked() {
                        ui.ctx().copy_text(text(missing_lines, printings));
                        *copied = Some(key);
                    }
                }
                for (format, store) in [(share::Format::ManaPool, "Mana Pool"), (share::Format::TcgPlayer, "TCGplayer")] {
                    let button = ui.add_enabled(has, egui::Button::new(format!("💳 {store}")));
                    if button.on_hover_text(format!("Open a {store} cart with the missing cards")).clicked() {
                        if let Some(url) = share::cart_url(format, &text(missing_lines, false)) {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                        }
                    }
                }
            });
            lines(ui, "missing", missing_lines, "Nothing missing: the deck is complete.");
        };
        let col_have = |ui: &mut egui::Ui| {
            ui.label(RichText::new(format!("You have ({have})")).size(17.0).strong().color(theme::info()));
            lines(ui, "have", &report.have, "None of this precon's cards are in your list yet.");
        };
        let col_extra = |ui: &mut egui::Ui| {
            ui.label(RichText::new(format!("Not in this precon ({extra})")).size(17.0).strong().color(theme::warn()));
            lines(ui, "extra", &report.extra, "Every card in your list is in this precon.");
        };
        if ui.available_width() >= 760.0 {
            ui.columns(3, |cols| {
                col_missing(&mut cols[0]);
                col_have(&mut cols[1]);
                col_extra(&mut cols[2]);
            });
        } else {
            col_missing(ui);
            ui.add_space(10.0);
            col_have(ui);
            ui.add_space(10.0);
            col_extra(ui);
        }
    }
}

/// The file dropped on the window this frame, if any: its name and bytes.
pub(crate) fn dropped_file(ctx: &egui::Context) -> Option<(String, Vec<u8>)> {
    let dropped = ctx.input(|i| i.raw.dropped_files.clone());
    let f = dropped.first()?;
    let bytes = match (&f.bytes, &f.path) {
        (Some(b), _) => b.to_vec(),
        (None, Some(p)) => std::fs::read(p).ok()?,
        _ => return None,
    };
    let name = match &f.path {
        _ if !f.name.is_empty() => f.name.clone(),
        Some(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        None => String::new(),
    };
    Some((name, bytes))
}

/// "📂 Open a file…", Clear, where the list came from, and the list itself.
/// `opened` gets a picked file's name and bytes. True when the list changed.
pub(crate) fn cards_box(
    ui: &mut egui::Ui,
    id: &str,
    mine: &mut String,
    file: &mut Option<String>,
    opened: impl FnOnce(String, Vec<u8>) + 'static,
) -> bool {
    let dragging = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        if ui.button("📂 Open a file…").on_hover_text("A card list (.txt) or spreadsheet (.csv)").clicked() {
            let ctx = ui.ctx().clone();
            pick::deck_file(move |name, bytes| {
                opened(name, bytes);
                ctx.request_repaint();
            });
        }
        if ui.add_enabled(!mine.is_empty(), egui::Button::new("Clear")).clicked() {
            mine.clear();
            *file = None;
            changed = true;
        }
        let note = match (&*file, dragging) {
            (_, true) => RichText::new("Drop the file to open it").strong(),
            (Some(f), _) => RichText::new(format!("From {f}")).weak(),
            (None, _) => RichText::new(".csv or .txt, or drop one on this page").weak(),
        };
        ui.label(note);
    });
    egui::ScrollArea::vertical().id_salt(id).max_height(220.0).show(ui, |ui| {
        let edit = ui.add(
            egui::TextEdit::multiline(mine)
                .hint_text("1 Sol Ring\n1x Arcane Signet (M3C) 283\n…or a CSV from ManaBox, Moxfield, Archidekt, Deckbox or TCGplayer")
                .desired_rows(8)
                .desired_width(f32::INFINITY),
        );
        changed |= edit.changed();
        touch_keyboard::note(edit);
    });
    changed
}

/// A list of cards: count, name (a Scryfall link), printing.
fn lines(ui: &mut egui::Ui, id: &str, lines: &[Line], empty: &str) {
    if lines.is_empty() {
        ui.label(RichText::new(empty).weak());
        return;
    }
    egui::ScrollArea::vertical().id_salt(("missing-lines", id)).max_height(480.0).show(ui, |ui| {
        for l in lines {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(l.count.to_string()).weak());
                let front = l.name.split(" // ").next().unwrap_or(&l.name);
                let url = format!("https://scryfall.com/search?q={}", urlencoding::encode(&format!("!\"{front}\"")));
                ui.add(egui::Hyperlink::from_label_and_url(&l.name, url).open_in_new_tab(true));
                if l.commander {
                    ui.label(RichText::new("Commander").small().strong().color(theme::error()));
                }
                if !l.set.is_empty() {
                    ui.label(RichText::new(format!("{} {}", l.set.to_uppercase(), l.number)).small().weak());
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn precon() -> Precon {
        Precon {
            name: "Test Deck".into(),
            set: "TST".into(),
            date: "2026-01-01".into(),
            commanders: vec!["Võx, Child of the Collective".into()],
            colours: "UB".into(),
            list: "Commander\n1 Võx, Child of the Collective (TRC) 54 *F*\n\nDeck\n1 Sol Ring (TRC) 499\n\
                   1 Arcane Signet (TRC) 300\n1 Virtue of Persistence // Locthwain Scorn (SLD) 2129 *F*\n\
                   10 Island (TRC) 501\n"
                .into(),
        }
    }

    fn run(mine: &str, ignore_basics: bool, exact: bool) -> Report {
        compare(&precon(), &importer::parse(mine).unwrap_or_default(), ignore_basics, exact)
    }

    fn names(lines: &[Line]) -> Vec<(&str, u32)> {
        lines.iter().map(|l| (l.name.as_str(), l.count)).collect()
    }

    #[test]
    fn matches_by_name_ignoring_accents_case_and_back_faces() {
        let r = run("1 vox, child of the collective\n1 SOL RING (C21) 263\n1 Virtue of Persistence\n1 Rhystic Study", true, false);
        assert_eq!(r.total, 4);
        assert_eq!(names(&r.missing), vec![("Arcane Signet", 1)]);
        assert_eq!(r.have.len(), 3);
        assert!(r.have[0].commander, "the commander sorts first");
        assert_eq!(names(&r.extra), vec![("Rhystic Study", 1)]);
    }

    #[test]
    fn exact_printing_needs_set_and_number() {
        let r = run("1 Sol Ring (C21) 263\n1 Arcane Signet (trc) 0300", true, true);
        assert_eq!(names(&r.have), vec![("Arcane Signet", 1)]);
        assert!(r.missing.iter().any(|l| l.name == "Sol Ring"));
    }

    #[test]
    fn basics_count_unless_ignored() {
        let r = run("4 Island", false, false);
        assert_eq!(r.total, 14);
        assert!(r.missing.contains(&Line {
            name: "Island".into(),
            set: String::new(),
            number: String::new(),
            count: 6,
            commander: false
        }));
        assert_eq!(run("4 Island", true, false).total, 4);
    }

    #[test]
    fn reads_a_manabox_csv() {
        let csv = "Name,Set code,Set name,Collector number,Foil,Rarity,Quantity,ManaBox ID,Scryfall ID\n\
                   Sol Ring,TRC,Star Trek,499,normal,uncommon,1,1,\n\
                   Arcane Signet,M3C,MH3 Commander,283,foil,common,2,2,\n";
        let r = run(csv, true, false);
        assert_eq!(names(&r.have), vec![("Arcane Signet", 1), ("Sol Ring", 1)]);
        let exact = run(csv, true, true);
        assert_eq!(names(&exact.have), vec![("Sol Ring", 1)]);
    }

    /// Every real precon, compared with its own list, misses nothing, in
    /// either mode: the importer reads every line of `precons.json`.
    #[test]
    fn every_precon_is_complete_against_itself() {
        #[derive(Deserialize)]
        struct File {
            decks: Vec<Precon>,
        }
        let f: File = serde_json::from_str(include_str!("../assets/precons.json")).unwrap();
        assert!(f.decks.len() > 100);
        for p in &f.decks {
            let own = importer::parse(&p.list).unwrap();
            for exact in [false, true] {
                let r = compare(p, &own, false, exact);
                assert_eq!(r.missing_count(), 0, "{} (exact {exact}): {:?}", p.name, r.missing);
                assert!(r.extra.is_empty(), "{}", p.name);
                assert!(r.total >= 98, "{}: {} cards", p.name, r.total);
            }
        }
    }

    #[test]
    fn copies_as_text() {
        let r = run("", true, false);
        assert_eq!(text(&r.missing[..1], false), "1 Võx, Child of the Collective");
        assert_eq!(text(&r.missing[..1], true), "1 Võx, Child of the Collective (TRC) 54");
    }
}
