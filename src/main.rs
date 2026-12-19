//! EDH Builder: pick a legal Commander, then see the cards that work best with it.
//!
//! Two builds of one crate: the website (wasm32) is the deck builder; the
//! desktop app is only the Mana Pool inventory tool (`InventoryApp`, at the
//! bottom). On the desktop the builder is compiled but unused, hence the
//! dead-code allowance; the wasm build still checks it.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
//!
//! Threading in one paragraph: egui redraws the window many times a second, so
//! a slow web request must never run on that thread. Each request runs on its
//! own short-lived background thread and posts its result back through a
//! channel (`Msg`); `update` drains the channel at the start of every frame.

mod account;
mod budget;
mod bytype;
mod challenge;
mod cardlist;
mod deck;
mod deckimage;
#[cfg(not(target_arch = "wasm32"))]
mod deck_link;
mod deckview;
mod deck_url;
mod edhrec;
mod guide;
mod home;
mod importer;
#[cfg(not(target_arch = "wasm32"))]
mod inventory_ui;
mod manabase;
mod missing;
mod setmissing;
#[cfg(not(target_arch = "wasm32"))]
mod manapool;
mod net;
mod partner;
mod pick;
mod precons;
mod preview;
mod prices;
#[cfg(not(target_arch = "wasm32"))]
mod sheet;
mod scryfall;
mod share;
mod spin;
mod storage;
mod stats;
mod template;
mod theme;
mod touch_keyboard;
mod versions;

use eframe::egui::{self, Color32, RichText};
use edhrec::{CardList, CardView};
use scryfall::Card;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};

/// One card in step 3's side note. `None` while it's being fetched.
#[derive(Default)]
pub(crate) struct CardNote {
    /// The whole card: only asked for a partner or Background.
    pub card: Option<Result<Option<Card>, String>>,
    pub rulings: Option<Result<Vec<scryfall::Ruling>, String>>,
}

const COLOURS: [(&str, &str); 5] = [
    ("W", "White"),
    ("U", "Blue"),
    ("B", "Black"),
    ("R", "Red"),
    ("G", "Green"),
];

enum Msg {
    Commanders { generation: u64, result: Result<scryfall::SearchPage, String> },
    /// Prices for one commander's suggested cards, for the Budget switch.
    /// Also their type lines (by id): EDHREC's mixed lists don't say a type.
    SuggestionPrices {
        commander_id: String,
        result: Result<Vec<(String, scryfall::Prices, Option<String>)>, String>,
    },
    /// Commanders revealed on Scryfall but not legal yet.
    Upcoming(Result<Vec<Card>, String>),
    /// "Pick a random commander": the commanders to put on the wheel.
    RandomPool { generation: u64, result: Result<Vec<Card>, String> },
    /// "Pick a random commander": Scryfall's pick, or `None` if none match.
    RandomCommander { generation: u64, result: Result<Option<Card>, String> },
    /// EDHREC's suggestions for one commander and theme (slug), and the
    /// commander's themes. `theme_missing`: EDHREC has no page for that
    /// theme, so these are from all its decks.
    Suggestions {
        commander_id: String,
        theme: Option<String>,
        theme_missing: bool,
        themes: Vec<edhrec::Theme>,
        result: Result<Suggestions, String>,
    },
    /// The cards a commander may pair with (partners or Backgrounds).
    PartnerChoices { commander_id: String, result: Result<Vec<Card>, String> },
    /// The commander search box's predictions for the text `typed`.
    Predictions { typed: String, result: Result<Vec<Card>, String> },
    /// A picture picked for the account's profile, as the file's bytes.
    AvatarPicked(Vec<u8>),
    /// A deck read from its web address and looked up: its title and cards.
    ImportedLink(Result<(String, importer::Resolved), String>),
    /// A deck list or spreadsheet opened in the Import window: its name and bytes.
    ImportFile { name: String, bytes: Vec<u8> },
    /// A card list opened on the What's My Precon Missing? page.
    MissingFile { name: String, bytes: Vec<u8> },
    /// Scryfall's sets, for What's My Set Missing?
    Sets(Result<Vec<scryfall::Set>, String>),
    /// A set's printings, or how far they've come.
    SetCards { code: String, cards: setmissing::Cards },
    /// A card list opened on the What's My Set Missing? page.
    SetFile { name: String, bytes: Vec<u8> },
    /// A deck card's type line, looked up after it was added.
    /// Either half may be missing if its lookup failed.
    CardDetails { commander_id: String, name: String, details: Option<deck::Details> },
    /// Many cards' details at once, from `look_up_details_many`: saved once.
    ManyCardDetails { commander_id: String, list: Vec<(String, Option<deck::Details>)> },
    /// One card's EDHREC salt score, from `load_salt`.
    CardSalt { commander_id: String, name: String, salt: f32 },
    CommanderSalt { commander_id: String, salt: Option<f32> },
    /// Scryfall prices, by card (printing) id.
    Prices(Vec<(String, scryfall::Prices)>),
    /// Deck cards allowed more than one copy (by name: the limit), found when
    /// the deck is opened. Decks saved before copies existed learn it here.
    CopyLimits { commander_id: String, limits: Vec<(String, u32)> },
    /// A store's whole price list (Mana Pool, Card Kingdom).
    StoreList { source: prices::Source, result: Result<prices::PriceList, String> },
    /// Template categories for deck cards, by name.
    Roles { commander_id: String, roles: std::collections::HashMap<String, Vec<String>> },
    /// Commander Spellbook's and Scryfall's answers for the Challenge rating,
    /// for the deck whose `challenge::key` this is.
    Challenge { key: String, result: Result<challenge::Lookup, String> },
    /// The template's tag searches for one commander's colours.
    TemplateSuggestions {
        commander_id: String,
        result: Result<std::collections::HashMap<&'static str, Vec<Card>>, String>,
    },
    /// The Mana base window's fixed lands, looked up once.
    ManaLands(Result<Vec<Card>, String>),
    /// MDFCs in one commander's colours.
    Mdfcs { commander_id: String, result: Result<Vec<Card>, String> },
    /// What the Template's plan candidates really do, for one commander.
    PlanRoles { commander_id: String, result: Result<template::PlanRoles, String> },
    /// EDHREC's list of deck themes, for the commander search.
    Themes(Result<Vec<edhrec::Theme>, String>),
    /// A pasted list or share link, looked up on Scryfall.
    Imported(Result<importer::Resolved, String>),
    /// The most played mana rocks in one commander's colours.
    Rocks { commander_id: String, result: Result<Vec<Card>, String> },
    /// The Mana base window's land search (`key`: commander id and text).
    LandSearch { key: String, result: Result<Vec<Card>, String> },
    /// Every printing of one card, for the Version window.
    Printings { name: String, result: Result<Vec<Card>, String> },
    /// From the app's own server: accounts and saved decks.
    Account(account::Msg),
    /// The Card list page's Scryfall search.
    ListSearch { generation: u64, result: Result<scryfall::SearchPage, String> },
    /// Pathways and MDFCs in every colour, for the Card list's Lands window.
    ListMdfcs(Result<Vec<Card>, String>),
    /// A list pasted into the Card list, looked up.
    ListImport(Result<importer::ListImport, String>),
    /// A card's Scryfall rulings, for the Pick a theme page's side note.
    Rulings { id: String, result: Result<Vec<scryfall::Ruling>, String> },
    /// A partner's or Background's whole card, for the same note.
    NoteCard { id: String, result: Result<Option<Card>, String> },
    /// Every Commander precon, for the Import window.
    Precons(Result<Vec<precons::Precon>, String>),
}

/// Runs an account request in the background and posts its `account::Msg`.
macro_rules! account_task {
    ($app:expr, $ctx:expr, $task:expr) => {{
        let (tx, ctx) = ($app.tx.clone(), $ctx.clone());
        net::spawn(async move {
            let msg = $task.await;
            let _ = tx.send(Msg::Account(msg));
            ctx.request_repaint();
        });
    }};
}

/// A click in the deck panel, applied once drawing is done.
enum DeckEdit {
    Remove(String),
    /// One more (+1) or fewer (-1) of a card that allows several.
    Copies(String, i32),
    Basic(&'static str, i32),
    LandTarget(u32),
    AutoBasics(bool),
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
    /// The landing page (`home.rs`): build, card list or import.
    Home,
    Builder,
    DeckView,
    /// The Card list page (`cardlist.rs`).
    List,
    /// What's My Precon Missing? (`missing.rs`).
    Missing,
    /// What's My Set Missing? (`setmissing.rs`).
    SetMissing,
}

/// On a narrow screen (a phone) the Deck builder shows one of its three
/// panels at a time instead of side by side.
#[derive(PartialEq, Clone, Copy)]
enum Pane {
    Commanders,
    Cards,
    Deck,
}

/// The chosen commander's picture: full size, or a thumbnail. Clicking it
/// switches. The web version starts with the thumbnail, so the suggestions
/// get the screen (on a phone the big picture filled most of it); the
/// desktop starts big.
const ART_BIG: f32 = 240.0;
const ART_SMALL: f32 = 72.0;
const ART_BIG_BY_DEFAULT: bool = cfg!(not(target_arch = "wasm32"));

/// Narrower than this (in egui points) counts as a phone.
const NARROW: f32 = 720.0;

/// What the deck keeps of a card's Scryfall entry.
fn card_details(c: Card) -> deck::Details {
    deck::Details {
        max_copies: deck::copy_limit(&c.rules_text()),
        mana_cost: c.mana_cost(),
        type_line: c.type_line,
        cmc: c.cmc,
        produced_mana: c.produced_mana.unwrap_or_default(),
        set: c.set,
        collector_number: c.collector_number,
        game_changer: c.game_changer,
    }
}

/// Where the salt & power checks switch is saved ("true" / "false").
const CHECKS_KEY: &str = "salt-power-checks.txt";

fn is_narrow(ctx: &egui::Context) -> bool {
    ctx.screen_rect().width() < NARROW
}

/// A window at `width` on a wide screen; on a phone, the screen's width less
/// a small margin, placed at the top so it isn't half off the screen.
fn fit_window<'a>(ctx: &egui::Context, window: egui::Window<'a>, width: f32) -> egui::Window<'a> {
    let screen = ctx.screen_rect();
    if screen.width() < NARROW {
        let w = screen.width() - 16.0;
        window.default_width(w).max_width(w).default_pos(egui::pos2(8.0, 48.0)).resizable(false)
    } else {
        window.default_width(width)
    }
}

/// A share link being opened, or just opened.
enum Shared {
    None,
    Opening,
    /// `owner`: a public deck's owner (`None` for a share link).
    Opened { name: String, kept_aside: bool, not_found: Vec<String>, owner: Option<String> },
}

/// Where the Import window is.
enum ImportState {
    /// Pasting; with the last error, if any.
    Editing(Option<String>),
    /// Looking this many cards up.
    Resolving(usize),
    Ready { resolved: importer::Resolved, choices: Vec<Card>, pick: usize },
}

/// What the page was opened with after `#`: a share link (`#deck=…`), a
/// public deck (`#pub=…`), a password-reset link (`#reset=…`) or the result
/// of a Discord or Google sign-in (`#signed-in`, `#signin-error=…`). Taken
/// out of the address bar so a reload doesn't act on it again.
#[cfg(target_arch = "wasm32")]
fn take_share_link() -> Option<String> {
    let window = eframe::web_sys::window()?;
    let hash = window.location().hash().ok()?;
    let ours = ["#deck=", "#pub=", "#reset=", "#signed-in", "#signin-error=", "#feedback"];
    if !ours.iter().any(|p| hash.starts_with(p)) {
        return None;
    }
    let path = window.location().pathname().ok()?;
    if let Ok(history) = window.history() {
        let _ = history.replace_state_with_url(&eframe::wasm_bindgen::JsValue::NULL, "", Some(&path));
    }
    Some(hash)
}

#[cfg(not(target_arch = "wasm32"))]
fn take_share_link() -> Option<String> {
    None
}

struct App {
    tab: Tab,
    /// Which Deck builder panel a phone is showing.
    pane: Pane,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,

    search_text: String,
    colours: [bool; 5],
    colourless: bool,
    exact_colours: bool,
    searching: bool,
    /// A search has been asked for (the list stays empty until then).
    searched: bool,
    /// EDHREC's themes, for the Theme field; `None` while loading.
    themes: Option<Result<Vec<edhrec::Theme>, String>>,
    /// The chosen theme (name, slug), and the text filtering the list.
    theme: Option<(String, String)>,
    theme_filter: String,
    /// The search box's predictions: for which text, and the commanders.
    predictions: (String, Vec<Card>),
    /// Text typed but not yet asked about, and when to ask (egui seconds):
    /// a short pause after the last key, so not every key is a request.
    prediction_due: Option<(String, f64)>,
    /// The predictions list shows (typing opens it; picking, Enter or Find
    /// commanders closes it).
    predictions_open: bool,
    /// Bumped per search, so a slow old reply can't overwrite a newer one.
    search_generation: u64,
    results: Vec<Card>,
    total_results: u32,
    search_error: Option<String>,
    /// A random commander is being picked.
    picking_random: bool,
    /// The random pick, waiting to be chosen (that needs the egui context).
    random_pick: Option<Card>,
    random_error: Option<String>,
    /// Which pick the replies belong to: STOP or a new pick ignores older ones.
    random_generation: u64,
    /// The spinning wheel of commanders, while a random one is being picked.
    wheel: Option<spin::Wheel>,
    /// Commanders revealed but not legal yet, asked for once, the first time
    /// the commander page shows.
    upcoming: Option<Result<Vec<Card>, String>>,
    upcoming_asked: bool,
    /// The commander list shows the upcoming commanders instead of the search's.
    showing_upcoming: bool,

    commander: Option<Card>,
    suggestions: SuggestState,
    /// The commander's EDHREC themes, for step 3, with its id; empty when
    /// EDHREC has none (or until its page has loaded).
    commander_themes: (String, Vec<edhrec::Theme>),
    /// Step 3 shows every theme, not just the most played.
    all_themes: bool,
    /// Step 3's side note, by Scryfall id: the commander's and partner's
    /// rulings, and the partner's whole card. An entry means it was asked for.
    card_notes: HashMap<String, CardNote>,
    /// What the commander may pair with, for its id; `None` while loading.
    partner_choices: (String, Option<Result<Vec<Card>, String>>),
    /// Filters the partner / Background list.
    partner_filter: String,
    /// The account's profile picture as a texture, with the picture's
    /// base64 text it was made from (to notice it changing).
    avatar: Option<(String, egui::TextureHandle)>,
    /// The commander's picture at full size (else a thumbnail); click toggles.
    commander_art_big: bool,
    /// The Budget switch: list only suggested cards under $1.
    budget: budget::Settings,
    /// The commander whose suggestions' prices were asked for (once each).
    budget_prices_for: Option<String>,
    budget_prices_loading: bool,
    budget_prices_error: Option<String>,
    /// 0 = "Best synergy"; n = EDHREC's list n-1.
    category: usize,

    /// The chosen commander's deck. `None` until a commander is picked.
    deck: Option<deck::Deck>,
    /// The last save failure, shown in the deck panel until a save works.
    deck_error: Option<String>,

    mana_open: bool,
    mana_lands: manabase::Lands,
    /// Which commander's MDFCs these are, and the search's state.
    mana_mdfcs: (String, manabase::Lands),
    /// Same, for the mana rocks.
    mana_rocks: (String, manabase::Lands),
    /// The Mana base window's land search: what's typed, when it last
    /// changed (egui seconds), and the results for which commander and text.
    land_find: String,
    land_find_at: f64,
    land_found: (String, manabase::Lands),

    stats_open: bool,
    /// The Challenge rating's lookups: for which deck (`challenge::key`),
    /// and where they stand.
    challenge: (String, challenge::State),
    /// The Save your deck window (step 4), and whether its link was just copied.
    save_open: bool,
    save_copied: bool,
    /// The Share window: open, and its format and options.
    share_open: bool,
    share: share::State,
    /// The Import window.
    import_open: bool,
    import_text: String,
    import: ImportState,
    /// The import under way came from a share link: open it straight away
    /// rather than showing the Import window.
    import_from_link: bool,
    /// A share link's deck, looked up and waiting to be opened.
    pending_shared: Option<importer::Resolved>,
    /// The strip under the menu bar about a share link.
    shared: Shared,
    /// How the Deck view tab is showing the deck.
    view: deckview::Settings,
    /// The Build your deck page (the Template and Cards by type).
    template_open: bool,
    /// On a phone, that window shows one pane at a time: Cards by type?
    build_cards_pane: bool,
    /// The deck view shows Cards by type beside the deck.
    view_cards: bool,
    /// The plan candidates' roles: whose, how many asked about, and the
    /// result (`None` while looking).
    plan_roles: (String, usize, Option<Result<template::PlanRoles, String>>),
    /// Which commander the template suggestions are for, and their state.
    template_suggest: (String, template::Suggestions),

    /// The deck card whose Version window is open, and its printings.
    version_card: Option<String>,
    printings: (String, versions::Printings),

    /// Scryfall prices by card (printing) id, for the deck price. In memory
    /// only: fetched fresh each time a deck is opened.
    prices: std::collections::HashMap<String, scryfall::Prices>,
    /// Scryfall type lines by card id, for Cards by type: EDHREC leaves a
    /// card in "Top Cards" out of its type list. Comes with the prices.
    type_lines: std::collections::HashMap<String, String>,
    /// Which store the deck is priced at, and the store lists loaded so far.
    price_source: prices::Source,
    store_lists: std::collections::HashMap<prices::Source, StoreList>,
    /// Salt & power checks (EDHREC salt, Game Changers and bracket): off
    /// until switched on, because salt is one EDHREC page per card. Saved.
    checks: bool,
    /// Names already sent off for salt, with the commander id they're for,
    /// so each is asked once.
    salt_asked: (String, std::collections::HashSet<String>),
    /// A "Check salt & power" button was clicked this frame. A `Cell`, so
    /// buttons drawn while the deck is borrowed can set it; `update` acts on it.
    checks_clicked: std::cell::Cell<bool>,

    /// Signing in, and decks kept in the account.
    account: account::State,
    /// Account replies, handled where the egui context is to hand.
    account_inbox: Vec<account::Msg>,
    /// The guided view's step bar.
    guide: guide::Guide,
    /// The Card list page.
    list: cardlist::State,
    /// The What's My Precon Missing? page.
    missing: missing::State,
    /// The What's My Set Missing? page.
    set_missing: setmissing::State,
    /// The Import window is showing the precons rather than the paste box;
    /// the precons, and the text searching them.
    import_precons: bool,
    precons: precons::State,
    precon_filter: String,
    /// The precon being imported, shown above its commander choice.
    import_title: Option<String>,
}

enum StoreList {
    Loading,
    Loaded(prices::PriceList),
    Failed(String),
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        let (tx, rx) = channel();
        let mut app = Self {
            tab: Tab::Builder,
            pane: Pane::Commanders,
            tx,
            rx,
            search_text: String::new(),
            colours: [false; 5],
            colourless: false,
            exact_colours: true,
            searching: false,
            searched: false,
            themes: None,
            theme: None,
            theme_filter: String::new(),
            predictions: (String::new(), Vec::new()),
            prediction_due: None,
            predictions_open: false,
            search_generation: 0,
            results: Vec::new(),
            total_results: 0,
            search_error: None,
            picking_random: false,
            random_pick: None,
            random_error: None,
            random_generation: 0,
            wheel: None,
            upcoming: None,
            upcoming_asked: false,
            showing_upcoming: false,
            commander: None,
            suggestions: SuggestState::Idle,
            commander_themes: (String::new(), Vec::new()),
            all_themes: false,
            card_notes: HashMap::new(),
            partner_choices: (String::new(), None),
            partner_filter: String::new(),
            avatar: None,
            commander_art_big: ART_BIG_BY_DEFAULT,
            budget: budget::saved(),
            budget_prices_for: None,
            budget_prices_loading: false,
            budget_prices_error: None,
            category: 0,
            deck: None,
            deck_error: None,
            mana_open: false,
            mana_lands: manabase::Lands::NotLoaded,
            mana_mdfcs: (String::new(), manabase::Lands::NotLoaded),
            mana_rocks: (String::new(), manabase::Lands::NotLoaded),
            land_find: String::new(),
            land_find_at: 0.0,
            land_found: (String::new(), manabase::Lands::NotLoaded),
            stats_open: false,
            challenge: (String::new(), challenge::State::None),
            save_open: false,
            save_copied: false,
            share_open: false,
            share: share::State::default(),
            import_open: false,
            import_text: String::new(),
            import: ImportState::Editing(None),
            import_from_link: false,
            pending_shared: None,
            shared: Shared::None,
            view: deckview::Settings::load(),
            template_open: false,
            build_cards_pane: false,
            view_cards: !is_narrow(ctx),
            plan_roles: (String::new(), 0, None),
            template_suggest: (String::new(), template::Suggestions::Loading),
            version_card: None,
            printings: (String::new(), versions::Printings::Loading),
            prices: std::collections::HashMap::new(),
            type_lines: std::collections::HashMap::new(),
            price_source: prices::Source::Tcgplayer,
            store_lists: std::collections::HashMap::new(),
            checks: storage::read(CHECKS_KEY).is_some_and(|b| b == b"true"),
            salt_asked: (String::new(), std::collections::HashSet::new()),
            checks_clicked: std::cell::Cell::new(false),
            account: account::State::new(),
            account_inbox: Vec::new(),
            guide: guide::Guide::new(),
            list: cardlist::State::new(),
            missing: missing::State::new(),
            set_missing: setmissing::State::new(),
            import_precons: false,
            precons: precons::State::NotLoaded,
            precon_filter: String::new(),
            import_title: None,
        };
        theme::fonts(ctx);
        theme::apply(ctx, theme::saved());
        touch_keyboard::install();
        app.choose_price_source(prices::saved_choice(), ctx);
        // The list waits for colours, a theme or a name and Find commanders;
        // the themes are fetched now so the field is ready.
        {
            let (tx, ctx) = (app.tx.clone(), ctx.clone());
            net::spawn(async move {
                let _ = tx.send(Msg::Themes(edhrec::themes().await));
                ctx.request_repaint();
            });
        }
        // Who's signed in (in a browser, the cookie says).
        account_task!(app, ctx, async { account::Msg::Me(account::me().await) });
        let link = take_share_link();
        // The landing page first, unless the link opens a deck.
        if !link.as_deref().is_some_and(|l| l.starts_with("#deck=") || l.starts_with("#pub=")) {
            app.tab = Tab::Home;
        }
        // Opened plainly (not from a share, public-deck, reset or feedback
        // link): offer sign-in or guest once the server says who's in.
        app.account.welcome_wanted = link.is_none() && account::welcome_allowed();
        match link {
            // A share link: show what it holds.
            Some(link) if link.starts_with("#deck=") => {
                app.import_text = link;
                app.read_import(ctx);
            }
            Some(link) if link.starts_with("#pub=") => {
                let id = link["#pub=".len()..].to_string();
                app.shared = Shared::Opening;
                account_task!(app, ctx, async move { account::Msg::PublicDeck(account::public_deck(id).await) });
            }
            Some(link) if link.starts_with("#reset=") => {
                app.account.mode = account::Mode::Reset(link["#reset=".len()..].to_string());
                app.account.sign_in_open = true;
            }
            // The owner's link from a feedback email: the inbox, once signed in.
            Some(link) if link == "#feedback" => app.account.inbox_wanted = true,
            Some(link) if link.starts_with("#signin-error=") => {
                let text = urlencoding::decode(&link["#signin-error=".len()..]).map(|t| t.into_owned());
                app.account.message = Some((false, text.unwrap_or_else(|_| "Sign-in didn't work.".into())));
                app.account.sign_in_open = true;
            }
            _ => {}
        }
        app
    }

    /// Import's "Read list": parses the text, then looks the cards up. A
    /// deck's web address is fetched first (`deck_url`).
    fn read_import(&mut self, ctx: &egui::Context) {
        match deck_url::read(&self.import_text) {
            Some(Err(e)) => {
                self.import = ImportState::Editing(Some(e));
                return;
            }
            Some(Ok(link)) => {
                self.import_from_link = false;
                self.import = ImportState::Resolving(0);
                let (tx, ctx) = (self.tx.clone(), ctx.clone());
                net::spawn(async move {
                    let result = match deck_url::fetch(link).await {
                        Ok((title, wanted)) => importer::resolve(wanted).await.map(|r| (title, r)),
                        Err(e) => Err(e),
                    };
                    let _ = tx.send(Msg::ImportedLink(result));
                    ctx.request_repaint();
                });
                return;
            }
            None => {}
        }
        self.import_from_link = self.import_text.contains("#deck=");
        match importer::parse(&self.import_text) {
            Err(e) => {
                self.import = ImportState::Editing(Some(e));
                self.import_open = true;
                self.shared = Shared::None;
            }
            Ok(wanted) => {
                if self.import_from_link {
                    self.shared = Shared::Opening;
                    self.import_open = false;
                }
                self.import = ImportState::Resolving(wanted.cards.len() + usize::from(wanted.commander.is_some()));
                let (tx, ctx) = (self.tx.clone(), ctx.clone());
                net::spawn(async move {
                    let _ = tx.send(Msg::Imported(importer::resolve(wanted).await));
                    ctx.request_repaint();
                });
            }
        }
    }

    /// A file opened or dropped in the Import window: its text goes in the
    /// box (to see and fix) and is read at once, titled with the file's name.
    fn open_import_file(&mut self, name: String, bytes: Vec<u8>, ctx: &egui::Context) {
        if !self.import_open || !matches!(self.import, ImportState::Editing(_)) {
            return;
        }
        self.import_precons = false;
        self.import_text = pick::file_text(&bytes);
        self.import_title = Some(name);
        self.read_import(ctx);
    }

    /// The Import window: paste or open a file, look up, check, open.
    fn import_window(&mut self, ctx: &egui::Context) {
        if !self.import_open {
            return;
        }
        // A file dropped on the window while it's waiting for a list.
        if matches!(self.import, ImportState::Editing(_)) && !self.import_precons {
            let dropped = ctx.input(|i| i.raw.dropped_files.clone());
            if let Some(f) = dropped.first() {
                let bytes = match (&f.bytes, &f.path) {
                    (Some(b), _) => Some(b.to_vec()),
                    (None, Some(p)) => std::fs::read(p).ok(),
                    _ => None,
                };
                let name = match &f.path {
                    _ if !f.name.is_empty() => f.name.clone(),
                    Some(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                    None => String::new(),
                };
                match bytes {
                    Some(b) => self.open_import_file(name, b, ctx),
                    None => self.import = ImportState::Editing(Some("Couldn't read the dropped file.".into())),
                }
            }
        }
        let dragging = ctx.input(|i| !i.raw.hovered_files.is_empty());
        let mut open = true;
        let mut read = false;
        let mut open_file = false;
        let mut back = false;
        let mut chosen: Option<(Card, deck::Deck)> = None;
        let mut precon: Option<precons::Precon> = None;
        if self.import_precons {
            self.load_precons(ctx);
        }
        fit_window(ctx, egui::Window::new("Import a deck"), 460.0).open(&mut open).show(ctx, |ui| match &mut self.import {
            ImportState::Editing(error) => {
                ui.horizontal(|ui| {
                    let size = 16.0;
                    ui.selectable_value(&mut self.import_precons, false, RichText::new("📋 Paste or open a list").size(size));
                    ui.selectable_value(&mut self.import_precons, true, RichText::new("📦 Commander precons").size(size));
                });
                ui.separator();
                if self.import_precons {
                    precon = precons::show(ui, &self.precons, &mut self.precon_filter);
                    if let Some(e) = error {
                        ui.colored_label(theme::error(), e.as_str());
                    }
                    return;
                }
                ui.label(
                    RichText::new(
                        "Paste a deck list, a deck's link (Archidekt, Moxfield, EDHREC, or an EDH Builder \
                         link), or open a file. Moxfield, Archidekt, MTGO/Arena and plain \"1 Sol Ring\" \
                         lists all work. A CSV export from Moxfield, Archidekt, ManaBox, Deckbox, TCGplayer, \
                         Mana Pool and the like brings in each card's exact printing and foil.",
                    )
                    .weak(),
                );
                ui.horizontal(|ui| {
                    open_file = ui
                        .button("📂 Open a file…")
                        .on_hover_text("A deck list (.txt) or spreadsheet (.csv) exported from a deck site or collection app")
                        .clicked();
                    if dragging {
                        ui.label(RichText::new("Drop the file to open it").strong());
                    } else {
                        ui.label(RichText::new(".csv or .txt, or drop one on this window").weak());
                    }
                });
                egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                    touch_keyboard::note(ui.add(
                        egui::TextEdit::multiline(&mut self.import_text)
                            .hint_text("https://archidekt.com/decks/…\nor\n1 Atraxa, Praetors' Voice\n1 Sol Ring\n…")
                            .desired_rows(12)
                            .desired_width(f32::INFINITY),
                    ));
                });
                if let Some(e) = error {
                    ui.colored_label(theme::error(), e.as_str());
                }
                read = ui.add_enabled(!self.import_text.trim().is_empty(), egui::Button::new("Read list")).clicked();
            }
            ImportState::Resolving(n) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    if *n == 0 {
                        ui.label("Reading the deck and looking its cards up…");
                    } else {
                        ui.label(format!("Looking up {n} cards on Scryfall…"));
                    }
                });
            }
            ImportState::Ready { resolved, choices, pick } => {
                if let Some(t) = &self.import_title {
                    ui.label(RichText::new(t).strong().size(17.0));
                }
                if choices.is_empty() {
                    ui.colored_label(
                        theme::error(),
                        "No card in the list can be a commander. Put the commander under a \"Commander\" line, \
                         or add it to the list.",
                    );
                } else {
                    ui.horizontal(|ui| {
                        ui.label("Commander:");
                        egui::ComboBox::from_id_salt("import-commander")
                            .selected_text(choices[*pick].name.as_str())
                            .show_ui(ui, |ui| {
                                for (i, c) in choices.iter().enumerate() {
                                    ui.selectable_value(pick, i, c.name.as_str());
                                }
                            });
                    });
                    let cmd = &choices[*pick];
                    let deck = importer::build(resolved, cmd);
                    if let Some(p) = &deck.partner {
                        ui.label(format!("{}: {}", partner::role(p.type_line.as_deref()), p.name));
                    }
                    let basics: u32 = deck.basics.values().sum();
                    ui.label(format!(
                        "{} cards and {basics} basic lands: {} in all.{}",
                        deck.count() - deck.commanders() - basics,
                        deck.count(),
                        if deck.auto_basics { " Basics will be filled in to the land total." } else { "" }
                    ));
                    // The pair's colours together, with a partner.
                    let identity = deck.identity(&cmd.color_identity);
                    let outside: Vec<&str> = resolved
                        .cards
                        .iter()
                        .map(|(c, _, _)| c)
                        .filter(|c| c.name != cmd.name && !manabase::fits(&c.color_identity, &identity))
                        .map(|c| c.name.as_str())
                        .collect();
                    if !outside.is_empty() {
                        let whose = match &deck.partner {
                            Some(p) => format!("{} and {}", cmd.name, p.name),
                            None => cmd.name.clone(),
                        };
                        ui.colored_label(theme::warn(), format!("Outside {whose}'s colours: {}", outside.join(", ")));
                    }
                    let saved = deck::Deck::load(&cmd.id, &cmd.name);
                    if !saved.cards.is_empty() {
                        ui.colored_label(
                            theme::warn(),
                            format!("This replaces your saved deck for {} ({} cards).", cmd.name, saved.cards.len()),
                        );
                    }
                    if ui.button("Open deck").clicked() {
                        chosen = Some((cmd.clone(), deck));
                    }
                }
                if !resolved.not_found.is_empty() {
                    egui::CollapsingHeader::new(format!("{} not found on Scryfall", resolved.not_found.len()))
                        .default_open(true)
                        .show(ui, |ui| {
                            for n in &resolved.not_found {
                                ui.label(n);
                            }
                        });
                }
                back = ui.button("Back to the list").clicked();
            }
        });
        if read {
            self.import_title = None;
            self.read_import(ctx);
        }
        if open_file {
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            pick::deck_file(move |name, bytes| {
                let _ = tx.send(Msg::ImportFile { name, bytes });
                ctx.request_repaint();
            });
        }
        if let Some(p) = precon {
            self.import_title = Some(format!("{} ({} {})", p.name, p.set, p.date.get(..4).unwrap_or("")));
            self.import_text = p.list;
            self.read_import(ctx);
        }
        if back {
            self.import = ImportState::Editing(None);
        }
        if let Some((cmd, mut deck)) = chosen {
            match deck.save() {
                Ok(()) => {
                    self.choose_commander(cmd, ctx);
                    self.tab = Tab::Builder;
                    self.import = ImportState::Editing(None);
                    self.import_text.clear();
                    open = false;
                }
                Err(e) => self.import = ImportState::Editing(Some(format!("Couldn't save the deck: {e}"))),
            }
        }
        self.import_open = open;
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

    /// Whether anything is chosen to search by.
    fn has_criteria(&self) -> bool {
        self.colours.iter().any(|c| *c) || self.colourless || self.theme.is_some() || !self.search_text.trim().is_empty()
    }

    /// The theme, and the EDHREC colour page to read it from: that colour
    /// identity's own page with "Exactly these", else the theme's overall one
    /// (Scryfall then narrows it to "Within these").
    fn theme_search(&self) -> Option<(String, Option<&'static str>)> {
        let (_, slug) = self.theme.as_ref()?;
        let letters: String = COLOURS.iter().zip(self.colours).filter(|(_, on)| *on).map(|((l, _), _)| *l).collect();
        let page = if self.colourless {
            Some("colorless")
        } else if self.exact_colours && !letters.is_empty() {
            Some(edhrec::colour_slug(&letters))
        } else {
            None
        };
        Some((slug.clone(), page))
    }

    fn start_search(&mut self, ctx: &egui::Context) {
        self.search_generation += 1;
        self.searching = true;
        self.searched = true;
        self.search_error = None;
        let (generation, query, theme, tx, ctx) =
            (self.search_generation, self.commander_query(), self.theme_search(), self.tx.clone(), ctx.clone());
        net::spawn(async move {
            let result = match with_theme(query, theme).await {
                Ok(Some(q)) => scryfall::search(&q).await,
                Ok(None) => Ok(scryfall::SearchPage::default()),
                Err(e) => Err(e),
            };
            let _ = tx.send(Msg::Commanders { generation, result });
            ctx.request_repaint();
        });
    }

    /// Asks Scryfall for one random commander matching the current choices.
    /// First the most-played matches, to spin on the wheel while Scryfall
    /// picks; then the pick itself, which the wheel slows to land on.
    fn pick_random_commander(&mut self, ctx: &egui::Context) {
        self.picking_random = true;
        self.random_error = None;
        self.random_generation += 1;
        let (generation, query, theme, tx, ctx) =
            (self.random_generation, self.commander_query(), self.theme_search(), self.tx.clone(), ctx.clone());
        net::spawn(async move {
            let q = match with_theme(query, theme).await {
                Ok(Some(q)) => q,
                Ok(None) => {
                    let _ = tx.send(Msg::RandomCommander { generation, result: Ok(None) });
                    ctx.request_repaint();
                    return;
                }
                Err(e) => {
                    let _ = tx.send(Msg::RandomCommander { generation, result: Err(e) });
                    ctx.request_repaint();
                    return;
                }
            };
            let pool = scryfall::search(&q).await.map(|page| page.data);
            let _ = tx.send(Msg::RandomPool { generation, result: pool });
            ctx.request_repaint();
            let result = scryfall::random(&q).await;
            let _ = tx.send(Msg::RandomCommander { generation, result });
            ctx.request_repaint();
        });
    }

    /// Asks Scryfall for the upcoming commanders, once. Not in tests: they
    /// draw the page many times, and Scryfall's queue is shared.
    fn ask_upcoming(&mut self, ctx: &egui::Context) {
        if self.upcoming_asked || cfg!(test) {
            return;
        }
        self.upcoming_asked = true;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        net::spawn(async move {
            let today = scryfall::date_from_ms(deck::now_ms());
            let _ = tx.send(Msg::Upcoming(scryfall::upcoming_commanders(&today).await));
            ctx.request_repaint();
        });
    }

    /// The upcoming commanders, in place of the search's list: each with its
    /// release date and set. Returns the one clicked.
    fn upcoming_list(&self, ui: &mut egui::Ui) -> Option<Card> {
        let cards = match &self.upcoming {
            Some(Ok(cards)) => cards,
            _ => return None,
        };
        ui.label(
            RichText::new(format!(
                "{} new commanders on Scryfall that aren't legal until they come out, soonest first. \
                 You can build with one now; EDHREC may have few decks for it yet.",
                cards.len()
            ))
            .weak(),
        );
        let mut picked = None;
        egui::ScrollArea::vertical().id_salt("upcoming").auto_shrink(false).show(ui, |ui| {
            for card in cards {
                let selected = self.commander.as_ref().map(|c| &c.id) == Some(&card.id);
                ui.horizontal_wrapped(|ui| {
                    identity_pips(ui, &card.color_identity);
                    let resp = ui.selectable_label(selected, &card.name);
                    preview::on_hover(&resp, &card.image_url(), Some("Not legal until it comes out"));
                    if resp.clicked() {
                        picked = Some(card.clone());
                    }
                    ui.label(
                        RichText::new(format!("out {} · {}", scryfall::pretty_date(&card.released_at), card.set.to_uppercase()))
                            .weak()
                            .small(),
                    );
                });
            }
        });
        picked
    }

    /// Draws the wheel while it spins; when it has stopped, its commander is
    /// the pick. STOP ends the pick early, so later replies are ignored.
    fn spin_wheel(&mut self, ctx: &egui::Context) {
        let Some(wheel) = &mut self.wheel else { return };
        let stopped_before = wheel.stopped();
        let outcome = wheel.show(ctx);
        if !stopped_before && wheel.stopped() && self.picking_random {
            self.picking_random = false;
            self.random_generation += 1;
        }
        if let spin::Outcome::Chosen(card) = outcome {
            self.wheel = None;
            self.random_pick = Some(card);
            ctx.request_repaint();
        }
    }

    /// Chooses the random pick, if one has arrived. Scryfall's random card is
    /// any printing; if the commander is in the list, use the list's copy so
    /// it shows as selected there.
    fn apply_random_pick(&mut self, ctx: &egui::Context) {
        let Some(card) = self.random_pick.take() else { return };
        let card = self.results.iter().find(|c| c.name == card.name).cloned().unwrap_or(card);
        self.choose_commander(card, ctx);
    }

    fn choose_commander(&mut self, card: Card, ctx: &egui::Context) {
        // A deck opened from Home or the Card list (My decks, a public
        // deck) shows in the builder.
        if matches!(self.tab, Tab::Home | Tab::List | Tab::Missing | Tab::SetMissing) {
            self.tab = Tab::Builder;
        }
        self.category = 0;
        let ctx = ctx.clone();
        // Each commander keeps its own deck; pick up where it was left.
        let mut deck = deck::Deck::load(&card.id, &card.name);
        // A new deck starts on the theme its commander was searched by (step
        // 3 can change it; if this commander has no such theme on EDHREC, the
        // suggestions' reply clears it).
        if deck.cards.is_empty() && deck.theme.is_none() {
            deck.theme = self.theme.clone();
        }
        // A new deck starts with its basics already filled in. Not saved yet:
        // just looking at a commander shouldn't leave a deck file behind.
        deck.rebalance_basics(&deck::basics_for(&deck.identity(&card.color_identity)));
        let untyped: Vec<(String, String)> =
            deck.cards.iter().filter(|c| c.needs_details()).map(|c| (c.id.clone(), c.name.clone())).collect();
        // Prices change daily, so they're fetched fresh rather than saved: the
        // commander's came with the search, the rest in two requests at most.
        self.prices.insert(deck.commander_id.clone(), card.prices.clone());
        // The partner's price comes in with the cards'.
        let ids: Vec<String> = deck.cards.iter().map(|c| c.id.clone()).chain(deck.partner.iter().map(|p| p.id.clone())).collect();
        if !ids.is_empty() {
            // The same lookup tells which cards may have several copies: by
            // id back to the deck's own name for it.
            let names: std::collections::HashMap<String, String> =
                deck.cards.iter().map(|c| (c.id.clone(), c.name.clone())).collect();
            let (commander_id, tx, ctx) = (card.id.clone(), self.tx.clone(), ctx.clone());
            net::spawn(async move {
                if let Ok(cards) = scryfall::cards_by_id(&ids).await {
                    let limits: Vec<(String, u32)> = cards
                        .iter()
                        .filter_map(|c| Some((names.get(&c.id)?.clone(), deck::copy_limit(&c.rules_text()))))
                        .filter(|(_, n)| *n > 1)
                        .collect();
                    if !limits.is_empty() {
                        let _ = tx.send(Msg::CopyLimits { commander_id, limits });
                    }
                    let _ = tx.send(Msg::Prices(cards.into_iter().map(|c| (c.id, c.prices)).collect()));
                    ctx.request_repaint();
                }
            });
        }
        let no_roles: Vec<String> = deck.cards.iter().filter(|c| c.roles.is_none()).map(|c| c.name.clone()).collect();
        self.deck = Some(deck);
        self.deck_error = None;
        self.look_up_details_many(&card.id, untyped, &ctx);
        self.look_up_roles(&card.id, no_roles, &ctx);
        // The same commander again (its account copy came in): the guide stays put.
        if self.commander.as_ref().map(|c| &c.id) != Some(&card.id) {
            let pairs = partner::pairing(&card).is_some() || self.deck.as_ref().is_some_and(|d| d.partner.is_some());
            self.guide_new_commander(pairs);
        }
        self.commander = Some(card);
        self.commander_art_big = ART_BIG_BY_DEFAULT;
        self.check_account_copy(&ctx);
        // On a phone, picking a commander moves on to its cards, unless it
        // can have a partner or Background: that's chosen on this screen.
        if !self.partner_applies() {
            self.pane = Pane::Cards;
        }
        self.load_edhrec(&ctx);
    }

    /// The commander's suggestions from EDHREC, from its decks of the deck's
    /// theme when it has one: Cards that work with it, the Template's plan
    /// cards and Complete deck all draw on these, so they follow the theme.
    fn load_edhrec(&mut self, ctx: &egui::Context) {
        let Some(card) = &self.commander else { return };
        self.suggestions = SuggestState::Loading;
        // The plan cards' roles were looked up for the old list.
        self.plan_roles = (String::new(), 0, None);
        let theme = self.deck.as_ref().and_then(|d| d.theme.as_ref().map(|(_, slug)| slug.clone()));
        // With a partner or Background: the pair's page (the commander's own
        // if EDHREC has none for the pair).
        let partner = self
            .deck
            .as_ref()
            .and_then(|d| d.partner.as_ref())
            .map(|p| (p.name.clone(), partner::is_background(p.type_line.as_deref())));
        let (id, name, identity, tx, ctx) = (card.id.clone(), card.name.clone(), self.identity(), self.tx.clone(), ctx.clone());
        net::spawn(async move {
            let partner = partner.as_ref().map(|(n, bg)| (n.as_str(), *bg));
            // The theme's page carries the commander's themes as well, so
            // one request; the plain page only if the theme has none.
            let themed = match &theme {
                Some(t) => edhrec::page_for(&name, partner, Some(t)).await.ok().flatten(),
                None => None,
            };
            let theme_missing = theme.is_some() && themed.is_none();
            let page = match themed {
                Some(p) => Ok(Some(p)),
                None => edhrec::page_for(&name, partner, None).await,
            };
            let mut themes = Vec::new();
            let result = match page {
                Ok(Some(p)) => {
                    themes = p.themes;
                    Ok(Suggestions::Edhrec(p.lists))
                }
                Ok(None) => {
                    // Colour identity is the deck's hard limit: every card must
                    // fit inside it, which is exactly Scryfall's `id<=`.
                    let ci = if identity.is_empty() { "c".to_string() } else { identity.concat() };
                    let q = format!("legal:commander -t:basic id<={ci} -!\"{name}\"");
                    scryfall::search(&q).await.map(|p| Suggestions::Popular(p.data))
                }
                Err(e) => Err(e),
            };
            let _ = tx.send(Msg::Suggestions { commander_id: id, theme, theme_missing, themes, result });
            ctx.request_repaint();
        });
    }

    /// The deck's colour identity: the commander's, with its partner's.
    pub(crate) fn identity(&self) -> Vec<String> {
        match (&self.commander, &self.deck) {
            (Some(c), Some(d)) => d.identity(&c.color_identity),
            (Some(c), None) => c.color_identity.clone(),
            _ => Vec::new(),
        }
    }

    /// What colour-dependent searches (MDFCs, rocks, the Template's tag
    /// searches) were made for: the commander and the deck's colours, so a
    /// partner joining or leaving makes them search again.
    fn colour_key(&self) -> String {
        match &self.commander {
            Some(c) => format!("{}|{}", c.id, self.identity().concat()),
            None => String::new(),
        }
    }

    /// Sets or removes the deck's second commander, then refreshes what
    /// depends on the deck's colours or the pair: basics, EDHREC's
    /// suggestions (the pair's page).
    pub(crate) fn set_partner(&mut self, partner: Option<deck::Partner>, ctx: &egui::Context) {
        let Some(deck) = &mut self.deck else { return };
        if deck.partner == partner {
            return;
        }
        // A card in the 99 that becomes the partner leaves the 99.
        if let Some(p) = &partner {
            deck.remove(&p.name);
        }
        deck.partner = partner;
        self.save_deck();
        self.load_edhrec(ctx);
    }

    /// Step 3: the deck's theme, saved with it, and its suggestions reloaded.
    pub(crate) fn set_deck_theme(&mut self, theme: Option<(String, String)>, ctx: &egui::Context) {
        let Some(deck) = &mut self.deck else { return };
        if deck.theme == theme {
            return;
        }
        deck.theme = theme;
        self.save_deck();
        self.load_edhrec(ctx);
    }

    /// Adds a card to the deck (ignored if it's already there) and saves,
    /// then looks the card up on Scryfall for its mana cost and the like
    /// (EDHREC's lists don't even carry its type).
    fn add_to_deck(&mut self, id: String, name: String, type_line: Option<String>, ctx: &egui::Context) {
        let Some(deck) = &mut self.deck else { return };
        if !deck.add(&id, &name, type_line) {
            // Already in: another copy, if it's a card that allows several.
            if deck.card(&name).is_some_and(|c| c.copies < c.limit()) {
                deck.change_copies(&name, 1);
                self.save_deck();
            }
            return;
        }
        let commander_id = deck.commander_id.clone();
        self.save_deck();
        self.look_up_roles(&commander_id, vec![name.clone()], ctx);
        self.look_up_details(&commander_id, id, name, ctx);
    }

    /// Template's "Complete deck": adds them all, saves once, and looks up
    /// their categories in one batch (4 requests per 30 cards) rather than
    /// 4 requests each.
    fn add_many_to_deck(&mut self, picks: Vec<template::Pick>, basics: u32, ctx: &egui::Context) {
        let identity = self.identity();
        let (Some(deck), Some(_)) = (&mut self.deck, &self.commander) else { return };
        let added: Vec<template::Pick> =
            picks.into_iter().filter(|p| deck.add(&p.id, &p.name, p.type_line.clone())).collect();
        // Basics to reach the land total (automatic basics off), split
        // evenly across the deck's colours.
        let kinds = deck::basics_for(&identity);
        for i in 0..basics as usize {
            if let Some(land) = kinds.get(i % kinds.len().max(1)) {
                deck.change_basic(land, 1);
            }
        }
        if added.is_empty() && basics == 0 {
            return;
        }
        let commander_id = deck.commander_id.clone();
        self.save_deck();
        self.look_up_roles(&commander_id, added.iter().map(|p| p.name.clone()).collect(), ctx);
        let cards = added.into_iter().map(|p| (p.id, p.name)).collect();
        self.look_up_details_many(&commander_id, cards, ctx);
    }

    /// What each card does (ramp, draw, removal, board wipe), for the
    /// template. Batched: 4 requests per 30 cards.
    fn look_up_roles(&self, commander_id: &str, names: Vec<String>, ctx: &egui::Context) {
        if names.is_empty() {
            return;
        }
        let (commander_id, tx, ctx) = (commander_id.to_string(), self.tx.clone(), ctx.clone());
        net::spawn(async move {
            // On failure nothing is sent; they're tried again on reopening.
            if let Ok(roles) = template::look_up_roles(&names).await {
                let _ = tx.send(Msg::Roles { commander_id, roles });
                ctx.request_repaint();
            }
        });
    }

    fn look_up_details(&self, commander_id: &str, card_id: String, name: String, ctx: &egui::Context) {
        let (commander_id, tx, ctx) = (commander_id.to_string(), self.tx.clone(), ctx.clone());
        net::spawn(async move {
            // A failed lookup leaves the card under "Other" and out of the
            // stats; it's tried again next time the deck is opened.
            let card = scryfall::card(&card_id).await.ok().flatten();
            if let Some(c) = &card {
                let _ = tx.send(Msg::Prices(vec![(c.id.clone(), c.prices.clone())]));
            }
            let details = card.map(card_details);
            let _ = tx.send(Msg::CardDetails { commander_id, name, details });
            ctx.request_repaint();
        });
    }

    /// `look_up_details` for many cards: Scryfall's `/cards/collection`, 75
    /// cards a request, so a deck's worth takes 2 requests rather than one
    /// each (about 1 second instead of 6 or more). One card goes the single
    /// way, which waits in Scryfall's faster queue.
    fn look_up_details_many(&self, commander_id: &str, cards: Vec<(String, String)>, ctx: &egui::Context) {
        match cards.len() {
            0 => return,
            1 => {
                let (id, name) = cards.into_iter().next().unwrap_or_default();
                return self.look_up_details(commander_id, id, name, ctx);
            }
            _ => {}
        }
        let (commander_id, tx, ctx) = (commander_id.to_string(), self.tx.clone(), ctx.clone());
        net::spawn(async move {
            let ids: Vec<String> = cards.iter().map(|(id, _)| id.clone()).collect();
            // A failed lookup leaves the cards without details; they're
            // tried again next time the deck is opened.
            let mut found: HashMap<String, Card> = scryfall::cards_by_id(&ids)
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|c| (c.id.clone(), c))
                .collect();
            let _ = tx.send(Msg::Prices(found.values().map(|c| (c.id.clone(), c.prices.clone())).collect()));
            let list = cards.into_iter().map(|(id, name)| (name, found.remove(&id).map(card_details))).collect();
            let _ = tx.send(Msg::ManyCardDetails { commander_id, list });
            ctx.request_repaint();
        });
    }

    fn apply_deck_edit(&mut self, edit: DeckEdit) {
        let Some(deck) = &mut self.deck else { return };
        match edit {
            DeckEdit::Remove(name) => deck.remove(&name),
            DeckEdit::Copies(name, delta) => deck.change_copies(&name, delta),
            // Setting a basic by hand switches automatic basics off first
            // (keeping the numbers it had filled in), or the change would be
            // undone straight away to match the land total.
            DeckEdit::Basic(land, delta) => {
                deck.auto_basics = false;
                deck.change_basic(land, delta);
            }
            DeckEdit::LandTarget(n) => deck.set_land_target(n),
            DeckEdit::AutoBasics(on) => deck.auto_basics = on,
        }
        self.save_deck();
    }

    /// Opens the Mana base window, looking its lands up the first time.
    fn open_mana_base(&mut self, ctx: &egui::Context) {
        self.mana_open = true;
        self.load_mana_lands(ctx);
    }

    /// The fixed lands (shared by Mana base and the Card list's Lands), once.
    fn load_mana_lands(&mut self, ctx: &egui::Context) {
        if matches!(self.mana_lands, manabase::Lands::NotLoaded | manabase::Lands::Failed(_)) {
            self.mana_lands = manabase::Lands::Loading;
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            net::spawn(async move {
                let _ = tx.send(Msg::ManaLands(manabase::load().await));
                ctx.request_repaint();
            });
        }
    }

    /// MDFCs depend on the commander's colours, so they're searched per
    /// commander: when the window first shows a commander, or on "Try again".
    fn load_mdfcs(&mut self, ctx: &egui::Context) {
        if self.commander.is_none() {
            return;
        }
        let key = self.colour_key();
        self.mana_mdfcs = (key.clone(), manabase::Lands::Loading);
        let (commander_id, identity, tx, ctx) = (key, self.identity(), self.tx.clone(), ctx.clone());
        net::spawn(async move {
            let result = manabase::load_mdfcs(&identity).await;
            let _ = tx.send(Msg::Mdfcs { commander_id, result });
            ctx.request_repaint();
        });
    }

    /// The land search asks Scryfall once typing pauses (0.4 s), for two
    /// letters or more, and only for text it hasn't already asked about.
    fn search_lands(&mut self, ctx: &egui::Context, now: f64) {
        if self.commander.is_none() {
            return;
        }
        let text = self.land_find.trim().to_lowercase();
        let key = format!("{}|{text}", self.colour_key());
        if text.chars().count() < 2 || key == self.land_found.0 {
            return;
        }
        let wait = self.land_find_at + 0.4 - now;
        if wait > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
            return;
        }
        self.land_found = (key.clone(), manabase::Lands::Loading);
        let (identity, tx, ctx) = (self.identity(), self.tx.clone(), ctx.clone());
        net::spawn(async move {
            let result = manabase::find_lands(&identity, &text).await;
            let _ = tx.send(Msg::LandSearch { key, result });
            ctx.request_repaint();
        });
    }

    /// Mana rocks, like MDFCs, are searched per commander.
    fn load_rocks(&mut self, ctx: &egui::Context) {
        if self.commander.is_none() {
            return;
        }
        let key = self.colour_key();
        self.mana_rocks = (key.clone(), manabase::Lands::Loading);
        let (commander_id, identity, tx, ctx) = (key, self.identity(), self.tx.clone(), ctx.clone());
        net::spawn(async move {
            let result = manabase::load_rocks(&identity).await;
            let _ = tx.send(Msg::Rocks { commander_id, result });
            ctx.request_repaint();
        });
    }

    /// Mana base, as the page itself rather than a floating window (James,
    /// 2026-12-03: "a normal window"): it fills the space under the step bar
    /// until closed. Returns whether it drew, so the caller knows the
    /// central panel is taken.
    fn mana_base_page(&mut self, ctx: &egui::Context) -> bool {
        if self.commander.is_some() && self.colour_key() != self.mana_mdfcs.0 {
            self.load_mdfcs(ctx);
        }
        if self.commander.is_some() && self.colour_key() != self.mana_rocks.0 {
            self.load_rocks(ctx);
        }
        let identity = self.identity();
        // Utility lands are EDHREC's: their prices, to show and for Budget.
        self.request_suggestion_prices(ctx, true);
        if self.deck.is_none() || self.commander.is_none() {
            return false;
        }
        let mut find = std::mem::take(&mut self.land_find);
        let before = find.clone();
        let (Some(deck), Some(cmd)) = (&self.deck, &self.commander) else { return false };
        let rule = self.budget_rule();
        let keep = |id: &str| rule.is_none_or(|r| r.allows(self.budget_price(id)));
        let utility = match &self.suggestions {
            SuggestState::Edhrec { lists, .. } => Some(manabase::top_utility(lists, &keep)),
            _ => None,
        };
        let budget = rule.map(|r| manabase::Budget {
            keep: &keep,
            note: self.budget_line(&r, "shown"),
        });
        let mut open = self.mana_open;
        let mut edits = Vec::new();
        egui::CentralPanel::default().show(ctx, |ui| {
                // Close on the right first, so a long name is cut short
                // rather than pushing it off a phone's screen.
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("× Close").on_hover_text("Back to the deck").clicked() {
                            open = false;
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let title = RichText::new(format!("Mana base: {}", cmd.name)).heading();
                            ui.add(egui::Label::new(title).truncate());
                        });
                    });
                });
                ui.separator();
                theme::card_text(ui);
                edits = manabase::show(
                    ui,
                    deck,
                    &identity,
                    &self.mana_lands,
                    &self.mana_mdfcs.1,
                    &self.mana_rocks.1,
                    utility.as_deref(),
                    budget,
                    &|id: &str| self.budget_price(id),
                    &mut find,
                    &self.land_found.1,
                );
            });
        self.mana_open = open;
        let now = ctx.input(|i| i.time);
        if find != before {
            self.land_find_at = now;
        }
        self.land_find = find;
        self.search_lands(ctx, now);
        for edit in edits {
            match edit {
                manabase::Edit::Add { id, name, type_line } => self.add_to_deck(id, name, type_line, ctx),
                manabase::Edit::Remove(name) => self.apply_deck_edit(DeckEdit::Remove(name)),
                manabase::Edit::Reload => self.open_mana_base(ctx),
                manabase::Edit::LandTarget(n) => self.apply_deck_edit(DeckEdit::LandTarget(n)),
                manabase::Edit::AutoBasics(on) => self.apply_deck_edit(DeckEdit::AutoBasics(on)),
                manabase::Edit::ReloadMdfcs => self.load_mdfcs(ctx),
                manabase::Edit::ReloadRocks => self.load_rocks(ctx),
                manabase::Edit::Done => self.go_to_step(guide::Step::Template, ctx),
            }
        }
        true
    }

    /// "Save your deck" (step 4, full or not: James, 2026-12-03): saves it
    /// in this browser and gives its link. A member gets the short public
    /// link to the copy in their account (`deck_link`, as on step 5);
    /// everyone gets the share link, which holds the whole deck and needs
    /// no account.
    pub(crate) fn open_save(&mut self) {
        if let Some(d) = &mut self.deck {
            let _ = d.save();
        }
        self.save_open = true;
        self.save_copied = false;
    }

    fn save_window(&mut self, ctx: &egui::Context) {
        if !self.save_open {
            return;
        }
        let Some(deck) = &self.deck else { return };
        let (link, count) = (importer::share_link(deck), deck.count());
        let mut open = true;
        let mut copy = false;
        fit_window(ctx, egui::Window::new("Save your deck"), 480.0).open(&mut open).show(ctx, |ui| {
            ui.label(format!(
                "Saved in this browser ({count} / {} cards). It's kept here as you build, full or not.",
                deck::DECK_SIZE
            ));
            ui.add_space(6.0);
            ui.strong("Your deck's link");
            ui.horizontal_wrapped(|ui| self.deck_link(ui));
            ui.add_space(6.0);
            ui.strong("Share link");
            ui.label(
                RichText::new("The whole deck is in the link itself: it works without an account, but it's long.")
                    .weak(),
            );
            ui.horizontal(|ui| {
                copy = ui.button(RichText::new("📋 Copy the share link").strong()).clicked();
                ui.hyperlink_to("Open it", &link);
                if self.save_copied {
                    ui.colored_label(theme::good(), "Copied");
                }
            });
        });
        if copy {
            ctx.copy_text(link);
            self.save_copied = true;
        }
        self.save_open = open;
    }

    /// Opens the Version window for a deck card, fetching its printings
    /// unless they're the ones already loaded.
    fn open_versions(&mut self, name: String, ctx: &egui::Context) {
        if self.printings.0 != name || matches!(self.printings.1, versions::Printings::Failed(_)) {
            self.printings = (name.clone(), versions::Printings::Loading);
            let (n, tx, ctx) = (name.clone(), self.tx.clone(), ctx.clone());
            net::spawn(async move {
                let result = scryfall::printings(&n).await;
                let _ = tx.send(Msg::Printings { name: n, result });
                ctx.request_repaint();
            });
        }
        self.version_card = Some(name);
    }

    fn versions_window(&mut self, ctx: &egui::Context) {
        let Some(name) = self.version_card.clone() else { return };
        // Closed if the card has been removed from the deck meanwhile.
        let Some(card) = self.deck.as_ref().and_then(|d| d.cards.iter().find(|c| c.name == name)) else {
            self.version_card = None;
            return;
        };
        let mut open = true;
        let mut edits = Vec::new();
        fit_window(ctx, egui::Window::new(format!("Version: {name}")), 520.0)
            .open(&mut open)
            .show(ctx, |ui| edits = versions::show(ui, card, &self.printings.1));
        if !open {
            self.version_card = None;
        }
        for edit in edits {
            match edit {
                versions::Edit::Reload => self.open_versions(name.clone(), ctx),
                versions::Edit::Finish(f) => {
                    if let Some(d) = &mut self.deck {
                        d.set_finish(&name, &f);
                    }
                    self.save_deck();
                }
                versions::Edit::Printing { id, set, number, finishes, prices } => {
                    self.prices.insert(id.clone(), prices);
                    if let Some(d) = &mut self.deck {
                        d.set_printing(&name, &id, &set, &number, &finishes);
                    }
                    self.save_deck();
                }
            }
        }
    }

    /// Switches the store the deck is priced at, remembering it for next time
    /// and loading its price list (cached for a day, else a 68 MB download).
    fn choose_price_source(&mut self, source: prices::Source, ctx: &egui::Context) {
        self.price_source = source;
        prices::save_choice(source);
        let needs_list = source != prices::Source::Tcgplayer
            && matches!(self.store_lists.get(&source), None | Some(StoreList::Failed(_)));
        if needs_list {
            self.store_lists.insert(source, StoreList::Loading);
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            net::spawn(async move {
                let result = prices::load(source).await;
                let _ = tx.send(Msg::StoreList { source, result });
                ctx.request_repaint();
            });
        }
    }

    /// The Deck builder on a phone: a bar to switch panels, then the one chosen.
    fn narrow_builder(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("panes").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.pane, Pane::Commanders, "Commanders");
                let has_commander = self.commander.is_some();
                ui.add_enabled_ui(has_commander, |ui| {
                    // Step 5 puts the Finish page in this pane.
                    let label = if self.guide.step == guide::Step::Complete { "Finish" } else { "Cards" };
                    ui.selectable_value(&mut self.pane, Pane::Cards, label);
                });
                let deck_label = match &self.deck {
                    Some(d) => format!("Deck {}/{}", d.count(), deck::DECK_SIZE),
                    None => "Deck".to_string(),
                };
                ui.add_enabled_ui(self.deck.is_some(), |ui| {
                    ui.selectable_value(&mut self.pane, Pane::Deck, deck_label);
                });
            });
        });
        // Without a commander there's only the first panel to show.
        if self.commander.is_none() {
            self.pane = Pane::Commanders;
        }
        egui::CentralPanel::default().show(ctx, |ui| match self.pane {
            Pane::Commanders => self.commander_panel(ui),
            Pane::Cards => self.cards_or_finish(ui),
            Pane::Deck => self.deck_panel(ui),
        });
    }

    /// With the Budget switch on, looks up the prices of this commander's
    /// suggested cards, once, as soon as the suggestions are there. Only
    /// needed for TCGplayer (Scryfall); the stores' lists already hold them.
    /// `always`: wanted even with Budget off (the Mana base shows prices).
    fn request_suggestion_prices(&mut self, ctx: &egui::Context, always: bool) {
        let Some(cmd) = &self.commander else { return };
        if !(self.budget.on || always) || self.budget_prices_for.as_ref() == Some(&cmd.id) {
            return;
        }
        let ids: Vec<String> = match &self.suggestions {
            SuggestState::Edhrec { lists, .. } => {
                let mut ids: Vec<String> =
                    lists.iter().flat_map(|l| &l.cardviews).map(|cv| cv.id.clone()).collect();
                ids.sort();
                ids.dedup();
                ids
            }
            // Searched on Scryfall, so their prices came with them.
            SuggestState::Popular(cards) => {
                let found: Vec<(String, scryfall::Prices)> =
                    cards.iter().map(|c| (c.id.clone(), c.prices.clone())).collect();
                self.prices.extend(found);
                Vec::new()
            }
            _ => return, // not loaded yet: try again next frame
        };
        let ids: Vec<String> = ids
            .into_iter()
            .filter(|id| !(self.prices.contains_key(id) && self.type_lines.contains_key(id)))
            .collect();
        let commander_id = cmd.id.clone();
        self.budget_prices_for = Some(commander_id.clone());
        self.budget_prices_error = None;
        if ids.is_empty() {
            return;
        }
        self.budget_prices_loading = true;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        net::spawn(async move {
            let result = scryfall::cards_by_id(&ids)
                .await
                .map(|cards| cards.into_iter().map(|c| (c.id, c.prices, c.type_line)).collect());
            let _ = tx.send(Msg::SuggestionPrices { commander_id, result });
            ctx.request_repaint();
        });
    }

    /// Prices that came with a Scryfall lookup, kept for the Budget switch
    /// (TCGplayer's; a store's come from its own list).
    fn keep_prices(&mut self, cards: &[Card]) {
        for c in cards {
            self.prices.entry(c.id.clone()).or_insert_with(|| c.prices.clone());
        }
    }

    /// Switches the salt & power checks on or off, and remembers it.
    fn set_checks(&mut self, on: bool) {
        self.checks = on;
        let _ = storage::write(CHECKS_KEY, if on { b"true" } else { b"false" });
    }

    /// The Game Changers badge with the checks on; otherwise a button that
    /// switches them on. Everywhere the badge used to be.
    fn power_badge(&self, ui: &mut egui::Ui) {
        if !self.checks {
            if ui
                .button("⚖ Check salt & power")
                .on_hover_text(
                    "Counts Game Changers (the Commander bracket), rates the deck's Challenge and looks up each card's EDHREC salt score. \
                     It loads in the background while you keep working, filling in over time.",
                )
                .clicked()
            {
                self.checks_clicked.set(true);
            }
            return;
        }
        let (game_changers, fast, pending) = self.game_changers();
        stats::game_changer_badge(ui, game_changers, fast, pending);
        let salt_left = self.salt_pending();
        if pending + salt_left > 0 {
            ui.label(
                RichText::new(format!("Salt & power loading in the background: {} card(s) to go", pending.max(salt_left)))
                    .weak(),
            );
        }
    }

    /// Cards (commander included) whose salt isn't known yet.
    fn salt_pending(&self) -> usize {
        let Some(deck) = &self.deck else { return 0 };
        usize::from(deck.commander_salt.is_none()) + deck.cards.iter().filter(|c| c.salt.is_none()).count()
    }

    /// With the checks on, sends off for the salt of every card that hasn't
    /// got it and hasn't been asked for: one EDHREC page per card, one card
    /// at a time in the background, so it never holds up the deck. Called
    /// every frame; asks nothing when nothing's new.
    fn load_salt(&mut self, ctx: &egui::Context) {
        let Some(deck) = self.deck.as_ref().filter(|_| self.checks) else { return };
        if self.salt_asked.0 != deck.commander_id {
            self.salt_asked = (deck.commander_id.clone(), std::collections::HashSet::new());
        }
        let asked = &mut self.salt_asked.1;
        let commander = deck.commander_salt.is_none() && asked.insert(deck.commander_name.clone());
        let names: Vec<String> =
            deck.cards.iter().filter(|c| c.salt.is_none() && asked.insert(c.name.clone())).map(|c| c.name.clone()).collect();
        if !commander && names.is_empty() {
            return;
        }
        let (commander_id, commander_name, tx, ctx) =
            (deck.commander_id.clone(), deck.commander_name.clone(), self.tx.clone(), ctx.clone());
        net::spawn(async move {
            if commander {
                // A failed lookup counts as 0 rather than asking forever.
                let salt = Some(edhrec::card_salt(&commander_name).await.unwrap_or(0.0));
                let _ = tx.send(Msg::CommanderSalt { commander_id: commander_id.clone(), salt });
                ctx.request_repaint();
            }
            for name in names {
                // A failed lookup counts as 0 rather than asking forever.
                let salt = edhrec::card_salt(&name).await.unwrap_or(0.0);
                let _ = tx.send(Msg::CardSalt { commander_id: commander_id.clone(), name, salt });
                ctx.request_repaint();
            }
        });
    }

    /// Game Changers in the deck, the commander included, its Permanent Fast
    /// Mana cards, and how many cards aren't looked up yet: the badge in the
    /// deck panel, Build your deck and step 5.
    fn game_changers(&self) -> (usize, usize, usize) {
        let Some(deck) = &self.deck else { return (0, 0, 0) };
        let cards = deck.cards.iter().filter(|c| c.is_game_changer()).count();
        let commander = self.commander.as_ref().is_some_and(|c| c.game_changer);
        let partner = deck.partner.as_ref().is_some_and(|p| p.game_changer);
        let fast = deck.cards.iter().filter(|c| stats::is_fast_mana(&c.name)).count();
        let pending = deck.cards.iter().filter(|c| c.game_changer.is_none()).count();
        (cards + usize::from(commander) + usize::from(partner), fast, pending)
    }

    /// Starts the Challenge rating's lookups once the deck has all 100 cards,
    /// and again whenever its cards change (checked every frame; the key is
    /// only built for a full deck). What's still being looked up per card
    /// (salt, roles) joins the rating as it arrives, as that's read from the
    /// deck each time it's drawn.
    fn refresh_challenge(&mut self, ctx: &egui::Context) {
        let Some(deck) = self.deck.as_ref().filter(|d| d.count() == deck::DECK_SIZE) else { return };
        let key = challenge::key(deck);
        if key == self.challenge.0 {
            return;
        }
        let (commanders, cards) = challenge::names(deck);
        self.challenge = (key.clone(), challenge::State::Loading);
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        net::spawn(async move {
            let result = challenge::look_up(commanders, cards).await;
            let _ = tx.send(Msg::Challenge { key, result });
            ctx.request_repaint();
        });
    }

    /// The Challenge rating's lookup state for the deck as it is now: what
    /// was looked up for other cards doesn't count.
    fn challenge_state(&self) -> &challenge::State {
        static NOT_ASKED: challenge::State = challenge::State::None;
        match &self.deck {
            Some(d) if d.count() == deck::DECK_SIZE && challenge::key(d) == self.challenge.0 => &self.challenge.1,
            _ => &NOT_ASKED,
        }
    }

    /// The deck's Challenge rating, once its lookups are in.
    fn challenge_rating(&self) -> Option<challenge::Rating> {
        let (Some(deck), Some(cmd)) = (&self.deck, &self.commander) else { return None };
        match self.challenge_state() {
            challenge::State::Loaded(lookup) => {
                Some(challenge::rate(&challenge::Inputs::new(deck, cmd.game_changer, lookup)))
            }
            _ => None,
        }
    }

    /// The Budget switch and its settings: the guide's Set your budget step
    /// only. Saved when changed.
    fn budget_controls(&mut self, ui: &mut egui::Ui) {
        let before = self.budget;
        // The question first, big: Yes or No.
        ui.vertical(|ui| {
            ui.horizontal_wrapped(|ui| {
                let size = if is_narrow(ui.ctx()) { 16.0 } else { 18.0 };
                ui.label(RichText::new("Building on a budget?").size(size).strong());
                let hint = format!(
                    "Yes: only suggest cards that fit, priced at {} (the printing + would add, non-foil). \
                     It applies to Cards that work with it, the Template, Complete deck and the Mana base.",
                    self.price_source.label()
                );
                for (on, text) in [(true, "Yes"), (false, "No")] {
                    let chosen = self.budget.on == on;
                    let mut label = RichText::new(text).size(size).strong();
                    if chosen {
                        label = label.color(Color32::WHITE);
                    }
                    let mut button = egui::Button::new(label).rounding(6.0).min_size(egui::vec2(64.0, 0.0));
                    if chosen {
                        button = button.fill(theme::step(2));
                    }
                    if ui.add(button).on_hover_text(&hint).clicked() {
                        self.budget.on = on;
                    }
                }
            });
            if !self.budget.on {
                return;
            }
            let amount = |ui: &mut egui::Ui, value: &mut f32, speed: f64, max: f32| {
                touch_keyboard::note(ui.add(
                    egui::DragValue::new(value).prefix("$").speed(speed).range(0.05..=max).fixed_decimals(2),
                ))
            };
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.budget.card_cap, "Card price limit?")
                    .on_hover_text("Every card costs less than this, so no one card takes most of the budget");
                if self.budget.card_cap {
                    ui.label("each card under");
                    amount(ui, &mut self.budget.card_limit, 0.25, 1000.0);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.budget.deck_cap, "Deck price limit?").on_hover_text(
                    "The whole deck, commander included, costs no more than this; \
                     Complete deck picks cards so the finished deck fits",
                );
                if self.budget.deck_cap {
                    ui.label("the whole deck up to");
                    amount(ui, &mut self.budget.deck_limit, 5.0, 100_000.0);
                    if let Some(budget::Rule::Left { left, .. }) = self.budget_rule() {
                        let used = (self.budget.deck_limit - left).max(0.0);
                        let text = format!("${used:.2} so far, ${left:.2} left");
                        let colour = if left > 0.0 { theme::good() } else { theme::warn() };
                        ui.colored_label(colour, text);
                    }
                }
            });
            if self.budget.deck_cap {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(24.0);
                    ui.label(RichText::new("ℹ Basic lands don't count toward the deck budget.").weak());
                    ui.checkbox(&mut self.budget.count_basics, "Count them, at")
                        .on_hover_text("Basics come in the deck as counts, not printings: set what one costs you");
                    amount(ui, &mut self.budget.basic_price, 0.01, 10.0).on_hover_text("Price per basic land");
                    ui.label("each");
                });
            }
            if !self.budget.card_cap && !self.budget.deck_cap {
                ui.colored_label(theme::warn(), "Tick a card or deck price limit: with neither, nothing is limited.");
            }
        });
        self.budget_status(ui);
        if self.budget != before {
            budget::save(&self.budget);
        }
    }

    /// Off step 2 the budget's settings stay out of the way (James,
    /// 2026-12-03: "only ever needs to show up on the budget step"): one
    /// line says what it is, with a way back to change it.
    fn budget_summary(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let text = match self.budget_rule() {
                Some(rule) => format!("Budget: Yes, cards {}.", rule.describe(&self.budget)),
                None => "Budget: No.".to_string(),
            };
            ui.label(RichText::new(text).weak());
            if ui.small_button("Change").on_hover_text("Step 2, Set your budget").clicked() {
                self.go_to_step(guide::Step::Budget, ui.ctx());
            }
        });
        self.budget_status(ui);
    }

    /// Prices still loading or failed, while the budget is on.
    fn budget_status(&self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if self.budget.on {
                if self.budget_prices_loading {
                    ui.spinner();
                    ui.label(RichText::new("Looking up prices…").weak());
                } else if let Some(e) = &self.budget_prices_error {
                    ui.colored_label(theme::error(), format!("Couldn't look up prices: {e}"));
                } else if self.budget_uses_tcgplayer() && self.price_source != prices::Source::Tcgplayer {
                    ui.colored_label(
                        theme::warn(),
                        format!("{} prices couldn't load, so Budget uses TCGplayer's.", self.price_source.label()),
                    );
                } else if self.price_source != prices::Source::Tcgplayer
                    && !matches!(self.store_lists.get(&self.price_source), Some(StoreList::Loaded(_)))
                {
                    ui.label(RichText::new(format!("Waiting for the {} price list…", self.price_source.label())).weak());
                }
            }
        });
    }

    /// What the Budget switch allows right now: `None` when it's off. For
    /// Deck value it depends on what the deck already costs.
    fn budget_rule(&self) -> Option<budget::Rule> {
        let total = match &self.deck {
            // With no store prices, the deck is priced at TCGplayer too.
            Some(d) if self.budget.on && self.budget.deck_cap && self.budget_uses_tcgplayer() => {
                stats::price(d, |id, f| stats::tcgplayer_lookup(&self.prices, id, f)).total
            }
            Some(d) if self.budget.on && self.budget.deck_cap => self.deck_price(d).0.total,
            _ => 0.0,
        };
        // Basics, only when asked to count them.
        let basics = self.deck.as_ref().map_or(0, |d| d.basics.values().sum::<u32>());
        let total = total + self.budget.basics_cost(basics);
        self.budget.rule(total)
    }

    /// "Budget: Yes, under $1.00 each at TCGplayer", for the windows.
    fn budget_line(&self, rule: &budget::Rule, what: &str) -> String {
        format!(
            "Budget: Yes (step 2, Set your budget): only cards {} at {} are {what}.",
            rule.describe(&self.budget),
            self.price_source.label()
        )
    }

    /// The chosen store's list failed to load (or can't, in a browser):
    /// Budget judges by TCGplayer's prices rather than hiding every card.
    fn budget_uses_tcgplayer(&self) -> bool {
        self.price_source != prices::Source::Tcgplayer
            && matches!(self.store_lists.get(&self.price_source), Some(StoreList::Failed(_)))
    }

    /// The price the Budget switch judges a suggested card by.
    fn budget_price(&self, id: &str) -> Option<f32> {
        if self.budget_uses_tcgplayer() {
            let p = self.prices.get(id)?;
            return budget::judged_price(p.for_finish("nonfoil"), p.for_finish("foil"), p.for_finish("etched"));
        }
        budget::judged_price(self.card_price(id, "nonfoil"), self.card_price(id, "foil"), self.card_price(id, "etched"))
    }

    /// One card's price at the chosen store, if it's known.
    fn card_price(&self, id: &str, finish: &str) -> Option<f32> {
        match (self.price_source, self.store_lists.get(&self.price_source)) {
            (prices::Source::Tcgplayer, _) => self.prices.get(id)?.for_finish(finish),
            (_, Some(StoreList::Loaded(list))) => list.cards.get(id)?.for_finish(finish),
            _ => None,
        }
    }

    /// The Deck view tab.
    fn deck_view(&mut self, ui: &mut egui::Ui) {
        let (Some(deck), Some(cmd)) = (&self.deck, &self.commander) else {
            ui.vertical_centered(|ui| {
                ui.add_space(120.0);
                ui.heading("No deck yet");
                ui.label("Pick a commander in the Deck builder tab first.");
            });
            return;
        };
        let mut rows = vec![deckview::Row {
            name: cmd.name.clone(),
            qty: 1,
            max_copies: 1,
            image: cmd.image_url(),
            type_line: cmd.type_line.clone().unwrap_or_default(),
            mana_cost: cmd.mana_cost(),
            cmc: cmd.cmc,
            is_land: false,
            is_commander: true,
            is_basic: false,
            price: self.card_price(&deck.commander_id, "nonfoil"),
            printing: format!("{} {}", cmd.set.to_uppercase(), cmd.collector_number),
            finish: "Non-foil".into(),
            game_changer: cmd.game_changer,
            salt: deck.commander_salt,
            category: None,
        }];
        // The partner or Background: in the command zone too.
        if let Some(p) = &deck.partner {
            rows.push(deckview::Row {
                name: p.name.clone(),
                qty: 1,
                max_copies: 1,
                image: scryfall::image_url_for_id(&p.id),
                type_line: p.type_line.clone().unwrap_or_default(),
                mana_cost: p.mana_cost.clone().unwrap_or_default(),
                cmc: p.cmc,
                is_land: false,
                is_commander: true,
                is_basic: false,
                price: self.card_price(&p.id, "nonfoil"),
                printing: p.printing_label(),
                finish: "Non-foil".into(),
                game_changer: p.game_changer,
                salt: None,
                category: None,
            });
        }
        for c in &deck.cards {
            rows.push(deckview::Row {
                name: c.name.clone(),
                qty: c.copies,
                max_copies: c.limit(),
                image: scryfall::image_url_for_id(&c.id),
                type_line: c.type_line.clone().unwrap_or_default(),
                mana_cost: c.mana_cost.clone().unwrap_or_default(),
                cmc: c.cmc.unwrap_or(0.0),
                is_land: c.is_land(),
                is_commander: false,
                is_basic: false,
                price: self.card_price(&c.id, c.finish()),
                printing: c.printing_label(),
                finish: versions::finish_label(c.finish()).to_string(),
                game_changer: c.is_game_changer(),
                salt: c.salt,
                category: template::primary(c.roles.as_ref()),
            });
        }
        for land in deck::basics_for(&deck.identity(&cmd.color_identity)) {
            let qty = deck.basic(land);
            if qty > 0 {
                rows.push(deckview::Row {
                    name: land.to_string(),
                    qty,
                    max_copies: 1,
                    image: scryfall::image_url_for_name(land),
                    type_line: format!("Basic Land — {land}"),
                    mana_cost: String::new(),
                    cmc: 0.0,
                    is_land: true,
                    is_commander: false,
                    is_basic: true,
                    price: None,
                    printing: String::new(),
                    finish: String::new(),
                    game_changer: false,
                    salt: None,
                    category: None,
                });
            }
        }
        let before = self.view;
        let edits = deckview::show(ui, &mut self.view, &rows, self.price_source.label());
        if self.view != before {
            self.view.save();
        }
        for edit in edits {
            match edit {
                deckview::Edit::Remove(name) => self.apply_deck_edit(DeckEdit::Remove(name)),
                deckview::Edit::PickVersion(name) => self.open_versions(name, ui.ctx()),
                deckview::Edit::Copies(name, delta) => self.apply_deck_edit(DeckEdit::Copies(name, delta)),
                deckview::Edit::OpenStats => self.stats_open = true,
            }
        }
    }

    /// The Cards by type pane (Building the Deck, and beside the deck view):
    /// returns the card whose + was clicked.
    fn cards_by_type(&self, ui: &mut egui::Ui) -> Option<bytype::Row> {
        theme::card_text(ui);
        let deck = self.deck.as_ref()?;
        let groups = match &self.suggestions {
            SuggestState::Edhrec { lists, .. } => {
                bytype::from_edhrec(lists, &|id: &str| self.type_lines.get(id).cloned())
            }
            SuggestState::Popular(cards) => bytype::from_popular(cards),
            SuggestState::Loading => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Asking EDHREC what this commander's decks play…");
                });
                return None;
            }
            SuggestState::Failed(e) => {
                ui.colored_label(theme::error(), format!("Couldn't load suggestions: {e}"));
                return None;
            }
            SuggestState::Idle => Vec::new(),
        };
        let rule = self.budget_rule();
        let keep = |id: &str| rule.is_none_or(|r| r.allows(self.budget_price(id)));
        let price = |id: &str| self.budget_price(id);
        let input = bytype::Input {
            price: &price,
            keep: rule.map(|_| &keep as &dyn Fn(&str) -> bool),
            budget_rule: rule.map(|r| r.describe(&self.budget)).unwrap_or_default(),
            prices_loading: self.budget_prices_loading,
        };
        bytype::show(ui, &groups, deck, input)
    }

    /// The deck view's Cards by type: a panel on the right, or a window on
    /// a phone. Adding a card shows up in the view straight away.
    fn view_cards_by_type(&mut self, ctx: &egui::Context) {
        if !self.view_cards || self.deck.is_none() {
            return;
        }
        self.request_suggestion_prices(ctx, true);
        let mut added = None;
        if is_narrow(ctx) {
            let mut open = true;
            fit_window(ctx, egui::Window::new("Cards by type"), 420.0)
                .open(&mut open)
                .default_height(560.0)
                .show(ctx, |ui| added = self.cards_by_type(ui));
            self.view_cards = open;
        } else {
            egui::SidePanel::right("view-cards-by-type").default_width(440.0).resizable(true).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Cards by type");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("×").on_hover_text("Hide (Cards by type in the menu bar brings it back)").clicked() {
                            self.view_cards = false;
                        }
                    });
                });
                added = self.cards_by_type(ui);
            });
        }
        if let Some(r) = added {
            self.add_to_deck(r.id, r.name, r.type_line, ctx);
        }
    }

    /// The deck's price at the chosen store, and what to say about it.
    fn deck_price(&self, deck: &deck::Deck) -> (stats::Price, String, Option<String>, Option<String>) {
        use stats::Lookup;
        let source = self.price_source;
        match (source, self.store_lists.get(&source)) {
            (prices::Source::Tcgplayer, _) => {
                (stats::price(deck, |id, f| stats::tcgplayer_lookup(&self.prices, id, f)), String::new(), None, None)
            }
            (_, Some(StoreList::Loaded(list))) => {
                let p = stats::price(deck, |id, f| {
                    list.cards.get(id).and_then(|c| c.for_finish(f)).map_or(Lookup::NoPrice, Lookup::Usd)
                });
                (p, String::new(), Some(list.as_of.clone()), None)
            }
            (_, Some(StoreList::Failed(e))) => (stats::Price::default(), String::new(), None, Some(e.clone())),
            _ => {
                let waiting = format!("downloading {}'s price list (about 20 s, once a day)", source.label());
                (stats::price(deck, |_, _| Lookup::Loading), waiting, None, None)
            }
        }
    }

    /// The card price limit the plan search is narrowed to: Budget on with
    /// a card limit. Only 21 of the plan search's first 175 cards were under
    /// $1 (green-white, 2026-12-03), so the limit goes in the search itself.
    fn plan_search_cap(&self) -> Option<f32> {
        (self.budget.on && self.budget.card_cap).then_some(self.budget.card_limit)
    }

    /// What the loaded suggestions are for: the commander (its colours
    /// decide the searches) and the plan search's price limit.
    fn suggest_key(&self) -> Option<String> {
        self.commander.as_ref()?;
        Some(match self.plan_search_cap() {
            Some(cap) => format!("{}|{cap:.2}", self.colour_key()),
            None => self.colour_key(),
        })
    }

    /// The tag searches and the plan search behind the template's
    /// suggestions, once per commander and card price limit.
    fn load_template_suggestions(&mut self, ctx: &egui::Context) {
        let Some(key) = self.suggest_key() else { return };
        self.template_suggest = (key.clone(), template::Suggestions::Loading);
        let cap = self.plan_search_cap();
        let (commander_id, identity, tx, ctx) = (key, self.identity(), self.tx.clone(), ctx.clone());
        net::spawn(async move {
            let result = template::load_suggestions(&identity, cap).await;
            let _ = tx.send(Msg::TemplateSuggestions { commander_id, result });
            ctx.request_repaint();
        });
    }

    /// Build your deck (step 4's name; it was "Building the Deck"), as the
    /// page itself rather than a floating window (James, 2026-12-03, as
    /// Mana base): it fills the space under the step
    /// bar until closed. Returns whether it drew, so the caller knows the
    /// central panel is taken.
    fn template_page(&mut self, ctx: &egui::Context) -> bool {
        if !self.template_open {
            return false;
        }
        // The suggestions' prices: Cards by type shows them, and Budget
        // judges the plan cards by them.
        self.request_suggestion_prices(ctx, true);
        if self.suggest_key().is_some_and(|k| k != self.template_suggest.0) {
            self.load_template_suggestions(ctx);
        }
        let (Some(deck), Some(cmd)) = (&self.deck, &self.commander) else { return false };

        // How this commander's decks play each card, and the plan-card pool:
        // every card EDHREC lists for the commander, best synergy first (not
        // just the top 100, so Budget has cheaper ones to choose from), or
        // the most-played cards without an EDHREC page.
        let mut edhrec = template::EdhrecPlay::new();
        let plan_pool: Vec<template::Pick> = match &self.suggestions {
            SuggestState::Edhrec { lists, .. } => {
                for cv in lists.iter().flat_map(|l| &l.cardviews) {
                    edhrec.insert(cv.name.clone(), (cv.inclusion(), cv.synergy));
                }
                // EDHREC's cards carry no type, so lands are known only by
                // the list they're in ("Lands", "Utility Lands"); without
                // this they could be suggested as plan cards.
                let lands: std::collections::HashSet<&str> = lists
                    .iter()
                    .filter(|l| l.header.contains("Lands"))
                    .flat_map(|l| l.cardviews.iter().map(|cv| cv.name.as_str()))
                    .collect();
                let mut seen = std::collections::HashSet::new();
                let mut all: Vec<&CardView> = lists
                    .iter()
                    .flat_map(|l| l.cardviews.iter())
                    .filter(|cv| !lands.contains(cv.name.as_str()) && seen.insert(cv.name.as_str()))
                    .collect();
                all.sort_by(|a, b| b.synergy.total_cmp(&a.synergy));
                all.into_iter()
                    .map(|cv| template::Pick {
                        id: cv.id.clone(),
                        name: cv.name.clone(),
                        type_line: None,
                        image: scryfall::image_url_for_id(&cv.id),
                        note: format!("synergy {:+.0}%, in {:.0}% of decks", cv.synergy * 100.0, cv.inclusion() * 100.0),
                    })
                    .collect()
            }
            SuggestState::Popular(cards) => cards
                .iter()
                .map(|c| template::Pick {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    type_line: c.type_line.clone(),
                    image: c.image_url(),
                    note: "popular in these colours".into(),
                })
                .collect(),
            _ => Vec::new(),
        };

        // Once per commander, when both the pool and the tag searches are
        // in: what the candidates that aren't in any tag search really do.
        let mut lookup: Option<Vec<String>> = None;
        if self.plan_roles.0 != cmd.id && !plan_pool.is_empty() {
            if let template::Suggestions::Loaded(tagged) = &self.template_suggest.1 {
                let in_tags: std::collections::HashSet<&str> =
                    template::role_tagged(tagged).map(|c| c.name.as_str()).collect();
                let names: Vec<String> = plan_pool
                    .iter()
                    .filter(|p| !in_tags.contains(p.name.as_str()) && !deck.contains(&p.name))
                    .map(|p| p.name.clone())
                    .collect();
                lookup = Some(names);
            }
        }
        if let Some(names) = lookup {
            let commander_id = cmd.id.clone();
            self.plan_roles = (commander_id.clone(), names.len(), None);
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            net::spawn(async move {
                let result = template::look_up_roles(&names).await;
                let _ = tx.send(Msg::PlanRoles { commander_id, result });
                ctx.request_repaint();
            });
            // Drawn on, with the borrows taken afresh: a page that skipped
            // a frame would flash the builder's panels in its place.
        }
        let (Some(deck), Some(cmd)) = (&self.deck, &self.commander) else { return false };

        let narrow = is_narrow(ctx);
        let mut open = true;
        let mut edits = Vec::new();
        let mut cards_pane = self.build_cards_pane;
        let mut save = false;
        egui::CentralPanel::default().show(ctx, |ui| {
                // Close on the right first, so a long name is cut short
                // rather than pushing it off a phone's screen.
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("× Close").on_hover_text("Back to the deck").clicked() {
                            open = false;
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let title = RichText::new(format!("Build your deck: {}", cmd.name)).heading();
                            ui.add(egui::Label::new(title).truncate());
                        });
                    });
                });
                ui.separator();
                theme::card_text(ui);
                ui.horizontal_wrapped(|ui| {
                    let button = egui::Button::new(RichText::new("💾 Save your deck").strong().color(egui::Color32::WHITE))
                        .fill(theme::step(6))
                        .rounding(6.0);
                    save = ui.add(button).on_hover_text("Saves it, and gives a link that opens it anywhere").clicked();
                    self.power_badge(ui);
                });
                ui.add_space(2.0);
                let rule = self.budget_rule();
                let keep = |id: &str| rule.is_none_or(|r| r.allows(self.budget_price(id)));
                let price = |id: &str| self.budget_price(id);
                let budget_note = rule.map(|r| self.budget_line(&r, "suggested or added"));
                let basic_price = self.budget.basics_cost(1);
                let money = rule.and_then(|r| r.money_left()).map(|left| template::Money { left, price: &price, basic_price });
                let roles = match &self.plan_roles {
                    (id, _, Some(Ok(r))) if *id == cmd.id => template::RolesState::Known(r),
                    (id, _, Some(Err(e))) if *id == cmd.id => template::RolesState::Failed(e),
                    (_, n, _) => template::RolesState::Loading(*n),
                };
                let sugg = template::SuggestInput {
                    tagged: &self.template_suggest.1,
                    edhrec: &edhrec,
                    plan_pool,
                    keep: &keep,
                    budget_note,
                    money,
                    roles,
                    show_complete: self.guide.show_complete,
                    highlight_complete: self.guide.step == guide::Step::Template,
                };
                let mut added = None;
                if narrow {
                    // A phone: one pane at a time.
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut cards_pane, false, "Template");
                        ui.selectable_value(&mut cards_pane, true, "Cards by type");
                    });
                    ui.separator();
                    if cards_pane {
                        added = self.cards_by_type(ui);
                    } else {
                        edits = template::show(ui, deck, sugg);
                    }
                } else {
                    ui.columns(2, |cols| {
                        cols[0].heading("Template");
                        edits = template::show(&mut cols[0], deck, sugg);
                        cols[1].heading("Cards by type");
                        added = self.cards_by_type(&mut cols[1]);
                    });
                }
                if let Some(r) = added {
                    edits.push(template::Edit::Add { id: r.id, name: r.name, type_line: r.type_line });
                }
            });
        self.template_open = open;
        self.build_cards_pane = cards_pane;
        if save {
            self.open_save();
        }
        for edit in edits {
            match edit {
                template::Edit::Targets(t) => {
                    if let Some(d) = &mut self.deck {
                        d.template = Some(t);
                    }
                    self.save_deck();
                }
                template::Edit::MatchLands(n) => self.apply_deck_edit(DeckEdit::LandTarget(n)),
                template::Edit::Add { id, name, type_line } => self.add_to_deck(id, name, type_line, ctx),
                template::Edit::AddMany(picks, basics) => self.add_many_to_deck(picks, basics, ctx),
                template::Edit::Swap(swaps) => {
                    let (cuts, adds): (Vec<String>, Vec<template::Pick>) = swaps.into_iter().unzip();
                    for name in cuts {
                        self.apply_deck_edit(DeckEdit::Remove(name));
                    }
                    self.add_many_to_deck(adds, 0, ctx);
                }
                template::Edit::OpenManaBase => self.open_mana_base(ctx),
                template::Edit::RetrySuggestions => self.load_template_suggestions(ctx),
                template::Edit::ShownComplete => self.guide.show_complete = false,
                template::Edit::Finish => self.go_to_step(guide::Step::Complete, ctx),
            }
        }
        true
    }

    /// Every change to the deck ends here: top the basics back up to the land
    /// target (if that's switched on), then save.
    fn save_deck(&mut self) {
        let basics = deck::basics_for(&self.identity());
        if let Some(deck) = &mut self.deck {
            deck.rebalance_basics(&basics);
            self.deck_error = deck.save().err();
        }
    }

    fn drain_messages(&mut self, ctx: &egui::Context) {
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
                Msg::Themes(result) => self.themes = Some(result),
                // Only for what's in the box now (a slow reply for older text
                // is dropped); a failure just shows no predictions.
                Msg::PartnerChoices { commander_id, result } if commander_id == self.partner_choices.0 => {
                    self.partner_choices.1 = Some(result);
                }
                Msg::PartnerChoices { .. } => {} // for a commander no longer shown
                Msg::Predictions { typed, result } => {
                    if typed == self.search_text.trim() {
                        self.predictions = (typed, result.unwrap_or_default());
                    }
                }
                Msg::AvatarPicked(bytes) => {
                    self.avatar_picked(bytes, ctx);
                }
                Msg::ImportFile { name, bytes } => self.open_import_file(name, bytes, ctx),
                Msg::MissingFile { name, bytes } => self.missing.open_file(name, bytes),
                Msg::Sets(result) => {
                    self.set_missing.sets = match result {
                        Ok(s) => setmissing::Sets::Loaded(s),
                        Err(e) => setmissing::Sets::Failed(e),
                    };
                }
                Msg::SetCards { code, cards } => self.set_missing.cards_arrived(code, cards),
                Msg::SetFile { name, bytes } => self.set_missing.open_file(name, bytes),
                Msg::Account(m) => self.account_inbox.push(m),
                Msg::PlanRoles { commander_id, result } if commander_id == self.plan_roles.0 => {
                    self.plan_roles.2 = Some(result);
                }
                Msg::PlanRoles { .. } => {} // for a commander no longer shown
                Msg::SuggestionPrices { commander_id, result } => {
                    let current = self.commander.as_ref().map(|c| &c.id) == Some(&commander_id);
                    match result {
                        // Prices are good to keep even if the commander changed.
                        Ok(list) => {
                            for (id, prices, type_line) in list {
                                if let Some(t) = type_line {
                                    self.type_lines.insert(id.clone(), t);
                                }
                                self.prices.insert(id, prices);
                            }
                        }
                        Err(e) if current => self.budget_prices_error = Some(e),
                        Err(_) => {}
                    }
                    if current {
                        self.budget_prices_loading = false;
                    }
                }
                // A share link that resolved: opened next frame (it needs
                // the context to pick the commander).
                Msg::Imported(Ok(resolved)) if self.import_from_link && resolved.commander.is_some() => {
                    self.pending_shared = Some(resolved);
                }
                Msg::ImportedLink(result) => {
                    self.import = match result {
                        Err(e) => ImportState::Editing(Some(e)),
                        Ok((title, resolved)) => {
                            self.import_title = Some(title);
                            let choices = importer::commander_choices(&resolved);
                            ImportState::Ready { resolved, choices, pick: 0 }
                        }
                    };
                }
                Msg::Imported(result) => {
                    if self.import_from_link {
                        // Something's wrong with the link: show it in the window.
                        self.import_open = true;
                        self.shared = Shared::None;
                    }
                    self.import = match result {
                        Err(e) => ImportState::Editing(Some(format!("Couldn't look the cards up: {e}"))),
                        Ok(resolved) => {
                            let choices = importer::commander_choices(&resolved);
                            ImportState::Ready { resolved, choices, pick: 0 }
                        }
                    };
                }
                Msg::Upcoming(result) => self.upcoming = Some(result),
                Msg::RandomPool { generation, result } if generation == self.random_generation => {
                    // No wheel if the list failed: the pick still comes.
                    if let Ok(pool) = result {
                        let now = ctx.input(|i| i.time);
                        self.wheel = spin::Wheel::new(pool, deck::now_ms(), now);
                    }
                }
                Msg::RandomCommander { generation, result } if generation == self.random_generation => {
                    self.picking_random = false;
                    match result {
                        Ok(Some(card)) => match &mut self.wheel {
                            Some(wheel) => wheel.land_on(card, ctx.input(|i| i.time)),
                            None => self.random_pick = Some(card),
                        },
                        Ok(None) => {
                            self.wheel = None;
                            self.random_error = Some("No legal commanders match.".to_string());
                        }
                        Err(e) => {
                            self.wheel = None;
                            self.random_error = Some(format!("Couldn't pick one: {e}"));
                        }
                    }
                }
                Msg::RandomPool { .. } | Msg::RandomCommander { .. } => {} // STOP, or a newer pick
                Msg::Suggestions { commander_id, theme, theme_missing, themes, result } => {
                    if self.commander.as_ref().map(|c| &c.id) != Some(&commander_id) {
                        continue; // user picked someone else meanwhile
                    }
                    let deck_theme = self.deck.as_ref().and_then(|d| d.theme.as_ref().map(|(_, s)| s.clone()));
                    if deck_theme != theme {
                        continue; // the theme was changed meanwhile
                    }
                    if theme_missing {
                        // The search's theme isn't one of this commander's.
                        if let Some(d) = &mut self.deck {
                            d.theme = None;
                        }
                    }
                    self.commander_themes = (commander_id, themes);
                    self.suggestions = match result {
                        Ok(Suggestions::Edhrec(lists)) => {
                            let best = best_synergy(&lists);
                            SuggestState::Edhrec { lists, best }
                        }
                        Ok(Suggestions::Popular(cards)) => SuggestState::Popular(cards),
                        Err(e) => SuggestState::Failed(e),
                    };
                }
                Msg::Mdfcs { commander_id, result } if commander_id == self.mana_mdfcs.0 => {
                    self.mana_mdfcs.1 = match result {
                        Ok(cards) => {
                            self.keep_prices(&cards);
                            manabase::Lands::Loaded(cards)
                        }
                        Err(e) => manabase::Lands::Failed(e),
                    };
                }
                Msg::Mdfcs { .. } => {} // for a commander no longer shown
                Msg::Rocks { commander_id, result } if commander_id == self.mana_rocks.0 => {
                    self.mana_rocks.1 = match result {
                        Ok(cards) => {
                            self.keep_prices(&cards);
                            manabase::Lands::Loaded(cards)
                        }
                        Err(e) => manabase::Lands::Failed(e),
                    };
                }
                Msg::Rocks { .. } => {}
                Msg::LandSearch { key, result } if key == self.land_found.0 => {
                    self.land_found.1 = match result {
                        Ok(cards) => {
                            self.keep_prices(&cards);
                            manabase::Lands::Loaded(cards)
                        }
                        Err(e) => manabase::Lands::Failed(e),
                    };
                }
                Msg::LandSearch { .. } => {} // older text
                Msg::Printings { name, result } if name == self.printings.0 => {
                    self.printings.1 = match result {
                        Ok(list) => versions::Printings::Loaded(list),
                        Err(e) => versions::Printings::Failed(e),
                    };
                }
                Msg::Printings { .. } => {} // another card was clicked since
                Msg::ManaLands(result) => {
                    self.mana_lands = match result {
                        Ok(cards) => {
                            self.keep_prices(&cards);
                            manabase::Lands::Loaded(cards)
                        }
                        Err(e) => manabase::Lands::Failed(e),
                    };
                }
                Msg::CommanderSalt { commander_id, salt: Some(salt) } => {
                    if let Some(deck) = self.deck.as_mut().filter(|d| d.commander_id == commander_id) {
                        deck.commander_salt = Some(salt);
                        // Kept in memory; saved with the deck's next change.
                    }
                }
                Msg::CommanderSalt { .. } => {}
                Msg::Prices(list) => self.prices.extend(list),
                Msg::ListSearch { generation, result } if generation == self.list.generation => {
                    self.list.results = match result {
                        Ok(page) => {
                            self.keep_prices(&page.data);
                            cardlist::Results::Done { total: page.total_cards, cards: page.data }
                        }
                        Err(e) => cardlist::Results::Failed(e),
                    };
                }
                Msg::ListSearch { .. } => {} // a newer search is under way
                Msg::Rulings { id, result } => self.card_notes.entry(id).or_default().rulings = Some(result),
                Msg::NoteCard { id, result } => self.card_notes.entry(id).or_default().card = Some(result),
                Msg::ListImport(result) => match result {
                    Ok(r) => {
                        let cards: Vec<Card> = r.cards.iter().map(|(c, _)| c.clone()).collect();
                        self.keep_prices(&cards);
                        self.list.take_import(r);
                    }
                    Err(e) => {
                        self.list.paste.busy = false;
                        self.list.paste.error = Some(e);
                    }
                },
                Msg::ListMdfcs(result) => {
                    self.list.mdfcs = match result {
                        Ok(cards) => {
                            self.keep_prices(&cards);
                            manabase::Lands::Loaded(cards)
                        }
                        Err(e) => manabase::Lands::Failed(e),
                    };
                }
                Msg::Precons(result) => {
                    self.precons = match result {
                        Ok(d) => precons::State::Loaded(d),
                        Err(e) => precons::State::Failed(e),
                    };
                }
                // Not saved: nothing about the deck's cards changes, and it's
                // found again on every opening.
                Msg::CopyLimits { commander_id, limits } => {
                    if let Some(deck) = self.deck.as_mut().filter(|d| d.commander_id == commander_id) {
                        for (name, max) in limits {
                            deck.set_max_copies(&name, max);
                        }
                    }
                }
                Msg::TemplateSuggestions { commander_id, result } if commander_id == self.template_suggest.0 => {
                    self.template_suggest.1 = match result {
                        Ok(map) => {
                            // Their prices came with the search: kept for the
                            // Budget switch, like the suggestions' own.
                            for c in map.values().flatten() {
                                self.prices.entry(c.id.clone()).or_insert_with(|| c.prices.clone());
                            }
                            template::Suggestions::Loaded(map)
                        }
                        Err(e) => template::Suggestions::Failed(e),
                    };
                }
                Msg::TemplateSuggestions { .. } => {} // for a commander no longer shown
                Msg::Roles { commander_id, roles } => {
                    if let Some(deck) = self.deck.as_mut().filter(|d| d.commander_id == commander_id) {
                        for (name, r) in roles {
                            deck.set_roles(&name, r);
                        }
                        self.save_deck();
                    }
                }
                Msg::Challenge { key, result } if key == self.challenge.0 => {
                    self.challenge.1 = match result {
                        Ok(lookup) => challenge::State::Loaded(lookup),
                        Err(e) => challenge::State::Failed(e),
                    };
                }
                Msg::Challenge { .. } => {} // the deck changed since
                Msg::StoreList { source, result } => {
                    let state = match result {
                        Ok(list) => StoreList::Loaded(list),
                        Err(e) => StoreList::Failed(e),
                    };
                    self.store_lists.insert(source, state);
                }
                Msg::CardSalt { commander_id, name, salt } => {
                    if let Some(deck) = self.deck.as_mut().filter(|d| d.commander_id == commander_id) {
                        deck.set_salt(&name, salt);
                        // Kept in memory; saved with the deck's next change.
                    }
                }
                Msg::ManyCardDetails { commander_id, list } => {
                    if let Some(deck) = self.deck.as_mut().filter(|d| d.commander_id == commander_id) {
                        for (name, details) in &list {
                            if let Some(details) = details {
                                deck.set_details(name, details);
                            }
                        }
                        self.save_deck();
                    }
                }
                Msg::CardDetails { commander_id, name, details } => {
                    match &mut self.deck {
                        Some(deck) if deck.commander_id == commander_id => {
                            if let Some(details) = details {
                                deck.set_details(&name, &details);
                            }
                            self.save_deck();
                        }
                        // Its deck was switched away from first. Nothing lost:
                        // cards without details are looked up when it's reopened.
                        _ => {}
                    }
                }
            }
        }
    }

    /// The Theme field: EDHREC's themes, most decks first, in a drop-down,
    /// and a filter box for them on its own line under it. The filter was
    /// inside the drop-down and took the focus as it opened, so on a phone
    /// the keyboard came up over the list being picked from (James,
    /// 2026-12-04: "separate the text search from the drop down").
    fn theme_field(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Theme:");
            let selected = self.theme.as_ref().map_or("Any theme", |(n, _)| n.as_str()).to_string();
            let popup_id = ui.make_persistent_id("theme-popup");
            let button = ui
                .add(egui::Button::new(format!("{selected}  ⏷")).min_size(egui::vec2(200.0, 0.0)))
                .on_hover_text(
                    "EDHREC's deck themes. With one chosen, Find commanders lists the commanders \
                     EDHREC's decks of that theme play most.",
                );
            if button.clicked() {
                ui.memory_mut(|m| m.toggle_popup(popup_id));
            }
            let mut chosen: Option<Option<(String, String)>> = None;
            egui::popup_below_widget(ui, popup_id, &button, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                ui.set_min_width(220.0);
                match &self.themes {
                    None => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Loading EDHREC's themes…");
                        });
                    }
                    Some(Err(e)) => {
                        ui.colored_label(theme::error(), format!("Couldn't load themes: {e}"));
                    }
                    Some(Ok(list)) => {
                        let filter = self.theme_filter.trim().to_lowercase();
                        if !filter.is_empty() {
                            ui.label(RichText::new(format!("Themes with \u{201c}{}\u{201d}:", self.theme_filter.trim())).weak());
                        }
                        if ui.selectable_label(self.theme.is_none(), "Any theme").clicked() {
                            chosen = Some(None);
                        }
                        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                            for t in list.iter().filter(|t| t.name.to_lowercase().contains(&filter)) {
                                let on = self.theme.as_ref().is_some_and(|(_, s)| *s == t.slug);
                                if ui.selectable_label(on, &t.name).on_hover_text(format!("{} decks", t.decks)).clicked() {
                                    chosen = Some(Some((t.name.clone(), t.slug.clone())));
                                }
                            }
                        });
                    }
                }
            });
            if let Some(c) = chosen {
                self.theme = c;
                self.theme_filter.clear();
                ui.memory_mut(|m| m.close_popup());
            }
        });
        // The filter, apart from the list: type, then open Theme to pick.
        if matches!(self.themes, Some(Ok(_))) {
            touch_keyboard::note(ui.add(
                egui::TextEdit::singleline(&mut self.theme_filter)
                    .hint_text("filter themes, e.g. tokens")
                    .desired_width(f32::INFINITY),
            ));
        }
    }

    /// Asks Scryfall for the search box's predictions once typing pauses.
    /// `changed`: the text changed this frame.
    fn predict(&mut self, ctx: &egui::Context, changed: bool) {
        /// How long after the last key to ask (seconds).
        const PAUSE: f64 = 0.3;
        let now = ctx.input(|i| i.time);
        let typed = self.search_text.trim().to_string();
        if changed {
            if scryfall::commander_name_query(&typed).is_some() {
                self.prediction_due = Some((typed.clone(), now + PAUSE));
            } else {
                self.prediction_due = None;
                self.predictions = (typed, Vec::new());
            }
        }
        match &self.prediction_due {
            Some((text, at)) if now >= *at => {
                let (text, tx, ctx) = (text.clone(), self.tx.clone(), ctx.clone());
                self.prediction_due = None;
                net::spawn(async move {
                    let result = scryfall::commander_predictions(&text).await;
                    let _ = tx.send(Msg::Predictions { typed: text, result });
                    ctx.request_repaint();
                });
            }
            Some((_, at)) => ctx.request_repaint_after(std::time::Duration::from_secs_f64((at - now).max(0.0))),
            None => {}
        }
    }

    /// The predictions under the search box: commanders whose names start a
    /// word with what's typed, most played first. Drawn in the panel rather
    /// than a popup, so a tap on one isn't lost when the box loses focus.
    /// The one tapped, if any.
    fn predictions_list(&mut self, ui: &mut egui::Ui) -> Option<Card> {
        let typed = self.search_text.trim();
        if !self.predictions_open || typed.is_empty() || self.predictions.0 != typed || self.predictions.1.is_empty() {
            return None;
        }
        let mut picked = None;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            for card in &self.predictions.1 {
                let row = ui.horizontal(|ui| {
                    for letter in &card.color_identity {
                        ui.label(RichText::new("●").color(pip_colour(letter)));
                    }
                    ui.add(egui::Button::new(RichText::new(&card.name).strong()).frame(false).truncate())
                });
                if row.inner.on_hover_text(card.type_line.clone().unwrap_or_default()).clicked() {
                    picked = Some(card.clone());
                }
            }
            if ui.small_button("Close").clicked() {
                self.predictions_open = false;
            }
        });
        picked
    }

    fn commander_panel(&mut self, ui: &mut egui::Ui) {
        self.ask_upcoming(ui.ctx());
        theme::card_text(ui);
        ui.heading("1. Pick a commander");
        ui.add_space(4.0);

        let resp = touch_keyboard::note(ui.add(
            egui::TextEdit::singleline(&mut self.search_text)
                .hint_text("name, or Scryfall syntax e.g. o:tokens")
                .desired_width(f32::INFINITY),
        ));
        let mut go = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && self.has_criteria();
        if resp.changed() {
            self.predictions_open = true;
        }
        self.predict(ui.ctx(), resp.changed());
        if go {
            self.predictions_open = false;
        }
        if let Some(card) = self.predictions_list(ui) {
            self.search_text = card.name.clone();
            self.predictions_open = false;
            self.prediction_due = None;
            self.choose_commander(card, ui.ctx());
        }

        ui.horizontal(|ui| {
            for (i, (letter, label)) in COLOURS.iter().enumerate() {
                let on = self.colours[i];
                let text = RichText::new(*letter).strong().color(if on { theme::on_pip() } else { pip_colour(letter) });
                let button = egui::Button::new(text).fill(if on { pip_colour(letter) } else { Color32::TRANSPARENT });
                if ui.add(button).on_hover_text(*label).clicked() {
                    self.colours[i] = !on;
                    self.colourless = false;
                }
            }
            if ui.selectable_label(self.colourless, "Colourless").clicked() {
                self.colourless = !self.colourless;
                if self.colourless {
                    self.colours = [false; 5];
                }
            }
        });
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.exact_colours, true, "Exactly these");
            ui.radio_value(&mut self.exact_colours, false, "Within these");
        });
        self.theme_field(ui);
        ui.horizontal_wrapped(|ui| {
            let find = ui
                .add_enabled(self.has_criteria(), egui::Button::new(RichText::new("Find commanders").strong()))
                .on_disabled_hover_text("Choose colours, a theme or a name first");
            if find.clicked() {
                go = true;
                self.predictions_open = false;
            }
            let random = ui
                .add_enabled(!self.picking_random && self.wheel.is_none(), egui::Button::new("Pick a random commander"))
                .on_hover_text("Any commander matching the colours, theme and name above (or any at all).");
            if random.clicked() {
                self.pick_random_commander(ui.ctx());
            }
            if self.picking_random && self.wheel.is_none() {
                ui.spinner();
            }
            // Only when Scryfall has some (James, 2026-12-11).
            let upcoming = self.upcoming.as_ref().and_then(|r| r.as_ref().ok()).map_or(0, |c| c.len());
            if upcoming > 0 {
                let label = format!("🆕 Preview new commanders ({upcoming})");
                if ui
                    .selectable_label(self.showing_upcoming, label)
                    .on_hover_text("Commanders revealed on Scryfall that aren't legal until their release date")
                    .clicked()
                {
                    self.showing_upcoming = !self.showing_upcoming;
                }
            }
        });
        if let Some(e) = &self.random_error {
            ui.colored_label(theme::error(), e);
        }
        if go {
            self.showing_upcoming = false;
            self.start_search(ui.ctx());
        }

        // Once a commander that can have a second one is picked, its partner
        // or Background is chosen right here (James, 2026-12-04), above the list.
        if self.partner_applies() {
            ui.separator();
            self.partner_section(ui);
        }

        ui.separator();
        if self.showing_upcoming {
            if let Some(card) = self.upcoming_list(ui) {
                self.choose_commander(card, ui.ctx());
            }
            return;
        }
        if !self.searched {
            ui.label(
                RichText::new("Choose colours, a theme or a name above, then Find commanders to see the list.").weak(),
            );
        } else if self.searching {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Searching…");
            });
        } else if let Some(e) = &self.search_error {
            ui.colored_label(theme::error(), format!("Search failed: {e}"));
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
                    preview::on_hover(&resp, &card.image_url(), None);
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

    /// Whether the chosen commander can have a second one (or its deck has
    /// one, from an import), so the commander panel shows `partner_section`.
    fn partner_applies(&self) -> bool {
        self.commander.as_ref().is_some_and(|c| partner::pairing(c).is_some())
            || self.deck.as_ref().is_some_and(|d| d.partner.is_some())
    }

    /// A second commander, in the commander panel: for one with Partner,
    /// Partner with or Choose a Background. The one chosen, with Change and
    /// Remove; or the cards it may pair with, most played first, each with
    /// Add. (A deck with a partner whose commander can't have one, from an
    /// import, still shows it, so it can be removed.)
    fn partner_section(&mut self, ui: &mut egui::Ui) {
        let Some(cmd) = self.commander.clone() else { return };
        let Some(current) = self.deck.as_ref().map(|d| d.partner.clone()) else { return };
        let pairing = partner::pairing(&cmd);
        if pairing.is_none() && current.is_none() {
            return;
        }
        let ctx = ui.ctx().clone();
        ui.add_space(4.0);
        let mut set: Option<Option<deck::Partner>> = None;
        if let Some(p) = &current {
            let noun = partner::role(p.type_line.as_deref());
            ui.horizontal_wrapped(|ui| {
                let url = scryfall::image_url_for_id(&p.id);
                let thumb = ui.add(egui::Image::new(url.as_str()).max_width(60.0));
                preview::on_hover(&thumb, &url, None);
                ui.label(RichText::new(format!("{noun}: {}", p.name)).strong());
                identity_pips(ui, &p.color_identity);
                if ui.small_button("Remove").on_hover_text(format!("Back to {} alone", cmd.name)).clicked() {
                    set = Some(None);
                }
            });
        }
        let Some(pairing) = pairing else {
            if let Some(s) = set {
                self.set_partner(s, &ctx);
            }
            return;
        };
        if current.is_none() {
            ui.label(pairing.about(&cmd.name));
        }
        // What it may pair with: asked once per commander.
        if self.partner_choices.0 != cmd.id {
            self.partner_choices = (cmd.id.clone(), None);
            self.partner_filter.clear();
            let (commander_id, name, pairing, tx, ctx) = (cmd.id.clone(), cmd.name.clone(), pairing.clone(), self.tx.clone(), ctx.clone());
            net::spawn(async move {
                let result = partner::candidates(&name, &pairing).await;
                let _ = tx.send(Msg::PartnerChoices { commander_id, result });
                ctx.request_repaint();
            });
        }
        let noun = pairing.noun();
        let title = if current.is_some() { format!("Change the {noun}") } else { format!("Choose a {noun}") };
        egui::CollapsingHeader::new(title)
            .id_salt(("partner", &cmd.id))
            .default_open(current.is_none())
            .show(ui, |ui| match &self.partner_choices.1 {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Finding them on Scryfall…");
                    });
                }
                Some(Err(e)) => {
                    ui.colored_label(theme::error(), format!("Couldn't find them: {e}"));
                }
                Some(Ok(cards)) => {
                    if cards.len() > 8 {
                        touch_keyboard::note(ui.add(
                            egui::TextEdit::singleline(&mut self.partner_filter)
                                .hint_text(format!("filter the {} {noun}s", cards.len()))
                                .desired_width(f32::INFINITY),
                        ));
                    }
                    let filter = self.partner_filter.trim().to_lowercase();
                    egui::ScrollArea::vertical().id_salt("partners").max_height(260.0).show(ui, |ui| {
                        for c in cards.iter().filter(|c| c.name.to_lowercase().contains(&filter)) {
                            let chosen = current.as_ref().is_some_and(|p| p.name == c.name);
                            ui.horizontal(|ui| {
                                let add = ui.add_enabled(!chosen, egui::Button::new(if chosen { "✔" } else { "+ Add" }));
                                if add.clicked() {
                                    self.prices.insert(c.id.clone(), c.prices.clone());
                                    set = Some(Some(deck::Partner::from_card(c)));
                                }
                                identity_pips(ui, &c.color_identity);
                                preview::on_hover(&ui.label(&c.name), &c.image_url(), None);
                            });
                        }
                    });
                }
            });
        if let Some(s) = set {
            self.set_partner(s, &ctx);
        }
    }

    fn main_panel(&mut self, ui: &mut egui::Ui) {
        theme::card_text(ui);
        let Some(cmd) = &self.commander else {
            ui.vertical_centered(|ui| {
                ui.add_space(120.0);
                ui.heading("Find a commander on the left");
                ui.label("Choose colours, a theme or a name, then Find commanders.");
                ui.label("Hover a name in the list to see the card; click it to see what goes well with it.");
            });
            return;
        };

        let mut toggle_art = false;
        ui.horizontal_top(|ui| {
            let (width, hint) = if self.commander_art_big {
                (ART_BIG, "Click to shrink")
            } else {
                (ART_SMALL, "Click to enlarge")
            };
            let art = ui.add(egui::Image::new(cmd.image_url()).max_width(width).sense(egui::Sense::click()));
            if art.on_hover_text(hint).clicked() {
                toggle_art = true;
            }
            ui.vertical(|ui| {
                ui.heading(&cmd.name);
                ui.label(cmd.mana_cost());
                ui.label(RichText::new(cmd.type_line.clone().unwrap_or_default()).italics());
                ui.horizontal(|ui| {
                    ui.label("Colour identity:");
                    identity_pips(ui, &cmd.color_identity);
                });
                if let Some(p) = self.deck.as_ref().and_then(|d| d.partner.as_ref()) {
                    let both = deck::identity_union(&cmd.color_identity, &p.color_identity);
                    ui.horizontal(|ui| {
                        ui.label(format!("With {}:", p.name));
                        identity_pips(ui, &both);
                    });
                }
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
        if toggle_art {
            self.commander_art_big = !self.commander_art_big;
        }
        // The partner or Background is chosen in the commander panel (step 1).
        if let Some(p) = self.deck.as_ref().and_then(|d| d.partner.as_ref()) {
            ui.label(RichText::new(format!("{}: {}", partner::role(p.type_line.as_deref()), p.name)).strong());
        } else if self.partner_applies() && is_narrow(ui.ctx()) {
            ui.label(RichText::new("It can have a second commander: choose it on the Commanders tab.").weak());
        }

        ui.separator();
        ui.heading("Cards that work with it");
        ui.label(RichText::new("Step 5 by hand: click + to add a card to the deck.").weak());

        self.budget_summary(ui);
        // Which decks these come from, with the way to change it.
        let theme = self.deck.as_ref().and_then(|d| d.theme.as_ref().map(|(n, _)| n.clone()));
        ui.horizontal_wrapped(|ui| {
            ui.label(match theme {
                Some(t) => format!("Theme: {t}, from EDHREC's {t} decks for this commander."),
                None => "Theme: any.".to_string(),
            });
            if ui.small_button("Change").on_hover_text("Step 3, Pick a theme").clicked() {
                self.go_to_step(guide::Step::Theme, ui.ctx());
            }
        });
        self.request_suggestion_prices(ui.ctx(), false);
        let rule = self.budget_rule();
        let rule_text = rule.map(|r| r.describe(&self.budget)).unwrap_or_default();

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
                ui.colored_label(theme::error(), format!("Couldn't load suggestions: {e}"));
            }
            SuggestState::Popular(cards) => {
                ui.label(
                    RichText::new(
                        "EDHREC has no data for this commander yet, so these are the most-played \
                         Commander cards that fit its colour identity (popularity, not synergy).",
                    )
                    .weak(),
                );
                let shown: Vec<&Card> = cards
                    .iter()
                    .filter(|c| rule.is_none_or(|r| r.allows(self.budget_price(&c.id))))
                    .collect();
                if self.budget.on {
                    budget_note(ui, shown.len(), cards.len(), &rule_text);
                }
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    egui::Grid::new("popular").striped(true).show(ui, |ui| {
                        ui.label("");
                        ui.strong("Card");
                        ui.strong("Type");
                        if self.budget.on {
                            ui.strong("Price");
                        }
                        ui.end_row();
                        for card in shown {
                            if add_button(ui, deck, &card.name) {
                                to_add = Some((card.id.clone(), card.name.clone(), card.type_line.clone()));
                            }
                            card_name(ui, &card.name, &card.image_url());
                            ui.label(RichText::new(card.type_line.clone().unwrap_or_default()).weak());
                            if self.budget.on {
                                price_cell(ui, self.budget_price(&card.id));
                            }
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
                let shown: Vec<&CardView> = rows
                    .iter()
                    .filter(|cv| rule.is_none_or(|r| r.allows(self.budget_price(&cv.id))))
                    .collect();
                if self.budget.on {
                    budget_note(ui, shown.len(), rows.len(), &rule_text);
                }
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    let columns = if self.budget.on { 5 } else { 4 };
                    egui::Grid::new("suggestions").striped(true).num_columns(columns).show(ui, |ui| {
                        ui.label("");
                        ui.strong("Card");
                        ui.strong("Synergy");
                        ui.strong("In decks");
                        if self.budget.on {
                            ui.strong("Price");
                        }
                        ui.end_row();
                        for cv in shown {
                            if add_button(ui, deck, &cv.name) {
                                to_add = Some((cv.id.clone(), cv.name.clone(), None));
                            }
                            card_name(ui, &cv.name, &scryfall::image_url_for_id(&cv.id));
                            let syn = cv.synergy * 100.0;
                            let colour = if syn >= 20.0 {
                                theme::good()
                            } else if syn < 0.0 {
                                Color32::GRAY
                            } else {
                                ui.visuals().text_color()
                            };
                            ui.colored_label(colour, format!("{syn:+.0}%"));
                            ui.label(format!("{:.0}%", cv.inclusion() * 100.0));
                            if self.budget.on {
                                price_cell(ui, self.budget_price(&cv.id));
                            }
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
        let mut open_version = None;

        let count = deck.count();
        let colour = if count > deck::DECK_SIZE {
            theme::error()
        } else if count == deck::DECK_SIZE {
            theme::good()
        } else {
            ui.visuals().text_color()
        };
        ui.heading("Your deck");
        let mut open_stats = false;
        ui.horizontal(|ui| {
            ui.colored_label(colour, RichText::new(format!("{count} / {} cards", deck::DECK_SIZE)).strong());
            open_stats = ui
                .button("📊 Stats")
                .on_hover_text("Mana curve, average mana value, colours, Game Changers, salt")
                .clicked();
        });
        if count > deck::DECK_SIZE {
            ui.colored_label(theme::error(), format!("{} too many", count - deck::DECK_SIZE));
        }
        ui.label(format!("Lands: {} / {}", deck.land_count(), deck.land_target()))
            .on_hover_text("Lands in the deck / the total set in Mana base");
        self.power_badge(ui);
        let rating = self.challenge_rating();
        if let Some(r) = challenge::badge(ui, self.challenge_state(), rating.as_ref()) {
            open_stats |= r.clicked();
        }
        let (price, waiting, _, error) = self.deck_price(deck);
        let mut new_source = None;
        ui.horizontal(|ui| {
            let text = if error.is_some() {
                "Price: couldn't load".to_string()
            } else if !waiting.is_empty() {
                "Price: …".to_string()
            } else if price.loading > 0 {
                format!("Price: ${:.2} (still fetching)", price.total)
            } else {
                format!("Price: ${:.2}", price.total)
            };
            ui.label(text).on_hover_text(format!(
                "Each card at the version and finish you picked, commander included, basic lands not. {} \
                 Stats… lists the most expensive.",
                self.price_source.explain()
            ));
            egui::ComboBox::from_id_salt("price-source").selected_text(self.price_source.label()).show_ui(ui, |ui| {
                for s in prices::Source::ALL {
                    let item = ui
                        .add_enabled(s.available(), egui::SelectableLabel::new(self.price_source == s, s.label()))
                        .on_disabled_hover_text("Desktop version only for now: its price list is too big for a browser");
                    if item.clicked() {
                        new_source = Some(s);
                    }
                }
            });
        });
        if !waiting.is_empty() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(&waiting).weak());
            });
        }
        if let Some(e) = &self.deck_error {
            ui.colored_label(theme::error(), format!("Not saved: {e}"));
        }
        ui.separator();

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.strong(if deck.partner.is_some() { "Commanders" } else { "Commander" });
            card_name(ui, &cmd.name, &cmd.image_url());
            if let Some(p) = &deck.partner {
                card_name(ui, &p.name, &scryfall::image_url_for_id(&p.id));
            }
            ui.add_space(6.0);

            for (group, cards) in deck.grouped() {
                ui.strong(format!("{group} ({})", cards.iter().map(|c| c.copies).sum::<u32>()));
                for c in cards {
                    ui.horizontal(|ui| {
                        let remove = if c.copies > 1 { "Remove all copies" } else { "Remove from deck" };
                        if ui.small_button("×").on_hover_text(remove).clicked() {
                            edits.push(DeckEdit::Remove(c.name.clone()));
                        }
                        // Relentless Rats, Nazgûl and the like: − n +, as for basics.
                        if c.is_multi() {
                            let minus = ui.add_enabled(c.copies > 1, egui::Button::new("−").small());
                            if minus.on_hover_text("One copy fewer").clicked() {
                                edits.push(DeckEdit::Copies(c.name.clone(), -1));
                            }
                            ui.label(format!("{:>2}", c.copies));
                            let limit = if c.limit() == deck::ANY {
                                "Any number allowed".to_string()
                            } else {
                                format!("Up to {} allowed", c.limit())
                            };
                            let plus = ui.add_enabled(c.copies < c.limit(), egui::Button::new("+").small());
                            if plus.on_hover_text(format!("One more copy. {limit}")).clicked() {
                                edits.push(DeckEdit::Copies(c.name.clone(), 1));
                            }
                        }
                        let resp = ui.add(egui::Label::new(&c.name).sense(egui::Sense::click()));
                        preview::on_hover(&resp, &scryfall::image_url_for_id(&c.id), Some("Click to pick the version and foil"));
                        if resp.clicked() {
                            open_version = Some(c.name.clone());
                        }
                        let mut tag = c.printing_label();
                        if c.finish() != "nonfoil" {
                            tag.push_str(if c.finish() == "etched" { " ★ etched" } else { " ★ foil" });
                        }
                        if c.is_game_changer() {
                            ui.label(RichText::new("GC").small().strong().color(theme::warn()))
                                .on_hover_text("Game Changer");
                        }
                        if !tag.is_empty() {
                            ui.label(RichText::new(tag).weak().small());
                        }
                    });
                }
                ui.add_space(6.0);
            }

            let basics = deck::basics_for(&deck.identity(&cmd.color_identity));
            let total: u32 = basics.iter().map(|b| deck.basic(b)).sum();
            ui.horizontal(|ui| {
                ui.strong(format!("Basic lands ({total})"));
                let mut auto = deck.auto_basics;
                let hint = "Ticked: basics fill whatever the land total still needs, split across your colours. \
                            Pressing + or − sets them by hand instead (and unticks this).";
                if ui.checkbox(&mut auto, "Automatic").on_hover_text(hint).changed() {
                    edits.push(DeckEdit::AutoBasics(auto));
                }
            });
            if !deck.auto_basics && !basics.is_empty() {
                let (have, want) = (deck.land_count(), deck.land_target());
                if have != want {
                    ui.label(RichText::new(format!("Lands {have} / {want}: tick Automatic to fill to {want}.")).weak());
                }
            }
            for land in basics {
                ui.horizontal(|ui| {
                    let n = deck.basic(land);
                    let minus = ui.add_enabled(n > 0, egui::Button::new("−").small());
                    if minus.on_hover_text(format!("One {land} fewer")).clicked() {
                        edits.push(DeckEdit::Basic(land, -1));
                    }
                    ui.label(format!("{n:>2}"));
                    if ui.small_button("+").on_hover_text(format!("One more {land}")).clicked() {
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
        if open_stats {
            self.stats_open = true;
        }
        if let Some(s) = new_source {
            self.choose_price_source(s, ui.ctx());
        }
        if let Some(name) = open_version {
            self.open_versions(name, ui.ctx());
        }
    }
}

/// The line above a list filtered by the Budget switch.
fn budget_note(ui: &mut egui::Ui, shown: usize, total: usize, rule: &str) {
    ui.label(
        RichText::new(format!(
            "Budget: {shown} of {total} cards here are {rule}. Cards with no known price are hidden."
        ))
        .weak(),
    );
}

/// A suggested card's price, as the Budget switch judged it.
fn price_cell(ui: &mut egui::Ui, price: Option<f32>) {
    match price {
        Some(p) => ui.label(format!("${p:.2}")),
        None => ui.label(RichText::new("?").weak()),
    };
}

/// The + in front of a suggestion; a ✔ instead if the card is already in.
/// A card that allows several copies (Relentless Rats, Nazgûl) keeps its +
/// until the limit, with "in deck / allowed" beside it: "3/∞", "9/9".
fn add_button(ui: &mut egui::Ui, deck: Option<&deck::Deck>, name: &str) -> bool {
    match deck {
        Some(d) if d.card(name).is_some_and(|c| c.is_multi()) => {
            let c = d.card(name).expect("just checked");
            let limit = if c.limit() == deck::ANY { "∞".to_string() } else { c.limit().to_string() };
            ui.horizontal(|ui| {
                let more = c.copies < c.limit();
                let plus = ui.add_enabled(more, egui::Button::new("+").small());
                let count = RichText::new(format!("{}/{limit}", c.copies)).small().color(theme::good());
                ui.label(count).on_hover_text(format!("{} in your deck; {limit} allowed", c.copies));
                plus.on_hover_text("Add another copy").on_disabled_hover_text("As many as it allows").clicked()
            })
            .inner
        }
        Some(d) if d.contains(name) => {
            ui.add_enabled(false, egui::Button::new("✔").small()).on_disabled_hover_text("Already in your deck");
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
        touch_keyboard::new_frame(ctx);
        self.drain_messages(ctx);
        if self.checks_clicked.take() {
            self.set_checks(true);
            ctx.request_repaint();
        }
        self.load_salt(ctx);
        if self.checks {
            self.refresh_challenge(ctx);
        }
        self.account_update(ctx);
        self.spin_wheel(ctx);
        self.apply_random_pick(ctx);
        self.open_shared(ctx);
        egui::TopBottomPanel::top("tabs").show(ctx, |ui| {
            if is_narrow(ctx) {
                // A phone: let the bar wrap onto more lines.
                ui.horizontal_wrapped(|ui| {
                    self.top_bar(ui);
                    self.top_bar_right(ui);
                });
            } else {
                ui.horizontal(|ui| {
                    // As tall as the logo from the start, so everything to
                    // its left is centred on it rather than on the top.
                    ui.set_min_height(LOGO_HEIGHT);
                    self.top_bar(ui);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| self.top_bar_right(ui));
                });
            }
        });
        self.shared_strip(ctx);
        self.import_window(ctx);
        self.account_windows(ctx);
        // Floats in the lower right corner, over every page.
        theme::menu(ctx);
        self.sync_avatar(ctx);
        match self.tab {
            Tab::Home => return self.home_page(ctx),
            Tab::List => return self.list_page(ctx),
            Tab::Missing => return self.missing_page(ctx),
            Tab::SetMissing => return self.set_missing_page(ctx),
            _ => {}
        }
        if self.tab == Tab::DeckView {
            self.view_cards_by_type(ctx);
            // Mana base, Build your deck or the deck itself: one at a time.
            if !(self.mana_open && self.mana_base_page(ctx)) && !self.template_page(ctx) {
                egui::CentralPanel::default().show(ctx, |ui| self.deck_view(ui));
            }
            self.deck_windows(ctx);
            return;
        }
        self.guide_bar(ctx);
        // Step 2 is the budget and nothing else: its settings and Previous /
        // Next are all in the step bar, with no panels under it (James,
        // 2026-12-03: "I don't need the bottom pane at all").
        if self.guide.step == guide::Step::Budget && self.commander.is_some() {
            egui::CentralPanel::default().show(ctx, |_| {});
            self.deck_windows(ctx);
            self.guide_after_windows();
            return;
        }
        // Step 3 is a page of its own: the commander's themes.
        if self.guide.step == guide::Step::Theme && self.commander.is_some() && !self.mana_open && !self.template_open {
            egui::CentralPanel::default().show(ctx, |ui| self.theme_page(ui));
            self.deck_windows(ctx);
            self.guide_after_windows();
            return;
        }
        if (self.mana_open && self.mana_base_page(ctx)) || self.template_page(ctx) {
            self.deck_windows(ctx);
            self.guide_after_windows();
            return;
        }
        if is_narrow(ctx) {
            self.narrow_builder(ctx);
        } else {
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
            egui::CentralPanel::default().show(ctx, |ui| self.cards_or_finish(ui));
        }
        self.deck_windows(ctx);
        self.guide_after_windows();
    }
}

impl App {
    /// The menu bar's left part: where you are (builder, each deck view,
    /// inventory), then the deck's tools.
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let size = if is_narrow(ui.ctx()) { 14.0 } else { 18.0 };
        let tab = |text: &str| RichText::new(text).size(size);
        ui.selectable_value(&mut self.tab, Tab::Home, tab("🏠")).on_hover_text("Home: build, list or import");
        // The landing page's own buttons are the way in: no Deck builder or
        // Card list here, and no deck to view (James, 2026-12-04).
        if self.tab == Tab::Home {
            return;
        }
        ui.selectable_value(&mut self.tab, Tab::Builder, tab("Deck builder"));
        ui.selectable_value(&mut self.tab, Tab::List, tab("Card list"))
            .on_hover_text("Collect cards from any Scryfall search into a list");
        let missing = if is_narrow(ui.ctx()) { "Precon?" } else { "Precon missing?" };
        ui.selectable_value(&mut self.tab, Tab::Missing, tab(missing))
            .on_hover_text("What's My Precon Missing? Compare a precon with the cards you have");
        let set = if is_narrow(ui.ctx()) { "Set?" } else { "Set missing?" };
        ui.selectable_value(&mut self.tab, Tab::SetMissing, tab(set))
            .on_hover_text("What's My Set Missing? Compare a Magic set with the cards you have, one of each printing");
        ui.separator();
        if !is_narrow(ui.ctx()) {
            ui.label(RichText::new("Deck view:").weak());
        }
        for (v, label, hint) in [
            (deckview::View::List, "List", "Grouped text, in columns"),
            (deckview::View::Table, "Table", "One row per card with every detail"),
            (deckview::View::Stacks, "Stacks", "Overlapping card pictures, a column per group"),
            (deckview::View::Grid, "Grid", "Every card's picture"),
        ] {
            let on = self.tab == Tab::DeckView && self.view.view == v;
            if ui.selectable_label(on, tab(label)).on_hover_text(hint).clicked() {
                self.tab = Tab::DeckView;
                if self.view.view != v {
                    self.view.view = v;
                    self.view.save();
                }
            }
        }
        if self.tab == Tab::DeckView && self.deck.is_some() {
            ui.toggle_value(&mut self.view_cards, tab("+ Cards by type"))
                .on_hover_text("Every suggested card by type, with synergy and price, beside the deck");
        }
        // The Deck builder's step bar has these (Fix your mana base, Build
        // your deck, and step 5's Share): only Deck view needs them here.
        if self.tab != Tab::DeckView {
            return;
        }

        // On a phone the deck's tools start their own line.
        if is_narrow(ui.ctx()) {
            ui.end_row();
        } else {
            ui.separator();
        }
        let has_deck = self.deck.is_some();
        let narrow = is_narrow(ui.ctx());
        let tool = |ui: &mut egui::Ui, label: &str, hint: &str| {
            // "Mana base…" on a wide screen, "Mana base" on a phone.
            let label = if narrow { label.trim_end_matches('…') } else { label };
            ui.add_enabled(has_deck, egui::Button::new(label))
                .on_hover_text(hint)
                .on_disabled_hover_text("Pick a commander first")
                .clicked()
        };
        if tool(ui, "Mana base…", "Land total, triomes, shock, fetch, MDFC and utility lands, mana rocks") {
            self.open_mana_base(ui.ctx());
        }
        if tool(ui, "Build your deck…", "The Command Zone's deckbuilding template, and every suggested card by type") {
            self.template_open = true;
        }
        if tool(ui, "Share…", "Moxfield, Archidekt, a share link, a deck image, buy lists") {
            self.share_open = true;
            self.share.deck_changed();
        }
    }

    /// Opens a share link's deck once it's been looked up: straight into
    /// the deck view. A different deck already saved for that commander is
    /// kept aside, with a button to put it back.
    fn open_shared(&mut self, ctx: &egui::Context) {
        let Some(resolved) = self.pending_shared.take() else { return };
        let Some((cmd, _)) = resolved.commander.clone() else { return };
        let mut deck = importer::build(&resolved, &cmd);
        let saved = deck::Deck::load(&cmd.id, &cmd.name);
        let kept_aside = !saved.cards.is_empty() && !saved.same_cards(&deck) && saved.save_backup().is_ok();
        if let Err(e) = deck.save() {
            self.import = ImportState::Editing(Some(format!("Couldn't save the shared deck: {e}")));
            self.import_open = true;
            self.shared = Shared::None;
            return;
        }
        self.shared =
            Shared::Opened { name: cmd.name.clone(), kept_aside, not_found: resolved.not_found.clone(), owner: None };
        self.choose_commander(cmd, ctx);
        self.tab = Tab::DeckView;
        self.import = ImportState::Editing(None);
        self.import_text.clear();
        self.import_from_link = false;
    }

    /// The strip under the menu bar while a share link opens, and after.
    fn shared_strip(&mut self, ctx: &egui::Context) {
        if matches!(self.shared, Shared::None) {
            return;
        }
        let mut close = false;
        let mut restore = false;
        egui::TopBottomPanel::top("shared").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| match &self.shared {
                Shared::None => {}
                Shared::Opening => {
                    ui.spinner();
                    ui.label("Opening the shared deck…");
                }
                Shared::Opened { name, kept_aside, not_found, owner } => {
                    let text = match owner {
                        Some(o) => format!("Opened {o}'s public deck for {name}: a copy of it as it is now."),
                        None => format!("Opened a shared deck for {name}."),
                    };
                    ui.label(RichText::new(text).strong());
                    if !not_found.is_empty() {
                        ui.colored_label(
                            theme::warn(),
                            format!("{} card(s) couldn't be found: {}.", not_found.len(), not_found.join(", ")),
                        );
                    }
                    if *kept_aside {
                        ui.label("Your own deck for this commander was kept aside.");
                        restore = ui.button("Restore my previous deck").clicked();
                    }
                    close = ui.button("Close").clicked();
                }
            });
        });
        if restore {
            let cmd = self.commander.clone();
            if let (Some(cmd), Some(mut old)) = (cmd, self.commander.as_ref().and_then(|c| deck::Deck::load_backup(&c.name))) {
                if old.save().is_ok() {
                    self.choose_commander(cmd, ctx);
                }
            }
            close = true;
        }
        if close {
            self.shared = Shared::None;
        }
    }

    /// The menu bar's right end: Import, the account and feedback. (The
    /// colour scheme floats in the lower right corner: `theme::menu`.)
    fn top_bar_right(&mut self, ui: &mut egui::Ui) {
        let narrow = is_narrow(ui.ctx());
        // On a narrow phone they don't fit after the tools: a line of their own.
        if narrow && ui.ctx().screen_rect().width() < 400.0 {
            ui.end_row();
        }
        // The logo goes at the far right: first in the wide bar (which is
        // laid out right to left), last on a phone (left to right).
        if !narrow {
            logo(ui, LOGO_HEIGHT);
            self.site_counts(ui);
        }
        // The landing page has its own Import a deck button.
        if self.tab != Tab::Home {
            let hint = "Open a deck from Moxfield, Archidekt, a plain list or a share link";
            let label = if narrow { "📥" } else { "📥 Import" };
            if ui.button(label).on_hover_text(hint).clicked() {
                self.import_open = true;
            }
        }
        self.account_buttons(ui);
        let label = if narrow { "Feedback" } else { "Suggestions / issues" };
        if ui.button(label).on_hover_text("Send MTG Jim an idea or report a problem").clicked() {
            self.account.feedback_open = true;
            self.account.feedback_note = None;
            if self.account.feedback_contact.is_empty() {
                if let Some(e) = self.account.user().and_then(|u| u.email.clone()) {
                    self.account.feedback_contact = e;
                }
            }
        }
        if narrow {
            self.site_counts(ui);
            logo(ui, 36.0);
        }
    }

    /// Registered users and decks saved in accounts, beside the logo.
    fn site_counts(&self, ui: &mut egui::Ui) {
        let Some(c) = self.account.counts else { return };
        let plural = |n: u64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let text = if is_narrow(ui.ctx()) {
            format!("\u{1f464} {}  \u{1f5c2} {}", c.users, c.decks)
        } else {
            format!("\u{1f464} {}  \u{1f5c2} {}", plural(c.users, "user", "users"), plural(c.decks, "deck", "decks"))
        };
        ui.label(RichText::new(text).weak()).on_hover_text(format!(
            "{} registered, {} saved in accounts",
            plural(c.users, "user", "users"),
            plural(c.decks, "deck", "decks")
        ));
    }

    /// The deck's stats, drawn into `ui`: the Stats window, and the Finish
    /// page.
    fn stats_inline(&self, ui: &mut egui::Ui) {
        let (Some(deck), Some(cmd)) = (&self.deck, &self.commander) else { return };
        let (price, _, as_of, error) = self.deck_price(deck);
        let note = stats::PriceNote {
            store: self.price_source.label(),
            explain: self.price_source.explain(),
            as_of: as_of.as_deref(),
            error: error.as_deref(),
        };
        if self.checks {
            let rating = self.challenge_rating();
            challenge::show(ui, self.challenge_state(), rating.as_ref(), deck.count() == deck::DECK_SIZE);
            ui.add_space(12.0);
        }
        if stats::show(ui, deck, &deck.identity(&cmd.color_identity), cmd.game_changer, self.checks, &price, &note) {
            self.checks_clicked.set(true);
        }
    }

    /// Cards that work with it, or on step 5 the Finish page in its place.
    fn cards_or_finish(&mut self, ui: &mut egui::Ui) {
        if self.guide.step == guide::Step::Complete && self.deck.is_some() {
            self.finish_page(ui);
        } else {
            self.main_panel(ui);
        }
    }

    /// The deck's windows (Version, Stats, Save, Share): on both the builder
    /// and the deck view. Mana base and Build your deck are pages instead
    /// (`mana_base_page`, `template_page`), drawn by `update`.
    fn deck_windows(&mut self, ctx: &egui::Context) {
        self.versions_window(ctx);
        if let (true, Some(cmd)) = (self.stats_open, &self.commander) {
            let mut open = true;
            fit_window(ctx, egui::Window::new(format!("Deck stats: {}", cmd.name)), 420.0)
                .open(&mut open)
                .show(ctx, |ui| self.stats_inline(ui));
            self.stats_open = open;
        }
        self.save_window(ctx);
        if let (true, Some(deck), Some(cmd)) = (self.share_open, &self.deck, &self.commander) {
            let mut open = true;
            fit_window(ctx, egui::Window::new(format!("Share: {}", cmd.name)), 460.0)
                .open(&mut open)
                .show(ctx, |ui| share::show(ui, &mut self.share, deck, cmd));
            self.share_open = open;
        }
    }
}

impl App {
    /// Sign in (or the signed-in name, with My decks and Sign out) and My
    /// decks, in the menu bar. The wide bar runs right to left, so Sign in
    /// comes first to sit to the right of My decks.
    fn account_buttons(&mut self, ui: &mut egui::Ui) {
        let user = self.account.user().map(|u| (u.name.clone(), u.describe()));
        match user {
            Some((name, about)) => {
                let waiting = if self.account.is_admin() { self.account.feedback_waiting() } else { 0 };
                let label = if waiting > 0 { format!("{name} ({waiting}) \u{25be}") } else { format!("{name} \u{25be}") };
                // With a profile picture, it goes in front of the name, round.
                let picture = self.avatar.as_ref().map(|(_, tex)| {
                    egui::Image::from_texture(tex).fit_to_exact_size(egui::vec2(26.0, 26.0)).rounding(13.0)
                });
                let menu = |ui: &mut egui::Ui| {
                    ui.label(RichText::new(format!("Signed in: {about}")).weak());
                    self.avatar_menu(ui);
                    if self.account.is_admin() {
                        let text = if waiting > 0 { format!("Feedback inbox ({waiting} new)") } else { "Feedback inbox".into() };
                        if ui.button(text).clicked() {
                            self.open_inbox(ui.ctx());
                            ui.close_menu();
                        }
                    }
                    if let Some(e) = &self.account.upload_error {
                        ui.colored_label(theme::warn(), format!("Last save to your account failed: {e}"));
                    }
                    if ui.button("My decks").clicked() {
                        self.open_my_decks(ui.ctx());
                        ui.close_menu();
                    }
                    if ui.button("Sign out").clicked() {
                        account_task!(self, ui.ctx(), async {
                            let _ = account::sign_out().await;
                            account::Msg::SignedOut
                        });
                        ui.close_menu();
                    }
                };
                let response = match picture {
                    Some(image) => ui.menu_image_text_button(image, label, menu).response,
                    None => ui.menu_button(format!("\u{1f464} {label}"), menu).response,
                };
                response.on_hover_text("Your account");
            }
            None => {
                let ready = self.account.me.is_some();
                if ui.add_enabled(ready, egui::Button::new("Sign in")).clicked() {
                    self.account.mode = account::Mode::SignIn;
                    self.account.message = None;
                    self.account.sign_in_open = true;
                }
                if ui.button("My decks").on_hover_text("The decks saved in this browser").clicked() {
                    self.open_my_decks(ui.ctx());
                }
            }
        }
    }

    /// The account menu's profile picture options: choose one (a JPEG or PNG,
    /// cropped square and shrunk before it's sent), or remove it.
    fn avatar_menu(&mut self, ui: &mut egui::Ui) {
        if self.account.avatar_busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Saving your picture…");
            });
            return;
        }
        let has = self.account.user().is_some_and(|u| u.avatar.is_some());
        let label = if has { "🖼 Change profile picture…" } else { "🖼 Add a profile picture…" };
        if ui.button(label).on_hover_text("A JPEG or PNG; it's cropped square and shown small").clicked() {
            let (tx, ctx) = (self.tx.clone(), ui.ctx().clone());
            pick::image(move |bytes| {
                let _ = tx.send(Msg::AvatarPicked(bytes));
                ctx.request_repaint();
            });
            ui.close_menu();
        }
        if has && ui.button("Remove profile picture").clicked() {
            self.account.avatar_busy = true;
            self.account.avatar_error = None;
            account_task!(self, ui.ctx(), async { account::Msg::Avatar(account::set_avatar(None).await) });
            ui.close_menu();
        }
        if let Some(e) = &self.account.avatar_error {
            ui.colored_label(theme::warn(), format!("Profile picture: {e}"));
        }
    }

    /// A picked file: made into the profile picture and sent.
    fn avatar_picked(&mut self, bytes: Vec<u8>, ctx: &egui::Context) {
        // A phone photo is a few MB; much past that it's not a photo.
        const MAX: usize = 25 * 1024 * 1024;
        let png = if bytes.len() > MAX { Err("that file is too big".to_string()) } else { account::shrink_avatar(&bytes) };
        match png {
            Ok(png) => {
                self.account.avatar_busy = true;
                self.account.avatar_error = None;
                account_task!(self, ctx, async move { account::Msg::Avatar(account::set_avatar(Some(png)).await) });
            }
            Err(e) => self.account.avatar_error = Some(e),
        }
    }

    /// Keeps the profile picture's texture in step with the account's.
    fn sync_avatar(&mut self, ctx: &egui::Context) {
        let want = self.account.user().and_then(|u| u.avatar.clone());
        match want {
            None => self.avatar = None,
            Some(b64) if self.avatar.as_ref().is_some_and(|(have, _)| *have == b64) => {}
            Some(b64) => {
                self.avatar = account::avatar_image(&b64)
                    .map(|img| (b64, ctx.load_texture("profile-picture", img, egui::TextureOptions::LINEAR)));
            }
        }
    }

    fn open_inbox(&mut self, ctx: &egui::Context) {
        self.account.inbox_open = true;
        self.refresh_inbox(ctx);
    }

    fn refresh_inbox(&mut self, ctx: &egui::Context) {
        self.account.inbox = None;
        account_task!(self, ctx, async { account::Msg::Inbox(account::feedback_list().await) });
    }

    /// What the user was doing, sent with feedback: the tab and the deck.
    fn feedback_context(&self) -> String {
        let place = match self.tab {
            Tab::Builder => "Deck builder",
            Tab::DeckView => "Deck view",
            Tab::Home => "Home",
            Tab::List => "Card list",
            Tab::Missing => "What's My Precon Missing?",
            Tab::SetMissing => "What's My Set Missing?",
        };
        match (&self.commander, &self.deck) {
            (Some(c), Some(d)) => format!("{place}, deck for {} ({} cards)", c.name, d.count()),
            _ => place.to_string(),
        }
    }

    fn open_my_decks(&mut self, ctx: &egui::Context) {
        self.account.decks_open = true;
        self.account.list_note = None;
        if self.account.signed_in() {
            self.refresh_my_decks(ctx);
        }
    }

    fn refresh_my_decks(&mut self, ctx: &egui::Context) {
        self.account.list = None;
        self.guide.listed = true;
        account_task!(self, ctx, async { account::Msg::List(account::decks().await) });
    }

    /// Asks the account for its copy of the open deck: a newer one (saved
    /// on another device) replaces this browser's; until it answers, the
    /// deck isn't uploaded.
    fn check_account_copy(&mut self, ctx: &egui::Context) {
        let Some(deck) = &self.deck else { return };
        if !self.account.signed_in() {
            return;
        }
        let slug = deck.slug();
        account_task!(self, ctx, async move {
            let result = account::get_deck(&slug).await;
            account::Msg::Checked { slug, result }
        });
    }

    fn account_windows(&mut self, ctx: &egui::Context) {
        if self.account.sign_in_open {
            let title = match self.account.mode {
                account::Mode::Reset(_) => "Choose a new password",
                account::Mode::SignUp => "Create an account",
                account::Mode::SignIn => "Sign in",
            };
            let title = if self.account.welcome { "Welcome" } else { title };
            let mut window = egui::Window::new(title).id(egui::Id::new("sign-in")).collapsible(false);
            // The page-load welcome sits in the middle of the screen.
            if self.account.welcome && !is_narrow(ctx) {
                window = window.anchor(egui::Align2::CENTER_CENTER, [0.0, -60.0]);
            }
            let window = fit_window(ctx, window, 340.0);
            if let Some(a) = account::sign_in_window(ctx, &mut self.account, window) {
                self.account_action(a, ctx);
            }
        }
        if self.account.decks_open {
            let window = fit_window(ctx, egui::Window::new("My decks"), 460.0);
            if let Some(a) = account::decks_window(ctx, &mut self.account, window) {
                self.account_action(a, ctx);
            }
        }
        if self.account.feedback_open {
            let window = fit_window(ctx, egui::Window::new("Suggestions / issues"), 420.0);
            if let Some(a) = account::feedback_window(ctx, &mut self.account, window) {
                self.account_action(a, ctx);
            }
        }
        if self.account.inbox_open {
            let window = fit_window(ctx, egui::Window::new("Feedback inbox"), 560.0);
            if let Some(a) = account::inbox_window(ctx, &mut self.account, window) {
                self.account_action(a, ctx);
            }
        }
    }

    fn account_action(&mut self, action: account::Action, ctx: &egui::Context) {
        let context = self.feedback_context();
        let st = &mut self.account;
        let (email, password, name) = (st.email.trim().to_string(), st.password.clone(), st.name.trim().to_string());
        match action {
            account::Action::SignIn => {
                st.busy = true;
                st.message = None;
                account_task!(self, ctx, async move { account::Msg::Signed(account::sign_in(email, password).await) });
            }
            account::Action::SignUp => {
                st.busy = true;
                st.message = None;
                account_task!(self, ctx, async move {
                    account::Msg::Signed(account::sign_up(email, password, name).await)
                });
            }
            account::Action::Forgot => {
                st.busy = true;
                st.message = None;
                account_task!(self, ctx, async move { account::Msg::ForgotSent(account::forgot(email).await) });
            }
            account::Action::Reset(token) => {
                st.busy = true;
                st.message = None;
                account_task!(self, ctx, async move { account::Msg::Signed(account::reset(token, password).await) });
            }
            account::Action::Provider(p) => {
                // Off to Discord or Google; they send the browser back to
                // the app, signed in.
                #[cfg(target_arch = "wasm32")]
                if let Some(w) = eframe::web_sys::window() {
                    let _ = w.location().set_href(&format!("api/?a=oauth_start&p={p}"));
                }
                #[cfg(not(target_arch = "wasm32"))]
                let _ = p;
            }
            account::Action::Refresh => self.refresh_my_decks(ctx),
            account::Action::Open { slug, local } => {
                st.list_note = Some("Opening…".into());
                account_task!(self, ctx, async move {
                    let result = async {
                        let deck = match local {
                            Some(d) => *d,
                            None => account::get_deck(&slug).await?.ok_or("that deck isn't in your account any more")?,
                        };
                        let card = scryfall::card(&deck.commander_id)
                            .await?
                            .ok_or("its commander couldn't be found on Scryfall")?;
                        Ok((deck, card))
                    };
                    account::Msg::Opened(result.await)
                });
            }
            account::Action::Delete { slug, commander_name } => {
                deck::Deck::delete_saved(&commander_name);
                st.in_account.remove(&slug);
                if st.signed_in() {
                    account_task!(self, ctx, async move {
                        account::Msg::Deleted(account::delete_deck(slug).await)
                    });
                } else {
                    st.list_note = Some(format!("Deleted the deck for {commander_name}."));
                }
            }
            account::Action::SendFeedback => {
                st.feedback_busy = true;
                st.feedback_note = None;
                let (issue, text, contact) = (st.feedback_issue, st.feedback_text.trim().to_string(), st.feedback_contact.trim().to_string());
                account_task!(self, ctx, async move {
                    account::Msg::FeedbackSent(account::send_feedback(issue, text, contact, context).await)
                });
            }
            account::Action::RefreshInbox => self.refresh_inbox(ctx),
            account::Action::SetFeedback { id, done, delete } => {
                account_task!(self, ctx, async move {
                    account::Msg::InboxChanged(account::feedback_set(id, done, delete).await)
                });
            }
            account::Action::Public { slug, on } => {
                account_task!(self, ctx, async move {
                    let result = account::set_public(slug.clone(), on).await;
                    account::Msg::PublicSet { slug, result }
                });
            }
        }
    }

    /// Copies the browser's decks in, then lists the account's and checks
    /// the open deck against it.
    fn after_sign_in(&mut self, ctx: &egui::Context) {
        let local = deck::Deck::all_saved();
        account_task!(self, ctx, async move { account::Msg::Copied(account::copy_browser_decks(local).await) });
    }

    /// Handles the server's replies, and uploads the open deck a moment
    /// after each save (so a burst of clicks is one upload).
    fn account_update(&mut self, ctx: &egui::Context) {
        for msg in std::mem::take(&mut self.account_inbox) {
            self.account_reply(msg, ctx);
        }
        // The menu bar's totals: at start, after a change, else every 2 minutes.
        let now = deck::now_ms();
        if !self.account.counts_busy {
            if now >= self.account.counts_due {
                self.account.counts_busy = true;
                account_task!(self, ctx, async { account::Msg::Counts(account::counts().await) });
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(self.account.counts_due - now));
            }
        }
        let Some(deck) = &self.deck else { return };
        if !self.account.signed_in() || self.account.uploading {
            return;
        }
        let slug = deck.slug();
        let Some(&have) = self.account.in_account.get(&slug) else { return };
        if deck.saved_at <= have {
            return;
        }
        let now = deck::now_ms();
        let due = (deck.saved_at + 1500).max(self.account.retry_at);
        if now < due {
            ctx.request_repaint_after(std::time::Duration::from_millis(due - now));
            return;
        }
        self.account.uploading = true;
        let (deck, saved_at) = (deck.clone(), deck.saved_at);
        account_task!(self, ctx, async move {
            let result = account::put_deck(&deck).await;
            account::Msg::Uploaded { slug, saved_at, result }
        });
    }

    fn account_reply(&mut self, msg: account::Msg, ctx: &egui::Context) {
        let st = &mut self.account;
        match msg {
            account::Msg::Me(result) => {
                let signed_in = result.as_ref().is_ok_and(|m| m.user.is_some());
                let signed_out = result.as_ref().is_ok_and(|m| m.user.is_none());
                st.me = Some(result);
                if std::mem::take(&mut st.welcome_wanted) && signed_out && !st.sign_in_open {
                    st.mode = account::Mode::SignIn;
                    st.message = None;
                    st.welcome = true;
                    st.sign_in_open = true;
                }
                if signed_in {
                    self.after_sign_in(ctx);
                }
                self.open_wanted_inbox(ctx);
            }
            account::Msg::Signed(Ok(user)) => {
                st.busy = false;
                st.password.clear();
                st.password2.clear();
                st.message = None;
                st.mode = account::Mode::SignIn;
                st.sign_in_open = false;
                st.set_user(Some(user));
                st.counts_due = 0;
                self.after_sign_in(ctx);
                self.open_wanted_inbox(ctx);
            }
            account::Msg::Signed(Err(e)) => {
                st.busy = false;
                st.message = Some((false, e));
            }
            account::Msg::Avatar(result) => {
                st.avatar_busy = false;
                match result {
                    Ok(user) => st.set_user(Some(user)),
                    Err(e) => st.avatar_error = Some(e),
                }
            }
            account::Msg::SignedOut => {
                st.set_user(None);
                st.list_note = None;
            }
            account::Msg::ForgotSent(result) => {
                st.busy = false;
                st.message = Some(match result {
                    Ok(()) => (
                        true,
                        "If there's an account for that email, a link to choose a new password is on its way \
                         (it can take a few minutes; check the spam folder too)."
                            .into(),
                    ),
                    Err(e) => (false, e),
                });
            }
            account::Msg::List(result) => {
                st.list = Some(result);
                self.guide.listed = false;
            }
            account::Msg::Copied(result) => {
                st.counts_due = 0;
                match result {
                    Ok(0) => {}
                    Ok(n) => {
                        st.list_note =
                            Some(format!("Copied {n} deck{} from this browser into your account.", if n == 1 { "" } else { "s" }))
                    }
                    Err(e) => st.list_note = Some(format!("Couldn't copy this browser's decks into your account: {e}")),
                }
                self.refresh_my_decks(ctx);
                self.check_account_copy(ctx);
            }
            account::Msg::Uploaded { slug, saved_at, result } => {
                st.uploading = false;
                match result {
                    Ok(true) => {
                        // A deck new to the account: the list (step 5's link) needs it.
                        let unlisted = matches!(&st.list, Some(Ok(l)) if !l.iter().any(|d| d.slug == slug));
                        st.in_account.insert(slug, saved_at);
                        st.upload_error = None;
                        st.counts_due = 0;
                        if st.decks_open || unlisted {
                            self.refresh_my_decks(ctx);
                        }
                    }
                    // The account had a newer copy: fetch it.
                    Ok(false) => self.check_account_copy(ctx),
                    Err(e) => {
                        st.upload_error = Some(e);
                        st.retry_at = deck::now_ms() + 30_000;
                    }
                }
            }
            account::Msg::Checked { slug, result } => match result {
                Ok(server) => {
                    let server_at = server.as_ref().map_or(0, |d| d.saved_at);
                    st.in_account.insert(slug.clone(), server_at);
                    let open = self.deck.as_ref().filter(|d| d.slug() == slug).map(|d| d.saved_at);
                    if let (Some(server), Some(local_at)) = (server, open) {
                        if server.saved_at > local_at && server.save_as_is().is_ok() {
                            if let Some(cmd) = self.commander.clone() {
                                self.choose_commander(cmd, ctx);
                            }
                        }
                    }
                }
                Err(e) => st.upload_error = Some(e),
            },
            account::Msg::Opened(Ok((deck, card))) => {
                let here = deck::Deck::load(&card.id, &card.name);
                if deck.saved_at > here.saved_at {
                    let _ = deck.save_as_is();
                }
                st.list_note = None;
                if is_narrow(ctx) {
                    st.decks_open = false;
                }
                self.choose_commander(card, ctx);
                self.tab = Tab::Builder;
            }
            account::Msg::Opened(Err(e)) => st.list_note = Some(format!("Couldn't open it: {e}")),
            account::Msg::PublicSet { slug, result } => match result {
                Ok(id) => {
                    if let Some(Ok(list)) = &mut st.list {
                        if let Some(d) = list.iter_mut().find(|d| d.slug == slug) {
                            d.public_id = id.clone();
                        }
                    }
                    st.list_note = Some(match id {
                        Some(id) => {
                            ctx.copy_text(account::public_link(&id));
                            "Public link made and copied: anyone with it sees this deck as you change it.".into()
                        }
                        None => "That deck is private again: its old link no longer works.".into(),
                    });
                }
                Err(e) => st.list_note = Some(format!("Couldn't change the public link: {e}")),
            },
            account::Msg::Counts(result) => {
                st.counts_busy = false;
                if let Ok(c) = result {
                    st.counts = Some(c);
                }
                st.counts_due = deck::now_ms() + 120_000;
            }
            account::Msg::Deleted(result) => {
                st.counts_due = 0;
                st.list_note = Some(match result {
                    Ok(()) => "Deleted.".into(),
                    Err(e) => format!("Couldn't delete it from your account: {e}"),
                });
                self.refresh_my_decks(ctx);
            }
            account::Msg::PublicDeck(Ok((deck, owner, card))) => self.open_public(deck, owner, card, ctx),
            account::Msg::FeedbackSent(result) => {
                st.feedback_busy = false;
                match result {
                    Ok(n) => {
                        st.feedback_text.clear();
                        st.feedback_note = Some((true, format!("Thanks! Sent as #{n}.")));
                    }
                    Err(e) => st.feedback_note = Some((false, format!("Couldn't send it: {e}"))),
                }
            }
            account::Msg::Inbox(result) => st.inbox = Some(result),
            account::Msg::InboxChanged(result) => match result {
                Ok(()) => self.refresh_inbox(ctx),
                Err(e) => st.inbox = Some(Err(e)),
            },
            account::Msg::PublicDeck(Err(e)) => {
                self.shared = Shared::None;
                self.import = ImportState::Editing(Some(format!("Couldn't open the public deck: {e}")));
                self.import_open = true;
            }
        }
    }

    /// After `#feedback`: the inbox if the owner is signed in, else Sign in.
    fn open_wanted_inbox(&mut self, ctx: &egui::Context) {
        if !self.account.inbox_wanted {
            return;
        }
        if self.account.is_admin() {
            self.account.inbox_wanted = false;
            self.open_inbox(ctx);
        } else if !self.account.signed_in() {
            self.account.sign_in_open = true;
        } else {
            self.account.inbox_wanted = false;
        }
    }

    /// Opens a public deck as a copy of your own, like a share link: a
    /// different deck you had for that commander is kept aside.
    fn open_public(&mut self, mut deck: deck::Deck, owner: String, card: Card, ctx: &egui::Context) {
        let saved = deck::Deck::load(&card.id, &card.name);
        let kept_aside = !saved.cards.is_empty() && !saved.same_cards(&deck) && saved.save_backup().is_ok();
        if let Err(e) = deck.save() {
            self.shared = Shared::None;
            self.import = ImportState::Editing(Some(format!("Couldn't save the public deck: {e}")));
            self.import_open = true;
            return;
        }
        self.shared = Shared::Opened { name: card.name.clone(), kept_aside, not_found: Vec::new(), owner: Some(owner) };
        self.choose_commander(card, ctx);
        self.tab = Tab::DeckView;
    }
}

/// The logo's height in the wide menu bar (on a phone it's smaller).
const LOGO_HEIGHT: f32 = 52.0;

/// The MTG Jim logo, `height` points tall. Built into the app from
/// `assets/logo.png` (made from the original with its white background
/// cleared and margins cropped; 110 x 128 px, sharp on high-DPI screens).
fn logo(ui: &mut egui::Ui, height: f32) {
    let size = egui::vec2(height * 110.0 / 128.0, height);
    ui.add(egui::Image::new(egui::include_image!("../assets/logo.png")).fit_to_exact_size(size))
        .on_hover_text("MTG Jim");
}

/// The Scryfall search for commanders, narrowed to a theme's commanders on
/// EDHREC when one is chosen. `None`: the theme has no commanders there.
async fn with_theme(query: String, theme: Option<(String, Option<&'static str>)>) -> Result<Option<String>, String> {
    let Some((slug, colours)) = theme else { return Ok(Some(query)) };
    let names = edhrec::theme_commanders(&slug, colours).await?;
    if names.is_empty() {
        return Ok(None);
    }
    let any: Vec<String> = names.iter().map(|n| format!("!\"{}\"", n.replace('"', ""))).collect();
    Ok(Some(format!("{query} ({})", any.join(" or "))))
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
    preview::on_hover(&ui.label(name), image_url, None);
}

/// A W U B R G pip's colour in the current colour scheme.
fn pip_colour(letter: &str) -> Color32 {
    theme::pip(letter)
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

/// Whether a fresh canvas can get a WebGL context, which egui draws with.
#[cfg(target_arch = "wasm32")]
fn webgl_available() -> bool {
    use eframe::wasm_bindgen::JsCast as _;
    let Some(canvas) = eframe::web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.create_element("canvas").ok())
        .and_then(|e| e.dyn_into::<eframe::web_sys::HtmlCanvasElement>().ok())
    else {
        return false;
    };
    ["webgl2", "webgl"].iter().any(|k| matches!(canvas.get_context(k), Ok(Some(_))))
}

/// The browser build: draws the app into the page's `<canvas id="the_canvas_id">`.
#[cfg(target_arch = "wasm32")]
fn main() {
    use eframe::wasm_bindgen::JsCast as _;
    wasm_bindgen_futures::spawn_local(async {
        let canvas = eframe::web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("the_canvas_id"))
            .and_then(|e| e.dyn_into::<eframe::web_sys::HtmlCanvasElement>().ok())
            .expect("the page has no <canvas id=\"the_canvas_id\">");
        let started = eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(|cc| {
                    egui_extras::install_image_loaders(&cc.egui_ctx);
                    Ok(Box::new(App::new(&cc.egui_ctx)))
                }),
            )
            .await;
        // index.html shows "Loading…" until the app is up; replace it either way.
        let loading = eframe::web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("loading"));
        match started {
            Ok(()) => {
                if let Some(el) = loading {
                    el.remove();
                }
            }
            Err(e) => {
                if let Some(el) = loading {
                    el.set_text_content(Some(if webgl_available() {
                        "EDH Builder couldn't start in this browser. Try a current Chrome, Edge, Firefox or Safari."
                    } else {
                        // LibreWolf and other privacy browsers ship with WebGL off.
                        "EDH Builder draws the page with WebGL, which this browser has turned off. \
                         In LibreWolf: open about:config, set webgl.disabled to false, then reload this page. \
                         (Other privacy browsers have a similar WebGL setting.)"
                    }));
                }
                eframe::web_sys::console::error_1(&e);
            }
        }
    });
}

/// The desktop app is the Mana Pool inventory tool and nothing else (James,
/// 2026-12-02): deck building is the website's job. The builder's code is
/// still compiled here, since it's the same crate, but never shown; the
/// inventory module and what it uses are desktop-only.
#[cfg(not(target_arch = "wasm32"))]
struct InventoryApp {
    inventory: inventory_ui::InventoryTab,
}

#[cfg(not(target_arch = "wasm32"))]
impl eframe::App for InventoryApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::top("bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(LOGO_HEIGHT);
                ui.label(RichText::new("MTG Jim · Mana Pool inventory").size(18.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    logo(ui, LOGO_HEIGHT);
                });
            });
        });
        self.inventory.show(ctx);
        theme::menu(ctx);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Mana Pool inventory")
            .with_inner_size([1200.0, 800.0])
            // The MTG Jim logo in the title bar and taskbar.
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
                    .expect("assets/icon.png is a valid PNG"),
            ),
        ..Default::default()
    };
    eframe::run_native(
        "EDH Builder",
        options,
        Box::new(|cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            theme::fonts(&cc.egui_ctx);
            theme::apply(&cc.egui_ctx, theme::saved());
            Ok(Box::new(InventoryApp { inventory: inventory_ui::InventoryTab::new() }))
        }),
    )
}

#[cfg(test)]
mod tests {
    /// The window icon is decoded when the desktop app starts: a bad file
    /// would stop it opening.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn icon_and_logo_decode() {
        let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap();
        assert_eq!((icon.width, icon.height), (256, 256));
        let logo = image::load_from_memory(include_bytes!("../assets/logo.png")).unwrap();
        assert_eq!((logo.width(), logo.height()), (110, 128));
    }

    /// The commander page with the upcoming commanders shown, and the
    /// pointer over one so its preview shows: it fits a phone and a desktop,
    /// and choosing one picks it.
    #[test]
    fn upcoming_commanders_fit_and_can_be_picked() {
        use eframe::egui;
        let card = |id: &str, name: &str| -> super::Card {
            serde_json::from_value(serde_json::json!({
                "id": id, "name": name, "type_line": "Legendary Creature — Serpent",
                "color_identity": ["U", "B"], "set": "nau", "collector_number": "1",
                "released_at": "2027-02-05"
            }))
            .unwrap()
        };
        let ctx = egui::Context::default();
        let mut app: Option<super::App> = None;
        for (width, height) in [(360.0, 640.0), (1280.0, 800.0)] {
            for frame in 0..4 {
                let mut input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height))),
                    ..Default::default()
                };
                // Over the list, near the bottom right: the preview has to move to stay on screen.
                input.events.push(egui::Event::PointerMoved(egui::pos2(width - 20.0, height - 30.0)));
                let _ = ctx.run(input, |ctx| {
                    let a = app.get_or_insert_with(|| {
                        let mut a = super::App::new(ctx);
                        let long = "Magik, Illyana Rasputin // Darkchild, Demon Uncaged, a Very Long Name";
                        a.upcoming = Some(Ok((0..30).map(|i| card(&format!("u{i}"), if i == 3 { long } else { "The Noble Serpent" })).collect()));
                        a.showing_upcoming = true;
                        a
                    });
                    egui::CentralPanel::default().show(ctx, |ui| a.commander_panel(ui));
                    if frame == 3 {
                        super::preview::show(ctx, "https://example.invalid/x.jpg", Some("Not legal until it comes out"));
                    }
                });
                let used = ctx.used_rect();
                // The first frame lays out before anything is placed.
                if frame > 0 {
                    assert!(used.right() <= width + 0.5 && used.bottom() <= height + 0.5, "{width}x{height}: {used:?}");
                }
            }
        }
        // The button counts them; a search hides them again.
        let a = app.as_mut().unwrap();
        assert_eq!(a.upcoming.as_ref().unwrap().as_ref().unwrap().len(), 30);
        assert!(a.showing_upcoming);
    }
}
