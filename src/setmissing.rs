//! What's My Set Missing? (2026-12-19): pick a Magic set, paste or open the
//! cards you have, and see which of the set's printings you still need, one
//! of each collector number.
//!
//! The sets come from Scryfall's `/sets` (paper sets with cards, no tokens or
//! art cards) and a set's printings from one search, `e:<code>
//! unique:prints include:extras`, every page, kept for the visit. *Main set
//! only* keeps numbers 1 to the set's printed size ("123/281"), leaving out
//! showcase, borderless and other variants numbered after it. Scryfall gives
//! that size for older sets only, so the rest come from MTGJSON's
//! baseSetSize, compiled in from `assets/set_sizes.json`
//! (`tools/make_set_sizes.py`).
//!
//! Your list is read by the importer like the precon tool's. A line with this
//! set's code and a collector number counts for that printing; a line with a
//! name only ("1 Sol Ring", or a basic land, which the importer keeps by name)
//! fills the first printing of that name still missing, in number order.
//! Lines from other sets don't count. Extra copies of a printing don't count
//! twice.

use crate::importer::{self, Wanted};
use crate::missing::{cards_box, dropped_file, entries, fold, number_key};
use crate::scryfall::{self, Card, Set};
use crate::{is_narrow, net, storage, theme, touch_keyboard, App, Msg};
use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const KEY: &str = "set-missing.json";

/// One printing of the set.
#[derive(Clone, Debug, PartialEq)]
pub struct Printing {
    pub name: String,
    pub number: String,
    pub rarity: String,
    /// Counted from a line that gave only the card's name.
    pub by_name: bool,
}

#[derive(Default, Debug)]
pub struct Report {
    pub missing: Vec<Printing>,
    pub have: Vec<Printing>,
    /// Lines with this set's code and a number the set doesn't have.
    pub unknown: Vec<String>,
    /// Cards in your list from other sets, or named only and not in this set.
    pub elsewhere: u32,
    /// Printings compared.
    pub total: u32,
}

/// A set's main-set size: Scryfall's printed size, else MTGJSON's (bundled).
pub fn main_size(set: &Set) -> Option<u32> {
    static SIZES: std::sync::OnceLock<HashMap<String, u32>> = std::sync::OnceLock::new();
    let sizes = SIZES.get_or_init(|| {
        #[derive(Deserialize)]
        struct File {
            sizes: HashMap<String, u32>,
        }
        serde_json::from_str::<File>(include_str!("../assets/set_sizes.json")).map(|f| f.sizes).unwrap_or_default()
    });
    set.printed_size.filter(|n| *n > 0).or_else(|| sizes.get(&set.code.to_lowercase()).copied())
}

/// Whether a printing is in the main set: numbered 1 to `size`.
fn in_main_set(number: &str, size: u32) -> bool {
    number.parse::<u32>().is_ok_and(|n| (1..=size).contains(&n))
}

/// Which of `cards` (one set's printings, in number order) the list has.
pub fn compare(code: &str, cards: &[Card], main_size: Option<u32>, mine: &Wanted) -> Report {
    let code = code.to_lowercase();
    let in_set: std::collections::HashSet<String> = cards.iter().map(|c| number_key(&c.collector_number)).collect();
    let set_names: std::collections::HashSet<String> = cards.iter().map(|c| fold(&c.name)).collect();

    let mut by_number: HashMap<String, u32> = HashMap::new();
    let mut by_name: HashMap<String, u32> = HashMap::new();
    let mut report = Report::default();
    for (name, set, number, n) in entries(mine) {
        let set = set.trim().to_lowercase();
        if set == code {
            let key = number_key(&number);
            if in_set.contains(&key) {
                *by_number.entry(key).or_default() += n;
            } else {
                report.unknown.push(format!("{n} {name} ({}) {number}", code.to_uppercase()));
            }
        } else if set.is_empty() && set_names.contains(&fold(&name)) {
            *by_name.entry(fold(&name)).or_default() += n;
        } else {
            report.elsewhere += n;
        }
    }

    let shown: Vec<&Card> =
        cards.iter().filter(|c| main_size.is_none_or(|size| in_main_set(&c.collector_number, size))).collect();
    report.total = shown.len() as u32;
    // Printings named by number first, so a name-only line never takes a
    // printing the list also names exactly.
    let mut have = vec![false; shown.len()];
    for (i, c) in shown.iter().enumerate() {
        if let Some(n) = by_number.get_mut(&number_key(&c.collector_number)) {
            if *n > 0 {
                *n -= 1;
                have[i] = true;
            }
        }
    }
    for (i, c) in shown.iter().enumerate() {
        let printing = |by_name| Printing {
            name: c.name.clone(),
            number: c.collector_number.clone(),
            rarity: c.rarity.clone(),
            by_name,
        };
        if have[i] {
            report.have.push(printing(false));
            continue;
        }
        match by_name.get_mut(&fold(&c.name)) {
            Some(n) if *n > 0 => {
                *n -= 1;
                report.have.push(printing(true));
            }
            _ => report.missing.push(printing(false)),
        }
    }
    report
}

/// "1 Name (SET) 123" a line, or names only ("1 Name").
pub fn text(code: &str, printings: &[Printing], with_numbers: bool) -> String {
    printings
        .iter()
        .map(|p| {
            if with_numbers {
                format!("1 {} ({}) {}", p.name, code.to_uppercase(), p.number)
            } else {
                format!("1 {}", p.name)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub enum Sets {
    NotLoaded,
    Loading,
    Loaded(Vec<Set>),
    Failed(String),
}

pub enum Cards {
    Loading { done: usize, total: u32 },
    Loaded(Vec<Card>),
    Failed(String),
}

#[derive(Serialize, Deserialize)]
struct Saved {
    code: Option<String>,
    mine: String,
    main_only: bool,
}

pub struct State {
    pub sets: Sets,
    /// The chosen set's code.
    pub code: Option<String>,
    pub filter: String,
    pub mine: String,
    pub file: Option<String>,
    pub main_only: bool,
    /// Show only this rarity in the lists ("" for all).
    pub rarity: &'static str,
    /// Each set's printings, fetched this visit.
    pub cards: HashMap<String, Cards>,
    report: Option<Report>,
    /// On a phone: the set list is showing.
    pub picking: bool,
    copied: Option<&'static str>,
}

impl State {
    pub fn new() -> Self {
        let saved: Option<Saved> = storage::read(KEY).and_then(|b| serde_json::from_slice(&b).ok());
        let s = saved.unwrap_or(Saved { code: None, mine: String::new(), main_only: false });
        State {
            sets: Sets::NotLoaded,
            picking: s.code.is_none(),
            code: s.code,
            filter: String::new(),
            mine: s.mine,
            file: None,
            main_only: s.main_only,
            rarity: "",
            cards: HashMap::new(),
            report: None,
            copied: None,
        }
    }

    pub fn changed(&mut self) {
        self.report = None;
        self.copied = None;
        let s = Saved { code: self.code.clone(), mine: self.mine.clone(), main_only: self.main_only };
        if let Ok(bytes) = serde_json::to_vec(&s) {
            let _ = storage::write(KEY, &bytes);
        }
    }

    pub fn open_file(&mut self, name: String, bytes: Vec<u8>) {
        self.mine = crate::pick::file_text(&bytes);
        self.file = Some(name);
        self.changed();
    }

    /// A set's printings, or how far they've come.
    pub fn cards_arrived(&mut self, code: String, cards: Cards) {
        self.cards.insert(code, cards);
        self.report = None;
    }
}

const RARITIES: [(&str, &str); 5] =
    [("", "All"), ("common", "Common"), ("uncommon", "Uncommon"), ("rare", "Rare"), ("mythic", "Mythic")];

impl App {
    pub(crate) fn set_missing_page(&mut self, ctx: &egui::Context) {
        self.load_sets(ctx);
        if let Some(code) = self.set_missing.code.clone() {
            self.load_set_cards(&code, ctx);
        }
        if !self.import_open {
            if let Some((name, bytes)) = dropped_file(ctx) {
                self.set_missing.open_file(name, bytes);
            }
        }
        if is_narrow(ctx) {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let s = &mut self.set_missing;
                    ui.selectable_value(&mut s.picking, true, RichText::new("📦 Set").size(16.0));
                    ui.add_enabled_ui(s.code.is_some(), |ui| {
                        ui.selectable_value(&mut s.picking, false, RichText::new("🔍 What's missing").size(16.0));
                    });
                });
                ui.separator();
                if self.set_missing.picking || self.set_missing.code.is_none() {
                    if self.set_picker(ui) {
                        self.set_missing.picking = false;
                    }
                } else {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.set_missing_body(ui));
                }
            });
        } else {
            egui::SidePanel::left("set-pick").default_width(340.0).resizable(true).show(ctx, |ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("1. Pick a set").size(18.0).strong());
                self.set_picker(ui);
            });
            egui::CentralPanel::default().show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.set_missing_body(ui));
            });
        }
    }

    /// Starts fetching the set list, once.
    fn load_sets(&mut self, ctx: &egui::Context) {
        if matches!(self.set_missing.sets, Sets::NotLoaded) {
            self.set_missing.sets = Sets::Loading;
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            net::spawn(async move {
                let _ = tx.send(Msg::Sets(scryfall::sets().await));
                ctx.request_repaint();
            });
        }
    }

    /// Starts fetching a set's printings, once per visit.
    fn load_set_cards(&mut self, code: &str, ctx: &egui::Context) {
        if self.set_missing.cards.contains_key(code) {
            return;
        }
        self.set_missing.cards.insert(code.to_string(), Cards::Loading { done: 0, total: 0 });
        let (tx, ctx, code) = (self.tx.clone(), ctx.clone(), code.to_string());
        net::spawn(async move {
            let (tx2, ctx2, code2) = (tx.clone(), ctx.clone(), code.clone());
            let result = scryfall::set_cards(&code, move |done, total| {
                let _ = tx2.send(Msg::SetCards { code: code2.clone(), cards: Cards::Loading { done, total } });
                ctx2.request_repaint();
            })
            .await;
            let cards = match result {
                Ok(c) => Cards::Loaded(c),
                Err(e) => Cards::Failed(e),
            };
            let _ = tx.send(Msg::SetCards { code, cards });
            ctx.request_repaint();
        });
    }

    /// The search and the set list. True when a set was picked.
    fn set_picker(&mut self, ui: &mut egui::Ui) -> bool {
        let s = &mut self.set_missing;
        let sets = match &s.sets {
            Sets::NotLoaded | Sets::Loading => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Loading Scryfall's sets…");
                });
                return false;
            }
            Sets::Failed(e) => {
                ui.colored_label(theme::error(), format!("Couldn't load the sets: {e}"));
                if ui.button("Try again").clicked() {
                    s.sets = Sets::NotLoaded;
                }
                return false;
            }
            Sets::Loaded(sets) => sets,
        };
        ui.horizontal(|ui| {
            let clear = !s.filter.is_empty();
            let width = ui.available_width() - if clear { 34.0 } else { 0.0 };
            touch_keyboard::note(
                ui.add(egui::TextEdit::singleline(&mut s.filter).hint_text("🔍 Set name, code or year").desired_width(width)),
            );
            if clear && ui.button("×").on_hover_text("Clear the search").clicked() {
                s.filter.clear();
            }
        });
        let words: Vec<String> = fold(&s.filter).split_whitespace().map(String::from).collect();
        let year = |set: &Set| set.released_at.get(..4).unwrap_or("").to_string();
        let shown: Vec<&Set> = sets
            .iter()
            .filter(|set| {
                let hay = fold(&format!("{} {} {}", set.name, set.code, year(set)));
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .collect();
        ui.label(RichText::new(format!("{} sets, newest first", shown.len())).weak());
        let mut picked = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if shown.is_empty() {
                ui.label(RichText::new("No set matches that search.").weak());
            }
            for set in shown {
                let on = s.code.as_deref() == Some(set.code.as_str());
                ui.scope(|ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    if ui.selectable_label(on, RichText::new(&set.name).strong()).clicked() {
                        picked = Some(set.code.clone());
                    }
                });
                let about = format!("{} · {} · {} cards", set.code.to_uppercase(), year(set), set.card_count);
                ui.label(RichText::new(about).weak());
                ui.add_space(4.0);
            }
        });
        match picked {
            Some(code) => {
                s.code = Some(code);
                s.changed();
                true
            }
            None => false,
        }
    }

    /// Your cards, the options and the answer.
    fn set_missing_body(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.label(RichText::new("What's My Set Missing?").size(24.0).strong());
        ui.label(
            RichText::new("Pick a set, add the cards you have, and see which printings you still need: one of each.").weak(),
        );
        ui.add_space(8.0);
        ui.label(RichText::new("2. Add your cards").size(18.0).strong());
        let tx = self.tx.clone();
        let s = &mut self.set_missing;
        let mut changed = cards_box(ui, "set-mine", &mut s.mine, &mut s.file, move |name, bytes| {
            let _ = tx.send(Msg::SetFile { name, bytes });
        });

        let set = match (&s.sets, &s.code) {
            (Sets::Loaded(sets), Some(code)) => sets.iter().find(|x| &x.code == code).cloned(),
            _ => None,
        };
        let size = set.as_ref().and_then(main_size);
        ui.horizontal_wrapped(|ui| {
            let label = match size {
                Some(n) => format!("Main set only (1–{n})"),
                None => "Main set only".to_string(),
            };
            changed |= ui
                .add_enabled(size.is_some(), egui::Checkbox::new(&mut s.main_only, label))
                .on_hover_text(if size.is_some() {
                    "Leave out showcase, borderless and other variants numbered after the main set"
                } else {
                    "This set's main-set size isn't known yet: every printing is counted"
                })
                .changed();
        });
        if changed {
            s.changed();
        }
        ui.add_space(10.0);

        let Some(set) = set else {
            ui.label(RichText::new("Pick a set to compare your cards with.").weak());
            return;
        };
        let cards = match s.cards.get(&set.code) {
            None | Some(Cards::Loading { .. }) => {
                let (done, total) = match s.cards.get(&set.code) {
                    Some(Cards::Loading { done, total }) => (*done, *total),
                    _ => (0, 0),
                };
                ui.horizontal(|ui| {
                    ui.spinner();
                    if total > 0 {
                        ui.label(format!("Loading {}'s printings… {done} of {total}", set.name));
                    } else {
                        ui.label(format!("Loading {}'s printings…", set.name));
                    }
                });
                return;
            }
            Some(Cards::Failed(e)) => {
                ui.colored_label(theme::error(), format!("Couldn't load {}: {e}", set.name));
                if ui.button("Try again").clicked() {
                    s.cards.remove(&set.code);
                }
                return;
            }
            Some(Cards::Loaded(c)) => c,
        };
        if s.report.is_none() {
            let mine = importer::parse(&s.mine).unwrap_or_default();
            s.report = Some(compare(&set.code, cards, if s.main_only { size } else { None }, &mine));
        }
        let Some(report) = &s.report else { return };
        ui.separator();
        let missing = report.missing.len() as u32;
        let have = report.have.len() as u32;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(missing.to_string()).size(48.0).strong().color(theme::error()));
            ui.vertical(|ui| {
                let what = if missing == 1 { "printing missing" } else { "printings missing" };
                ui.label(RichText::new(what).size(16.0).strong());
                ui.label(RichText::new(&set.name).size(18.0).strong());
                let year = set.released_at.get(..4).unwrap_or("");
                let main = if s.main_only { ", main set only" } else { "" };
                ui.label(RichText::new(format!("{} · {year} · {} printings{main}", set.code.to_uppercase(), report.total)).weak());
            });
        });
        let width = ui.available_width().min(640.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 16.0), egui::Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 4.0, theme::error());
        if report.total > 0 && have > 0 {
            let mut h = rect;
            h.set_width(rect.width() * have as f32 / report.total as f32);
            p.rect_filled(h, 4.0, theme::info());
        }
        let mut summary = format!("You have {have} · Missing {missing}");
        if report.elsewhere > 0 {
            summary.push_str(&format!(" · {} cards in your list aren't from this set", report.elsewhere));
        }
        ui.label(summary);
        if s.mine.trim().is_empty() {
            ui.label(RichText::new("Add your cards above to compare. Until then, every printing shows as missing.").weak());
        }
        if !report.unknown.is_empty() {
            let header = RichText::new(format!("Numbers this set doesn't have ({})", report.unknown.len())).color(theme::warn());
            egui::CollapsingHeader::new(header).id_salt("set-unknown").show(ui, |ui| {
                ui.label(RichText::new("Lines with this set's code and a collector number Scryfall doesn't list for it.").weak());
                for l in &report.unknown {
                    ui.label(l);
                }
            });
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Show:").weak());
            for (r, label) in RARITIES {
                ui.selectable_value(&mut s.rarity, r, label);
            }
        });
        let rarity = s.rarity;
        let pick = |list: &[Printing]| -> Vec<Printing> {
            list.iter().filter(|p| rarity.is_empty() || p.rarity == rarity).cloned().collect()
        };
        let (missing_shown, have_shown) = (pick(&report.missing), pick(&report.have));
        let code = set.code.clone();
        let copied = &mut s.copied;
        let mut col_missing = |ui: &mut egui::Ui| {
            ui.label(RichText::new(format!("Missing ({})", missing_shown.len())).size(17.0).strong().color(theme::error()));
            let has = !missing_shown.is_empty();
            ui.horizontal_wrapped(|ui| {
                for (key, label, numbers, hint) in [
                    ("print", "📋 Copy", true, "\"1 Name (SET) 123\" a line"),
                    ("names", "📋 Copy names", false, "\"1 Name\" a line, any printing"),
                ] {
                    let label = if *copied == Some(key) { "✔ Copied" } else { label };
                    if ui.add_enabled(has, egui::Button::new(label)).on_hover_text(hint).clicked() {
                        ui.ctx().copy_text(text(&code, &missing_shown, numbers));
                        *copied = Some(key);
                    }
                }
            });
            rows(ui, "set-missing", &code, &missing_shown, "Nothing missing: you have the whole set.");
        };
        let col_have = |ui: &mut egui::Ui| {
            ui.label(RichText::new(format!("You have ({})", have_shown.len())).size(17.0).strong().color(theme::info()));
            rows(ui, "set-have", &code, &have_shown, "None of this set's printings are in your list yet.");
        };
        if ui.available_width() >= 640.0 {
            ui.columns(2, |cols| {
                col_missing(&mut cols[0]);
                col_have(&mut cols[1]);
            });
        } else {
            col_missing(ui);
            ui.add_space(10.0);
            col_have(ui);
        }
    }
}

/// Printings: number, name (a Scryfall link to that printing), rarity.
fn rows(ui: &mut egui::Ui, id: &str, code: &str, list: &[Printing], empty: &str) {
    if list.is_empty() {
        ui.label(RichText::new(empty).weak());
        return;
    }
    egui::ScrollArea::vertical().id_salt(id).max_height(560.0).show(ui, |ui| {
        for p in list {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("#{}", p.number)).weak());
                let url = format!(
                    "https://scryfall.com/card/{}/{}",
                    urlencoding::encode(code),
                    urlencoding::encode(&p.number)
                );
                ui.add(egui::Hyperlink::from_label_and_url(p.name.as_str(), url).open_in_new_tab(true));
                let r = match p.rarity.as_str() {
                    "common" => "C",
                    "uncommon" => "U",
                    "rare" => "R",
                    "mythic" => "M",
                    "special" => "S",
                    "bonus" => "B",
                    _ => "",
                };
                ui.label(RichText::new(r).small().weak());
                if p.by_name {
                    ui.label(RichText::new("by name").small().weak())
                        .on_hover_text("Your list gave this card's name without a set and number");
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(name: &str, number: &str, rarity: &str) -> Card {
        serde_json::from_value(serde_json::json!({
            "id": format!("id-{number}"), "name": name, "set": "tst", "collector_number": number, "rarity": rarity
        }))
        .unwrap()
    }

    fn set() -> Vec<Card> {
        vec![
            card("Alpha Knight", "1", "common"),
            card("Beta Mage", "2", "rare"),
            card("Gamma Dragon // Gamma Lair", "3", "mythic"),
            card("Forest", "4", "common"),
            card("Beta Mage", "5", "rare"),
            card("Alpha Knight", "6★", "common"),
        ]
    }

    fn run(mine: &str, main: Option<u32>) -> Report {
        compare("TST", &set(), main, &importer::parse(mine).unwrap_or_default())
    }

    fn numbers(list: &[Printing]) -> Vec<&str> {
        list.iter().map(|p| p.number.as_str()).collect()
    }

    #[test]
    fn exact_printings_count_once_each() {
        let r = run("4 Alpha Knight (TST) 1\n1 Beta Mage (tst) 005\n1 Gamma Dragon (TST) 3", None);
        assert_eq!(r.total, 6);
        assert_eq!(numbers(&r.have), vec!["1", "3", "5"]);
        assert_eq!(numbers(&r.missing), vec!["2", "4", "6★"]);
    }

    #[test]
    fn names_fill_the_first_printings_still_missing() {
        // Beta Mage #5 is named exactly; the name-only line takes #2. Basics
        // come by name from the importer, set or not.
        let r = run("1 Beta Mage (TST) 5\n2 Beta Mage\n1 Forest (TST) 4\n1 gamma dragon", None);
        assert_eq!(numbers(&r.have), vec!["2", "3", "4", "5"]);
        assert!(r.have.iter().find(|p| p.number == "2").unwrap().by_name);
        assert!(!r.have.iter().find(|p| p.number == "5").unwrap().by_name);
        assert_eq!(numbers(&r.missing), vec!["1", "6★"]);
    }

    #[test]
    fn other_sets_and_unknown_numbers() {
        let r = run("1 Alpha Knight (ABC) 1\n1 Sol Ring\n1 Alpha Knight (TST) 99", None);
        assert!(r.have.is_empty());
        assert_eq!(r.elsewhere, 2);
        assert_eq!(r.unknown, vec!["1 Alpha Knight (TST) 99"]);
    }

    #[test]
    fn main_set_only_leaves_out_variants() {
        let r = run("1 Alpha Knight (TST) 6★", Some(5));
        assert_eq!(r.total, 5);
        assert!(r.have.is_empty(), "the variant isn't in the main set");
        assert!(r.unknown.is_empty(), "but it is in the set");
    }

    #[test]
    fn copies_with_numbers() {
        let r = run("", None);
        assert_eq!(text("tst", &r.missing[..2], true), "1 Alpha Knight (TST) 1\n1 Beta Mage (TST) 2");
        assert_eq!(text("tst", &r.missing[..1], false), "1 Alpha Knight");
    }

    #[test]
    fn bundled_sizes_fill_in_for_scryfall() {
        let set = |code: &str, printed: Option<u32>| Set {
            code: code.into(),
            name: String::new(),
            set_type: String::new(),
            released_at: String::new(),
            card_count: 1,
            printed_size: printed,
            digital: false,
        };
        assert_eq!(main_size(&set("mkm", None)), Some(286));
        assert_eq!(main_size(&set("one", Some(271))), Some(271));
        assert_eq!(main_size(&set("zzz", None)), None);
    }

    /// The real thing, from Scryfall: Murders at Karlov Manor's sets and
    /// cards load, and a card named by number counts.
    #[test]
    #[ignore]
    fn live_a_real_set() {
        let sets = scryfall::block(scryfall::sets()).unwrap();
        let mkm = sets.iter().find(|s| s.code == "mkm").expect("MKM is listed");
        assert_eq!(main_size(mkm), Some(286), "from the bundled sizes: Scryfall has none for MKM");
        let cards = scryfall::block(scryfall::set_cards("mkm", |_, _| {})).unwrap();
        assert!(cards.len() > 286, "{} printings", cards.len());
        let first = &cards[0];
        let mine = importer::parse(&format!("1 {} (MKM) {}", first.name, first.collector_number)).unwrap();
        let r = compare("mkm", &cards, main_size(mkm), &mine);
        assert_eq!(r.total, 286);
        assert_eq!(r.have.len(), 1);
    }
}
