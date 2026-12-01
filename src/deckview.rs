//! The Deck view tab: the whole deck, full width, shown the ways the big deck
//! sites do it, mixed together:
//! - List: text grouped with a price beside each card (MTGGoldfish).
//! - Table: one row per card with sortable columns (Moxfield's table).
//! - Stacks: overlapping card images in a column per group (Moxfield's visual
//!   stacks, Archidekt's stacks).
//! - Grid: every card image, grouped (Moxfield's visual spoiler, Archidekt's grid).
//!
//! Group by type, mana value, colour or template category (Archidekt-style
//! categories); sort by name, mana value or price. Right-click any card to
//! pick its version or remove it.

use crate::template::Category;
use eframe::egui::{self, Color32, RichText};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum View {
    List,
    Table,
    Stacks,
    Grid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GroupBy {
    Type,
    ManaValue,
    Colour,
    Category,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortBy {
    Name,
    ManaValue,
    Price,
}

/// Remembered between runs (key `deck-view.json`, see `storage`).
/// A setting missing from the file (or a file that can't be read) falls back
/// to the default, so an older or damaged file never stops the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub view: View,
    pub group: GroupBy,
    pub sort: SortBy,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { view: View::List, group: GroupBy::Type, sort: SortBy::Name }
    }
}

const SETTINGS_FILE: &str = "deck-view.json";

impl Settings {
    pub fn load() -> Self {
        crate::storage::read(SETTINGS_FILE).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Best effort: if it can't be written, the choice just isn't remembered.
    pub fn save(&self) {
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            let _ = crate::storage::write(SETTINGS_FILE, &json);
        }
    }
}

/// One line of the deck, ready to show.
pub struct Row {
    pub name: String,
    pub qty: u32,
    /// How many its rules allow (`deck::ANY`: no limit). Above 1, the
    /// right-click menu offers one more and one fewer.
    pub max_copies: u32,
    pub image: String,
    pub type_line: String,
    pub mana_cost: String,
    pub cmc: f32,
    pub is_land: bool,
    pub is_commander: bool,
    /// Basics aren't individual cards: no version window, removed via Mana base.
    pub is_basic: bool,
    pub price: Option<f32>,
    pub printing: String,
    pub finish: String,
    pub game_changer: bool,
    pub salt: Option<f32>,
    /// The template category it counts under first (a card can fit two; the
    /// view shows it once).
    pub category: Option<Category>,
}

pub enum Edit {
    Remove(String),
    PickVersion(String),
    /// One more (+1) or fewer (-1) of a card that allows several.
    Copies(String, i32),
    /// The Stats button beside the deck's count and price.
    OpenStats,
}

/// The group a row falls in, and a key that puts the groups in order.
fn group_of(r: &Row, by: GroupBy) -> (u32, String) {
    if r.is_commander {
        return (0, "Commander".into());
    }
    match by {
        GroupBy::None => (1, "Deck".into()),
        GroupBy::Type => {
            let g = crate::deck::group_for(&r.type_line);
            let i = crate::deck::GROUPS.iter().position(|x| *x == g).unwrap_or(99) as u32;
            (1 + i, g.into())
        }
        GroupBy::ManaValue if r.is_land => (100, "Lands".into()),
        GroupBy::ManaValue => {
            let mv = r.cmc.floor() as u32;
            if mv >= 7 {
                (8, "Mana value 7+".into())
            } else {
                (1 + mv, format!("Mana value {mv}"))
            }
        }
        GroupBy::Colour if r.is_land => (100, "Lands".into()),
        GroupBy::Colour => {
            let colours: Vec<&str> = ["W", "U", "B", "R", "G"]
                .into_iter()
                .filter(|c| r.mana_cost.contains(&format!("{{{c}")) || r.mana_cost.contains(&format!("/{c}}}")))
                .collect();
            match colours.as_slice() {
                [] => (7, "Colourless".into()),
                [c] => {
                    let i = ["W", "U", "B", "R", "G"].iter().position(|x| x == c).unwrap_or(0) as u32;
                    let name = ["White", "Blue", "Black", "Red", "Green"][i as usize];
                    (1 + i, name.into())
                }
                _ => (6, "Multicolour".into()),
            }
        }
        GroupBy::Category => match (r.is_land, r.category) {
            (true, _) => (100, "Lands".into()),
            (false, Some(c)) => {
                let i = Category::ALL.iter().position(|x| *x == c).unwrap_or(0) as u32;
                (1 + i, c.label().into())
            }
            (false, None) => (99, "Not sorted yet".into()),
        },
    }
}

/// Rows grouped and sorted as asked: (group title, rows).
pub fn arrange(rows: &[Row], group: GroupBy, sort: SortBy) -> Vec<(String, Vec<&Row>)> {
    let mut groups: Vec<((u32, String), Vec<&Row>)> = Vec::new();
    for r in rows {
        let key = group_of(r, group);
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, list)) => list.push(r),
            None => groups.push((key, vec![r])),
        }
    }
    groups.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, list) in &mut groups {
        list.sort_by(|a, b| match sort {
            SortBy::Name => a.name.cmp(&b.name),
            SortBy::ManaValue => a.cmc.total_cmp(&b.cmc).then(a.name.cmp(&b.name)),
            SortBy::Price => b.price.unwrap_or(0.0).total_cmp(&a.price.unwrap_or(0.0)).then(a.name.cmp(&b.name)),
        });
    }
    groups.into_iter().map(|((_, title), list)| (title, list)).collect()
}

fn money(p: Option<f32>, qty: u32) -> String {
    match p {
        Some(usd) => format!("${:.2}", usd * qty as f32),
        None => String::new(),
    }
}

pub fn show(ui: &mut egui::Ui, settings: &mut Settings, rows: &[Row], store: &str) -> Vec<Edit> {
    let mut edits = Vec::new();
    // List / Table / Stacks / Grid are chosen in the menu bar at the top.
    ui.horizontal_wrapped(|ui| {
        ui.label("Group by:");
        egui::ComboBox::from_id_salt("group-by")
            .selected_text(match settings.group {
                GroupBy::Type => "Type",
                GroupBy::ManaValue => "Mana value",
                GroupBy::Colour => "Colour",
                GroupBy::Category => "Template category",
                GroupBy::None => "None",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut settings.group, GroupBy::Type, "Type");
                ui.selectable_value(&mut settings.group, GroupBy::ManaValue, "Mana value");
                ui.selectable_value(&mut settings.group, GroupBy::Colour, "Colour");
                ui.selectable_value(&mut settings.group, GroupBy::Category, "Template category");
                ui.selectable_value(&mut settings.group, GroupBy::None, "None");
            });
        ui.label("Sort by:");
        egui::ComboBox::from_id_salt("sort-by")
            .selected_text(match settings.sort {
                SortBy::Name => "Name",
                SortBy::ManaValue => "Mana value",
                SortBy::Price => "Price",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut settings.sort, SortBy::Name, "Name");
                ui.selectable_value(&mut settings.sort, SortBy::ManaValue, "Mana value");
                ui.selectable_value(&mut settings.sort, SortBy::Price, "Price (high to low)");
            });
        ui.separator();
        let count: u32 = rows.iter().map(|r| r.qty).sum();
        let total: f32 = rows.iter().filter_map(|r| r.price.map(|p| p * r.qty as f32)).sum();
        ui.label(RichText::new(format!("{count} cards · ${total:.2} at {store}")).strong());
        if ui.button("📊 Stats").on_hover_text("Mana curve, average mana value, colours, Game Changers, salt").clicked() {
            edits.push(Edit::OpenStats);
        }
    });
    ui.separator();

    let groups = arrange(rows, settings.group, settings.sort);
    egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| match settings.view {
        View::List => list(ui, &groups, &mut edits),
        View::Table => table(ui, &groups, &mut edits),
        View::Stacks => stacks(ui, &groups, &mut edits),
        View::Grid => grid(ui, &groups, &mut edits),
    });
    edits
}

/// Right-click menu for a card, plus its picture on hover.
fn card_actions(resp: egui::Response, r: &Row, edits: &mut Vec<Edit>) {
    if r.is_commander || r.is_basic {
        return;
    }
    resp.context_menu(|ui| {
        if ui.button("Pick version and foil…").clicked() {
            edits.push(Edit::PickVersion(r.name.clone()));
            ui.close_menu();
        }
        if r.max_copies > 1 {
            // Left open, so several clicks add several.
            if ui.add_enabled(r.qty < r.max_copies, egui::Button::new("One more copy")).clicked() {
                edits.push(Edit::Copies(r.name.clone(), 1));
            }
            if ui.add_enabled(r.qty > 1, egui::Button::new("One fewer copy")).clicked() {
                edits.push(Edit::Copies(r.name.clone(), -1));
            }
        }
        if ui.button(if r.qty > 1 { "Remove all copies" } else { "Remove from deck" }).clicked() {
            edits.push(Edit::Remove(r.name.clone()));
            ui.close_menu();
        }
    });
}

fn name_label(ui: &mut egui::Ui, r: &Row, edits: &mut Vec<Edit>) {
    let image = r.image.clone();
    let mut text = RichText::new(&r.name);
    if r.is_commander {
        text = text.strong();
    }
    let resp = ui.add(egui::Label::new(text).sense(egui::Sense::click())).on_hover_ui(move |ui| {
        ui.add(egui::Image::new(image.as_str()).max_width(240.0));
    });
    card_actions(resp, r, edits);
}

fn group_title(ui: &mut egui::Ui, title: &str, list: &[&Row]) {
    let n: u32 = list.iter().map(|r| r.qty).sum();
    let total: f32 = list.iter().filter_map(|r| r.price.map(|p| p * r.qty as f32)).sum();
    ui.horizontal(|ui| {
        ui.strong(format!("{title} ({n})"));
        if total > 0.0 {
            ui.label(RichText::new(format!("${total:.2}")).weak());
        }
    });
}

fn gc_tag(ui: &mut egui::Ui, r: &Row) {
    if r.game_changer {
        ui.label(RichText::new("GC").small().strong().color(crate::theme::warn()))
            .on_hover_text("Game Changer");
    }
}

fn list(ui: &mut egui::Ui, groups: &[(String, Vec<&Row>)], edits: &mut Vec<Edit>) {
    // Groups flow into as many columns as fit, like a printed decklist.
    let cols = ((ui.available_width() / 330.0).floor() as usize).clamp(1, 4);
    ui.columns(cols, |columns| {
        for (i, (title, rows)) in groups.iter().enumerate() {
            let ui = &mut columns[i % cols];
            group_title(ui, title, rows);
            egui::Grid::new(("list", title)).num_columns(4).spacing([8.0, 2.0]).show(ui, |ui| {
                for r in rows {
                    ui.label(r.qty.to_string());
                    ui.horizontal(|ui| {
                        name_label(ui, r, edits);
                        gc_tag(ui, r);
                    });
                    ui.label(RichText::new(&r.mana_cost).weak().small());
                    ui.label(money(r.price, r.qty));
                    ui.end_row();
                }
            });
            ui.add_space(10.0);
        }
    });
}

fn table(ui: &mut egui::Ui, groups: &[(String, Vec<&Row>)], edits: &mut Vec<Edit>) {
    egui::Grid::new("deck-table").striped(true).num_columns(10).spacing([14.0, 4.0]).show(ui, |ui| {
        for h in ["Qty", "Name", "Type", "Cost", "MV", "Version", "Finish", "Price", "Salt", ""] {
            ui.strong(h);
        }
        ui.end_row();
        for (title, rows) in groups {
            ui.label("");
            ui.label(RichText::new(title).strong().underline());
            ui.end_row();
            for r in rows {
                ui.label(r.qty.to_string());
                name_label(ui, r, edits);
                ui.label(RichText::new(&r.type_line).weak());
                ui.label(&r.mana_cost);
                ui.label(if r.is_land { String::new() } else { format!("{}", r.cmc) });
                ui.label(&r.printing);
                ui.label(&r.finish);
                ui.label(money(r.price, r.qty));
                ui.label(r.salt.map(|s| format!("{s:.2}")).unwrap_or_default());
                gc_tag(ui, r);
                ui.end_row();
            }
        }
    });
}

const CARD_W: f32 = 146.0;
const CARD_H: f32 = 204.0;
/// How much of each card shows above the next one in a stack: the name bar.
const PEEK: f32 = 26.0;

fn stacks(ui: &mut egui::Ui, groups: &[(String, Vec<&Row>)], edits: &mut Vec<Edit>) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(16.0, 16.0);
        for (title, rows) in groups {
            ui.vertical(|ui| {
                ui.set_width(CARD_W);
                group_title(ui, title, rows);
                let h = CARD_H + PEEK * (rows.len().saturating_sub(1)) as f32;
                let (rect, _) = ui.allocate_exact_size(egui::vec2(CARD_W, h), egui::Sense::hover());
                // The card under the pointer is the lowest one whose top it's below.
                let hovered = ui.ctx().pointer_hover_pos().filter(|p| rect.contains(*p)).map(|p| {
                    (((p.y - rect.top()) / PEEK).floor() as usize).min(rows.len().saturating_sub(1))
                });
                for (i, r) in rows.iter().enumerate() {
                    let top = rect.top() + PEEK * i as f32;
                    let card = egui::Rect::from_min_size(egui::pos2(rect.left(), top), egui::vec2(CARD_W, CARD_H));
                    egui::Image::new(r.image.as_str()).rounding(6.0).paint_at(ui, card);
                    if r.qty > 1 {
                        badge(ui, card, &format!("×{}", r.qty));
                    }
                    let strip_h = if i + 1 == rows.len() { CARD_H } else { PEEK };
                    let strip = egui::Rect::from_min_size(card.min, egui::vec2(CARD_W, strip_h));
                    let resp = ui.interact(strip, ui.id().with(("stack", title, i)), egui::Sense::click());
                    card_actions(resp, r, edits);
                }
                // The hovered card, shown whole on top.
                if let Some(i) = hovered {
                    let top = rect.top() + PEEK * i as f32;
                    let card = egui::Rect::from_min_size(egui::pos2(rect.left(), top), egui::vec2(CARD_W, CARD_H));
                    egui::Image::new(rows[i].image.as_str()).rounding(6.0).paint_at(ui, card);
                }
            });
        }
    });
}

fn grid(ui: &mut egui::Ui, groups: &[(String, Vec<&Row>)], edits: &mut Vec<Edit>) {
    for (title, rows) in groups {
        group_title(ui, title, rows);
        ui.horizontal_wrapped(|ui| {
            for r in rows {
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(CARD_W, CARD_H), egui::Sense::click());
                egui::Image::new(r.image.as_str()).rounding(6.0).paint_at(ui, rect);
                if r.qty > 1 {
                    badge(ui, rect, &format!("×{}", r.qty));
                }
                let image = r.image.clone();
                let resp = resp.on_hover_ui(move |ui| {
                    ui.add(egui::Image::new(image.as_str()).max_width(300.0));
                });
                card_actions(resp, r, edits);
            }
        });
        ui.add_space(12.0);
    }
}

/// A small dark label in a card's top-right corner (e.g. "×12").
fn badge(ui: &egui::Ui, card: egui::Rect, text: &str) {
    let pos = card.right_top() + egui::vec2(-6.0, 6.0);
    let galley = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(14.0), Color32::WHITE);
    let r = egui::Rect::from_min_size(pos - egui::vec2(galley.size().x + 8.0, 0.0), galley.size() + egui::vec2(8.0, 4.0));
    ui.painter().rect_filled(r, 4.0, Color32::from_black_alpha(200));
    ui.painter().galley(r.min + egui::vec2(4.0, 2.0), galley, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, type_line: &str, cost: &str, cmc: f32, price: Option<f32>) -> Row {
        Row {
            name: name.into(),
            qty: 1,
            max_copies: 1,
            image: String::new(),
            type_line: type_line.into(),
            mana_cost: cost.into(),
            cmc,
            is_land: type_line.starts_with("Land") || type_line.starts_with("Basic Land"),
            is_commander: false,
            is_basic: false,
            price,
            printing: String::new(),
            finish: "Non-foil".into(),
            game_changer: false,
            salt: None,
            category: None,
        }
    }

    #[test]
    fn settings_round_trip_and_fall_back() {
        let s = Settings { view: View::Stacks, group: GroupBy::Category, sort: SortBy::Price };
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
        // A file from before a setting existed: the rest still load.
        let partial: Settings = serde_json::from_str(r#"{"view":"Grid"}"#).unwrap();
        assert_eq!(partial, Settings { view: View::Grid, ..Settings::default() });
    }

    fn titles(groups: &[(String, Vec<&Row>)]) -> Vec<String> {
        groups.iter().map(|(t, _)| t.clone()).collect()
    }

    #[test]
    fn groups_and_sorts() {
        let mut cmd = row("Cmd", "Legendary Creature", "{2}{G}{W}", 4.0, Some(3.0));
        cmd.is_commander = true;
        let rows = vec![
            row("Sol Ring", "Artifact", "{1}", 1.0, Some(1.5)),
            row("Swords to Plowshares", "Instant", "{W}", 1.0, Some(2.0)),
            row("Knight of Autumn", "Creature — Dryad Knight", "{1}{G}{W}", 3.0, Some(0.5)),
            row("Craterhoof Behemoth", "Creature — Beast", "{5}{G}{G}{G}", 8.0, Some(40.0)),
            row("Forest", "Basic Land — Forest", "", 0.0, None),
            cmd,
        ];
        let by_type = arrange(&rows, GroupBy::Type, SortBy::Name);
        assert_eq!(titles(&by_type), ["Commander", "Creatures", "Instants", "Artifacts", "Lands"]);
        assert_eq!(by_type[1].1[0].name, "Craterhoof Behemoth");

        let by_price = arrange(&rows, GroupBy::Type, SortBy::Price);
        assert_eq!(by_price[1].1[0].name, "Craterhoof Behemoth", "dearest first");

        let by_mv = arrange(&rows, GroupBy::ManaValue, SortBy::Name);
        assert_eq!(titles(&by_mv), ["Commander", "Mana value 1", "Mana value 3", "Mana value 7+", "Lands"]);

        let by_colour = arrange(&rows, GroupBy::Colour, SortBy::Name);
        assert_eq!(titles(&by_colour), ["Commander", "White", "Green", "Multicolour", "Colourless", "Lands"]);
    }
}
