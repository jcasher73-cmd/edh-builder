//! The Card list page: collect cards without a commander, for a wishlist,
//! a trade binder or a shopping list.
//!
//! - Any Scryfall search finds cards (`t:dragon c:r mv<=4`), most played
//!   first, one page of up to 175; "+" puts one in the list.
//! - Lands opens every land type the Mana base window has (any-colour,
//!   triomes, shocks, the two-colour cycles, fetches, Pathways, MDFCs) for
//!   all colours, since a list has no commander to narrow them.
//! - Lists are kept on this device (`lists/<id>.json`), several of them,
//!   and can be copied as text or sent to a Mana Pool or TCGplayer cart.

use crate::scryfall::{self, Card};
use crate::{fit_window, is_narrow, manabase, net, share, storage, theme, touch_keyboard, App, Msg};
use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub type_line: Option<String>,
    pub count: u32,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct CardList {
    pub name: String,
    pub cards: Vec<Entry>,
    /// Lines of pasted lists that matched no card, as "count name", kept
    /// with the list until cleared so they can be fixed and pasted again.
    #[serde(default)]
    pub not_found: Vec<String>,
}

const PREFIX: &str = "lists/";
/// Which list was open last.
const CURRENT: &str = "lists-current";

impl CardList {
    pub fn count(&self, name: &str) -> u32 {
        self.cards.iter().find(|e| e.name == name).map_or(0, |e| e.count)
    }

    pub fn total(&self) -> u32 {
        self.cards.iter().map(|e| e.count).sum()
    }

    pub fn add(&mut self, id: &str, name: &str, type_line: Option<String>) {
        self.add_n(id, name, type_line, 1);
    }

    /// `n` more of a card; a card already in the list keeps its row.
    pub fn add_n(&mut self, id: &str, name: &str, type_line: Option<String>, n: u32) {
        if n == 0 {
            return;
        }
        match self.cards.iter_mut().find(|e| e.name == name) {
            Some(e) => e.count = e.count.saturating_add(n),
            None => self.cards.push(Entry { id: id.into(), name: name.into(), type_line, count: n }),
        }
    }

    /// One more or fewer; at none it leaves the list.
    pub fn change(&mut self, name: &str, delta: i32) {
        if let Some(e) = self.cards.iter_mut().find(|e| e.name == name) {
            e.count = (e.count as i32 + delta).max(0) as u32;
        }
        self.cards.retain(|e| e.count > 0);
    }

    pub fn remove(&mut self, name: &str) {
        self.cards.retain(|e| e.name != name);
    }

    /// "1 Sol Ring" a line: what Moxfield, Archidekt and both carts read.
    pub fn text(&self) -> String {
        self.cards.iter().map(|e| format!("{} {}\n", e.count, e.name)).collect()
    }

    fn title(&self) -> &str {
        if self.name.trim().is_empty() { "Untitled list" } else { self.name.trim() }
    }
}

/// A new list's storage key: the time, so names can change freely.
fn new_key() -> String {
    let ms = web_time::SystemTime::now().duration_since(web_time::SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    format!("{PREFIX}{ms}.json")
}

fn read(key: &str) -> Option<CardList> {
    serde_json::from_slice(&storage::read(key)?).ok()
}

/// Every saved list: (key, name), by name.
fn saved() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> =
        storage::keys(PREFIX).into_iter().filter_map(|k| read(&k).map(|l| (k, l.title().to_string()))).collect();
    out.sort_by_key(|(_, n)| n.to_lowercase());
    out
}

pub enum Results {
    Idle,
    Searching,
    Done { total: u32, cards: Vec<Card> },
    Failed(String),
}

pub struct State {
    /// The open list and its storage key.
    pub key: String,
    pub list: CardList,
    pub query: String,
    /// Bumped per search, so a slow old reply can't overwrite a newer one.
    pub generation: u64,
    pub results: Results,
    pub lands_open: bool,
    /// Pathways and MDFCs in every colour, for the Lands window.
    pub mdfcs: manabase::Lands,
    /// On a phone, the list is showing instead of the search.
    pub show_list: bool,
    pub copied: bool,
    pub confirm_delete: bool,
    /// Prices were asked for the list's cards since it was opened.
    pub priced: bool,
    pub error: Option<String>,
    pub paste: Paste,
}

/// The Paste a list window.
#[derive(Default)]
pub struct Paste {
    pub open: bool,
    pub text: String,
    pub busy: bool,
    /// What the last paste did, shown in the window until it's closed.
    pub report: Option<Report>,
    pub error: Option<String>,
}

pub struct Report {
    pub added: u32,
    pub different: usize,
    pub corrected: Vec<(String, String)>,
    pub not_found: Vec<String>,
}

impl State {
    /// The list open last time, or a new one.
    pub fn new() -> Self {
        let last = storage::read(CURRENT).and_then(|b| String::from_utf8(b).ok());
        let (key, list) = match last.as_deref().and_then(|k| read(k).map(|l| (k.to_string(), l))) {
            Some(found) => found,
            None => (new_key(), CardList::default()),
        };
        State {
            key,
            list,
            query: String::new(),
            generation: 0,
            results: Results::Idle,
            lands_open: false,
            mdfcs: manabase::Lands::NotLoaded,
            show_list: false,
            copied: false,
            confirm_delete: false,
            priced: false,
            error: None,
            paste: Paste::default(),
        }
    }

    /// A pasted list's cards go into the open list, and what wasn't found
    /// joins its Did Not Find list.
    pub fn take_import(&mut self, r: crate::importer::ListImport) {
        let added = r.cards.iter().map(|(_, n)| *n).sum();
        let mut names: Vec<&str> = r.cards.iter().map(|(c, _)| c.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        let different = names.len();
        for (c, n) in &r.cards {
            self.list.add_n(&c.id, &c.name, c.type_line.clone(), *n);
        }
        for line in &r.not_found {
            if !self.list.not_found.contains(line) {
                self.list.not_found.push(line.clone());
            }
        }
        self.paste.busy = false;
        self.paste.text.clear();
        self.paste.report = Some(Report { added, different, corrected: r.corrected, not_found: r.not_found });
        self.save();
    }

    /// Saved on every change. An empty list that was never named isn't kept.
    fn save(&mut self) {
        self.copied = false;
        if self.list.cards.is_empty() && self.list.not_found.is_empty() && self.list.name.trim().is_empty() {
            storage::remove(&self.key);
            return;
        }
        let json = serde_json::to_vec(&self.list).expect("a list always serialises");
        self.error = storage::write(&self.key, &json).err();
        let _ = storage::write(CURRENT, self.key.as_bytes());
    }

    fn open(&mut self, key: String) {
        if let Some(list) = read(&key) {
            self.key = key;
            self.list = list;
            self.priced = false;
            self.confirm_delete = false;
            self.copied = false;
            self.paste.report = None;
            let _ = storage::write(CURRENT, self.key.as_bytes());
        }
    }

    fn start_new(&mut self) {
        self.key = new_key();
        self.list = CardList::default();
        self.confirm_delete = false;
        self.copied = false;
        self.paste.report = None;
    }
}

/// Clicks in the page, applied once drawing is done.
enum Edit {
    Add { id: String, name: String, type_line: Option<String> },
    Change(String, i32),
    Remove(String),
    Search,
    ClearNotFound,
}

const EXAMPLES: [(&str, &str); 5] = [
    ("Dragons", "t:dragon"),
    ("Card draw in blue", "otag:draw c:u"),
    ("Ramp under $1", "otag:ramp usd<1"),
    ("Board wipes", "otag:board-wipe"),
    ("Commanders", "is:commander"),
];

impl App {
    pub(crate) fn list_page(&mut self, ctx: &egui::Context) {
        self.price_list_cards(ctx);
        let mut edits = Vec::new();
        if is_narrow(ctx) {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let n = self.list.list.total();
                    ui.selectable_value(&mut self.list.show_list, false, RichText::new("🔍 Find cards").size(16.0));
                    ui.selectable_value(&mut self.list.show_list, true, RichText::new(format!("📝 My list ({n})")).size(16.0));
                });
                ui.separator();
                if self.list.show_list {
                    self.list_panel(ui, &mut edits);
                } else {
                    self.search_panel(ui, &mut edits);
                }
            });
        } else {
            egui::SidePanel::right("card-list")
                .default_width(340.0)
                .resizable(true)
                .show(ctx, |ui| self.list_panel(ui, &mut edits));
            egui::CentralPanel::default().show(ctx, |ui| self.search_panel(ui, &mut edits));
        }
        self.list_lands_window(ctx, &mut edits);
        self.paste_window(ctx);
        self.apply_list_edits(edits, ctx);
    }

    /// Looks up the pasted text; the answer comes back as `Msg::ListImport`.
    fn import_pasted(&mut self, ctx: &egui::Context) {
        let text = self.list.paste.text.clone();
        if text.trim().is_empty() {
            return;
        }
        self.list.paste.busy = true;
        self.list.paste.error = None;
        self.list.paste.report = None;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        net::spawn(async move {
            let _ = tx.send(Msg::ListImport(crate::importer::resolve_list(&text).await));
            ctx.request_repaint();
        });
    }

    fn paste_window(&mut self, ctx: &egui::Context) {
        if !self.list.paste.open {
            return;
        }
        let mut open = true;
        let mut go = false;
        fit_window(ctx, egui::Window::new("Paste a list"), 460.0).open(&mut open).default_height(520.0).show(ctx, |ui| {
            theme::card_text(ui);
            let p = &mut self.list.paste;
            ui.label(
                RichText::new(
                    "One card a line, with how many: \"4 Lightning Bolt\" or \"4x Lightning Bolt\". \
                     Moxfield and Archidekt exports work too. Cards are added to this list; \
                     misspelt names are put right where they can be.",
                )
                .weak(),
            );
            egui::ScrollArea::vertical().id_salt("paste-text").max_height(220.0).show(ui, |ui| {
                touch_keyboard::note(ui.add(
                    egui::TextEdit::multiline(&mut p.text)
                        .hint_text("4 Lightning Bolt\n1 Sol Ring\n12 Mountain")
                        .desired_rows(10)
                        .desired_width(f32::INFINITY),
                ));
            });
            ui.horizontal(|ui| {
                if ui.add_enabled(!p.busy && !p.text.trim().is_empty(), egui::Button::new("📥 Add to list")).clicked() {
                    go = true;
                }
                if p.busy {
                    ui.spinner();
                    ui.label("Looking up cards on Scryfall…");
                }
            });
            if let Some(e) = &p.error {
                ui.colored_label(theme::error(), e);
            }
            if let Some(r) = &p.report {
                ui.separator();
                let s = |n: usize| if n == 1 { "" } else { "s" };
                ui.label(
                    RichText::new(format!("Added {} card{} ({} different).", r.added, s(r.added as usize), r.different))
                        .color(theme::good()),
                );
                if !r.corrected.is_empty() {
                    ui.label(RichText::new(format!("Corrected {} name{}:", r.corrected.len(), s(r.corrected.len()))).strong());
                    for (was, now) in &r.corrected {
                        ui.label(format!("{was}  →  {now}"));
                    }
                }
                if !r.not_found.is_empty() {
                    ui.colored_label(
                        theme::error(),
                        RichText::new(format!("Did not find {} line{} (kept under Did Not Find):", r.not_found.len(), s(r.not_found.len())))
                            .strong(),
                    );
                    for line in &r.not_found {
                        ui.label(line);
                    }
                }
            }
        });
        if go {
            self.import_pasted(ctx);
        }
        if !open {
            self.list.paste = Paste::default();
        }
    }

    fn apply_list_edits(&mut self, edits: Vec<Edit>, ctx: &egui::Context) {
        let mut changed = false;
        for e in edits {
            match e {
                Edit::Add { id, name, type_line } => {
                    self.list.list.add(&id, &name, type_line);
                    changed = true;
                }
                Edit::Change(name, d) => {
                    self.list.list.change(&name, d);
                    changed = true;
                }
                Edit::Remove(name) => {
                    self.list.list.remove(&name);
                    changed = true;
                }
                Edit::Search => self.search_list_cards(ctx),
                Edit::ClearNotFound => {
                    self.list.list.not_found.clear();
                    changed = true;
                }
            }
        }
        if changed {
            self.list.save();
        }
    }

    fn search_list_cards(&mut self, ctx: &egui::Context) {
        let query = self.list.query.trim().to_string();
        if query.is_empty() {
            return;
        }
        self.list.generation += 1;
        self.list.results = Results::Searching;
        let (generation, tx, ctx) = (self.list.generation, self.tx.clone(), ctx.clone());
        net::spawn(async move {
            let result = scryfall::search(&query).await;
            let _ = tx.send(Msg::ListSearch { generation, result });
            ctx.request_repaint();
        });
    }

    /// Prices for a list opened from storage (search results bring their own).
    fn price_list_cards(&mut self, ctx: &egui::Context) {
        if self.list.priced {
            return;
        }
        self.list.priced = true;
        let ids: Vec<String> =
            self.list.list.cards.iter().map(|e| e.id.clone()).filter(|id| !self.prices.contains_key(id)).collect();
        if ids.is_empty() {
            return;
        }
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        net::spawn(async move {
            if let Ok(cards) = scryfall::cards_by_id(&ids).await {
                let _ = tx.send(Msg::Prices(cards.into_iter().map(|c| (c.id, c.prices)).collect()));
                ctx.request_repaint();
            }
        });
    }

    fn search_panel(&mut self, ui: &mut egui::Ui, edits: &mut Vec<Edit>) {
        theme::card_text(ui);
        ui.heading("Find cards");
        // On a phone the field takes the whole line and the buttons wrap under it.
        ui.horizontal_wrapped(|ui| {
            let avail = ui.available_width();
            let width = if avail < 480.0 { avail } else { avail - 170.0 };
            let field = touch_keyboard::note(ui.add(
                egui::TextEdit::singleline(&mut self.list.query)
                    .hint_text("Scryfall search: t:dragon c:r mv<=4")
                    .desired_width(width),
            ));
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.add_enabled(!self.list.query.trim().is_empty(), egui::Button::new("Search")).clicked() || enter {
                edits.push(Edit::Search);
            }
            if ui.button("🏔 Lands").on_hover_text("Every land type from the Mana base window").clicked() {
                self.list.lands_open = true;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Any Scryfall search works; see its").weak());
            ui.hyperlink_to("search syntax", "https://scryfall.com/docs/syntax");
            ui.label(RichText::new("or try:").weak());
            for (label, q) in EXAMPLES {
                if ui.small_button(label).on_hover_text(q).clicked() {
                    self.list.query = q.to_string();
                    edits.push(Edit::Search);
                }
            }
        });
        ui.separator();
        match &self.list.results {
            Results::Idle => {
                ui.label(RichText::new("Search for cards, then press + to put them in your list.").weak());
            }
            Results::Searching => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Searching Scryfall…");
                });
            }
            Results::Failed(e) => {
                ui.colored_label(theme::error(), format!("Couldn't search: {e}"));
            }
            Results::Done { cards, .. } if cards.is_empty() => {
                ui.label("No cards match that search.");
            }
            Results::Done { total, cards } => {
                let note = if *total as usize > cards.len() {
                    format!("{total} cards; the {} most played are shown. Add to the search to narrow it.", cards.len())
                } else {
                    format!("{total} cards, most played first.")
                };
                ui.label(RichText::new(note).weak());
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    for c in cards {
                        ui.horizontal(|ui| {
                            if ui.button("+").on_hover_text("Add to your list").clicked() {
                                edits.push(Edit::Add { id: c.id.clone(), name: c.name.clone(), type_line: c.type_line.clone() });
                            }
                            let n = self.list.list.count(&c.name);
                            if n > 0 {
                                ui.label(RichText::new(format!("{n}×")).color(theme::good()))
                                    .on_hover_text(format!("{n} in your list"));
                            }
                            price_label(ui, self.card_price(&c.id, "nonfoil"));
                            short_name(ui, &c.name, c.image_url());
                            if let Some(t) = c.type_line.as_ref().filter(|_| ui.available_width() > 60.0) {
                                ui.add(egui::Label::new(RichText::new(t).weak()).truncate());
                            }
                        });
                    }
                });
            }
        }
    }

    fn list_panel(&mut self, ui: &mut egui::Ui, edits: &mut Vec<Edit>) {
        theme::card_text(ui);
        ui.horizontal(|ui| {
            ui.label("List:");
            let name = touch_keyboard::note(ui.add(
                egui::TextEdit::singleline(&mut self.list.list.name).hint_text("Name this list").desired_width(f32::INFINITY),
            ));
            if name.changed() {
                self.list.save();
            }
        });
        let mut open = None;
        ui.horizontal_wrapped(|ui| {
            let others: Vec<(String, String)> = saved().into_iter().filter(|(k, _)| *k != self.list.key).collect();
            ui.add_enabled_ui(!others.is_empty(), |ui| {
                ui.menu_button("📂 Open…", |ui| {
                    for (k, n) in others {
                        if ui.button(n).clicked() {
                            open = Some(k);
                            ui.close_menu();
                        }
                    }
                })
                .response
                .on_disabled_hover_text("No other lists saved yet");
            });
            if ui.button("➕ New list").clicked() {
                self.list.start_new();
            }
            if ui.button("📥 Paste a list").on_hover_text("Add many cards at once from a pasted list").clicked() {
                self.list.paste.open = true;
            }
            if self.list.confirm_delete {
                ui.label("Delete this list?");
                if ui.button(RichText::new("Delete").color(theme::error())).clicked() {
                    storage::remove(&self.list.key);
                    storage::remove(CURRENT);
                    self.list.start_new();
                }
                if ui.button("Keep it").clicked() {
                    self.list.confirm_delete = false;
                }
            } else if ui.add_enabled(!self.list.list.cards.is_empty(), egui::Button::new("🗑 Delete")).clicked() {
                self.list.confirm_delete = true;
            }
        });
        if let Some(k) = open {
            self.list.open(k);
            self.price_list_cards(ui.ctx());
        }
        if let Some(e) = &self.list.error {
            ui.colored_label(theme::error(), format!("Couldn't save the list: {e}"));
        }

        let total = self.list.list.total();
        let mut sum = 0.0;
        let mut unpriced = 0;
        for e in &self.list.list.cards {
            match self.card_price(&e.id, "nonfoil") {
                Some(p) => sum += p * e.count as f32,
                None => unpriced += e.count,
            }
        }
        let mut summary = format!("{total} card{}, ${sum:.2}", if total == 1 { "" } else { "s" });
        if unpriced > 0 {
            summary.push_str(&format!(" ({unpriced} not priced)"));
        }
        ui.label(RichText::new(summary).strong())
            .on_hover_text(format!("At {}, cheapest printing", self.price_source.label()));

        let has = !self.list.list.cards.is_empty();
        ui.horizontal_wrapped(|ui| {
            let copy = if self.list.copied { "✔ Copied" } else { "📋 Copy as text" };
            if ui.add_enabled(has, egui::Button::new(copy)).on_hover_text("\"1 Sol Ring\" a line").clicked() {
                ui.ctx().copy_text(self.list.list.text());
                self.list.copied = true;
            }
            for (format, store) in [(share::Format::ManaPool, "Mana Pool"), (share::Format::TcgPlayer, "TCGplayer")] {
                let button = ui.add_enabled(has, egui::Button::new(format!("🛒 {store}")));
                if button.on_hover_text(format!("Open a {store} cart with this list")).clicked() {
                    if let Some(url) = share::cart_url(format, &self.list.list.text()) {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    }
                }
            }
        });
        ui.separator();
        if !self.list.list.not_found.is_empty() {
            let n = self.list.list.not_found.len();
            let header = RichText::new(format!("Did Not Find ({n})")).strong().color(theme::error());
            egui::CollapsingHeader::new(header).id_salt("list-not-found").default_open(true).show(ui, |ui| {
                ui.label(RichText::new("Pasted lines that matched no card. Fix them and paste them again.").weak());
                for line in &self.list.list.not_found {
                    ui.label(line);
                }
                ui.horizontal(|ui| {
                    if ui.button("📋 Copy").on_hover_text("Copy these lines, to fix and paste again").clicked() {
                        ui.ctx().copy_text(self.list.list.not_found.join("\n"));
                    }
                    if ui.button("Clear").clicked() {
                        edits.push(Edit::ClearNotFound);
                    }
                });
            });
            ui.separator();
        }
        if !has {
            ui.label(RichText::new("Empty. Search for cards, press 🏔 Lands, or 📥 Paste a list.").weak());
            return;
        }
        egui::ScrollArea::vertical().id_salt("card-list-rows").auto_shrink([false, false]).show(ui, |ui| {
            for e in &self.list.list.cards {
                ui.horizontal(|ui| {
                    if ui.small_button("×").on_hover_text("Take it out of the list").clicked() {
                        edits.push(Edit::Remove(e.name.clone()));
                    }
                    if ui.small_button("−").on_hover_text("One fewer").clicked() {
                        edits.push(Edit::Change(e.name.clone(), -1));
                    }
                    ui.label(RichText::new(e.count.to_string()).strong());
                    if ui.small_button("+").on_hover_text("One more").clicked() {
                        edits.push(Edit::Change(e.name.clone(), 1));
                    }
                    price_label(ui, self.card_price(&e.id, "nonfoil"));
                    short_name(ui, &e.name, scryfall::image_url_for_id(&e.id));
                });
            }
        });
    }

    fn list_lands_window(&mut self, ctx: &egui::Context, edits: &mut Vec<Edit>) {
        if !self.list.lands_open {
            return;
        }
        if matches!(self.mana_lands, manabase::Lands::NotLoaded) {
            self.load_mana_lands(ctx);
        }
        if matches!(self.list.mdfcs, manabase::Lands::NotLoaded) {
            self.list.mdfcs = manabase::Lands::Loading;
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            net::spawn(async move {
                let all: Vec<String> = ["W", "U", "B", "R", "G"].iter().map(|s| s.to_string()).collect();
                let _ = tx.send(Msg::ListMdfcs(manabase::load_mdfcs(&all).await));
                ctx.request_repaint();
            });
        }
        let mut open = true;
        let mut retry = false;
        fit_window(ctx, egui::Window::new("Lands"), 460.0).open(&mut open).default_height(560.0).show(ctx, |ui| {
            theme::card_text(ui);
            ui.label(RichText::new("Every land type from the Mana base window, in all colours. Tick one to put it in your list.").weak());
            ui.separator();
            egui::ScrollArea::vertical().scroll_bar_visibility(manabase::NO_BAR).show(ui, |ui| {
                match &self.mana_lands {
                    manabase::Lands::Loaded(cards) => {
                        for t in manabase::land_types() {
                            let found: Vec<(&Card, Option<&str>)> = t
                                .lands
                                .iter()
                                .filter_map(|(n, note)| cards.iter().find(|c| c.name == *n).map(|c| (c, *note)))
                                .collect();
                            self.land_section(ui, edits, t.title, t.about, &found);
                        }
                    }
                    manabase::Lands::Failed(e) => {
                        ui.colored_label(theme::error(), format!("Couldn't look up lands: {e}"));
                        retry = ui.button("Try again").clicked();
                    }
                    _ => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Looking up lands on Scryfall…");
                        });
                    }
                }
                match &self.list.mdfcs {
                    manabase::Lands::Loaded(cards) => {
                        let (paths, spells): (Vec<&Card>, Vec<&Card>) =
                            cards.iter().partition(|c| c.type_line.as_deref().is_some_and(manabase::is_pathway));
                        let paths: Vec<(&Card, Option<&str>)> = paths.into_iter().map(|c| (c, None)).collect();
                        let kinds: Vec<String> =
                            spells.iter().map(|c| c.type_line.as_deref().map(manabase::front_kind).unwrap_or_default()).collect();
                        let spells: Vec<(&Card, Option<&str>)> =
                            spells.into_iter().zip(kinds.iter()).map(|(c, k)| (c, Some(k.as_str()))).collect();
                        let about = "A land on both sides: choose its colour as you play it.";
                        self.land_section(ui, edits, "Pathways", about, &paths);
                        self.land_section(ui, edits, "MDFCs", "A spell on the front, a land on the back.", &spells);
                    }
                    manabase::Lands::Failed(e) => {
                        ui.colored_label(theme::error(), format!("Couldn't find Pathways and MDFCs: {e}"));
                    }
                    _ => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Finding Pathways and MDFCs…");
                        });
                    }
                }
            });
        });
        if retry {
            self.load_mana_lands(ctx);
        }
        self.list.lands_open = open;
    }

    /// One land type, folded: "(2 of 10 in list)" on the header, an Add all
    /// box, and a tick per land.
    fn land_section(&self, ui: &mut egui::Ui, edits: &mut Vec<Edit>, title: &str, about: &str, lands: &[(&Card, Option<&str>)]) {
        let list = &self.list.list;
        let in_list = lands.iter().filter(|(c, _)| list.count(&c.name) > 0).count();
        let header = if in_list > 0 {
            format!("{title}   ({in_list} of {} in list)", lands.len())
        } else {
            format!("{title}   ({})", lands.len())
        };
        egui::CollapsingHeader::new(RichText::new(header).strong()).id_salt(("list-lands", title)).show(ui, |ui| {
            ui.label(RichText::new(about).weak());
            let mut all = in_list == lands.len() && !lands.is_empty();
            if ui.checkbox(&mut all, format!("Add all ({})", lands.len())).changed() {
                for (c, _) in lands {
                    match (all, list.count(&c.name) > 0) {
                        (true, false) => edits.push(add(c)),
                        (false, true) => edits.push(Edit::Remove(c.name.clone())),
                        _ => {}
                    }
                }
            }
            for (c, note) in lands {
                ui.horizontal_wrapped(|ui| {
                    let mut on = list.count(&c.name) > 0;
                    let (full, image) = (c.name.clone(), c.image_url());
                    let resp = ui.checkbox(&mut on, manabase::front_name(&c.name)).on_hover_ui(move |ui| {
                        ui.label(&full);
                        ui.add(egui::Image::new(image.as_str()).max_width(240.0));
                    });
                    if resp.changed() {
                        edits.push(if on { add(c) } else { Edit::Remove(c.name.clone()) });
                    }
                    price_label(ui, self.card_price(&c.id, "nonfoil"));
                    if let Some(n) = note {
                        ui.label(RichText::new(*n).weak());
                    }
                });
            }
        });
        ui.add_space(4.0);
    }
}

fn add(c: &Card) -> Edit {
    Edit::Add { id: c.id.clone(), name: c.name.clone(), type_line: c.type_line.clone() }
}

/// The card's name, cut short to the space left (a whole MDFC name is wider
/// than a phone), with the full name and picture on hover.
fn short_name(ui: &mut egui::Ui, name: &str, image: String) {
    let full = name.to_string();
    ui.add(egui::Label::new(name).truncate()).on_hover_ui(move |ui| {
        ui.label(&full);
        ui.add(egui::Image::new(image.as_str()).max_width(240.0));
    });
}

fn price_label(ui: &mut egui::Ui, price: Option<f32>) {
    match price {
        Some(p) => ui.label(format!("${p:.2}")),
        None => ui.label(RichText::new("?").weak()).on_hover_text("No price known (yet)"),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_text() {
        let mut l = CardList::default();
        l.add("a", "Sol Ring", None);
        l.add("a", "Sol Ring", None);
        l.add("b", "Arcane Signet", None);
        assert_eq!(l.total(), 3);
        assert_eq!(l.text(), "2 Sol Ring\n1 Arcane Signet\n");
        l.change("Sol Ring", -2);
        assert_eq!(l.count("Sol Ring"), 0);
        assert_eq!(l.cards.len(), 1);
        l.remove("Arcane Signet");
        assert!(l.cards.is_empty());
    }
}
