//! The guided view: four steps across the top of the Deck builder, with a
//! line saying what to do now and a button that does it.
//!
//! 1. Pick a commander (the panel on the left).
//! 2. Fix the mana base (the Mana base window).
//! 3. Building the Deck (the Template, and every suggested card by type).
//! 4. Complete the deck: by hand from "Cards that work with it", or
//!    automatically with the Template's Complete deck.
//!
//! The steps are a guide, not a gate: any step can be clicked at any time
//! (once there's a commander), and the menu bar's buttons still work.

use eframe::egui::{self, RichText};

use crate::{deck, is_narrow, theme, App, Pane};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Commander,
    ManaBase,
    Template,
    Complete,
}

impl Step {
    const ALL: [Step; 4] = [Step::Commander, Step::ManaBase, Step::Template, Step::Complete];

    fn number(self) -> usize {
        Step::ALL.iter().position(|s| *s == self).unwrap_or(0) + 1
    }

    fn label(self, narrow: bool) -> &'static str {
        match (self, narrow) {
            (Step::Commander, false) => "Pick a commander",
            (Step::ManaBase, false) => "Fix the mana base",
            (Step::Template, false) => "Building the Deck",
            (Step::Complete, false) => "Complete the deck",
            (Step::Commander, true) => "Commander",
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
    /// The Mana base and Template windows have been opened for this commander.
    seen_mana: bool,
    seen_template: bool,
    /// Last frame's window states, to notice one being closed.
    mana_was_open: bool,
    template_was_open: bool,
    /// Step 4's "Complete automatically": scroll the Template window to its
    /// Complete deck button (cleared once it has).
    pub show_complete: bool,
}

impl Guide {
    pub fn new() -> Self {
        Guide {
            step: Step::Commander,
            seen_mana: false,
            seen_template: false,
            mana_was_open: false,
            template_was_open: false,
            show_complete: false,
        }
    }
}

impl App {
    /// A different commander was chosen: on to the mana base, or straight to
    /// the last step if its deck is already full.
    pub(crate) fn guide_new_commander(&mut self) {
        let full = self.deck.as_ref().is_some_and(|d| d.count() >= deck::DECK_SIZE);
        let g = &mut self.guide;
        g.seen_mana = false;
        g.seen_template = false;
        g.show_complete = false;
        g.step = if full { Step::Complete } else { Step::ManaBase };
    }

    /// After the windows are drawn: closing the window of the step you're on
    /// moves the guide to the next step.
    pub(crate) fn guide_after_windows(&mut self) {
        let g = &mut self.guide;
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
            Step::ManaBase => self.guide.seen_mana,
            Step::Template => self.guide.seen_template,
            Step::Complete => self.deck.as_ref().is_some_and(|d| d.count() == deck::DECK_SIZE),
        }
    }

    /// Goes to a step, opening what it's about.
    fn go_to_step(&mut self, step: Step, ctx: &egui::Context) {
        self.guide.step = step;
        match step {
            Step::Commander => self.pane = Pane::Commanders,
            Step::ManaBase => self.open_mana_base(ctx),
            Step::Template => self.template_open = true,
            Step::Complete => self.pane = Pane::Cards,
        }
    }

    /// The step bar, under the menu bar (Deck builder only).
    pub(crate) fn guide_bar(&mut self, ctx: &egui::Context) {
        let narrow = is_narrow(ctx);
        let has_commander = self.commander.is_some();
        if !has_commander {
            self.guide.step = Step::Commander;
        }
        let mut go = None;
        egui::TopBottomPanel::top("steps").show(ctx, |ui| {
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                for (i, step) in Step::ALL.into_iter().enumerate() {
                    if i > 0 {
                        ui.label(RichText::new("›").weak());
                    }
                    let current = self.guide.step == step;
                    let done = self.step_done(step);
                    let mark = if done && !current { "✓ " } else { "" };
                    let mut text = RichText::new(format!("{mark}{} {}", step.number(), step.label(narrow)));
                    if current {
                        text = text.strong();
                    } else if done {
                        text = text.color(theme::good());
                    }
                    let enabled = step == Step::Commander || has_commander;
                    let chip = ui
                        .add_enabled(enabled, egui::SelectableLabel::new(current, text))
                        .on_disabled_hover_text("Pick a commander first");
                    if chip.clicked() {
                        go = Some(step);
                    }
                }
            });
            ui.horizontal_wrapped(|ui| self.step_line(ui, narrow, &mut go));
            ui.add_space(2.0);
        });
        if let Some(step) = go {
            self.go_to_step(step, ctx);
        }
    }

    /// What to do on this step, and its buttons.
    fn step_line(&mut self, ui: &mut egui::Ui, narrow: bool, go: &mut Option<Step>) {
        let step = self.guide.step;
        let next_button = |ui: &mut egui::Ui, go: &mut Option<Step>| {
            if let Some(next) = step.next() {
                let label = format!("Next: {} ›", next.label(narrow));
                if ui.button(label).clicked() {
                    *go = Some(next);
                }
            }
        };
        match step {
            Step::Commander => {
                let text = if self.commander.is_some() {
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
            Step::ManaBase => {
                let lands = self.deck.as_ref().map(|d| (d.land_count(), d.land_target()));
                ui.label("Set the land total and add dual lands, fetches and mana rocks.");
                if let Some((have, want)) = lands {
                    ui.label(RichText::new(format!("Lands {have} / {want}")).weak());
                }
                if ui.button(RichText::new("Open Mana base").strong()).clicked() {
                    *go = Some(Step::ManaBase);
                }
                next_button(ui, go);
            }
            Step::Template => {
                ui.label(
                    "The Command Zone's template suggests cards for whatever is short (ramp, card draw, removal, \
                     wipes, your plan); Cards by type lists every suggestion with its synergy and price.",
                );
                if ui.button(RichText::new("Open Building the Deck").strong()).clicked() {
                    *go = Some(Step::Template);
                }
                next_button(ui, go);
            }
            Step::Complete => {
                let count = self.deck.as_ref().map_or(0, |d| d.count());
                if count == deck::DECK_SIZE {
                    ui.colored_label(theme::good(), format!("✓ {count} / {} cards. Done!", deck::DECK_SIZE));
                    ui.label("Look it over in Deck view, check Stats, or Share it.");
                    if ui.button("Share…").clicked() {
                        self.share_open = true;
                        self.share.deck_changed();
                    }
                } else if count > deck::DECK_SIZE {
                    ui.colored_label(
                        theme::error(),
                        format!("{count} / {} cards: take out {}.", deck::DECK_SIZE, count - deck::DECK_SIZE),
                    );
                } else {
                    ui.label(format!(
                        "{count} / {} cards. Add cards by hand with + (under Cards that work with it, \
                         or Cards by type), or let Complete deck fill the rest.",
                        deck::DECK_SIZE
                    ));
                    if narrow && ui.button("Add by hand").clicked() {
                        self.pane = Pane::Cards;
                    }
                    let auto = ui
                        .button(RichText::new("Complete automatically").strong())
                        .on_hover_text("Opens Building the Deck at the Template's Complete deck button, which fills the deck to 100");
                    if auto.clicked() {
                        self.template_open = true;
                        self.build_cards_pane = false;
                        self.guide.show_complete = true;
                    }
                }
            }
        }
    }
}
