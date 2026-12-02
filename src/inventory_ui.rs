//! The "My inventory" tab: browse your Mana Pool listings and edit prices and
//! quantities.
//!
//! Edits are local until you press Review, see every change listed old -> new,
//! and press Apply. Only then does anything reach Mana Pool. Quantities are SET,
//! not adjusted, and only fields you actually changed are sent: a price-only
//! edit leaves the live quantity alone even if a card sold in the meantime.
//!
//! "Add or remove cards…" is the bulk tool. It takes a spreadsheet (CSV or
//! Excel: the stock bot's pull list, a collection app's export, one typed by
//! hand; see `sheet`) and you choose Add or Remove. Remove also takes an
//! Archidekt / Moxfield / EDH Builder deck link or a pasted deck list (what
//! each accepts, and how a deck's copies are picked, is in `deck_link`).
//!
//! Either way it reloads the live inventory first, so the old quantities are
//! current and not however old the table is. Cards for a listing you have
//! become ordinary quantity edits (live − taken, or live + added). Cards you
//! don't have listed become new listings at Mana Pool's market price
//! (James's choice, 2026-12-02). Both open the same Review, and what
//! couldn't be placed is listed and left alone.

use crate::deck_link::{self, DeckWants, Source};
use crate::manapool::{self, AddResult, Change, Creds, InventoryItem, Market, NewListing, UpdateResult};
use crate::scryfall;
use crate::sheet;
use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

type Key = (String, String); // (product_type, product_id)

enum Msg {
    Progress { done: usize, total: usize },
    Loaded(Result<Vec<InventoryItem>, String>),
    Applied {
        sent: Vec<Change>,
        result: Result<UpdateResult, String>,
        /// The new listings' outcome, if there were any.
        added: Option<Result<AddResult, String>>,
    },
    /// A deck link or list, fetched and looked up.
    DeckRead(Result<DeckWants, String>),
    /// A sheet to add, looked up on Scryfall and priced.
    SheetPriced(Result<AddSheet, String>),
}

/// A sheet to add, with each card's Scryfall ID and market price found.
struct AddSheet {
    label: String,
    rows: Vec<sheet::Row>,
    market: HashMap<String, Market>,
}

/// What to add or take off, waiting for the fresh inventory.
enum Import {
    Remove { label: String, rows: Vec<sheet::Row> },
    Deck(DeckWants),
    Add(AddSheet),
}

enum Load {
    NotStarted,
    Loading { done: usize, total: usize },
    Loaded(Instant),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    All,
    Singles,
    Sealed,
}

#[derive(Clone, Copy, PartialEq)]
enum SortBy {
    Name,
    Set,
    Qty,
    Price,
    Value,
}

/// What the user has typed, kept as text so a half-typed "5." isn't lost.
struct Edit {
    price: String,
    qty: String,
}

/// One edited listing, parsed and compared with what Mana Pool has.
struct Pending {
    index: usize,
    new_price: Option<i64>, // None = unchanged
    new_qty: Option<i64>,
}

pub struct InventoryTab {
    tx: Sender<Msg>,
    rx: Receiver<Msg>,

    creds: Option<Creds>,
    from_env: bool,
    email_input: String,
    token_input: String,

    load: Load,
    items: Vec<InventoryItem>,
    index: HashMap<Key, usize>,

    filter: String,
    kind: Kind,
    in_stock_only: bool,
    sort: SortBy,
    ascending: bool,
    /// Rows to show, as indexes into `items`; rebuilt when filter/sort/data change.
    view: Vec<usize>,
    view_stale: bool,

    /// Every distinct card or product name in the store, A–Z, for the filter
    /// box's suggestions; and the same lower-cased, for matching.
    names: Vec<String>,
    names_lower: Vec<String>,
    /// Suggestion dropdown: shown, which row is highlighted, and whether the
    /// pointer was over it last frame (so a click on it isn't lost when the
    /// text box gives up focus).
    suggest_open: bool,
    suggest_sel: usize,
    suggest_hover: bool,

    edits: HashMap<Key, Edit>,
    reviewing: bool,
    applying: bool,
    /// (is_error, text) from the last apply.
    status: Option<(bool, String)>,

    /// Listings to create on Apply, from a sheet's Add.
    new_listings: Vec<NewListing>,

    /// The "Add or remove cards" window: open, pasted text, a chosen or
    /// dropped spreadsheet (its name and rows), and why it didn't read.
    import_open: bool,
    import_text: String,
    import_file: Option<(String, Vec<sheet::Row>)>,
    import_error: Option<String>,
    /// A deck link being fetched, or a sheet being looked up and priced.
    import_fetching: bool,
    /// A read sheet or deck, waiting for the fresh inventory to match against.
    import_rows: Option<Import>,
    /// (has_problems, text): what the sheet or deck came to, until applied.
    import_note: Option<(bool, String)>,
}

impl InventoryTab {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        let creds = Creds::from_env();
        Self {
            tx,
            rx,
            from_env: creds.is_some(),
            creds,
            email_input: String::new(),
            token_input: String::new(),
            load: Load::NotStarted,
            items: Vec::new(),
            index: HashMap::new(),
            filter: String::new(),
            kind: Kind::All,
            in_stock_only: true,
            sort: SortBy::Name,
            ascending: true,
            view: Vec::new(),
            view_stale: true,
            names: Vec::new(),
            names_lower: Vec::new(),
            suggest_open: false,
            suggest_sel: 0,
            suggest_hover: false,
            edits: HashMap::new(),
            reviewing: false,
            applying: false,
            status: None,
            new_listings: Vec::new(),
            import_open: false,
            import_text: String::new(),
            import_file: None,
            import_error: None,
            import_fetching: false,
            import_rows: None,
            import_note: None,
        }
    }

    fn start_load(&mut self, ctx: &egui::Context) {
        let Some(creds) = self.creds.clone() else { return };
        self.load = Load::Loading { done: 0, total: 0 };
        self.status = None;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = manapool::fetch_inventory(&creds, |done, total| {
                let _ = tx.send(Msg::Progress { done, total });
                ctx.request_repaint();
            });
            let _ = tx.send(Msg::Loaded(result));
            ctx.request_repaint();
        });
    }

    /// Sends the edits, then creates the new listings. The listings are
    /// only attempted if the edits went through, so a failure leaves one
    /// clear state to report.
    fn start_apply(&mut self, changes: Vec<Change>, new: Vec<NewListing>, ctx: &egui::Context) {
        let Some(creds) = self.creds.clone() else { return };
        self.applying = true;
        self.status = None;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = if changes.is_empty() {
                Ok(UpdateResult { updated: Vec::new(), skipped: Vec::new() })
            } else {
                manapool::apply_changes(&creds, &changes)
            };
            let added = (result.is_ok() && !new.is_empty()).then(|| manapool::add_listings(&creds, &new));
            let _ = tx.send(Msg::Applied { sent: changes, result, added });
            ctx.request_repaint();
        });
    }

    /// Looks a sheet's cards up on Scryfall (rows with only set + number
    /// get their Scryfall ID) and on Mana Pool (market prices), then reloads
    /// the inventory to plan the add against.
    fn start_add(&mut self, label: String, mut rows: Vec<sheet::Row>, ctx: &egui::Context) {
        let Some(creds) = self.creds.clone() else { return };
        self.import_fetching = true;
        self.import_error = None;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            // This is already its own thread, so blocking on the lookup is fine.
            let result = pollster::block_on(sheet::resolve(&mut rows)).and_then(|()| {
                let ids: Vec<String> = rows.iter().filter_map(|r| r.scryfall_id.clone()).collect();
                let market = manapool::market_prices(&creds, &ids)?;
                Ok(AddSheet { label, rows, market })
            });
            let _ = tx.send(Msg::SheetPriced(result));
            ctx.request_repaint();
        });
    }

    fn drain_messages(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Progress { done, total } => self.load = Load::Loading { done, total },
                Msg::Loaded(Ok(items)) => {
                    self.set_items(items);
                    self.load = Load::Loaded(Instant::now());
                    if let Some(import) = self.import_rows.take() {
                        self.apply_import(import);
                    }
                }
                Msg::Loaded(Err(e)) => {
                    if self.import_rows.take().is_some() {
                        self.import_note = Some((true, "The sheet or deck wasn't used: the inventory didn't load.".into()));
                    }
                    self.load = Load::Failed(e)
                }
                Msg::DeckRead(result) => {
                    self.import_fetching = false;
                    match result {
                        Ok(deck) => self.import_ready(Import::Deck(deck), ctx),
                        Err(e) => self.import_error = Some(e),
                    }
                }
                Msg::SheetPriced(result) => {
                    self.import_fetching = false;
                    match result {
                        Ok(sheet) => self.import_ready(Import::Add(sheet), ctx),
                        Err(e) => self.import_error = Some(format!("Couldn't look the cards up: {e}")),
                    }
                }
                Msg::Applied { sent, result, added } => {
                    self.applying = false;
                    self.reviewing = false;
                    match result {
                        Ok(res) => {
                            self.absorb(sent, res);
                            if let Some(added) = added {
                                self.absorb_added(added);
                            }
                        }
                        Err(e) => {
                            self.status = Some((true, format!("Changes not applied: {e}\nYour edits are still here.")))
                        }
                    }
                }
            }
        }
    }

    fn set_items(&mut self, items: Vec<InventoryItem>) {
        self.index = items.iter().enumerate().map(|(i, it)| (it.key(), i)).collect();
        let mut names: Vec<String> = items.iter().map(|it| it.name().to_string()).collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        self.names_lower = names.iter().map(|n| n.to_lowercase()).collect();
        self.names = names;
        self.items = items;
        self.view_stale = true;
    }

    /// Mana Pool returned the listings as they now are: take those, drop the
    /// edits that went through, keep the ones it skipped so they can be fixed.
    fn absorb(&mut self, sent: Vec<Change>, res: UpdateResult) {
        for item in &res.updated {
            if let Some(&i) = self.index.get(&item.key()) {
                self.items[i] = item.clone();
            }
        }
        let skipped: HashMap<Key, &str> =
            res.skipped.iter().map(|(t, id, why)| ((t.clone(), id.clone()), why.as_str())).collect();
        for c in &sent {
            let key = (c.product_type.clone(), c.product_id.clone());
            if !skipped.contains_key(&key) {
                self.edits.remove(&key);
            }
        }
        let applied = sent.len() - skipped.len();
        let mut text = if sent.is_empty() {
            String::new()
        } else {
            format!("Applied {applied} change{} on Mana Pool.", if applied == 1 { "" } else { "s" })
        };
        if !skipped.is_empty() {
            text.push_str(&format!("\n{} skipped by Mana Pool (still shown as edits):", skipped.len()));
            for (key, why) in skipped.iter().take(10) {
                let name = self.index.get(key).map(|&i| self.items[i].name()).unwrap_or("?");
                text.push_str(&format!("\n  • {name}: {}", why.replace('_', " ")));
            }
        }
        self.status = Some((!skipped.is_empty(), text));
        self.import_note = None;
        self.view_stale = true;
    }

    /// The new listings came back: add the created ones to the table, keep
    /// the refused ones out (they're reported), and say so after the edits'
    /// own line.
    fn absorb_added(&mut self, added: Result<AddResult, String>) {
        let sent = std::mem::take(&mut self.new_listings);
        let (mut is_err, mut text) = self.status.take().unwrap_or_default();
        if !text.is_empty() {
            text.push('\n');
        }
        match added {
            Ok(res) => {
                let made = res.created.len();
                text.push_str(&format!("Created {made} new listing{} on Mana Pool.", if made == 1 { "" } else { "s" }));
                if !res.skipped.is_empty() {
                    is_err = true;
                    text.push_str(&format!("\n{} new listing{} refused by Mana Pool:", res.skipped.len(), if res.skipped.len() == 1 { "" } else { "s" }));
                    for (what, why) in &res.skipped {
                        text.push_str(&format!("\n  • {what}: {}", why.replace('_', " ")));
                    }
                }
                // Into the table as Mana Pool saved them; one it turned out
                // to have already replaces that row rather than doubling it.
                let mut items = std::mem::take(&mut self.items);
                for c in res.created {
                    match self.index.get(&c.key()) {
                        Some(&i) => items[i] = c,
                        None => items.push(c),
                    }
                }
                self.set_items(items);
            }
            Err(e) => {
                is_err = true;
                text.push_str(&format!("New listings not created: {e}\nThey're still waiting in Review."));
                self.new_listings = sent;
            }
        }
        self.status = Some((is_err, text));
        self.import_note = None;
    }

    /// The sheet or deck against the inventory just loaded: an edit per
    /// matched listing (and, for an add, the new listings), a note of
    /// everything else, then straight to Review.
    fn apply_import(&mut self, import: Import) {
        if let Import::Add(sheet) = &import {
            self.apply_add(sheet);
            return;
        }
        let (source, out) = match &import {
            Import::Remove { label, rows } => (label.clone(), sheet::match_rows(rows, &self.items)),
            Import::Deck(d) => (d.label.clone(), deck_link::match_deck(d, &self.items)),
            Import::Add(_) => unreachable!("handled above"),
        };
        let cards: i64 = out.take.iter().map(|(_, n)| n).sum();
        for &(i, take) in &out.take {
            let it = &self.items[i];
            self.edits.insert(it.key(), Edit { price: plain_price(it.price_cents), qty: (it.quantity - take).to_string() });
        }
        let plural = |n: usize| if n == 1 { "" } else { "s" };
        let mut text = format!(
            "{source}: {cards} card{} from {} listing{} to take off.",
            plural(cards as usize),
            out.take.len(),
            plural(out.take.len())
        );
        for (title, lines) in [
            ("Taken from another printing or finish, the cheapest you had", &out.swapped),
            ("You have fewer than it wants", &out.short),
            ("Not in your inventory", &out.not_found),
            ("Matches more than one listing, left alone", &out.ambiguous),
            ("Skipped", &out.skipped),
        ] {
            if !lines.is_empty() {
                text.push_str(&format!("\n{title} ({}):", lines.len()));
                for l in lines {
                    text.push_str(&format!("\n  • {l}"));
                }
            }
        }
        let problems = !(out.short.is_empty() && out.not_found.is_empty() && out.ambiguous.is_empty() && out.swapped.is_empty());
        self.import_note = Some((problems, text));
        self.status = None;
        self.view_stale = true;
        self.reviewing = !out.take.is_empty();
    }

    /// An add: listings you have get live + added as an edit; the rest
    /// wait in `new_listings` at market price; Review shows both.
    fn apply_add(&mut self, sheet: &AddSheet) {
        let plan = sheet::plan_adds(&sheet.rows, &self.items, &sheet.market);
        for &(i, add) in &plan.raise {
            let it = &self.items[i];
            self.edits.insert(it.key(), Edit { price: plain_price(it.price_cents), qty: (it.quantity + add).to_string() });
        }
        let raised: i64 = plan.raise.iter().map(|(_, n)| n).sum();
        let created: i64 = plan.new.iter().map(|l| l.quantity).sum();
        let plural = |n: usize| if n == 1 { "" } else { "s" };
        let mut text = format!(
            "{}: {raised} card{} onto {} listing{} you have, {created} card{} as {} new listing{} at Mana Pool's market price.",
            sheet.label,
            plural(raised as usize),
            plan.raise.len(),
            plural(plan.raise.len()),
            plural(created as usize),
            plan.new.len(),
            plural(plan.new.len()),
        );
        for (title, lines) in [
            ("No market price on Mana Pool, not added", &plan.no_price),
            ("Scryfall doesn't know this set and number, not added", &plan.unknown),
            ("Matches more than one listing, left alone", &plan.ambiguous),
        ] {
            if !lines.is_empty() {
                text.push_str(&format!("\n{title} ({}):", lines.len()));
                for l in lines {
                    text.push_str(&format!("\n  • {l}"));
                }
            }
        }
        let problems = !(plan.no_price.is_empty() && plan.unknown.is_empty() && plan.ambiguous.is_empty());
        self.new_listings = plan.new;
        self.import_note = Some((problems, text));
        self.status = None;
        self.view_stale = true;
        self.reviewing = !plan.raise.is_empty() || !self.new_listings.is_empty();
    }

    /// Takes a file (chosen or dropped) and reads it as a spreadsheet.
    fn take_file(&mut self, name: String, bytes: std::io::Result<Vec<u8>>) {
        match bytes.map_err(|e| format!("Couldn't read {name}: {e}")).and_then(|b| sheet::read_file(&name, &b)) {
            Ok(rows) => {
                self.import_file = Some((name, rows));
                self.import_text.clear();
                self.import_error = None;
            }
            Err(e) => {
                self.import_file = None;
                self.import_error = Some(format!("{name}: {e}"));
            }
        }
    }

    /// Choose or drop a spreadsheet, or paste a sheet, deck link or list;
    /// then Add or Remove.
    fn import_window(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(f) = dropped.first() {
            match (&f.path, &f.bytes) {
                (Some(p), _) => self.take_file(file_name(p), std::fs::read(p)),
                (None, Some(b)) => self.take_file(f.name.clone(), Ok(b.to_vec())),
                _ => self.import_error = Some("Couldn't read the dropped file.".into()),
            }
        }
        let mut open = true;
        let (mut add, mut remove, mut choose) = (false, false, false);
        egui::Window::new("Add or remove cards")
            .collapsible(false)
            .default_width(640.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    "Choose a spreadsheet (.xlsx or .csv), drop one on this window, or paste:\n\
                     • a spreadsheet of cards: a Quantity column, and a Scryfall ID column or Set Code and \
                     Collector Number columns. Finish, Condition and Language columns are read if there; \
                     otherwise non-foil, NM, English. The stock bot's pull list is one.\n\
                     • to remove only: an Archidekt or Moxfield deck link, an EDH Builder link \
                     (mtgjim.com/edh), or a deck list. Each card comes from your copies of its exact \
                     printing first, then the cheapest other copy.\n\
                     Add puts cards onto listings you have, and lists the rest new at Mana Pool's market \
                     price. Your inventory is reloaded first, then every change is shown for review: \
                     nothing reaches Mana Pool until you press Apply.",
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    choose = ui.add_enabled(!self.import_fetching, egui::Button::new("📂 Choose a spreadsheet…")).clicked();
                    if let Some((name, rows)) = &self.import_file {
                        let cards: i64 = rows.iter().map(|r| r.quantity).sum();
                        ui.label(
                            RichText::new(format!(
                                "{name}: {} row{}, {cards} card{}",
                                rows.len(),
                                if rows.len() == 1 { "" } else { "s" },
                                if cards == 1 { "" } else { "s" }
                            ))
                            .strong(),
                        );
                    }
                });
                if self.import_file.is_none() {
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.import_text)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("…or paste a spreadsheet's CSV, https://archidekt.com/decks/…, or a deck list")
                                .desired_rows(8)
                                .desired_width(f32::INFINITY),
                        );
                    });
                }
                if let Some(e) = &self.import_error {
                    ui.colored_label(crate::theme::error(), e);
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if self.import_fetching {
                        ui.spinner();
                        ui.label("Looking the cards up…");
                        return;
                    }
                    let ready = self.import_file.is_some() || !self.import_text.trim().is_empty();
                    add = ui
                        .add_enabled(ready, egui::Button::new(RichText::new("➕ Add to my stock").strong()))
                        .on_hover_text("Raise listings you have; list the rest new at market price")
                        .clicked();
                    remove = ui
                        .add_enabled(ready, egui::Button::new(RichText::new("➖ Remove from my stock").strong()))
                        .on_hover_text("Lower your quantities by what's on it")
                        .clicked();
                    if ui.button("Clear").clicked() {
                        self.import_text.clear();
                        self.import_file = None;
                        self.import_error = None;
                    }
                });
            });
        if choose {
            // Blocking, like every dialog here: it is modal anyway.
            if let Some(p) = rfd::FileDialog::new()
                .set_title("Choose a spreadsheet of cards")
                .add_filter("Spreadsheet", &["xlsx", "xlsm", "xls", "ods", "csv", "txt"])
                .pick_file()
            {
                self.take_file(file_name(&p), std::fs::read(&p));
            }
        }
        if add {
            self.import_error = None;
            let read = match self.import_file.take() {
                Some((name, rows)) => Ok((name, rows)),
                None => sheet::parse(&self.import_text)
                    .map(|rows| ("Pasted sheet".to_string(), rows))
                    .map_err(|e| format!("Add takes a spreadsheet of cards (a deck link or list can only be removed). {e}")),
            };
            match read {
                Ok((name, rows)) => self.start_add(name, rows, ctx),
                Err(e) => self.import_error = Some(e),
            }
        }
        if remove {
            self.import_error = None;
            if let Some((label, rows)) = self.import_file.take() {
                self.import_ready(Import::Remove { label, rows }, ctx);
            } else {
                match deck_link::read(&self.import_text) {
                    Ok(Source::PullList(rows)) => self.import_ready(Import::Remove { label: "Pasted sheet".into(), rows }, ctx),
                    Ok(Source::Deck(link)) => {
                        self.import_fetching = true;
                        let (tx, ctx) = (self.tx.clone(), ctx.clone());
                        crate::net::spawn(async move {
                            let result = deck_link::fetch(link).await;
                            let _ = tx.send(Msg::DeckRead(result));
                            ctx.request_repaint();
                        });
                    }
                    Err(e) => self.import_error = Some(e),
                }
            }
        }
        if !open && !self.import_fetching {
            self.import_open = false;
        }
    }

    /// Read: close the window and reload the inventory to match against.
    fn import_ready(&mut self, import: Import, ctx: &egui::Context) {
        self.import_rows = Some(import);
        self.import_error = None;
        self.import_open = false;
        self.import_text.clear();
        self.import_file = None;
        self.start_load(ctx);
    }

    fn rebuild_view(&mut self) {
        let needle = self.filter.trim().to_lowercase();
        let mut view: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| match self.kind {
                Kind::All => true,
                Kind::Singles => !it.is_sealed(),
                Kind::Sealed => it.is_sealed(),
            })
            .filter(|(_, it)| !self.in_stock_only || it.quantity > 0 || self.edits.contains_key(&it.key()))
            .filter(|(_, it)| {
                needle.is_empty()
                    || it.name().to_lowercase().contains(&needle)
                    || it.set().to_lowercase() == needle
            })
            .map(|(i, _)| i)
            .collect();
        let items = &self.items;
        view.sort_by(|&a, &b| {
            let (x, y) = (&items[a], &items[b]);
            let ord = match self.sort {
                SortBy::Name => x.name().cmp(y.name()),
                SortBy::Set => x.set().cmp(y.set()).then_with(|| x.collector_number().cmp(y.collector_number())),
                SortBy::Qty => x.quantity.cmp(&y.quantity),
                SortBy::Price => x.price_cents.cmp(&y.price_cents),
                SortBy::Value => (x.price_cents * x.quantity).cmp(&(y.price_cents * y.quantity)),
            }
            .then_with(|| x.name().cmp(y.name()));
            if self.ascending { ord } else { ord.reverse() }
        });
        self.view = view;
        self.view_stale = false;
    }

    /// Edits that really change something, plus how many can't be parsed.
    fn pending(&self) -> (Vec<Pending>, usize) {
        let mut out = Vec::new();
        let mut invalid = 0;
        for (key, edit) in &self.edits {
            let Some(&index) = self.index.get(key) else { continue };
            let item = &self.items[index];
            let price = manapool::parse_price(&edit.price).filter(|&c| c >= 1);
            let qty = edit.qty.trim().parse::<i64>().ok().filter(|q| (0..=99_999).contains(q));
            let (Some(price), Some(qty)) = (price, qty) else {
                invalid += 1;
                continue;
            };
            let new_price = (price != item.price_cents).then_some(price);
            let new_qty = (qty != item.quantity).then_some(qty);
            if new_price.is_some() || new_qty.is_some() {
                out.push(Pending { index, new_price, new_qty });
            }
        }
        out.sort_by(|a, b| self.items[a.index].name().cmp(self.items[b.index].name()));
        (out, invalid)
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        self.drain_messages(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            if self.creds.is_none() {
                self.login(ui);
                return;
            }
            if matches!(self.load, Load::NotStarted) {
                self.start_load(ctx);
            }
            self.toolbar(ui);
            ui.separator();
            match &self.load {
                Load::NotStarted => {}
                Load::Loading { done, total } => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        if *total > 0 {
                            ui.label(format!("Loading your Mana Pool inventory… {done} of {total}"));
                        } else {
                            ui.label("Loading your Mana Pool inventory…");
                        }
                    });
                }
                Load::Failed(e) => {
                    ui.colored_label(crate::theme::error(), e);
                    ui.horizontal(|ui| {
                        if ui.button("Try again").clicked() {
                            self.start_load(ctx);
                        }
                        if ui.button("Use a different login").clicked() {
                            self.forget_login();
                        }
                    });
                }
                Load::Loaded(_) => self.table(ui),
            }
        });
        if self.reviewing {
            self.review_window(ctx);
        }
        if self.import_open {
            self.import_window(ctx);
        }
    }

    fn forget_login(&mut self) {
        self.creds = None;
        self.from_env = false;
        self.token_input.clear();
        self.load = Load::NotStarted;
        self.items.clear();
        self.index.clear();
        self.edits.clear();
        self.new_listings.clear();
        self.view_stale = true;
    }

    fn login(&mut self, ui: &mut egui::Ui) {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            ui.heading("Connect to your Mana Pool store");
            ui.label("Create an API access token in Mana Pool under Seller → Integrations → Mana Pool API.");
            ui.add_space(12.0);
            egui::Grid::new("login").num_columns(2).show(ui, |ui| {
                ui.label("Account email");
                ui.add(egui::TextEdit::singleline(&mut self.email_input).desired_width(320.0));
                ui.end_row();
                ui.label("Access token");
                ui.add(
                    egui::TextEdit::singleline(&mut self.token_input)
                        .password(true)
                        .hint_text("mpat_…")
                        .desired_width(320.0),
                );
                ui.end_row();
            });
            ui.add_space(8.0);
            let ready = !self.email_input.trim().is_empty() && !self.token_input.trim().is_empty();
            if ui.add_enabled(ready, egui::Button::new("Connect")).clicked() {
                self.creds =
                    Some(Creds { email: self.email_input.trim().to_string(), token: self.token_input.trim().to_string() });
                self.load = Load::NotStarted;
            }
            ui.add_space(12.0);
            ui.label(
                RichText::new(
                    "The token is kept in memory only, for as long as the app is open. To skip this \
                     screen, set MANAPOOL_EMAIL and MANAPOOL_ACCESS_TOKEN as environment variables.",
                )
                .weak(),
            );
        });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let busy = matches!(self.load, Load::Loading { .. }) || self.applying;
        ui.horizontal(|ui| {
            ui.heading("My Mana Pool inventory");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !self.from_env && ui.add_enabled(!busy, egui::Button::new("Disconnect")).clicked() {
                    self.forget_login();
                }
                let refresh = ui
                    .add_enabled(!busy && self.edits.is_empty(), egui::Button::new("⟳ Refresh"))
                    .on_disabled_hover_text("Apply or discard your edits first");
                if refresh.clicked() {
                    self.start_load(ui.ctx());
                }
                let loaded = matches!(self.load, Load::Loaded(_));
                let idle = self.edits.is_empty() && self.new_listings.is_empty();
                let import = ui
                    .add_enabled(!busy && loaded && idle, egui::Button::new(RichText::new("📂 Add or remove cards…").strong()))
                    .on_hover_text(
                        "Add or remove a spreadsheet of cards (.xlsx or .csv), or remove an Archidekt / Moxfield / \
                         EDH Builder deck or a deck list, after a review",
                    )
                    .on_disabled_hover_text("Apply or discard your edits first");
                if import.clicked() {
                    self.import_open = true;
                }
                if let Load::Loaded(at) = self.load {
                    let mins = at.elapsed().as_secs() / 60;
                    let when = if mins == 0 { "just now".to_string() } else { format!("{mins} min ago") };
                    ui.label(RichText::new(format!("Loaded {when}")).weak());
                }
            });
        });
        ui.horizontal(|ui| {
            let mut changed = self.filter_box(ui);
            changed |= ui.selectable_value(&mut self.kind, Kind::All, "All").changed();
            changed |= ui.selectable_value(&mut self.kind, Kind::Singles, "Singles").changed();
            changed |= ui.selectable_value(&mut self.kind, Kind::Sealed, "Sealed").changed();
            changed |= ui.checkbox(&mut self.in_stock_only, "In stock only").changed();
            if changed {
                self.view_stale = true;
            }
        });
    }

    /// The filter box, with a dropdown of matching names from the store as you
    /// type: ↑/↓ to move, Enter or Tab to pick, Esc to close, or click one.
    /// True if the filter text changed.
    fn filter_box(&mut self, ui: &mut egui::Ui) -> bool {
        let id = egui::Id::new("inventory-filter");
        let matches = if self.suggest_open { suggest(&self.names_lower, &self.filter, MAX_SUGGESTIONS) } else { Vec::new() };
        if self.suggest_sel >= matches.len() {
            self.suggest_sel = 0;
        }
        let mut pick: Option<usize> = None;
        // Keys are taken before the text box sees them, so Enter picks a name
        // instead of leaving the box.
        if !matches.is_empty() && ui.memory(|m| m.has_focus(id)) {
            ui.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                    self.suggest_sel = (self.suggest_sel + 1).min(matches.len() - 1);
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                    self.suggest_sel = self.suggest_sel.saturating_sub(1);
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) || i.consume_key(egui::Modifiers::NONE, egui::Key::Tab) {
                    pick = Some(matches[self.suggest_sel]);
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
                    self.suggest_open = false;
                }
            });
        }
        let resp = ui.add(
            egui::TextEdit::singleline(&mut self.filter)
                .id(id)
                .hint_text("Filter by card name, or a set code like BLB")
                .desired_width(300.0),
        );
        let mut changed = resp.changed();
        if changed {
            self.suggest_open = true;
            self.suggest_sel = 0;
        }

        let showing = self.suggest_open && pick.is_none() && !matches.is_empty() && (resp.has_focus() || self.suggest_hover);
        self.suggest_hover = false;
        if showing {
            let area = egui::Area::new(id.with("suggestions"))
                .order(egui::Order::Foreground)
                .fixed_pos(resp.rect.left_bottom())
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_min_width(resp.rect.width());
                        for (row, &n) in matches.iter().enumerate() {
                            let item = ui.selectable_label(row == self.suggest_sel, &self.names[n]);
                            if item.hovered() {
                                self.suggest_sel = row;
                            }
                            if item.clicked() {
                                pick = Some(n);
                            }
                        }
                    });
                });
            self.suggest_hover = area.response.contains_pointer();
        } else if !resp.has_focus() {
            self.suggest_open = false;
        }

        if let Some(n) = pick {
            self.filter = self.names[n].clone();
            self.suggest_open = false;
            self.suggest_hover = false;
            changed = true;
            // Stay in the box, cursor at the end, ready to type again.
            resp.request_focus();
            if let Some(mut state) = egui::text_edit::TextEditState::load(ui.ctx(), id) {
                let end = egui::text::CCursor::new(self.filter.chars().count());
                state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                state.store(ui.ctx(), id);
            }
        }
        changed
    }

    fn table(&mut self, ui: &mut egui::Ui) {
        if self.view_stale {
            self.rebuild_view();
        }
        let (pending, invalid) = self.pending();

        // Summary of what's on screen.
        let (cards, value) = self
            .view
            .iter()
            .map(|&i| &self.items[i])
            .fold((0i64, 0i64), |(c, v), it| (c + it.quantity, v + it.quantity * it.price_cents));
        ui.label(format!(
            "{} listings · {cards} items in stock · {} at your prices{}",
            self.view.len(),
            manapool::format_price(value),
            if self.view.len() < self.items.len() { format!(" (of {} listings)", self.items.len()) } else { String::new() }
        ));

        if let Some((is_err, text)) = &self.status {
            let colour = if *is_err { crate::theme::warn() } else { crate::theme::good() };
            ui.colored_label(colour, text);
        }
        if let Some((problems, text)) = &self.import_note {
            let colour = if *problems { crate::theme::warn() } else { crate::theme::info() };
            ui.colored_label(colour, text);
        }

        // Pending-changes bar.
        ui.horizontal(|ui| {
            if self.edits.is_empty() && self.new_listings.is_empty() {
                ui.label(RichText::new("Click a price or quantity to change it. Nothing is sent until you review.").weak());
                return;
            }
            ui.label(RichText::new(format!("{} pending change{}", pending.len(), if pending.len() == 1 { "" } else { "s" })).strong());
            if !self.new_listings.is_empty() {
                let n = self.new_listings.len();
                ui.label(RichText::new(format!("+ {n} new listing{}", if n == 1 { "" } else { "s" })).strong());
            }
            if invalid > 0 {
                ui.colored_label(crate::theme::error(), format!("{invalid} not valid yet (red)"));
            }
            let can_review = (!pending.is_empty() || !self.new_listings.is_empty()) && invalid == 0 && !self.applying;
            if ui.add_enabled(can_review, egui::Button::new("Review & apply…")).clicked() {
                self.reviewing = true;
            }
            if ui.add_enabled(!self.applying, egui::Button::new("Discard edits")).clicked() {
                self.edits.clear();
                self.new_listings.clear();
                self.import_note = None;
                self.view_stale = true;
            }
        });
        ui.add_space(4.0);

        let Self { items, view, edits, sort, ascending, view_stale, reviewing, applying, .. } = self;
        let locked = *reviewing || *applying;
        let mut clicked_sort = None;

        TableBuilder::new(ui)
            .striped(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::remainder().at_least(220.0).clip(true))
            .column(Column::auto().at_least(80.0))
            .column(Column::auto().at_least(150.0))
            .column(Column::exact(70.0))
            .column(Column::exact(100.0))
            .column(Column::exact(90.0))
            .header(22.0, |mut header| {
                for (label, by) in [
                    ("Name", Some(SortBy::Name)),
                    ("Set", Some(SortBy::Set)),
                    ("Details", None),
                    ("Qty", Some(SortBy::Qty)),
                    ("Price", Some(SortBy::Price)),
                    ("Value", Some(SortBy::Value)),
                ] {
                    header.col(|ui| match by {
                        Some(by) => {
                            let arrow = if *sort == by { if *ascending { " ⏶" } else { " ⏷" } } else { "" };
                            let b = egui::Button::new(RichText::new(format!("{label}{arrow}")).strong()).frame(false);
                            if ui.add(b).clicked() {
                                clicked_sort = Some(by);
                            }
                        }
                        None => {
                            ui.strong(label);
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(24.0, view.len(), |mut row| {
                    let item = &items[view[row.index()]];
                    let key = item.key();
                    let edit = edits.get(&key).map(|e| (e.price.clone(), e.qty.clone()));

                    row.col(|ui| {
                        let resp = ui.label(item.name());
                        if let Some(id) = item.scryfall_id() {
                            let url = scryfall::image_url_for_id(id);
                            resp.on_hover_ui(move |ui| {
                                ui.add(egui::Image::new(url.as_str()).max_width(240.0));
                            });
                        }
                    });
                    row.col(|ui| {
                        let num = item.collector_number();
                        ui.label(if num.is_empty() { item.set().to_string() } else { format!("{} #{num}", item.set()) });
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(item.details()).weak());
                    });

                    // Quantity and price: always editable boxes; the first
                    // keystroke creates the edit, seeded from the live value.
                    let seed = || Edit { price: plain_price(item.price_cents), qty: item.quantity.to_string() };
                    row.col(|ui| {
                        let mut text = edit.as_ref().map(|e| e.1.clone()).unwrap_or_else(|| item.quantity.to_string());
                        let ok = text.trim().parse::<i64>().is_ok_and(|q| (0..=99_999).contains(&q));
                        let changed_from_live = ok && text.trim().parse::<i64>().ok() != Some(item.quantity);
                        let resp = ui.add_enabled(
                            !locked,
                            egui::TextEdit::singleline(&mut text)
                                .desired_width(50.0)
                                .text_color_opt(cell_colour(ok, changed_from_live)),
                        );
                        if resp.changed() {
                            edits.entry(key.clone()).or_insert_with(seed).qty = text;
                        }
                    });
                    row.col(|ui| {
                        let mut text = edit.as_ref().map(|e| e.0.clone()).unwrap_or_else(|| plain_price(item.price_cents));
                        let parsed = manapool::parse_price(&text).filter(|&c| c >= 1);
                        let changed_from_live = parsed.is_some_and(|c| c != item.price_cents);
                        ui.label("$");
                        let resp = ui.add_enabled(
                            !locked,
                            egui::TextEdit::singleline(&mut text)
                                .desired_width(60.0)
                                .text_color_opt(cell_colour(parsed.is_some(), changed_from_live)),
                        );
                        if resp.changed() {
                            edits.entry(key.clone()).or_insert_with(seed).price = text;
                        }
                        if let Some(a) = &item.pricing_anomaly {
                            ui.colored_label(crate::theme::warn(), "⚠").on_hover_text(format!(
                                "Mana Pool flags this price as an anomaly: {}",
                                a.anomaly_type.replace('_', " ")
                            ));
                        }
                    });
                    row.col(|ui| {
                        ui.label(RichText::new(manapool::format_price(item.price_cents * item.quantity)).weak());
                    });
                });
            });

        // An edit typed back to the live value is no edit at all.
        edits.retain(|key, e| {
            let Some(&i) = self.index.get(key) else { return false };
            let it = &self.items[i];
            !(manapool::parse_price(&e.price) == Some(it.price_cents) && e.qty.trim().parse::<i64>().ok() == Some(it.quantity))
        });

        if let Some(by) = clicked_sort {
            if self.sort == by {
                self.ascending = !self.ascending;
            } else {
                self.sort = by;
                self.ascending = !matches!(by, SortBy::Qty | SortBy::Price | SortBy::Value);
            }
            *view_stale = true;
        }
    }

    fn review_window(&mut self, ctx: &egui::Context) {
        let (pending, invalid) = self.pending();
        if (pending.is_empty() && self.new_listings.is_empty()) || invalid > 0 {
            self.reviewing = false;
            return;
        }
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Review changes before sending to Mana Pool")
            .collapsible(false)
            .resizable(true)
            .default_width(720.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                let new_n = self.new_listings.len();
                ui.label(match (pending.len(), new_n) {
                    (p, 0) => format!("{p} listing{} will change on your LIVE store.", if p == 1 { "" } else { "s" }),
                    (0, n) => format!("{n} new listing{} will go on sale on your LIVE store.", if n == 1 { "" } else { "s" }),
                    (p, n) => format!(
                        "{p} listing{} will change, and {n} new listing{} will go on sale, on your LIVE store.",
                        if p == 1 { "" } else { "s" },
                        if n == 1 { "" } else { "s" }
                    ),
                });
                if let Load::Loaded(at) = self.load {
                    let mins = at.elapsed().as_secs() / 60;
                    if mins >= 5 {
                        ui.colored_label(
                            crate::theme::warn(),
                            format!(
                                "Your inventory was loaded {mins} minutes ago. New quantities replace what Mana \
                                 Pool has now, so a sale since then would be overwritten."
                            ),
                        );
                    }
                }
                if let Some((problems, text)) = &self.import_note {
                    let colour = if *problems { crate::theme::warn() } else { crate::theme::info() };
                    egui::ScrollArea::vertical().id_salt("import-note").max_height(140.0).show(ui, |ui| {
                        ui.colored_label(colour, text);
                    });
                }
                ui.separator();
                egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                    egui::Grid::new("review").striped(true).num_columns(4).show(ui, |ui| {
                        ui.strong("Listing");
                        ui.strong("Quantity");
                        ui.strong("Price");
                        ui.strong("");
                        ui.end_row();
                        for p in &pending {
                            let it = &self.items[p.index];
                            ui.label(format!("{} — {} {}", it.name(), it.set(), it.details()));
                            match p.new_qty {
                                Some(q) => ui.label(RichText::new(format!("{} → {q}", it.quantity)).strong()),
                                None => ui.label(RichText::new(it.quantity.to_string()).weak()),
                            };
                            match p.new_price {
                                Some(c) => ui.label(
                                    RichText::new(format!(
                                        "{} → {}",
                                        manapool::format_price(it.price_cents),
                                        manapool::format_price(c)
                                    ))
                                    .strong(),
                                ),
                                None => ui.label(RichText::new(manapool::format_price(it.price_cents)).weak()),
                            };
                            let mut warn = Vec::new();
                            if p.new_qty == Some(0) {
                                warn.push("taken off sale".to_string());
                            }
                            if let Some(c) = p.new_price {
                                if c * 2 <= it.price_cents {
                                    warn.push(format!("price cut {}%", 100 - c * 100 / it.price_cents.max(1)));
                                } else if c >= it.price_cents * 3 {
                                    warn.push(format!("price ×{:.1}", c as f64 / it.price_cents.max(1) as f64));
                                }
                            }
                            ui.colored_label(crate::theme::warn(), warn.join(", "));
                            ui.end_row();
                        }
                    });
                    if !self.new_listings.is_empty() {
                        ui.add_space(8.0);
                        ui.strong("New listings, at Mana Pool's market price");
                        egui::Grid::new("review-new").striped(true).num_columns(4).show(ui, |ui| {
                            ui.strong("Listing");
                            ui.strong("Quantity");
                            ui.strong("Price");
                            ui.strong("Value");
                            ui.end_row();
                            for l in &self.new_listings {
                                let resp = ui.label(l.describe());
                                let url = scryfall::image_url_for_id(&l.scryfall_id);
                                resp.on_hover_ui(move |ui| {
                                    ui.add(egui::Image::new(url.as_str()).max_width(240.0));
                                });
                                ui.label(RichText::new(l.quantity.to_string()).strong());
                                ui.label(RichText::new(manapool::format_price(l.price_cents)).strong());
                                ui.label(RichText::new(manapool::format_price(l.price_cents * l.quantity)).weak());
                                ui.end_row();
                            }
                        });
                        let total: i64 = self.new_listings.iter().map(|l| l.price_cents * l.quantity).sum();
                        ui.label(RichText::new(format!("New listings total {}", manapool::format_price(total))).weak());
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if self.applying {
                        ui.spinner();
                        ui.label("Sending to Mana Pool…");
                    } else {
                        let n = pending.len() + new_n;
                        let label = format!("Apply {n} change{} to Mana Pool", if n == 1 { "" } else { "s" });
                        if ui.button(RichText::new(label).strong()).clicked() {
                            apply = true;
                        }
                        if ui.button("Back to editing").clicked() {
                            cancel = true;
                        }
                    }
                });
            });

        if apply {
            let changes = pending
                .iter()
                .map(|p| {
                    let it = &self.items[p.index];
                    Change {
                        product_type: it.product_type.clone(),
                        product_id: it.product_id.clone(),
                        price_cents: p.new_price,
                        quantity: p.new_qty,
                    }
                })
                .collect();
            let new = self.new_listings.clone();
            self.start_apply(changes, new, ctx);
        }
        if (cancel || !open) && !self.applying {
            self.reviewing = false;
        }
    }
}

const MAX_SUGGESTIONS: usize = 10;

/// Indexes into `names_lower` (A–Z) of the names to suggest for `typed`:
/// names starting with it, then names with a word starting with it, then
/// names containing it. Nothing for under 2 characters, or when the text
/// already is the only match.
fn suggest(names_lower: &[String], typed: &str, max: usize) -> Vec<usize> {
    let t = typed.trim().to_lowercase();
    if t.chars().count() < 2 {
        return Vec::new();
    }
    let word_start = |n: &str| n.split([' ', ',', '-', '/', '\'']).any(|w| w.starts_with(&t));
    let mut tiers: [Vec<usize>; 3] = Default::default();
    for (i, n) in names_lower.iter().enumerate() {
        if n.starts_with(&t) {
            tiers[0].push(i);
        } else if word_start(n) {
            tiers[1].push(i);
        } else if n.contains(&t) {
            tiers[2].push(i);
        }
    }
    let out: Vec<usize> = tiers.into_iter().flatten().take(max).collect();
    if out.len() == 1 && names_lower[out[0]] == t {
        return Vec::new();
    }
    out
}

fn file_name(p: &std::path::Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

fn plain_price(cents: i64) -> String {
    format!("{}.{:02}", cents / 100, cents % 100)
}

/// Red for text that won't parse, blue for a valid change, default otherwise.
fn cell_colour(valid: bool, changed: bool) -> Option<Color32> {
    if !valid {
        Some(crate::theme::error())
    } else if changed {
        Some(crate::theme::info())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::suggest;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_lowercase()).collect()
    }

    #[test]
    fn suggestions_rank_prefix_then_word_then_anywhere() {
        let n = names(&["Arcane Signet", "Blood Ring", "Ring of Three Wishes", "Sol Ring", "Solemn Simulacrum", "Springleaf Drum"]);
        let got: Vec<&str> = suggest(&n, "ring", 10).into_iter().map(|i| n[i].as_str()).collect();
        assert_eq!(got, ["ring of three wishes", "blood ring", "sol ring", "springleaf drum"]);
        let got: Vec<&str> = suggest(&n, "  SOL", 10).into_iter().map(|i| n[i].as_str()).collect();
        assert_eq!(got, ["sol ring", "solemn simulacrum"]);
        assert_eq!(suggest(&n, "ring", 2).len(), 2);
    }

    #[test]
    fn no_suggestions_for_one_letter_or_an_exact_name() {
        let n = names(&["Sol Ring", "Solemn Simulacrum"]);
        assert!(suggest(&n, "s", 10).is_empty());
        assert!(suggest(&n, "sol ring", 10).is_empty());
        assert!(suggest(&n, "zz", 10).is_empty());
    }
}
