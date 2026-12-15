//! The guided view: six steps across the top of the Deck builder, with a
//! line saying what to do now and a button that does it.
//!
//! 1. Pick a commander (the panel on the left).
//! 2. Set your budget (the Budget switch, on the step's own line).
//! 3. Pick a theme (one of EDHREC's for the commander, on its own page):
//!    the suggestions from then on come from that theme's decks.
//! 4. Fix your mana base (the Mana base page).
//! 5. Build your deck (the Template, every suggested card by type, and
//!    Complete deck to fill it to 100 automatically).
//! 6. Complete your deck: its link, Stats, Share and Buy (the Finish page).
//!
//! The steps are a guide, not a gate: any step can be clicked at any time
//! (once there's a commander), and the menu bar's buttons still work.

use eframe::egui::{self, RichText};

use crate::{account, deck, is_narrow, theme, App, Pane};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Commander,
    Budget,
    Theme,
    ManaBase,
    Template,
    Complete,
}

impl Step {
    const ALL: [Step; 6] = [Step::Commander, Step::Budget, Step::Theme, Step::ManaBase, Step::Template, Step::Complete];

    pub fn number(self) -> usize {
        Step::ALL.iter().position(|s| *s == self).unwrap_or(0) + 1
    }

    fn label(self, narrow: bool) -> &'static str {
        match (self, narrow) {
            (Step::Commander, false) => "Pick a commander",
            (Step::Budget, false) => "Set your budget",
            (Step::Theme, false) => "Pick a theme",
            (Step::ManaBase, false) => "Fix your mana base",
            (Step::Template, false) => "Build your deck",
            (Step::Complete, false) => "Complete your deck",
            (Step::Commander, true) => "Commander",
            (Step::Budget, true) => "Budget",
            (Step::Theme, true) => "Theme",
            (Step::ManaBase, true) => "Mana",
            (Step::Template, true) => "Build",
            (Step::Complete, true) => "Finish",
        }
    }

    fn next(self) -> Option<Step> {
        Step::ALL.get(self.number()).copied()
    }
}

/// Where the guide is, and what it has seen happen for this commander.
pub struct Guide {
    pub step: Step,
    /// The Budget step has been shown, and the Mana base and Template
    /// windows opened, for this commander.
    seen_budget: bool,
    seen_theme: bool,
    seen_mana: bool,
    seen_template: bool,
    /// Last frame's window states, to notice one being closed.
    mana_was_open: bool,
    template_was_open: bool,
    /// Step 4's "Complete deck automatically": scroll the Template window to its
    /// Complete deck button (cleared once it has).
    pub show_complete: bool,
    /// The account's deck list has been asked for and not yet come back.
    pub listed: bool,
    /// Step 5 asked for a public link for this deck (by slug): once, so a
    /// refusal isn't retried every frame.
    link_asked: Option<String>,
}

impl Guide {
    pub fn new() -> Self {
        Guide {
            step: Step::Commander,
            seen_budget: false,
            seen_theme: false,
            seen_mana: false,
            seen_template: false,
            mana_was_open: false,
            template_was_open: false,
            show_complete: false,
            listed: false,
            link_asked: None,
        }
    }
}

impl App {
    /// A different commander was chosen: on to the budget, or straight to
    /// the last step if its deck is already full. One that can have a
    /// partner or Background (`pairs`) stays on step 1, where that's chosen,
    /// until Next (James, 2026-12-04).
    pub(crate) fn guide_new_commander(&mut self, pairs: bool) {
        let full = self.deck.as_ref().is_some_and(|d| d.count() >= deck::DECK_SIZE);
        let g = &mut self.guide;
        g.seen_budget = false;
        g.seen_theme = false;
        g.seen_mana = false;
        g.seen_template = false;
        g.show_complete = false;
        g.step = if full {
            Step::Complete
        } else if pairs {
            Step::Commander
        } else {
            Step::Budget
        };
    }

    /// After the windows are drawn: closing the window of the step you're on
    /// moves the guide to the next step.
    pub(crate) fn guide_after_windows(&mut self) {
        let g = &mut self.guide;
        g.seen_budget |= g.step == Step::Budget;
        g.seen_theme |= g.step == Step::Theme;
        g.seen_mana |= self.mana_open;
        g.seen_template |= self.template_open;
        if g.step == Step::ManaBase && g.mana_was_open && !self.mana_open {
            g.step = Step::Template;
        }
        if g.step == Step::Template && g.template_was_open && !self.template_open {
            g.step = Step::Complete;
        }
        g.mana_was_open = self.mana_open;
        g.template_was_open = self.template_open;
    }

    fn step_done(&self, step: Step) -> bool {
        match step {
            Step::Commander => self.commander.is_some(),
            Step::Budget => self.guide.seen_budget,
            Step::Theme => self.guide.seen_theme,
            Step::ManaBase => self.guide.seen_mana,
            Step::Template => self.guide.seen_template,
            Step::Complete => self.deck.as_ref().is_some_and(|d| d.count() == deck::DECK_SIZE),
        }
    }

    /// Goes to a step, opening what it's about.
    pub(crate) fn go_to_step(&mut self, step: Step, ctx: &egui::Context) {
        self.guide.step = step;
        match step {
            // Mana base and Build your deck are pages that hold the bar on
            // their own step while open, so every other step closes them.
            Step::Commander => {
                self.mana_open = false;
                self.template_open = false;
                self.pane = Pane::Commanders;
            }
            // The budget is set on the step's own line, the theme on its
            // own page.
            Step::Budget | Step::Theme => {
                self.mana_open = false;
                self.template_open = false;
            }
            // Steps 4 and 5 each have a page: going to one closes the other.
            Step::ManaBase => {
                self.template_open = false;
                self.open_mana_base(ctx);
            }
            // Step 5 opens at the Template (the phone shows one pane at a time).
            Step::Template => {
                self.mana_open = false;
                self.template_open = true;
                self.build_cards_pane = false;
                self.guide.show_complete = false;
            }
            Step::Complete => {
                self.mana_open = false;
                self.template_open = false;
                self.pane = Pane::Cards;
            }
        }
    }

    /// The step bar, under the menu bar (Deck builder only).
    pub(crate) fn guide_bar(&mut self, ctx: &egui::Context) {
        let narrow = is_narrow(ctx);
        let has_commander = self.commander.is_some();
        if !has_commander {
            self.guide.step = Step::Commander;
        } else if self.mana_open {
            // A page open is its step, however it was opened (the menu
            // bar's tools too): Build your deck showed under step 5's line,
            // link, Stats, Share and Buy (James, 2026-12-03, a phone).
            // Mana base first: it takes the screen when both are open.
            self.guide.step = Step::ManaBase;
        } else if self.template_open {
            self.guide.step = Step::Template;
        }
        let mut go = None;
        // The bar takes on the current step's colour, and a strip along its
        // bottom fills as the steps get done.
        let done_count = Step::ALL.into_iter().filter(|s| self.step_done(*s)).count();
        let all_done = done_count == Step::ALL.len();
        let colour = theme::step(self.guide.step.number());
        let base = ctx.style().visuals.panel_fill;
        let frame = egui::Frame::side_top_panel(&ctx.style())
            .fill(theme::mix(base, colour, if all_done { 0.32 } else { 0.2 }));
        let resp = egui::TopBottomPanel::top("steps").frame(frame).show(ctx, |ui| {
            ui.add_space(3.0);
            if narrow {
                // A phone: a grid of equal buttons rather than a wrapping
                // row (which left arrows dangling and a step on its own
                // line): the six steps across, or two rows of three when
                // narrower.
                let gap = 4.0;
                let width = ui.available_width();
                let per_row = if width >= 560.0 { 6 } else { 3 };
                let w = (width - gap * (per_row - 1) as f32) / per_row as f32;
                for row in Step::ALL.chunks(per_row) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        ui.spacing_mut().button_padding = egui::vec2(4.0, 6.0);
                        for &step in row {
                            if self.step_button(ui, step, narrow, has_commander, Some(w)) {
                                go = Some(step);
                            }
                        }
                    });
                }
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().button_padding = egui::vec2(10.0, 5.0);
                    for (i, step) in Step::ALL.into_iter().enumerate() {
                        if i > 0 {
                            ui.label(RichText::new("›").size(18.0).weak());
                        }
                        if self.step_button(ui, step, narrow, has_commander, None) {
                            go = Some(step);
                        }
                    }
                });
            }
            // With Build your deck open, its step line goes: the page has
            // Complete deck, Save and Close itself, and on a phone the line
            // took four rows above it (James, 2026-12-03).
            // Step 5's likewise: the Finish page has all of it.
            let page_has_it = (self.guide.step == Step::Template && self.template_open)
                || (self.guide.step == Step::Complete && self.deck.is_some());
            if !page_has_it {
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| self.step_line(ui, narrow, &mut go));
            }
            ui.add_space(5.0);
        });
        // The progress strip: as wide as the share of steps done.
        let rect = resp.response.rect;
        let strip = egui::Rect::from_min_size(
            egui::pos2(rect.left(), rect.bottom() - 3.0),
            egui::vec2(rect.width() * done_count as f32 / Step::ALL.len() as f32, 3.0),
        );
        let strip_colour = if all_done { theme::good() } else { colour };
        // On the bar's own layer, so windows cover it like the rest of the
        // bar. It was on the Foreground layer, above every window: on a phone
        // the Building the Deck window lies over the bar, and the strip showed
        // through as a line across it that stayed put while the window
        // scrolled (2026-12-01, step 3's green).
        ctx.layer_painter(resp.response.layer_id).rect_filled(strip, 0.0, strip_colour);
        if let Some(step) = go {
            self.go_to_step(step, ctx);
        }
    }

    /// One step's button: filled with its colour when it's the current step,
    /// outlined with a ✔ when done, plain otherwise. True when clicked.
    /// `width`: a fixed width (the phone's grid).
    fn step_button(&self, ui: &mut egui::Ui, step: Step, narrow: bool, has_commander: bool, width: Option<f32>) -> bool {
        let current = self.guide.step == step;
        let done = self.step_done(step);
        let colour = theme::step(step.number());
        let size = if narrow { 13.0 } else { 16.0 };
        // On a phone the ✔ stands in for the number, to fit the grid.
        let label = match (done, narrow) {
            (true, true) => format!("✔ {}", step.label(narrow)),
            (true, false) => format!("✔ {}  {}", step.number(), step.label(narrow)),
            (false, _) => format!("{}  {}", step.number(), step.label(narrow)),
        };
        let mut text = RichText::new(label).size(size);
        let mut button = if current {
            text = text.strong().color(egui::Color32::WHITE);
            egui::Button::new(text).fill(colour).stroke(egui::Stroke::new(2.0_f32, theme::mix(colour, egui::Color32::WHITE, 0.45)))
        } else if done {
            text = text.color(theme::good());
            egui::Button::new(text).stroke(egui::Stroke::new(1.5_f32, theme::good()))
        } else {
            egui::Button::new(text).stroke(egui::Stroke::new(1.0_f32, theme::mix(ui.visuals().weak_text_color(), colour, 0.5)))
        };
        button = button.rounding(6.0);
        if let Some(w) = width {
            button = button.min_size(egui::vec2(w, 0.0));
        }
        let enabled = step == Step::Commander || has_commander;
        let hint = match step {
            Step::Commander => "Search for a commander, or pick a random one",
            Step::Budget => "Only suggest cards that fit a budget: per card, or for the whole deck",
            Step::Theme => "Pick one of EDHREC's themes for this commander: the cards suggested come from decks of that theme",
            Step::ManaBase => "Opens Mana base: land total, dual lands, fetches, rocks",
            Step::Template => "Opens Build your deck: the Template, Cards by type and Complete deck",
            Step::Complete => "The deck's link, Stats, Share and Buy",
        };
        ui.add_enabled(enabled, button).on_hover_text(hint).on_disabled_hover_text("Pick a commander first").clicked()
    }

    /// Share and Buy, after the steps: both open the Share window, at its
    /// sharing formats or its "Buy it" row.
    /// `width`: each button's fixed width (the phone's grid).
    fn share_buy_buttons(&mut self, ui: &mut egui::Ui, has_commander: bool, width: Option<f32>) {
        use crate::share::Format;
        let colour = theme::step(Step::Complete.number());
        let size = if ui.ctx().screen_rect().width() < crate::NARROW { 14.0 } else { 16.0 };
        let button = |text: &str| {
            let b = egui::Button::new(RichText::new(text).size(size).strong().color(egui::Color32::WHITE))
                .fill(colour)
                .rounding(6.0);
            match width {
                Some(w) => b.min_size(egui::vec2(w, 0.0)),
                None => b,
            }
        };
        let buying = |f: Format| matches!(f, Format::TcgPlayer | Format::CardKingdom | Format::ManaPool);
        let share = ui
            .add_enabled(has_commander, button("📤 Share"))
            .on_hover_text("Moxfield, Archidekt, a plain list, a share link or a deck image")
            .on_disabled_hover_text("Pick a commander first");
        if share.clicked() {
            if buying(self.share.format) {
                self.share.format = Format::Link;
            }
            self.share_open = true;
            self.share.deck_changed();
        }
        let buy = ui
            .add_enabled(has_commander, button("💳 Buy"))
            .on_hover_text("A list for TCGplayer, Card Kingdom or Mana Pool's mass entry")
            .on_disabled_hover_text("Pick a commander first");
        if buy.clicked() {
            if !buying(self.share.format) {
                self.share.format = Format::TcgPlayer;
            }
            self.share_open = true;
            self.share.deck_changed();
        }
    }

    /// What to do on this step, and its buttons.
    fn step_line(&mut self, ui: &mut egui::Ui, narrow: bool, go: &mut Option<Step>) {
        let step = self.guide.step;
        let next_button = |ui: &mut egui::Ui, go: &mut Option<Step>| {
            if let Some(next) = step.next() {
                let label = format!("Next: {} ›", next.label(narrow));
                if action(ui, &label, theme::step(next.number())).clicked() {
                    *go = Some(next);
                }
            }
        };
        match step {
            Step::Commander => {
                let pairing = self.commander.as_ref().and_then(crate::partner::pairing);
                let has_second = self.deck.as_ref().is_some_and(|d| d.partner.is_some());
                let ask = match (&pairing, has_second) {
                    (Some(p), false) => Some(format!(
                        "It can have a {} too: choose one {} (or skip it), then Next.",
                        p.noun(),
                        if narrow { "below" } else { "on the left" }
                    )),
                    _ => None,
                };
                let text = if let Some(ask) = &ask {
                    ask.as_str()
                } else if self.commander.is_some() {
                    "Pick another commander, or carry on with this one."
                } else if narrow {
                    "Choose colours, a theme or a name, then Find commanders and tap one (or pick a random one)."
                } else {
                    "Choose colours, a theme or a name on the left, then Find commanders and click one \
                     (or pick a random one)."
                };
                ui.label(text);
                if self.commander.is_some() {
                    next_button(ui, go);
                }
            }
            // Opens on the question itself: Building on a budget? Yes / No.
            // Top to bottom, not in the line's wrapping row: the controls are
            // several rows tall and Next was placed over the question (on a
            // phone, 2026-12-01).
            Step::Budget => {
                ui.vertical(|ui| {
                    self.budget_controls(ui);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let back = format!("‹ Previous: {}", Step::Commander.label(narrow));
                        if action(ui, &back, theme::step(Step::Commander.number())).clicked() {
                            *go = Some(Step::Commander);
                        }
                        next_button(ui, go);
                    });
                });
            }
            // The themes are on the page below: just where it stands, and
            // the way back and on.
            Step::Theme => {
                let theme = self.deck.as_ref().and_then(|d| d.theme.as_ref().map(|(n, _)| n.clone()));
                ui.label(match theme {
                    Some(t) => format!("Theme: {t}."),
                    None => "Theme: any (all of EDHREC's decks for this commander).".to_string(),
                });
                let back = format!("‹ Previous: {}", Step::Budget.label(narrow));
                if action(ui, &back, theme::step(Step::Budget.number())).clicked() {
                    *go = Some(Step::Budget);
                }
                next_button(ui, go);
            }
            Step::ManaBase => {
                let lands = self.deck.as_ref().map(|d| (d.land_count(), d.land_target()));
                ui.label("Set the land total and add dual lands, fetches and mana rocks.");
                if let Some((have, want)) = lands {
                    ui.label(RichText::new(format!("Lands {have} / {want}")).weak());
                }
                // (No "Open Mana base" here: the step's own button does it.)
                if !self.mana_open {
                    ui.label(RichText::new("Click Fix your mana base above to open it.").weak());
                }
                next_button(ui, go);
            }
            Step::Template => {
                ui.label(
                    "The Command Zone's template suggests cards for whatever is short (ramp, card draw, removal, \
                     wipes, your plan); Cards by type lists every suggestion with its synergy and price.",
                );
                if !self.template_open {
                    ui.label(RichText::new("Click Build your deck above to open it.").weak());
                }
                // Filling the deck automatically belongs here, with the
                // Template it fills from (it was on step 5 until 2026-12-01).
                let count = self.deck.as_ref().map_or(0, |d| d.count());
                if count < deck::DECK_SIZE {
                    ui.label(RichText::new(format!("{count} / {} cards.", deck::DECK_SIZE)).weak());
                    let auto = ui
                        .add(action_button("Complete deck automatically", theme::step(Step::Template.number())))
                        .on_hover_text("Opens Build your deck at the Template's Complete deck button, which fills the deck to 100");
                    if auto.clicked() {
                        self.template_open = true;
                        self.build_cards_pane = false;
                        self.guide.show_complete = true;
                    }
                    if narrow && ui.button("Add by hand").clicked() {
                        self.template_open = false;
                        self.pane = Pane::Cards;
                    }
                }
                // Full or not, the deck can be saved and linked from here;
                // with the page open its own top has both, so not twice.
                if !self.template_open {
                    let save = action(ui, "💾 Save your deck", theme::step(Step::Complete.number()))
                        .on_hover_text("Saves it, and gives a link that opens it anywhere");
                    if save.clicked() {
                        self.open_save();
                    }
                    let (game_changers, fast, pending) = self.game_changers();
                    crate::stats::game_changer_badge(ui, game_changers, fast, pending);
                }
                next_button(ui, go);
            }
            Step::Complete => {
                let count = self.deck.as_ref().map_or(0, |d| d.count());
                if count == deck::DECK_SIZE {
                    ui.colored_label(theme::good(), format!("✔ {count} / {} cards. Done!", deck::DECK_SIZE));
                } else if count > deck::DECK_SIZE {
                    ui.colored_label(
                        theme::error(),
                        format!("{count} / {} cards: take out {}.", deck::DECK_SIZE, count - deck::DECK_SIZE),
                    );
                } else {
                    ui.label(format!(
                        "{count} / {} cards: fill the rest in Build your deck, by hand or with Complete deck.",
                        deck::DECK_SIZE
                    ));
                    if action(ui, "‹ Build your deck", theme::step(Step::Template.number())).clicked() {
                        *go = Some(Step::Template);
                    }
                }
                let (game_changers, fast, pending) = self.game_changers();
                crate::stats::game_changer_badge(ui, game_changers, fast, pending);
                // The deck's own link, then everything to do with the deck.
                ui.end_row();
                self.deck_link(ui);
                ui.end_row();
                let stats = action(ui, "📊 Stats", theme::step(Step::Complete.number()))
                    .on_hover_text("Mana curve, average mana value, colours, Game Changers, salt");
                if stats.clicked() {
                    self.stats_open = true;
                }
                self.share_buy_buttons(ui, true, None);
            }
        }
    }

    /// Step 5's link to the deck. A member's deck is in their account, so it
    /// gets a public link by itself, the first time step 5 shows it (with
    /// a button to make it private again); anyone else is told signing up
    /// would do that.
    pub(crate) fn deck_link(&mut self, ui: &mut egui::Ui) {
        let Some(slug) = self.deck.as_ref().map(|d| d.slug()) else { return };
        let ctx = ui.ctx().clone();
        if !self.account.signed_in() {
            ui.label("To have a link to your deck made automatically, sign up (it's free).");
            let ready = self.account.me.is_some();
            if ui.add_enabled(ready, egui::Button::new("Sign up")).clicked() {
                self.account.mode = account::Mode::SignUp;
                self.account.message = None;
                self.account.welcome = false;
                self.account.sign_in_open = true;
            }
            return;
        }
        // The account's list says which decks have a link.
        let info = match &self.account.list {
            Some(Ok(list)) => list.iter().find(|d| d.slug == slug).map(|d| d.public_id.clone()),
            Some(Err(e)) => {
                ui.colored_label(theme::error(), format!("Couldn't reach your account: {e}"));
                if ui.button("Try again").clicked() {
                    self.refresh_my_decks(&ctx);
                }
                return;
            }
            None => {
                if !self.guide.listed {
                    self.refresh_my_decks(&ctx);
                }
                ui.spinner();
                ui.label("Getting your deck's link…");
                return;
            }
        };
        match info {
            // Not uploaded yet: the upload refreshes the list when it lands.
            None => {
                ui.spinner();
                ui.label("Saving your deck to your account…");
            }
            Some(Some(id)) => {
                let link = account::public_link(&id);
                ui.label("Your deck's link:");
                ui.hyperlink_to(RichText::new(&link).strong(), &link)
                    .on_hover_text("Anyone with it sees the deck as you change it");
                if ui.button("📋 Copy").clicked() {
                    ctx.copy_text(link);
                }
                if ui.small_button("Make private").on_hover_text("The link stops working").clicked() {
                    self.account_action(account::Action::Public { slug, on: false }, &ctx);
                }
            }
            Some(None) if self.guide.link_asked.as_deref() != Some(slug.as_str()) => {
                self.guide.link_asked = Some(slug.clone());
                self.account_action(account::Action::Public { slug, on: true }, &ctx);
                ui.spinner();
            }
            // Asked once already: made private, or it failed.
            Some(None) => {
                if let Some(note) = &self.account.list_note {
                    ui.label(RichText::new(note).weak());
                }
                if ui.button("🔗 Make a link to this deck").clicked() {
                    self.account_action(account::Action::Public { slug, on: true }, &ctx);
                }
            }
        }
    }
}

/// A filled button for the guide's line: what to do now.
fn action_button(text: &str, colour: egui::Color32) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).strong().color(egui::Color32::WHITE)).fill(colour).rounding(6.0)
}

impl App {
    /// Step 5, Finish: the page in place of Cards that work with it (James,
    /// 2026-12-03). How full the deck is, its Game Changers, its link, Share,
    /// Buy and Save, the four ways to look at it, and its stats on the page.
    pub(crate) fn finish_page(&mut self, ui: &mut egui::Ui) {
        let Some(name) = self.commander.as_ref().map(|c| c.name.clone()) else { return };
        let colour = theme::step(Step::Complete.number());
        ui.add(egui::Label::new(RichText::new(format!("Finish: {name}")).heading()).truncate());
        ui.separator();
        let count = self.deck.as_ref().map_or(0, |d| d.count());
        ui.horizontal_wrapped(|ui| {
            if count == deck::DECK_SIZE {
                ui.colored_label(theme::good(), format!("✔ {count} / {} cards. Done!", deck::DECK_SIZE));
            } else if count > deck::DECK_SIZE {
                ui.colored_label(theme::error(), format!("{count} / {} cards: take out {}.", deck::DECK_SIZE, count - deck::DECK_SIZE));
            } else {
                ui.label(format!("{count} / {} cards: fill the rest in Build your deck.", deck::DECK_SIZE));
                if action(ui, "‹ Build your deck", theme::step(Step::Template.number())).clicked() {
                    self.go_to_step(Step::Template, ui.ctx());
                }
            }
            let (game_changers, fast, pending) = self.game_changers();
            crate::stats::game_changer_badge(ui, game_changers, fast, pending);
            let rating = self.challenge_rating();
            if crate::challenge::badge(ui, self.challenge_state(), rating.as_ref()).is_some_and(|r| r.clicked()) {
                self.stats_open = true;
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| self.deck_link(ui));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            self.share_buy_buttons(ui, true, None);
            if action(ui, "💾 Save", colour).on_hover_text("Saves it, and gives a link that opens it anywhere").clicked() {
                self.open_save();
            }
        });
        ui.add_space(4.0);
        // The deck's four views: each opens Deck view in that layout.
        ui.horizontal_wrapped(|ui| {
            ui.label("See the deck:");
            for (v, label, hint) in [
                (crate::deckview::View::List, "List", "Grouped text, in columns"),
                (crate::deckview::View::Table, "Table", "One row per card with every detail"),
                (crate::deckview::View::Stacks, "Stacks", "Overlapping card pictures, a column per group"),
                (crate::deckview::View::Grid, "Grid", "Every card's picture"),
            ] {
                if ui.button(label).on_hover_text(hint).clicked() {
                    self.tab = crate::Tab::DeckView;
                    if self.view.view != v {
                        self.view.view = v;
                        self.view.save();
                    }
                }
            }
        });
        ui.separator();
        ui.heading("Stats");
        self.stats_inline(ui);
    }
}

/// How many themes step 3 shows before "Show all": a commander can have 70
/// and more, most of them a handful of decks.
const THEMES_SHOWN: usize = 18;

impl App {
    /// Step 3, Pick a theme: the commander's themes on EDHREC, most decks
    /// first. The one picked is saved with the deck, and from then on its
    /// suggestions (Cards that work with it, the Template's plan cards,
    /// Complete deck) come from EDHREC's decks of that theme (James,
    /// 2026-12-04: "make sure they align with the theme chosen").
    ///
    /// Beside the themes, a scrollable side note on the commander, and its
    /// partner or Background if it has one: each card and Scryfall's rulings,
    /// where corrections to its wording are explained (James, 2026-12-10). On
    /// a phone it's a fold above the themes instead.
    pub(crate) fn theme_page(&mut self, ui: &mut egui::Ui) {
        let Some(cmd) = self.commander.clone() else { return };
        let partner = self.deck.as_ref().and_then(|d| d.partner.clone());
        self.load_note(&cmd.id, false, ui.ctx());
        if let Some(p) = &partner {
            self.load_note(&p.id, true, ui.ctx());
        }
        theme::card_text(ui);
        ui.add(egui::Label::new(RichText::new(format!("Pick a theme: {}", cmd.name)).heading()).truncate());
        ui.separator();
        if is_narrow(ui.ctx()) {
            let fold = if partner.is_some() { "📜 The commanders' cards and rulings" } else { "📜 The commander's card and rulings" };
            egui::CollapsingHeader::new(RichText::new(fold).strong()).id_salt("theme-note-fold").show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("theme-note-narrow").max_height(380.0).show(ui, |ui| {
                    let w = ui.available_width();
                    self.commanders_note(ui, &cmd, partner.as_ref(), w);
                });
            });
            ui.add_space(4.0);
            self.theme_choices(ui, &cmd);
            return;
        }
        let side = (ui.available_width() * 0.36).clamp(260.0, 360.0);
        let height = ui.available_height();
        let down = egui::Layout::top_down(egui::Align::Min);
        ui.horizontal_top(|ui| {
            // The separator's own width plus the gap on each side of it.
            let gaps = ui.spacing().item_spacing.x * 2.0 + 6.0;
            let left = (ui.available_width() - side - gaps).max(200.0);
            ui.allocate_ui_with_layout(egui::vec2(left, height), down, |ui| {
                ui.set_width(left);
                self.theme_choices(ui, &cmd);
            });
            ui.separator();
            ui.allocate_ui_with_layout(egui::vec2(side, height), down, |ui| {
                ui.set_width(side);
                egui::ScrollArea::vertical().id_salt("theme-note").auto_shrink([false, false]).show(ui, |ui| {
                    self.commanders_note(ui, &cmd, partner.as_ref(), side - 14.0);
                });
            });
        });
    }

    /// Asks Scryfall, once per card, for its rulings and (`whole_card`: a
    /// partner, which the deck keeps only in outline) the card itself.
    fn load_note(&mut self, id: &str, whole_card: bool, ctx: &egui::Context) {
        if id.is_empty() || self.card_notes.contains_key(id) {
            return;
        }
        self.card_notes.insert(id.to_string(), crate::CardNote::default());
        let (id, tx, ctx) = (id.to_string(), self.tx.clone(), ctx.clone());
        crate::net::spawn(async move {
            if whole_card {
                let result = crate::scryfall::card(&id).await;
                let _ = tx.send(crate::Msg::NoteCard { id: id.clone(), result });
            }
            let result = crate::scryfall::rulings(&id).await;
            let _ = tx.send(crate::Msg::Rulings { id, result });
            ctx.request_repaint();
        });
    }

    /// The commander's note, then its partner's or Background's under a heading.
    fn commanders_note(&self, ui: &mut egui::Ui, cmd: &crate::scryfall::Card, partner: Option<&deck::Partner>, width: f32) {
        self.card_note(ui, cmd, width);
        let Some(p) = partner else { return };
        ui.add_space(8.0);
        ui.separator();
        ui.label(RichText::new(crate::partner::role(p.type_line.as_deref())).strong().size(18.0).color(theme::step(Step::Theme.number())));
        match self.card_notes.get(&p.id).and_then(|n| n.card.as_ref()) {
            Some(Ok(Some(card))) => self.card_note(ui, card, width),
            Some(Ok(None)) | Some(Err(_)) => {
                // Scryfall didn't give the card: what the deck knows of it.
                ui.label(RichText::new(&p.name).strong().size(16.0));
                if let Some(t) = &p.type_line {
                    ui.label(RichText::new(t).weak());
                }
                if let Some(Err(e)) = self.card_notes.get(&p.id).and_then(|n| n.card.as_ref()) {
                    ui.colored_label(theme::error(), format!("Couldn't get its card: {e}"));
                }
            }
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("Getting {} from Scryfall…", p.name));
                });
            }
        }
    }

    /// One card in the side note: picture, cost, type and rules text, then
    /// each ruling with its date and who wrote it.
    fn card_note(&self, ui: &mut egui::Ui, card: &crate::scryfall::Card, width: f32) {
        ui.add(egui::Image::new(card.image_url()).max_width(width.min(300.0)).rounding(10.0));
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&card.name).strong().size(16.0));
            let cost = card.mana_cost();
            if !cost.is_empty() {
                ui.label(RichText::new(cost).weak());
            }
        });
        if let Some(t) = &card.type_line {
            ui.label(RichText::new(t).weak());
        }
        ui.add_space(4.0);
        ui.label(card.rules_text());
        ui.add_space(6.0);
        ui.separator();
        ui.label(RichText::new("Rulings").strong().size(16.0));
        match self.card_notes.get(&card.id).and_then(|n| n.rulings.as_ref()) {
            Some(Ok(rulings)) => {
                if rulings.is_empty() {
                    ui.label(RichText::new("Scryfall has no rulings for this card.").weak());
                }
                for r in rulings {
                    let who = match r.source.as_str() {
                        "wotc" => "Wizards of the Coast",
                        "scryfall" => "Scryfall note",
                        other => other,
                    };
                    ui.label(RichText::new(format!("{}  ·  {who}", r.published_at)).weak().small());
                    ui.label(&r.comment);
                    ui.add_space(6.0);
                }
            }
            Some(Err(e)) => {
                ui.colored_label(theme::error(), format!("Couldn't get its rulings: {e}"));
            }
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Getting its rulings from Scryfall…");
                });
            }
        }
        if !card.set.is_empty() {
            ui.add_space(4.0);
            ui.hyperlink_to("See it on Scryfall", format!("https://scryfall.com/card/{}/{}", card.set, card.collector_number));
        }
    }

    /// The theme buttons: Any theme, the most played themes, Show all.
    fn theme_choices(&mut self, ui: &mut egui::Ui, cmd: &crate::scryfall::Card) {
        ui.label(
            "EDHREC sorts this commander's decks by what they're built around. Pick a theme and the cards \
             suggested from here on come from decks of that theme. Any theme uses all of them.",
        );
        ui.add_space(6.0);
        let current = self.deck.as_ref().and_then(|d| d.theme.clone());
        let loading = matches!(self.suggestions, crate::SuggestState::Loading);
        let mut chosen: Option<Option<(String, String)>> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if loading && self.commander_themes.0 != cmd.id {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Loading this commander's themes from EDHREC…");
                });
                return;
            }
            let themes = if self.commander_themes.0 == cmd.id { self.commander_themes.1.as_slice() } else { &[] };
            if themes.is_empty() {
                ui.label(RichText::new("EDHREC has no themes for this commander, so its suggestions come from every deck.").weak());
                return;
            }
            let colour = theme::step(Step::Theme.number());
            // A big button per theme: filled when it's the deck's.
            let pick = |ui: &mut egui::Ui, on: bool, text: String| {
                let label = if on { RichText::new(format!("✔ {text}")).strong().color(egui::Color32::WHITE) } else { RichText::new(text) };
                let mut b = egui::Button::new(label).rounding(6.0).min_size(egui::vec2(0.0, 34.0));
                b = if on { b.fill(colour) } else { b.stroke(egui::Stroke::new(1.0_f32, colour)) };
                ui.add(b)
            };
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                if pick(ui, current.is_none(), "Any theme".into()).on_hover_text("Every deck EDHREC has for this commander").clicked() {
                    chosen = Some(None);
                }
                let shown = if self.all_themes { themes.len() } else { THEMES_SHOWN.min(themes.len()) };
                for t in &themes[..shown] {
                    let on = current.as_ref().is_some_and(|(_, s)| *s == t.slug);
                    let plural = if t.decks == 1 { "deck" } else { "decks" };
                    if pick(ui, on, format!("{}  ·  {} {plural}", t.name, t.decks)).clicked() {
                        chosen = Some(Some((t.name.clone(), t.slug.clone())));
                    }
                }
            });
            if themes.len() > THEMES_SHOWN {
                ui.add_space(6.0);
                let text = if self.all_themes { "Show fewer".to_string() } else { format!("Show all {} themes", themes.len()) };
                if ui.button(text).clicked() {
                    self.all_themes = !self.all_themes;
                }
            }
            // A theme picked from beyond the first few stays visible.
            if let Some((name, slug)) = &current {
                if !self.all_themes && !themes[..THEMES_SHOWN.min(themes.len())].iter().any(|t| &t.slug == slug) {
                    ui.label(RichText::new(format!("This deck's theme: {name}")).strong());
                }
            }
            ui.add_space(8.0);
            if loading {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Loading suggestions for this theme…");
                });
            }
        });
        if let Some(t) = chosen {
            self.set_deck_theme(t, ui.ctx());
        }
    }
}

fn action(ui: &mut egui::Ui, text: &str, colour: egui::Color32) -> egui::Response {
    ui.add(action_button(text, colour))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws the Pick a theme page with its side note, with and without a
    /// Background, on a phone and a wide screen: nothing may run off the side.
    /// One App for all four: each `App::new` fetches EDHREC's themes, and
    /// more of those at once crowd `net::tests::throttle_spaces_each_queue`.
    #[test]
    fn theme_page_side_note_fits() {
        let ctx = egui::Context::default();
        let cmd: crate::scryfall::Card = serde_json::from_value(serde_json::json!({
            "id": "c1", "name": "Atraxa, Praetors' Voice", "mana_cost": "{G}{W}{U}{B}",
            "type_line": "Legendary Creature — Phyrexian Angel Horror",
            "oracle_text": "Flying, vigilance, deathtouch, lifelink\nAt the beginning of your end step, proliferate.",
            "set": "c16", "collector_number": "28"
        }))
        .unwrap();
        let bg: crate::scryfall::Card = serde_json::from_value(serde_json::json!({
            "id": "p1", "name": "Raised by Giants, Long-Named Background For Width", "mana_cost": "{5}{G}",
            "type_line": "Legendary Enchantment — Background",
            "oracle_text": "Commander creatures you own have base power and toughness 10/10 and are Giants in addition to their other types.",
            "set": "clb", "collector_number": "250"
        }))
        .unwrap();
        let long = "You don't have to choose every permanent or player that has a counter, only the ones you want to add another counter to. ".repeat(3);
        let r = |s: &str| crate::scryfall::Ruling { source: s.into(), published_at: "2023-02-04".into(), comment: long.clone() };
        let mut app: Option<App> = None;
        for with_partner in [false, true] {
            for width in [360.0, 1280.0] {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 800.0))),
                    ..Default::default()
                };
                let mut used = 0.0;
                for _ in 0..4 {
                    let _ = ctx.run(input.clone(), |ctx| {
                        let a = app.get_or_insert_with(|| {
                            let mut a = App::new(ctx);
                            a.commander = Some(cmd.clone());
                            a.commander_themes = (
                                "c1".into(),
                                (0..12).map(|i| crate::edhrec::Theme { name: format!("Plus-One Counters {i}"), slug: format!("t{i}"), decks: 1200 }).collect(),
                            );
                            a.card_notes.insert("c1".into(), crate::CardNote { card: None, rulings: Some(Ok(vec![r("wotc"), r("scryfall")])) });
                            a.card_notes.insert("p1".into(), crate::CardNote { card: Some(Ok(Some(bg.clone()))), rulings: Some(Ok(vec![r("wotc")])) });
                            a
                        });
                        a.deck = with_partner.then(|| {
                            let mut d = deck::Deck::default();
                            d.partner = Some(deck::Partner::from_card(&bg));
                            d
                        });
                        egui::CentralPanel::default().show(ctx, |ui| a.theme_page(ui));
                        used = ctx.used_rect().width();
                    });
                }
                assert!(used <= width + 0.5, "Pick a theme (partner: {with_partner}) drew {used} px wide on a {width} px screen");
            }
        }
    }

    /// Hits Scryfall: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_rulings() {
        // Atraxa, Praetors' Voice (C16): proliferate rulings from Wizards.
        let r = crate::scryfall::block(crate::scryfall::rulings("d0d33d52-3d28-4635-b985-51e126289259")).unwrap();
        assert!(r.iter().any(|x| x.source == "wotc" && x.comment.contains("proliferate")), "{r:?}");
        assert!(r.iter().all(|x| x.published_at.len() == 10), "{r:?}");
    }

    /// Lays out the budget step's shape headless at a phone's width, the old
    /// way (in the line's wrapping row, Next after `end_row`) or the new way
    /// (one vertical block). Returns (question's bottom, Next's top).
    fn budget_step(stacked: bool) -> (f32, f32) {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 800.0))),
            ..Default::default()
        };
        let mut out = (0.0, 0.0);
        // Twice: egui settles some sizes on the second frame.
        for _ in 0..2 {
            let _ = ctx.run(input.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let controls = |ui: &mut egui::Ui| {
                            let q = ui
                                .vertical(|ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new("Building on a budget?").size(16.0).strong());
                                        ui.add(egui::Button::new(RichText::new("Yes").size(16.0)));
                                        ui.add(egui::Button::new(RichText::new("No").size(16.0)));
                                    })
                                    .response
                                })
                                .inner;
                            ui.horizontal_wrapped(|_| {});
                            q.rect.bottom()
                        };
                        if stacked {
                            ui.vertical(|ui| {
                                let bottom = controls(ui);
                                ui.add_space(4.0);
                                let next = action(ui, "Next: Mana ›", egui::Color32::DARK_BLUE);
                                out = (bottom, next.rect.top());
                            });
                        } else {
                            let bottom = controls(ui);
                            ui.end_row();
                            let next = action(ui, "Next: Mana ›", egui::Color32::DARK_BLUE);
                            out = (bottom, next.rect.top());
                        }
                    });
                });
            });
        }
        out
    }

    /// Step 3 on a phone: the six steps and the page of themes (42 of them,
    /// some long) all fit the screen's width.
    #[test]
    fn theme_step_fits_a_phone() {
        let ctx = egui::Context::default();
        let width = 360.0;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 800.0))),
            ..Default::default()
        };
        let card: crate::scryfall::Card = serde_json::from_value(serde_json::json!({
            "id": "test-konrad", "name": "Syr Konrad, the Grim", "type_line": "Legendary Creature — Human Knight",
            "color_identity": ["B"]
        }))
        .unwrap();
        let theme = |name: &str, slug: &str, decks| crate::edhrec::Theme { name: name.into(), slug: slug.into(), decks };
        let mut app = None;
        let mut used = 0.0;
        for _ in 0..3 {
            let _ = ctx.run(input.clone(), |ctx| {
                let app = app.get_or_insert_with(|| {
                    let mut a = App::new(ctx);
                    a.deck = Some(crate::deck::Deck::new(&card.id, &card.name));
                    a.commander = Some(card.clone());
                    a.suggestions = crate::SuggestState::Idle;
                    let mut themes = vec![theme("Mill", "mill", 440), theme("Self-Mill", "self-mill", 194)];
                    themes.extend((0..40).map(|i| theme(&format!("Long theme name number {i}"), &format!("t{i}"), 3)));
                    a.commander_themes = (card.id.clone(), themes);
                    a.guide.step = Step::Theme;
                    a
                });
                app.guide_bar(ctx);
                egui::CentralPanel::default().show(ctx, |ui| app.theme_page(ui));
                used = ctx.used_rect().width();
            });
        }
        assert!(used <= width + 0.5, "drew {used} px wide on a {width} px screen");
        assert_eq!(app.unwrap().guide.step, Step::Theme, "the bar stays on step 3");
    }

    #[test]
    fn budget_step_next_is_below_the_question() {
        let (bottom, top) = budget_step(false);
        println!("old: question ends {bottom}, Next starts {top}");
        let (bottom, top) = budget_step(true);
        println!("new: question ends {bottom}, Next starts {top}");
        assert!(top >= bottom, "Next ({top}) overlaps the question (ends {bottom})");
    }
}
