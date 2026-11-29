//! EDH Builder: pick a legal Commander, then see the cards that work best with it.
//!
//! Threading in one paragraph: egui redraws the window many times a second, so
//! a slow web request must never run on that thread. Each request runs on its
//! own short-lived background thread and posts its result back through a
//! channel (`Msg`); `update` drains the channel at the start of every frame.

mod deck;
mod edhrec;
mod inventory_ui;
mod manabase;
mod manapool;
mod net;
mod scryfall;

use eframe::egui::{self, Color32, RichText};
use edhrec::{CardList, CardView};
use scryfall::Card;
use std::sync::mpsc::{channel, Receiver, Sender};

const COLOURS: [(&str, &str); 5] = [
    ("W", "White"),
    ("U", "Blue"),
    ("B", "Black"),
    ("R", "Red"),
    ("G", "Green"),
];

enum Msg {
    Commanders { generation: u64, result: Result<scryfall::SearchPage, String> },
    Suggestions { commander_id: String, result: Result<Suggestions, String> },
    /// A deck card's type line, looked up after it was added.
    CardType { commander_id: String, name: String, type_line: Option<String> },
    /// The Mana base window's fixed lands, looked up once.
    ManaLands(Result<Vec<Card>, String>),
}

/// A click in the deck panel, applied once drawing is done.
enum DeckEdit {
    Remove(String),
    Basic(&'static str, i32),
}

enum Suggestions {
    Edhrec(Vec<CardList>),
    /// EDHREC had no page, so: the most-played cards in the commander's colours.
    Popular(Vec<Card>),
}

enum SuggestState {
    Idle,
    Loading,
    Edhrec { lists: Vec<CardList>, best: Vec<CardView> },
    Popular(Vec<Card>),
    Failed(String),
}

#[derive(PartialEq)]
enum Tab {
    Builder,
    Inventory,
}

struct App {
    tab: Tab,
    inventory: inventory_ui::InventoryTab,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,

    search_text: String,
    colours: [bool; 5],
    colourless: bool,
    exact_colours: bool,
    searching: bool,
    /// Bumped per search, so a slow old reply can't overwrite a newer one.
    search_generation: u64,
    results: Vec<Card>,
    total_results: u32,
    search_error: Option<String>,

    commander: Option<Card>,
    suggestions: SuggestState,
    /// 0 = "Best synergy"; n = EDHREC's list n-1.
    category: usize,

    /// The chosen commander's deck. `None` until a commander is picked.
    deck: Option<deck::Deck>,
    /// The last save failure, shown in the deck panel until a save works.
    deck_error: Option<String>,

    mana_open: bool,
    mana_lands: manabase::Lands,
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        let (tx, rx) = channel();
        let mut app = Self {
            tab: Tab::Builder,
            inventory: inventory_ui::InventoryTab::new(),
            tx,
            rx,
            search_text: String::new(),
            colours: [false; 5],
            colourless: false,
            exact_colours: true,
            searching: false,
            search_generation: 0,
            results: Vec::new(),
            total_results: 0,
            search_error: None,
            commander: None,
            suggestions: SuggestState::Idle,
            category: 0,
            deck: None,
            deck_error: None,
            mana_open: false,
            mana_lands: manabase::Lands::NotLoaded,
        };
        app.start_search(ctx); // open on the most popular commanders
        app
    }

    /// Scryfall does the legality work: `is:commander` means "may lead a deck"
    /// (legendary creatures plus the cards that say they can be your commander),
    /// and `legal:commander` drops the banned ones.
    fn commander_query(&self) -> String {
        let mut q = String::from("is:commander legal:commander");
        let letters: String = COLOURS
            .iter()
            .zip(self.colours)
            .filter(|(_, on)| *on)
            .map(|((l, _), _)| *l)
            .collect();
        if self.colourless {
            q.push_str(" id=c");
        } else if !letters.is_empty() {
            q.push_str(if self.exact_colours { " id=" } else { " id<=" });
            q.push_str(&letters);
        }
        let text = self.search_text.trim();
        if !text.is_empty() {
            q.push(' ');
            q.push_str(text);
        }
        q
    }

    fn start_search(&mut self, ctx: &egui::Context) {
        self.search_generation += 1;
        self.searching = true;
        self.search_error = None;
        let (generation, query, tx, ctx) =
            (self.search_generation, self.commander_query(), self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = scryfall::search(&query);
            let _ = tx.send(Msg::Commanders { generation, result });
            ctx.request_repaint();
        });
    }

    fn choose_commander(&mut self, card: Card, ctx: &egui::Context) {
        self.suggestions = SuggestState::Loading;
        self.category = 0;
        let (id, name, identity, tx, ctx) = (
            card.id.clone(),
            card.name.clone(),
            card.color_identity.clone(),
            self.tx.clone(),
            ctx.clone(),
        );
        // Each commander keeps its own deck; pick up where it was left.
        let deck = deck::Deck::load(&card.id, &card.name);
        let untyped: Vec<(String, String)> =
            deck.cards.iter().filter(|c| c.type_line.is_none()).map(|c| (c.id.clone(), c.name.clone())).collect();
        self.deck = Some(deck);
        self.deck_error = None;
        for (card_id, card_name) in untyped {
            self.look_up_type(&card.id, card_id, card_name, &ctx);
        }
        self.commander = Some(card);
        std::thread::spawn(move || {
            let result = match edhrec::commander_lists(&name) {
                Ok(Some(lists)) => Ok(Suggestions::Edhrec(lists)),
                Ok(None) => {
                    // Colour identity is the deck's hard limit: every card must
                    // fit inside it, which is exactly Scryfall's `id<=`.
                    let ci = if identity.is_empty() { "c".to_string() } else { identity.concat() };
                    let q = format!("legal:commander -t:basic id<={ci} -!\"{name}\"");
                    scryfall::search(&q).map(|p| Suggestions::Popular(p.data))
                }
                Err(e) => Err(e),
            };
            let _ = tx.send(Msg::Suggestions { commander_id: id, result });
            ctx.request_repaint();
        });
    }

    /// Adds a card to the deck (ignored if it's already there) and saves.
    /// EDHREC's lists carry no card types, so those are looked up on Scryfall.
    fn add_to_deck(&mut self, id: String, name: String, type_line: Option<String>, ctx: &egui::Context) {
        let Some(deck) = &mut self.deck else { return };
        let needs_type = type_line.is_none();
        if !deck.add(&id, &name, type_line) {
            return;
        }
        let commander_id = deck.commander_id.clone();
        self.save_deck();
        if needs_type {
            self.look_up_type(&commander_id, id, name, ctx);
        }
    }

    fn look_up_type(&self, commander_id: &str, card_id: String, name: String, ctx: &egui::Context) {
        let (commander_id, tx, ctx) = (commander_id.to_string(), self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            // A failed lookup just leaves the card under "Other".
            let type_line = scryfall::card(&card_id).ok().flatten().and_then(|c| c.type_line);
            let _ = tx.send(Msg::CardType { commander_id, name, type_line });
            ctx.request_repaint();
        });
    }

    fn apply_deck_edit(&mut self, edit: DeckEdit) {
        let Some(deck) = &mut self.deck else { return };
        match edit {
            DeckEdit::Remove(name) => deck.remove(&name),
            DeckEdit::Basic(land, delta) => deck.change_basic(land, delta),
        }
        self.save_deck();
    }

    /// Opens the Mana base window, looking its lands up the first time.
    fn open_mana_base(&mut self, ctx: &egui::Context) {
        self.mana_open = true;
        if matches!(self.mana_lands, manabase::Lands::NotLoaded | manabase::Lands::Failed(_)) {
            self.mana_lands = manabase::Lands::Loading;
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Msg::ManaLands(manabase::load()));
                ctx.request_repaint();
            });
        }
    }

    fn mana_base_window(&mut self, ctx: &egui::Context) {
        let (Some(deck), Some(cmd)) = (&self.deck, &self.commander) else { return };
        let utility = match &self.suggestions {
            SuggestState::Edhrec { lists, .. } => Some(manabase::top_utility(lists)),
            _ => None,
        };
        let mut open = self.mana_open;
        let mut edits = Vec::new();
        egui::Window::new(format!("Mana base: {}", cmd.name))
            .open(&mut open)
            .default_width(380.0)
            .default_height(560.0)
            .show(ctx, |ui| {
                edits = manabase::show(ui, deck, &cmd.color_identity, &self.mana_lands, utility.as_deref());
            });
        self.mana_open = open;
        for edit in edits {
            match edit {
                manabase::Edit::Add { id, name, type_line } => self.add_to_deck(id, name, type_line, ctx),
                manabase::Edit::Remove(name) => self.apply_deck_edit(DeckEdit::Remove(name)),
                manabase::Edit::Reload => self.open_mana_base(ctx),
            }
        }
    }

    fn save_deck(&mut self) {
        if let Some(deck) = &self.deck {
            self.deck_error = deck.save().err();
        }
    }

    fn drain_messages(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Commanders { generation, result } if generation == self.search_generation => {
                    self.searching = false;
                    match result {
                        Ok(page) => {
                            self.total_results = page.total_cards;
                            self.results = page.data;
                        }
                        Err(e) => self.search_error = Some(e),
                    }
                }
                Msg::Commanders { .. } => {} // stale
                Msg::Suggestions { commander_id, result } => {
                    if self.commander.as_ref().map(|c| &c.id) != Some(&commander_id) {
                        continue; // user picked someone else meanwhile
                    }
                    self.suggestions = match result {
                        Ok(Suggestions::Edhrec(lists)) => {
                            let best = best_synergy(&lists);
                            SuggestState::Edhrec { lists, best }
                        }
                        Ok(Suggestions::Popular(cards)) => SuggestState::Popular(cards),
                        Err(e) => SuggestState::Failed(e),
                    };
                }
                Msg::ManaLands(result) => {
                    self.mana_lands = match result {
                        Ok(cards) => manabase::Lands::Loaded(cards),
                        Err(e) => manabase::Lands::Failed(e),
                    };
                }
                Msg::CardType { commander_id, name, type_line } => {
                    let Some(type_line) = type_line else { continue };
                    match &mut self.deck {
                        Some(deck) if deck.commander_id == commander_id => {
                            deck.set_type_line(&name, type_line);
                            self.save_deck();
                        }
                        // Its deck was switched away from first. Nothing lost:
                        // untyped cards are looked up again when it's reopened.
                        _ => {}
                    }
                }
            }
        }
    }

    fn commander_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("1. Find a commander");
        ui.add_space(4.0);

        let resp = ui.add(
            egui::TextEdit::singleline(&mut self.search_text)
                .hint_text("name, or Scryfall syntax e.g. o:tokens")
                .desired_width(f32::INFINITY),
        );
        let mut go = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

        ui.horizontal(|ui| {
            for (i, (letter, label)) in COLOURS.iter().enumerate() {
                let on = self.colours[i];
                let text = RichText::new(*letter).strong().color(if on { Color32::BLACK } else { pip_colour(letter) });
                let button = egui::Button::new(text).fill(if on { pip_colour(letter) } else { Color32::TRANSPARENT });
                if ui.add(button).on_hover_text(*label).clicked() {
                    self.colours[i] = !on;
                    self.colourless = false;
                    go = true;
                }
            }
            if ui.selectable_label(self.colourless, "Colourless").clicked() {
                self.colourless = !self.colourless;
                if self.colourless {
                    self.colours = [false; 5];
                }
                go = true;
            }
        });
        ui.horizontal(|ui| {
            go |= ui.radio_value(&mut self.exact_colours, true, "Exactly these").changed();
            go |= ui.radio_value(&mut self.exact_colours, false, "Within these").changed();
        });
        if ui.button("Search").clicked() {
            go = true;
        }
        if go {
            self.start_search(ui.ctx());
        }

        ui.separator();
        if self.searching {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Searching Scryfall…");
            });
        } else if let Some(e) = &self.search_error {
            ui.colored_label(Color32::LIGHT_RED, format!("Search failed: {e}"));
        } else if self.results.is_empty() {
            ui.label("No legal commanders match.");
        } else {
            let shown = self.results.len() as u32;
            let note = if shown < self.total_results {
                format!("{} commanders (showing the {shown} most played)", self.total_results)
            } else {
                format!("{shown} commanders, most played first")
            };
            ui.label(RichText::new(note).weak());
        }

        let mut picked = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (i, card) in self.results.iter().enumerate() {
                let selected = self.commander.as_ref().map(|c| &c.id) == Some(&card.id);
                ui.horizontal(|ui| {
                    identity_pips(ui, &card.color_identity);
                    let resp = ui.selectable_label(selected, &card.name);
                    let resp = resp.on_hover_ui(|ui| {
                        ui.add(egui::Image::new(card.image_url()).max_width(240.0));
                    });
                    if resp.clicked() {
                        picked = Some(i);
                    }
                });
            }
        });
        if let Some(i) = picked {
            let card = self.results[i].clone();
            self.choose_commander(card, ui.ctx());
        }
    }

    fn main_panel(&mut self, ui: &mut egui::Ui) {
        let Some(cmd) = &self.commander else {
            ui.vertical_centered(|ui| {
                ui.add_space(120.0);
                ui.heading("Pick a commander on the left");
                ui.label("Hover a name to see the card. Click it to see what goes well with it.");
            });
            return;
        };

        ui.horizontal_top(|ui| {
            ui.add(egui::Image::new(cmd.image_url()).max_width(240.0));
            ui.vertical(|ui| {
                ui.heading(&cmd.name);
                ui.label(cmd.mana_cost());
                ui.label(RichText::new(cmd.type_line.clone().unwrap_or_default()).italics());
                ui.horizontal(|ui| {
                    ui.label("Colour identity:");
                    identity_pips(ui, &cmd.color_identity);
                });
                ui.add_space(6.0);
                ui.label(cmd.rules_text());
                ui.add_space(6.0);
                if let Some(rank) = cmd.edhrec_rank {
                    ui.label(RichText::new(format!("EDHREC popularity rank: #{rank}")).weak());
                }
                if let Some(usd) = &cmd.prices.usd {
                    ui.label(RichText::new(format!("This printing: ${usd}")).weak());
                }
            });
        });

        ui.separator();
        ui.heading("2. Cards that work with it");

        // A + click, applied after drawing (the lists are borrowed while drawn).
        let mut to_add: Option<(String, String, Option<String>)> = None;
        let deck = self.deck.as_ref();

        match &self.suggestions {
            SuggestState::Idle => {}
            SuggestState::Loading => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Asking EDHREC what this commander's decks play…");
                });
            }
            SuggestState::Failed(e) => {
                ui.colored_label(Color32::LIGHT_RED, format!("Couldn't load suggestions: {e}"));
            }
            SuggestState::Popular(cards) => {
                ui.label(
                    RichText::new(
                        "EDHREC has no data for this commander yet, so these are the most-played \
                         Commander cards that fit its colour identity (popularity, not synergy).",
                    )
                    .weak(),
                );
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    egui::Grid::new("popular").striped(true).show(ui, |ui| {
                        ui.label("");
                        ui.strong("Card");
                        ui.strong("Type");
                        ui.end_row();
                        for card in cards {
                            if add_button(ui, deck, &card.name) {
                                to_add = Some((card.id.clone(), card.name.clone(), card.type_line.clone()));
                            }
                            card_name(ui, &card.name, &card.image_url());
                            ui.label(RichText::new(card.type_line.clone().unwrap_or_default()).weak());
                            ui.end_row();
                        }
                    });
                });
            }
            SuggestState::Edhrec { lists, best } => {
                let current = if self.category == 0 {
                    "Best synergy".to_string()
                } else {
                    lists.get(self.category - 1).map(|l| l.header.clone()).unwrap_or_default()
                };
                ui.horizontal(|ui| {
                    ui.label("Show:");
                    egui::ComboBox::from_id_salt("category").selected_text(current).show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.category, 0, "Best synergy");
                        for (i, list) in lists.iter().enumerate() {
                            ui.selectable_value(&mut self.category, i + 1, &list.header);
                        }
                    });
                });
                ui.label(
                    RichText::new(
                        "Synergy: how much more this commander's decks play the card than other decks \
                         in the same colours. In decks: share of this commander's decks that run it.",
                    )
                    .weak(),
                );

                let rows: &[CardView] = if self.category == 0 {
                    best
                } else {
                    lists.get(self.category - 1).map(|l| l.cardviews.as_slice()).unwrap_or(&[])
                };
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    egui::Grid::new("suggestions").striped(true).num_columns(4).show(ui, |ui| {
                        ui.label("");
                        ui.strong("Card");
                        ui.strong("Synergy");
                        ui.strong("In decks");
                        ui.end_row();
                        for cv in rows {
                            if add_button(ui, deck, &cv.name) {
                                to_add = Some((cv.id.clone(), cv.name.clone(), None));
                            }
                            card_name(ui, &cv.name, &scryfall::image_url_for_id(&cv.id));
                            let syn = cv.synergy * 100.0;
                            let colour = if syn >= 20.0 {
                                Color32::from_rgb(110, 200, 110)
                            } else if syn < 0.0 {
                                Color32::GRAY
                            } else {
                                ui.visuals().text_color()
                            };
                            ui.colored_label(colour, format!("{syn:+.0}%"));
                            ui.label(format!("{:.0}%", cv.inclusion() * 100.0));
                            ui.end_row();
                        }
                    });
                });
            }
        }

        if let Some((id, name, type_line)) = to_add {
            self.add_to_deck(id, name, type_line, ui.ctx());
        }
    }

    fn deck_panel(&mut self, ui: &mut egui::Ui) {
        let (Some(deck), Some(cmd)) = (&self.deck, &self.commander) else { return };
        let mut edits = Vec::new();
        let mut open_mana = false;

        let count = deck.count();
        let colour = if count > deck::DECK_SIZE {
            Color32::LIGHT_RED
        } else if count == deck::DECK_SIZE {
            Color32::from_rgb(110, 200, 110)
        } else {
            ui.visuals().text_color()
        };
        ui.heading("3. Your deck");
        ui.colored_label(colour, RichText::new(format!("{count} / {} cards", deck::DECK_SIZE)).strong());
        if count > deck::DECK_SIZE {
            ui.colored_label(Color32::LIGHT_RED, format!("{} too many", count - deck::DECK_SIZE));
        }
        if let Some(e) = &self.deck_error {
            ui.colored_label(Color32::LIGHT_RED, format!("Not saved: {e}"));
        }
        if ui.button("Mana base…").on_hover_text("Triomes, shock lands, fetch lands and utility lands").clicked() {
            open_mana = true;
        }
        ui.separator();

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.strong("Commander");
            card_name(ui, &cmd.name, &cmd.image_url());
            ui.add_space(6.0);

            for (group, cards) in deck.grouped() {
                ui.strong(format!("{group} ({})", cards.len()));
                for c in cards {
                    ui.horizontal(|ui| {
                        if ui.small_button("×").on_hover_text("Remove from deck").clicked() {
                            edits.push(DeckEdit::Remove(c.name.clone()));
                        }
                        card_name(ui, &c.name, &scryfall::image_url_for_id(&c.id));
                    });
                }
                ui.add_space(6.0);
            }

            let basics = deck::basics_for(&cmd.color_identity);
            let total: u32 = basics.iter().map(|b| deck.basic(b)).sum();
            ui.strong(format!("Basic lands ({total})"));
            for land in basics {
                ui.horizontal(|ui| {
                    if ui.small_button("−").clicked() {
                        edits.push(DeckEdit::Basic(land, -1));
                    }
                    ui.label(format!("{:>2}", deck.basic(land)));
                    if ui.small_button("+").clicked() {
                        edits.push(DeckEdit::Basic(land, 1));
                    }
                    ui.label(land);
                });
            }

            if deck.cards.is_empty() {
                ui.add_space(10.0);
                ui.label(RichText::new("Click + next to a suggestion to add it.").weak());
            }
        });

        for edit in edits {
            self.apply_deck_edit(edit);
        }
        if open_mana {
            self.open_mana_base(ui.ctx());
        }
    }
}

/// The + in front of a suggestion; a ✓ instead if the card is already in.
fn add_button(ui: &mut egui::Ui, deck: Option<&deck::Deck>, name: &str) -> bool {
    match deck {
        Some(d) if d.contains(name) => {
            ui.add_enabled(false, egui::Button::new("✓").small()).on_disabled_hover_text("Already in your deck");
            false
        }
        Some(_) => ui.small_button("+").on_hover_text("Add to deck").clicked(),
        None => {
            ui.label("");
            false
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_messages();
        egui::TopBottomPanel::top("tabs").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Builder, RichText::new("Deck builder").heading());
                ui.selectable_value(&mut self.tab, Tab::Inventory, RichText::new("My inventory").heading());
            });
        });
        if self.tab == Tab::Inventory {
            self.inventory.show(ctx);
            return;
        }
        egui::SidePanel::left("commanders")
            .default_width(320.0)
            .resizable(true)
            .show(ctx, |ui| self.commander_panel(ui));
        if self.deck.is_some() {
            egui::SidePanel::right("deck")
                .default_width(300.0)
                .resizable(true)
                .show(ctx, |ui| self.deck_panel(ui));
        }
        egui::CentralPanel::default().show(ctx, |ui| self.main_panel(ui));
        if self.mana_open {
            self.mana_base_window(ctx);
        }
    }
}

/// Every card across EDHREC's lists, once each, highest synergy first.
fn best_synergy(lists: &[CardList]) -> Vec<CardView> {
    let mut seen = std::collections::HashSet::new();
    let mut all: Vec<CardView> = lists
        .iter()
        .flat_map(|l| l.cardviews.iter())
        .filter(|cv| seen.insert(cv.name.clone()))
        .cloned()
        .collect();
    all.sort_by(|a, b| b.synergy.total_cmp(&a.synergy));
    all.truncate(100);
    all
}

fn card_name(ui: &mut egui::Ui, name: &str, image_url: &str) {
    let url = image_url.to_string();
    ui.label(name).on_hover_ui(move |ui| {
        ui.add(egui::Image::new(url.as_str()).max_width(240.0));
    });
}

fn pip_colour(letter: &str) -> Color32 {
    match letter {
        "W" => Color32::from_rgb(248, 231, 185),
        "U" => Color32::from_rgb(80, 150, 220),
        "B" => Color32::from_rgb(150, 130, 140),
        "R" => Color32::from_rgb(230, 90, 70),
        "G" => Color32::from_rgb(70, 170, 100),
        _ => Color32::GRAY,
    }
}

fn identity_pips(ui: &mut egui::Ui, identity: &[String]) {
    let letters: Vec<&str> = if identity.is_empty() {
        vec!["C"]
    } else {
        identity.iter().map(String::as_str).collect()
    };
    ui.spacing_mut().item_spacing.x = 2.0;
    for l in letters {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), 5.5, pip_colour(l));
    }
    ui.spacing_mut().item_spacing.x = 8.0;
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("EDH Builder")
            .with_inner_size([1200.0, 800.0]),
        ..Default::default()
    };
    eframe::run_native(
        "EDH Builder",
        options,
        Box::new(|cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            Ok(Box::new(App::new(&cc.egui_ctx)))
        }),
    )
}
