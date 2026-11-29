//! EDH Builder: pick a legal Commander, then see the cards that work best with it.
//!
//! Threading in one paragraph: egui redraws the window many times a second, so
//! a slow web request must never run on that thread. Each request runs on its
//! own short-lived background thread and posts its result back through a
//! channel (`Msg`); `update` drains the channel at the start of every frame.

mod edhrec;
mod inventory_ui;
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
                        ui.strong("Card");
                        ui.strong("Type");
                        ui.end_row();
                        for card in cards {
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
                    egui::Grid::new("suggestions").striped(true).num_columns(3).show(ui, |ui| {
                        ui.strong("Card");
                        ui.strong("Synergy");
                        ui.strong("In decks");
                        ui.end_row();
                        for cv in rows {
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
        egui::CentralPanel::default().show(ctx, |ui| self.main_panel(ui));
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
