//! The Version window: pick which printing of a deck card you want, and
//! whether it's non-foil, foil or etched. Opened by clicking a card in the
//! deck panel. Only finishes that printing was really made in are offered.

use crate::deck::DeckCard;
use crate::scryfall::Card;
use eframe::egui::{self, RichText};

pub enum Printings {
    Loading,
    Loaded(Vec<Card>),
    Failed(String),
}

pub enum Edit {
    Printing { id: String, set: String, number: String, finishes: Vec<String>, prices: crate::scryfall::Prices },
    Finish(String),
    Reload,
}

pub fn finish_label(finish: &str) -> &str {
    match finish {
        "nonfoil" => "Non-foil",
        "foil" => "Foil",
        "etched" => "Etched",
        other => other,
    }
}

/// Scryfall's price for this printing in this finish, if it has one.
pub fn price<'a>(p: &'a Card, finish: &str) -> Option<&'a str> {
    match finish {
        "foil" => p.prices.usd_foil.as_deref(),
        "etched" => p.prices.usd_etched.as_deref(),
        _ => p.prices.usd.as_deref(),
    }
}

/// "$1.29 · foil $12.63", for every finish this printing comes in.
fn prices_line(p: &Card) -> String {
    p.finishes
        .iter()
        .map(|f| match (f.as_str(), price(p, f)) {
            ("nonfoil", Some(usd)) => format!("${usd}"),
            ("nonfoil", None) => "no price".to_string(),
            (f, Some(usd)) => format!("{} ${usd}", finish_label(f).to_lowercase()),
            (f, None) => format!("{} (no price)", finish_label(f).to_lowercase()),
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

pub fn show(ui: &mut egui::Ui, card: &DeckCard, printings: &Printings) -> Vec<Edit> {
    let mut edits = Vec::new();
    let list = match printings {
        Printings::Loading => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Finding every printing on Scryfall…");
            });
            return edits;
        }
        Printings::Failed(e) => {
            ui.colored_label(egui::Color32::LIGHT_RED, format!("Couldn't load printings: {e}"));
            if ui.button("Try again").clicked() {
                edits.push(Edit::Reload);
            }
            return edits;
        }
        Printings::Loaded(list) => list,
    };
    let current = list.iter().find(|p| p.id == card.id);

    ui.horizontal_top(|ui| {
        ui.add(egui::Image::new(crate::scryfall::image_url_for_id(&card.id)).max_width(180.0));
        ui.vertical(|ui| {
            match current {
                Some(p) => {
                    ui.strong(&p.set_name);
                    ui.label(format!("{} #{} · {}", p.set.to_uppercase(), p.collector_number, year(p)));
                    ui.add_space(8.0);
                    ui.strong("Finish");
                    for f in &p.finishes {
                        let text = match price(p, f) {
                            Some(usd) => format!("{} (${usd})", finish_label(f)),
                            None => finish_label(f).to_string(),
                        };
                        if ui.radio(card.finish() == f, text).clicked() && card.finish() != f {
                            edits.push(Edit::Finish(f.clone()));
                        }
                    }
                }
                None => {
                    ui.label(RichText::new("This printing isn't in Scryfall's paper list. Pick one below.").weak());
                }
            }
        });
    });

    // Star City Games has no price list to read, and bars automated searches,
    // so this opens its search in the browser for the user to look themselves.
    let scg = format!("https://starcitygames.com/search/?search_query={}", urlencoding::encode(&card.name));
    ui.hyperlink_to("Look up on Star City Games ↗", scg)
        .on_hover_text("Opens Star City Games' search for this card in your browser");

    ui.separator();
    ui.label(RichText::new(format!("{} printings, newest first. Hover to see one, click to use it.", list.len())).weak());
    egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
        for p in list {
            let selected = p.id == card.id;
            let text = format!(
                "{:<5} #{:<5} {} ({})   {}",
                p.set.to_uppercase(),
                p.collector_number,
                p.set_name,
                year(p),
                prices_line(p)
            );
            let image = p.image_url();
            let resp = ui.selectable_label(selected, text).on_hover_ui(move |ui| {
                ui.add(egui::Image::new(image.as_str()).max_width(240.0));
            });
            if resp.clicked() && !selected {
                edits.push(Edit::Printing {
                    id: p.id.clone(),
                    set: p.set.clone(),
                    number: p.collector_number.clone(),
                    finishes: p.finishes.clone(),
                    prices: p.prices.clone(),
                });
            }
        }
    });
    edits
}

fn year(p: &Card) -> &str {
    p.released_at.get(..4).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hits Scryfall: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_printings() {
        let list = crate::scryfall::block(crate::scryfall::printings("Sol Ring")).unwrap();
        assert!(list.len() > 100, "only {}", list.len());
        // A Secret Lair reversible printing is named "Sol Ring // Sol Ring".
        assert!(list.iter().all(|p| p.name == "Sol Ring" || p.name == "Sol Ring // Sol Ring"));
        assert!(list.windows(2).all(|w| w[0].released_at >= w[1].released_at), "newest first");
        assert!(list.iter().any(|p| p.finishes.iter().any(|f| f == "foil")));
        println!("{} printings; newest: {} {}", list.len(), list[0].set, prices_line(&list[0]));
    }
}
