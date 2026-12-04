//! The deckbuilding template from The Command Zone podcast, episode 658,
//! "Commander Deckbuilding Template for the New Era" (February 2025):
//! 38 lands, 10 ramp, 12 card advantage, 12 targeted disruption, 6 mass
//! disruption, about 30 plan cards. Those add up to more than 99 on purpose:
//! a card that does two jobs (removal that draws) counts for both.
//! Numbers checked 2026-11-29 against several write-ups of the episode.
//!
//! What each card does comes from Scryfall Tagger's crowd-sourced function
//! tags, looked up once per card and saved with the deck:
//! - Ramp: `otag:ramp`. Card advantage: `otag:card-advantage`.
//! - Targeted disruption: `otag:removal` but not a board wipe.
//! - Mass disruption: `otag:board-wipe`.
//! - Plan: non-land cards with none of those, i.e. the cards that do what
//!   the deck is for.
//!   Lands count only as lands.

use crate::deck::{self, Deck, DECK_SIZE};
use crate::scryfall::Card;
use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Role name saved in the deck -> Scryfall tag.
pub const TAGS: [(&str, &str); 4] = [
    ("ramp", "ramp"),
    ("draw", "card-advantage"),
    ("removal", "removal"),
    ("wipe", "board-wipe"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Targets {
    pub lands: u32,
    pub ramp: u32,
    pub draw: u32,
    pub targeted: u32,
    pub mass: u32,
    pub plan: u32,
}

/// The Command Zone's numbers.
pub const COMMAND_ZONE: Targets = Targets { lands: 38, ramp: 10, draw: 12, targeted: 12, mass: 6, plan: 30 };

impl Default for Targets {
    fn default() -> Self {
        COMMAND_ZONE
    }
}

/// Looks up which roles each card has. Every name asked about gets an
/// entry, empty if it has none. 4 tags, one request per 30 cards each.
pub async fn look_up_roles(names: &[String]) -> Result<HashMap<String, Vec<String>>, String> {
    let mut roles: HashMap<String, Vec<String>> = names.iter().map(|n| (n.clone(), Vec::new())).collect();
    for (role, tag) in TAGS {
        for name in crate::scryfall::names_with_tag(tag, names).await? {
            if let Some(r) = roles.get_mut(&name) {
                r.push(role.to_string());
            }
        }
    }
    Ok(roles)
}

/// The Scryfall search for popular cards of a category in these colours,
/// most played first. `None` for lands.
///
/// Plan cards are the cards with none of the four tags. EDHREC's list for
/// the commander comes first; this search backs it up, because with Budget
/// on few of EDHREC's cards are cheap enough, and Complete deck then filled
/// the plan slots with more removal: 29 / 12 targeted, 9 / 30 plan (James,
/// 2026-12-03, H.E.R.B.I.E.).
pub fn suggestion_query(cat: Category, identity: &[String]) -> Option<String> {
    let tag = match cat {
        Category::Ramp => "otag:ramp",
        Category::Draw => "otag:card-advantage",
        Category::Targeted => "otag:removal -otag:board-wipe",
        Category::Mass => "otag:board-wipe",
        Category::Plan => "-otag:ramp -otag:card-advantage -otag:removal -otag:board-wipe",
        Category::Lands => return None,
    };
    let ci = if identity.is_empty() { "c".to_string() } else { identity.concat() };
    Some(format!("{tag} -t:land legal:commander id<={ci}"))
}

/// The four tag searches and the plan search for a commander's colours:
/// five requests. `plan_cap`: the Budget's card price limit, narrowing the
/// plan search to cards under it (its most played are mostly dearer).
pub async fn load_suggestions(identity: &[String], plan_cap: Option<f32>) -> Result<HashMap<&'static str, Vec<Card>>, String> {
    let mut out = HashMap::new();
    for cat in Category::ALL {
        if let Some(mut q) = suggestion_query(cat, identity) {
            if let (Category::Plan, Some(cap)) = (cat, plan_cap) {
                q.push_str(&format!(" usd<={cap:.2}"));
            }
            out.insert(cat.label(), crate::scryfall::search(&q).await?.data);
        }
    }
    Ok(out)
}

/// The cards from the four role searches (ramp, draw, targeted, mass), not
/// the plan search: a card in one of these counts toward that role.
pub fn role_tagged<'a>(tagged: &'a HashMap<&'static str, Vec<Card>>) -> impl Iterator<Item = &'a Card> {
    tagged.iter().filter(|(k, _)| **k != Category::Plan.label()).flat_map(|(_, v)| v)
}

/// Every plan card that could be suggested, best first: EDHREC's pool for
/// the commander (by synergy), then the plan search (most played in these
/// colours). Never one in the deck, a land, one `keep` turns down, or one
/// in a role search or looked up to have a role (it would count there).
pub fn plan_candidates(
    pool: Vec<Pick>,
    deck: &Deck,
    tagged: &HashMap<&'static str, Vec<Card>>,
    roles: &PlanRoles,
    keep: Keep,
) -> Vec<Pick> {
    let in_tags: std::collections::HashSet<&str> = role_tagged(tagged).map(|c| c.name.as_str()).collect();
    // Looked up and found to be ramp, draw or removal: not a plan card.
    let other_job = |name: &str| roles.get(name).is_some_and(|r| !r.is_empty());
    let searched = tagged.get(Category::Plan.label()).map(Vec::as_slice).unwrap_or(&[]).iter().map(|c| Pick {
        id: c.id.clone(),
        name: c.name.clone(),
        type_line: c.type_line.clone(),
        image: c.image_url(),
        note: "popular in these colours".into(),
    });
    let mut seen = std::collections::HashSet::new();
    pool.into_iter()
        .chain(searched)
        .filter(|p| !deck.contains(&p.name) && !in_tags.contains(p.name.as_str()) && !other_job(&p.name) && keep(&p.id))
        .filter(|p| !p.type_line.as_deref().is_some_and(|t| t.contains("Land")))
        .filter(|p| seen.insert(p.name.clone()))
        .collect()
}

/// A card suggested for a category.
#[derive(Clone)]
pub struct Pick {
    pub id: String,
    pub name: String,
    pub type_line: Option<String>,
    pub image: String,
    /// "in 45% of this commander's decks", or "popular".
    pub note: String,
}

/// How this commander's EDHREC decks play a card: share of decks, synergy.
pub type EdhrecPlay = HashMap<String, (f32, f32)>;

/// Whether a card (by Scryfall id) may be suggested at all: the Budget
/// switch's under-$1 rule, or always yes.
pub type Keep<'a> = &'a dyn Fn(&str) -> bool;

/// Up to 10 cards for a category the deck is short on: ones this commander's
/// EDHREC decks play first (most played first), then generally popular ones.
/// Never a card already in the deck or the commander, nor one `keep`
/// turns down (by id: the Budget switch).
pub fn picks(candidates: &[Card], deck: &Deck, edhrec: &EdhrecPlay, keep: Keep) -> Vec<Pick> {
    let fresh = candidates.iter().filter(|c| !deck.contains(&c.name) && keep(&c.id));
    let (mut played, popular): (Vec<&Card>, Vec<&Card>) = fresh.partition(|c| edhrec.contains_key(&c.name));
    played.sort_by(|a, b| edhrec[&b.name].0.total_cmp(&edhrec[&a.name].0));
    played
        .into_iter()
        .map(|c| (c, format!("in {:.0}% of this commander's decks", edhrec[&c.name].0 * 100.0)))
        .chain(popular.into_iter().map(|c| (c, "popular in these colours".to_string())))
        .take(10)
        .map(|(c, note)| Pick {
            id: c.id.clone(),
            name: c.name.clone(),
            type_line: c.type_line.clone(),
            image: c.image_url(),
            note,
        })
        .collect()
}

/// Plan-card suggestions: the first 10 of `plan_candidates`.
pub fn plan_picks(
    pool: Vec<Pick>,
    deck: &Deck,
    tagged: &HashMap<&'static str, Vec<Card>>,
    roles: &PlanRoles,
    keep: Keep,
) -> Vec<Pick> {
    plan_candidates(pool, deck, tagged, roles, keep).into_iter().take(10).collect()
}

/// Swaps that move a deck over its other targets toward its plan target:
/// each cuts a card whose every category stays at or above its target
/// without it, and adds a plan card in its place. The deck is at 100 (or
/// near), so Complete deck can't fix the balance by adding.
///
/// Cut first from the category furthest over, and in it the card this
/// commander's EDHREC decks play least. Multiple-copy cards are never cut.
/// With a deck value budget an add may cost no more than the money left
/// plus what the cuts so far have freed.
pub fn rebalance(
    deck: &Deck,
    f: &Fill,
    targets: &Targets,
    edhrec: &EdhrecPlay,
    plan: Vec<Pick>,
    money: Option<&Money>,
) -> Vec<(String, Pick)> {
    // Only what Complete deck can't add: the room it has goes first.
    let lands_to_come = deck.land_target().saturating_sub(deck.land_count());
    let room = DECK_SIZE.saturating_sub(deck.count() + lands_to_come);
    let plan_short = targets.plan.saturating_sub(f.count(Category::Plan)).saturating_sub(room);
    if plan_short == 0 {
        return Vec::new();
    }
    let mut count: HashMap<Category, u32> = Category::ALL.into_iter().map(|c| (c, f.count(c))).collect();
    // The deck's cards with a role (not plan cards, not lands), and theirs.
    let mut cuttable: Vec<(&deck::DeckCard, Vec<Category>)> = deck
        .cards
        .iter()
        .filter(|c| !c.is_land() && c.copies == 1)
        .filter_map(|c| {
            let cats = categories_for(c.roles.as_ref()?);
            (cats != [Category::Plan]).then_some((c, cats))
        })
        .collect();
    let mut left = money.map(|m| m.left);
    let mut plan = plan.into_iter();
    let mut swaps = Vec::new();
    while (swaps.len() as u32) < plan_short {
        // How far over its fullest category is, if every one of its
        // categories stays at its target without it.
        let over = |cats: &[Category], count: &HashMap<Category, u32>| -> Option<u32> {
            let mut most = 0;
            for k in cats {
                most = most.max(count[k].checked_sub(k.target(targets) + 1)?);
            }
            Some(most)
        };
        let share = |name: &str| edhrec.get(name).map_or(0.0, |e| e.0);
        let best = cuttable
            .iter()
            .enumerate()
            .filter_map(|(i, (c, cats))| over(cats, &count).map(|o| (i, o, share(&c.name))))
            .max_by(|a, b| a.1.cmp(&b.1).then(b.2.total_cmp(&a.2)));
        let Some((i, _, _)) = best else { break };
        let (cut, cats) = cuttable.swap_remove(i);
        let freed = money.and_then(|m| (m.price)(&cut.id)).unwrap_or(0.0);
        let add = match (money, left) {
            (Some(m), Some(l)) => plan.find(|p| (m.price)(&p.id).is_some_and(|p| p <= l + freed)),
            _ => plan.next(),
        };
        let Some(add) = add else { break };
        if let (Some(m), Some(l)) = (money, left.as_mut()) {
            *l += freed - (m.price)(&add.id).unwrap_or(0.0);
        }
        for k in &cats {
            *count.get_mut(k).expect("every category counted") -= 1;
        }
        swaps.push((cut.name.clone(), add));
    }
    swaps
}

/// What "Complete deck" would add, and what's left after it.
pub struct Completion {
    pub picks: Vec<Pick>,
    /// Categories still short afterwards, with how many.
    pub still_short: Vec<(Category, u32)>,
    /// It stopped because the deck reached 100 (less room kept for lands),
    /// not because it ran out of things to fill.
    pub out_of_room: bool,
    /// Basic lands to add to reach the Mana base land total: only when
    /// automatic basics are off (when on, they're already there).
    pub basics: u32,
    /// Deck value budget: it stopped short of 100 because the money left
    /// can't pay for more cards.
    pub out_of_money: bool,
    /// What the picks cost, when there's a deck value budget.
    pub spend: f32,
}

/// A Deck value budget for Complete deck: the money left, and each card's
/// price (by Scryfall id; `None` = unknown, never picked).
pub struct Money<'a> {
    pub left: f32,
    pub price: &'a dyn Fn(&str) -> Option<f32>,
    /// What one basic land costs the budget: 0 unless basics count.
    pub basic_price: f32,
}

/// Fills the template's non-land categories as far as the suggestions allow.
///
/// Greedy: each step adds the candidate that fills the most categories the
/// deck is still short on (a ramp spell that draws counts twice); among
/// those, the one that pushes the fewest full categories further over
/// their target; then the card this commander's EDHREC decks play most, and
/// the more popular one. Candidates are the full tag searches (not just the
/// 10 shown per category) and the plan pool: every card EDHREC lists for the
/// commander, each counted by what it really does (`roles`, looked up first:
/// a plan candidate that turns out to be ramp is a ramp candidate). A card
/// in the targeted search is never a board wipe, matching how `fill` counts.
/// Once every target is met it carries on until the deck is at 100, after
/// the lands the Mana base total still needs (added as basics if automatic
/// basics are off): still avoiding categories that are already over, then
/// by synergy with this commander rather than general popularity, so the
/// rest is plan cards for this commander rather than more staples.
pub fn complete(
    deck: &Deck,
    f: &Fill,
    targets: &Targets,
    tagged: &HashMap<&'static str, Vec<Card>>,
    edhrec: &EdhrecPlay,
    plan_pool: &[Pick],
    roles: &PlanRoles,
    keep: Keep,
    money: Option<Money>,
) -> Completion {
    struct Cand {
        pick: Pick,
        cats: Vec<Category>,
        share: f32,
        /// EDHREC synergy with this commander (0 if it isn't listed).
        synergy: f32,
        /// What it costs (0 with no deck value budget).
        price: f32,
        pos: usize,
    }
    let mut cands: Vec<Cand> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    // Every tagged card, kept or not: one turned down for its price mustn't
    // come back in as a plan card.
    let tagged_names: std::collections::HashSet<&str> = role_tagged(tagged).map(|c| c.name.as_str()).collect();
    for cat in [Category::Ramp, Category::Draw, Category::Targeted, Category::Mass] {
        for (pos, c) in tagged.get(cat.label()).map(Vec::as_slice).unwrap_or(&[]).iter().enumerate() {
            if deck.contains(&c.name) || !keep(&c.id) {
                continue;
            }
            if let Some(&i) = index.get(&c.name) {
                cands[i].cats.push(cat);
                cands[i].pos = cands[i].pos.min(pos);
                continue;
            }
            index.insert(c.name.clone(), cands.len());
            cands.push(Cand {
                pick: Pick {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    type_line: c.type_line.clone(),
                    image: c.image_url(),
                    note: String::new(),
                },
                cats: vec![cat],
                share: edhrec.get(&c.name).map_or(0.0, |p| p.0),
                synergy: edhrec.get(&c.name).map_or(0.0, |p| p.1),
                price: 0.0,
                pos,
            });
        }
    }
    // EDHREC's pool, then the plan search behind it (its cards have none of
    // the four tags, so they're plan cards without a lookup).
    let searched: Vec<Pick> = tagged
        .get(Category::Plan.label())
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .map(|c| Pick {
            id: c.id.clone(),
            name: c.name.clone(),
            type_line: c.type_line.clone(),
            image: c.image_url(),
            note: String::new(),
        })
        .collect();
    let plan: Vec<&Pick> = plan_pool
        .iter()
        .chain(&searched)
        .filter(|p| !deck.contains(&p.name) && !tagged_names.contains(p.name.as_str()) && keep(&p.id))
        .filter(|p| !p.type_line.as_deref().is_some_and(|t| t.contains("Land")))
        .collect();
    for (pos, p) in plan.into_iter().enumerate() {
        if index.contains_key(&p.name) {
            continue; // listed twice in the pool
        }
        index.insert(p.name.clone(), cands.len());
        cands.push(Cand {
            pick: Pick { note: String::new(), ..p.clone() },
            // What it really does, if looked up; else a plan card.
            cats: roles.get(&p.name).map_or_else(|| vec![Category::Plan], |r| categories_for(r)),
            share: edhrec.get(&p.name).map_or(0.0, |e| e.0),
            synergy: edhrec.get(&p.name).map_or(0.0, |e| e.1),
            price: 0.0,
            pos,
        });
    }

    let mut need: HashMap<&'static str, u32> = Category::ALL
        .into_iter()
        .filter(|c| *c != Category::Lands)
        .map(|c| (c.label(), c.target(targets).saturating_sub(f.count(c))))
        .collect();
    // How far each category already is past its target.
    let mut over: HashMap<&'static str, u32> = Category::ALL
        .into_iter()
        .filter(|c| *c != Category::Lands)
        .map(|c| (c.label(), f.count(c).saturating_sub(c.target(targets))))
        .collect();
    let lands_to_come = deck.land_target().saturating_sub(deck.land_count());
    let basics = if deck.auto_basics { 0 } else { lands_to_come };
    let mut room = DECK_SIZE.saturating_sub(deck.count() + lands_to_come);
    let mut picks = Vec::new();
    let mut out_of_room = false;

    // Deck value: price every candidate (unknown prices are out), and if
    // even the cheapest cards can't fill every slot, aim for as many as the
    // money can buy.
    const CENT: f32 = 0.005; // rounding slack on sums of prices
    const SPREAD: f32 = 2.0; // a pick may cost up to this many average shares
    // The lands still to come arrive as basics: when basics count toward the
    // budget, their cost is set aside before any card is picked, so the
    // finished deck fits with them in it.
    let basics_cost = money.as_ref().map_or(0.0, |m| lands_to_come as f32 * m.basic_price);
    let mut money_left = money.as_ref().map(|m| (m.left - basics_cost).max(0.0));
    let mut out_of_money = false;
    let mut spend = basics_cost;
    if let (Some(m), Some(left)) = (&money, money_left) {
        cands.retain_mut(|c| match (m.price)(&c.pick.id) {
            Some(p) => {
                c.price = p;
                true
            }
            None => false,
        });
        let mut prices: Vec<f32> = cands.iter().map(|c| c.price).collect();
        prices.sort_by(f32::total_cmp);
        let (mut sum, mut can) = (0.0, 0u32);
        for p in prices {
            if can == room || sum + p > left + CENT {
                break;
            }
            sum += p;
            can += 1;
        }
        if can < room && (can as usize) < cands.len() {
            room = can;
            out_of_money = true;
        }
    }

    loop {
        let gain = |c: &Cand| c.cats.iter().filter(|k| need[k.label()] > 0).count();
        // With a deck value budget, a card may only be picked if the
        // cheapest of the others can still fill the rest of the slots
        // with the money that's left after it.
        let affordable: Vec<bool> = match money_left {
            None => vec![true; cands.len()],
            Some(left) => {
                let others = room.saturating_sub(1) as usize;
                let mut order: Vec<usize> = (0..cands.len()).collect();
                order.sort_by(|a, b| cands[*a].price.total_cmp(&cands[*b].price));
                let mut rank = vec![0; cands.len()];
                for (r, i) in order.iter().enumerate() {
                    rank[*i] = r;
                }
                let first = |n: usize| order.iter().take(n).map(|i| cands[*i].price).sum::<f32>();
                let (sum_k, sum_k1) = (first(others), first(others + 1));
                (0..cands.len())
                    .map(|i| {
                        let rest = if rank[i] < others { sum_k1 - cands[i].price } else { sum_k };
                        cands[i].price + rest <= left + CENT
                    })
                    .collect()
            }
        };
        // How much a card would push full categories further over: one more
        // for each, plus how far over they already are, so a category at
        // 16/10 is avoided harder than one at 10/10. Plan cards don't count:
        // the template's 30 is "about", and spare slots are best spent on
        // what the deck is for.
        let overfill = |c: &Cand| {
            c.cats
                .iter()
                .filter(|k| **k != Category::Plan && need[k.label()] == 0)
                .map(|k| 1 + over[k.label()])
                .sum::<u32>()
        };
        // Cards that fill a gap win, then the ones that overfill least; while
        // filling gaps, the most played by this commander's decks; with no
        // gaps left, the best synergy with this commander.
        // Deck value: spread the money. Prefer cards costing at most twice
        // the average left per open slot, so a few dear cards early can't
        // leave only the cheapest bulk (board wipes, mostly) for the rest;
        // a dearer card is still allowed when nothing under the cap fills
        // as many gaps.
        let mut allowed = affordable.clone();
        if let Some(left) = money_left {
            let cap = SPREAD * left / room.max(1) as f32;
            let best_gain = |capped: bool| {
                (0..cands.len())
                    .filter(|i| affordable[*i] && (!capped || cands[*i].price <= cap))
                    .map(|i| gain(&cands[i]))
                    .max()
            };
            let capped = best_gain(true);
            if capped.is_some() && capped == best_gain(false) {
                allowed = (0..cands.len()).map(|i| affordable[i] && cands[i].price <= cap).collect();
            }
        }
        let best = cands
            .iter()
            .enumerate()
            .filter(|(i, _)| allowed[*i])
            .max_by(|(_, a), (_, b)| {
                let by_fit = gain(a).cmp(&gain(b)).then(overfill(b).cmp(&overfill(a)));
                let by_choice = if gain(a) == 0 && gain(b) == 0 {
                    a.synergy.total_cmp(&b.synergy).then(a.share.total_cmp(&b.share))
                } else {
                    a.share.total_cmp(&b.share).then(a.synergy.total_cmp(&b.synergy))
                };
                by_fit.then(by_choice).then(b.pos.cmp(&a.pos))
            })
            .map(|(i, _)| i);
        let Some(i) = best else { break };
        if room == 0 {
            out_of_room = !out_of_money;
            break;
        }
        let c = cands.swap_remove(i);
        for k in &c.cats {
            let n = need.get_mut(k.label()).unwrap();
            if *n > 0 {
                *n -= 1;
            } else {
                *over.get_mut(k.label()).unwrap() += 1;
            }
        }
        room -= 1;
        if let Some(left) = money_left.as_mut() {
            *left -= c.price;
            spend += c.price;
        }
        picks.push(c.pick);
    }
    let still_short = Category::ALL
        .into_iter()
        .filter_map(|c| need.get(c.label()).filter(|n| **n > 0).map(|n| (c, *n)))
        .collect();
    Completion { picks, still_short, out_of_room, basics, out_of_money, spend }
}

pub enum Suggestions {
    Loading,
    Loaded(HashMap<&'static str, Vec<Card>>),
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    Lands,
    Ramp,
    Draw,
    Targeted,
    Mass,
    Plan,
}

impl Category {
    pub const ALL: [Category; 6] =
        [Category::Lands, Category::Ramp, Category::Draw, Category::Targeted, Category::Mass, Category::Plan];

    pub fn label(self) -> &'static str {
        match self {
            Category::Lands => "Lands",
            Category::Ramp => "Ramp",
            Category::Draw => "Card advantage",
            Category::Targeted => "Targeted disruption",
            Category::Mass => "Mass disruption",
            Category::Plan => "Plan cards",
        }
    }

    pub fn explain(self) -> &'static str {
        match self {
            Category::Lands => "Lands, basics included.",
            Category::Ramp => "Extra mana: rocks, dorks, land searching.",
            Category::Draw => "Draw, impulse draw, card selection that nets cards.",
            Category::Targeted => "Removal aimed at one thing: kill, exile, bounce, counter.",
            Category::Mass => "Board wipes and other mass removal.",
            Category::Plan => "Everything else: the cards that do what the deck is for.",
        }
    }

    fn target(self, t: &Targets) -> u32 {
        match self {
            Category::Lands => t.lands,
            Category::Ramp => t.ramp,
            Category::Draw => t.draw,
            Category::Targeted => t.targeted,
            Category::Mass => t.mass,
            Category::Plan => t.plan,
        }
    }

    fn target_mut(self, t: &mut Targets) -> &mut u32 {
        match self {
            Category::Lands => &mut t.lands,
            Category::Ramp => &mut t.ramp,
            Category::Draw => &mut t.draw,
            Category::Targeted => &mut t.targeted,
            Category::Mass => &mut t.mass,
            Category::Plan => &mut t.plan,
        }
    }
}

/// The categories a card with these roles counts toward, by the same rules
/// as `fill`: a board wipe is mass disruption only, and a card with none of
/// the four roles is a plan card.
pub fn categories_for(roles: &[String]) -> Vec<Category> {
    let has = |r: &str| roles.iter().any(|x| x == r);
    let mut out = Vec::new();
    if has("ramp") {
        out.push(Category::Ramp);
    }
    if has("draw") {
        out.push(Category::Draw);
    }
    if has("wipe") {
        out.push(Category::Mass);
    } else if has("removal") {
        out.push(Category::Targeted);
    }
    if out.is_empty() {
        out.push(Category::Plan);
    }
    out
}

/// What each plan candidate really does (name -> roles), looked up once per
/// commander, so a card the tag searches missed (Ruby, Daring Tracker is
/// ramp) isn't counted as a plan card.
pub type PlanRoles = HashMap<String, Vec<String>>;

/// The deck's cards in each category. A card can be in more than one.
/// Cards whose roles aren't known yet are in none (counted in `unknown`).
pub struct Fill {
    /// Each card named once, however many copies.
    pub cards: HashMap<&'static str, Vec<String>>,
    /// Cards per category counting every copy: 20 Dragon's Approach are 20
    /// toward the target, not one.
    copies: HashMap<&'static str, u32>,
    pub lands: u32,
    pub unknown: u32,
}

impl Fill {
    pub fn count(&self, c: Category) -> u32 {
        match c {
            Category::Lands => self.lands,
            _ => self.copies.get(c.label()).copied().unwrap_or(0),
        }
    }
}

/// The one category a non-land card is shown under in the Deck view, when
/// it fits several: ramp, then card advantage, then mass, then targeted.
pub fn primary(roles: Option<&Vec<String>>) -> Option<Category> {
    let roles = roles?;
    let has = |r: &str| roles.iter().any(|x| x == r);
    Some(if has("ramp") {
        Category::Ramp
    } else if has("draw") {
        Category::Draw
    } else if has("wipe") {
        Category::Mass
    } else if has("removal") {
        Category::Targeted
    } else {
        Category::Plan
    })
}

pub fn fill(deck: &Deck) -> Fill {
    let mut cards: HashMap<&'static str, Vec<String>> = HashMap::new();
    let mut copies: HashMap<&'static str, u32> = HashMap::new();
    let mut unknown = 0;
    for c in deck.cards.iter().filter(|c| !c.is_land()) {
        let Some(roles) = &c.roles else {
            unknown += 1;
            continue;
        };
        let has = |r: &str| roles.iter().any(|x| x == r);
        let mut put = |cat: Category| {
            cards.entry(cat.label()).or_default().push(c.name.clone());
            *copies.entry(cat.label()).or_default() += c.copies;
        };
        if has("ramp") {
            put(Category::Ramp);
        }
        if has("draw") {
            put(Category::Draw);
        }
        if has("wipe") {
            put(Category::Mass);
        } else if has("removal") {
            put(Category::Targeted);
        }
        if !["ramp", "draw", "removal", "wipe"].iter().any(|r| has(r)) {
            put(Category::Plan);
        }
    }
    for list in cards.values_mut() {
        list.sort();
    }
    Fill { cards, copies, lands: deck.land_count(), unknown }
}

pub enum Edit {
    Targets(Targets),
    /// Set the Mana base land total to the template's land count.
    MatchLands(u32),
    Add { id: String, name: String, type_line: Option<String> },
    /// "Complete deck": add all of these at once, and this many basics.
    AddMany(Vec<Pick>, u32),
    /// Take out each named card and add the plan card paired with it.
    Swap(Vec<(String, Pick)>),
    OpenManaBase,
    RetrySuggestions,
    /// The guide's "Complete automatically" scrolled to Complete deck.
    ShownComplete,
    /// Go on to the Finish step.
    Finish,
}

/// What the window needs for suggestions: the tag searches, how this
/// commander's EDHREC decks play cards, and the plan-card pool.
pub struct SuggestInput<'a> {
    pub tagged: &'a Suggestions,
    pub edhrec: &'a EdhrecPlay,
    pub plan_pool: Vec<Pick>,
    pub keep: Keep<'a>,
    /// The Budget switch is on: say so above the suggestions.
    pub budget_note: Option<String>,
    /// Budget by deck value: what Complete deck may spend.
    pub money: Option<Money<'a>>,
    /// What the plan candidates really do: `Loading` until looked up.
    pub roles: RolesState<'a>,
    /// The guide asked for Complete deck: scroll to it (once).
    pub show_complete: bool,
    /// The guide is on its last step: make Complete deck stand out.
    pub highlight_complete: bool,
}

pub enum RolesState<'a> {
    Loading(usize),
    Known(&'a PlanRoles),
    /// The lookup failed: Complete deck goes by the tag searches alone.
    Failed(&'a str),
}

pub fn show(ui: &mut egui::Ui, deck: &Deck, sugg: SuggestInput) -> Vec<Edit> {
    let mut edits = Vec::new();
    let f = fill(deck);
    let mut targets = deck.template.unwrap_or_default();
    let before = targets;

    if f.unknown > 0 {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!("Sorting {} card{} into categories…", f.unknown, if f.unknown == 1 { "" } else { "s" }));
        });
    }
    ui.add_space(6.0);

    egui::ScrollArea::vertical().show(ui, |ui| {
        egui::Grid::new("template").num_columns(4).spacing([14.0, 8.0]).show(ui, |ui| {
            ui.strong("Category");
            ui.strong("Target");
            ui.strong("In deck");
            ui.strong("");
            ui.end_row();
            for cat in Category::ALL {
                let have = f.count(cat);
                ui.label(cat.label()).on_hover_text(cat.explain());
                crate::touch_keyboard::note(ui.add(egui::DragValue::new(cat.target_mut(&mut targets)).range(0..=99)));
                let want = cat.target(&targets);
                ui.label(format!("{have} / {want}"));
                ui.horizontal(|ui| {
                    progress(ui, have, want);
                    let (text, colour) = if have >= want {
                        ("✔".to_string(), crate::theme::good())
                    } else {
                        (format!("need {}", want - have), crate::theme::warn())
                    };
                    ui.colored_label(colour, text);
                });
                ui.end_row();
            }
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Reset to Command Zone numbers").clicked() {
                targets = COMMAND_ZONE;
            }
            let lands = targets.lands.clamp(deck::LAND_TARGET_MIN, deck::LAND_TARGET_MAX);
            let set = ui.add_enabled(deck.land_target() != lands, egui::Button::new(format!("Set land total to {lands}")));
            if set.on_hover_text("Sets the Mana base land total, which tops up basics to match").clicked() {
                edits.push(Edit::MatchLands(lands));
            }
        });
        ui.add_space(6.0);
        let finish = egui::Button::new(RichText::new("Finish ›").strong().color(egui::Color32::WHITE))
            .fill(crate::theme::step(6))
            .rounding(6.0);
        if ui.add(finish).on_hover_text("Stats, views, Share and Buy for the deck").clicked() {
            edits.push(Edit::Finish);
        }
        ui.separator();

        let short: Vec<Category> = Category::ALL.into_iter().filter(|c| f.count(*c) < c.target(&targets)).collect();
        if !short.is_empty() {
            ui.heading("Suggestions");
            suggestions(ui, deck, &f, &targets, &short, sugg, &mut edits);
            ui.separator();
        }

        ui.heading("In the deck");
        for cat in Category::ALL.into_iter().filter(|c| *c != Category::Lands) {
            let list = f.cards.get(cat.label()).map(Vec::as_slice).unwrap_or(&[]);
            egui::CollapsingHeader::new(format!("{} ({})", cat.label(), list.len()))
                .id_salt(cat.label())
                .show(ui, |ui| {
                    if list.is_empty() {
                        ui.label(RichText::new("None yet.").weak());
                    }
                    for name in list {
                        ui.label(name);
                    }
                });
        }
        ui.label(
            RichText::new(
                "Categories come from Scryfall Tagger's crowd-sourced tags, so the odd card may sit somewhere \
                 you'd argue with.",
            )
            .weak(),
        );
    });

    if targets != before {
        edits.push(Edit::Targets(targets));
    }
    edits
}

/// One open drop-down per short category, up to 10 cards each with a +.
fn suggestions(
    ui: &mut egui::Ui,
    deck: &Deck,
    f: &Fill,
    targets: &Targets,
    short: &[Category],
    sugg: SuggestInput,
    edits: &mut Vec<Edit>,
) {
    let tagged = match sugg.tagged {
        Suggestions::Loaded(t) => Some(t),
        Suggestions::Loading => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Finding cards for the categories you're short on…");
            });
            None
        }
        Suggestions::Failed(e) => {
            ui.colored_label(crate::theme::error(), format!("Couldn't load suggestions: {e}"));
            if ui.button("Try again").clicked() {
                edits.push(Edit::RetrySuggestions);
            }
            None
        }
    };
    if let Some(note) = &sugg.budget_note {
        ui.label(RichText::new(note).color(crate::theme::info()));
    }
    let no_roles = PlanRoles::new();
    let roles = match sugg.roles {
        RolesState::Known(r) => Some(r),
        RolesState::Failed(e) => {
            ui.label(
                RichText::new(format!(
                    "Couldn't check what the plan candidates do ({e}); Complete deck goes by Scryfall's tag searches only."
                ))
                .weak(),
            );
            Some(&no_roles)
        }
        RolesState::Loading(n) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!(
                    "Checking what {n} candidate plan cards do (about {} s, once per commander)…",
                    (n.div_ceil(30) * 4 * 55).div_ceil(100)
                ));
            });
            None
        }
    };
    if let (Some(tagged), Some(roles)) = (tagged, roles) {
        if f.unknown == 0 {
            let plan = plan_candidates(sugg.plan_pool.clone(), deck, tagged, roles, sugg.keep);
            let swaps = rebalance(deck, f, targets, sugg.edhrec, plan, sugg.money.as_ref());
            swap_button(ui, f, targets, swaps, edits);
        }
        let budget_on = sugg.budget_note.is_some();
        let guide = (sugg.show_complete, sugg.highlight_complete);
        complete_button(ui, deck, f, targets, tagged, sugg.edhrec, &sugg.plan_pool, roles, sugg.keep, sugg.money, budget_on, guide, edits);
    }
    let roles = roles.unwrap_or(&no_roles);
    let mut plan_pool = Some(sugg.plan_pool);
    for &cat in short {
        let need = cat.target(targets) - f.count(cat);
        let header = format!("{} (need {need})", cat.label());
        if cat == Category::Lands {
            ui.horizontal(|ui| {
                ui.strong(header);
                if ui.button("Open Mana base…").clicked() {
                    edits.push(Edit::OpenManaBase);
                }
            });
            if !deck.auto_basics {
                ui.label(RichText::new("Automatic basics are off, so add lands there or by hand.").weak());
            }
            continue;
        }
        let Some(tagged) = tagged else { continue };
        let list = match cat {
            Category::Plan => plan_picks(plan_pool.take().unwrap_or_default(), deck, tagged, roles, sugg.keep),
            _ => picks(tagged.get(cat.label()).map(Vec::as_slice).unwrap_or(&[]), deck, sugg.edhrec, sugg.keep),
        };
        egui::CollapsingHeader::new(header).id_salt(("suggest", cat.label())).default_open(true).show(ui, |ui| {
            if list.is_empty() {
                ui.label(RichText::new("Nothing left to suggest here.").weak());
            }
            for p in list {
                ui.horizontal(|ui| {
                    if ui.small_button("+").on_hover_text("Add to deck").clicked() {
                        edits.push(Edit::Add { id: p.id.clone(), name: p.name.clone(), type_line: p.type_line.clone() });
                    }
                    let image = p.image.clone();
                    ui.label(&p.name).on_hover_ui(move |ui| {
                        ui.add(egui::Image::new(image.as_str()).max_width(240.0));
                    });
                    ui.label(RichText::new(&p.note).weak().small());
                });
            }
        });
    }
}

/// "Swap for plan cards": short on plan cards while other categories are
/// over, cut the extras and add plan cards in their place. The list of
/// swaps opens under it, so a phone (no hover) can see what it would do.
fn swap_button(ui: &mut egui::Ui, f: &Fill, targets: &Targets, swaps: Vec<(String, Pick)>, edits: &mut Vec<Edit>) {
    if swaps.is_empty() {
        return;
    }
    let short = targets.plan.saturating_sub(f.count(Category::Plan));
    ui.label(format!(
        // (A deck with room is filled by Complete deck instead; swaps are
        // only for what it can't add.)
        "Plan cards are {short} short while other categories are over their targets: {} card{} could be swapped \
         for plan cards, keeping every category at its target.",
        swaps.len(),
        if swaps.len() == 1 { "" } else { "s" }
    ));
    let text = RichText::new(format!("Swap {} for plan cards", swaps.len())).strong().color(egui::Color32::WHITE);
    let button = egui::Button::new(text).fill(crate::theme::step(5)).rounding(6.0);
    if ui.add(button).on_hover_text("Takes out the cards below and adds the plan cards beside them").clicked() {
        edits.push(Edit::Swap(swaps.clone()));
    }
    egui::CollapsingHeader::new("What it would swap").id_salt("plan-swaps").show(ui, |ui| {
        for (cut, add) in &swaps {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("− {cut}")).color(crate::theme::warn()));
                ui.label("→");
                let image = add.image.clone();
                ui.label(RichText::new(format!("+ {}", add.name)).color(crate::theme::good())).on_hover_ui(move |ui| {
                    ui.add(egui::Image::new(image.as_str()).max_width(240.0));
                });
            });
        }
    });
    ui.add_space(6.0);
}

/// The "Complete deck" button, its hover preview, and a line saying what it
/// can't fill.
#[allow(clippy::too_many_arguments)]
fn complete_button(
    ui: &mut egui::Ui,
    deck: &Deck,
    f: &Fill,
    targets: &Targets,
    tagged: &HashMap<&'static str, Vec<Card>>,
    edhrec: &EdhrecPlay,
    plan_pool: &[Pick],
    roles: &PlanRoles,
    keep: Keep,
    money: Option<Money>,
    budget_on: bool,
    (scroll, highlight): (bool, bool),
    edits: &mut Vec<Edit>,
) {
    let budgeted = money.as_ref().map(|m| m.left);
    let c = complete(deck, f, targets, tagged, edhrec, plan_pool, roles, keep, money);
    let n = c.picks.len() as u32 + c.basics;
    // Nothing to add (already at 100, or no suggestions left): no button.
    if n > 0 || f.unknown > 0 {
        ui.horizontal(|ui| {
            // Until every card's categories are known, it would double up.
            let ready = f.unknown == 0 && n > 0;
            let mut text = RichText::new(format!("Complete deck (adds {n})"));
            if highlight {
                text = text.strong().color(crate::theme::good());
            }
            let button = ui.add_enabled(ready, egui::Button::new(text));
            if scroll && ready {
                button.scroll_to_me(Some(egui::Align::Center));
                edits.push(Edit::ShownComplete);
            }
            let button = if f.unknown > 0 {
                button.on_disabled_hover_text("Wait until every card is sorted into categories.")
            } else {
                let mut names: Vec<String> = c.picks.iter().map(|p| p.name.clone()).collect();
                if c.basics > 0 {
                    names.push(format!("{} basic lands", c.basics));
                }
                let cost = match budgeted {
                    Some(left) => format!("\n\nCosts ${:.2} of the ${left:.2} the deck budget has left.", c.spend),
                    None => String::new(),
                };
                button.on_hover_text(format!(
                    "Fills the deck to 100. First the suggestions that fill the most of what the template \
                     is missing (cards that do two jobs first, without overfilling a category), then the \
                     cards with the best synergy with this commander.{cost}\n\n{}",
                    names.join(", ")
                ))
            };
            if button.clicked() {
                edits.push(Edit::AddMany(c.picks.clone(), c.basics));
            }
        });
    }
    if f.unknown == 0 && c.out_of_money {
        let at = deck.count() + c.picks.len() as u32 + c.basics;
        ui.colored_label(
            crate::theme::warn(),
            format!("The deck budget only stretches to {at} of {DECK_SIZE} cards, even with the cheapest suggestions."),
        );
    }
    if f.unknown == 0 && !c.still_short.is_empty() {
        let left: Vec<String> = c.still_short.iter().map(|(cat, n)| format!("{} {n}", cat.label().to_lowercase())).collect();
        let why = if c.out_of_room {
            "the deck reaches 100 first"
        } else if budget_on {
            "there's nothing more to suggest within the budget"
        } else {
            "there's nothing more to suggest"
        };
        ui.label(RichText::new(format!("After that it would still be short: {}, as {why}.", left.join(", "))).weak());
    }
    ui.add_space(6.0);
}

fn progress(ui: &mut egui::Ui, have: u32, want: u32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(120.0, 10.0), egui::Sense::hover());
    let share = if want == 0 { 1.0 } else { (have as f32 / want as f32).min(1.0) };
    let colour = if have >= want { crate::theme::good() } else { crate::theme::warn() };
    ui.painter().rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
    let mut filled = rect;
    filled.set_width(rect.width() * share);
    ui.painter().rect_filled(filled, 3.0, colour);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(d: &mut Deck, name: &str, type_line: &str, roles: &[&str]) {
        d.add(name, name, Some(type_line.into()));
        d.set_roles(name, roles.iter().map(|s| s.to_string()).collect());
    }

    #[test]
    fn sorts_into_categories() {
        let mut d = Deck::new("c", "Cmd");
        d.auto_basics = false;
        card(&mut d, "Sol Ring", "Artifact", &["ramp"]);
        card(&mut d, "Rhystic Study", "Enchantment", &["draw"]);
        card(&mut d, "Swords to Plowshares", "Instant", &["removal"]);
        card(&mut d, "Wrath of God", "Sorcery", &["removal", "wipe"]);
        card(&mut d, "Bala Ged Recovery // Bala Ged Sanctuary", "Sorcery // Land", &["draw"]);
        card(&mut d, "Ramp And Draw", "Creature — Elf", &["ramp", "draw"]);
        card(&mut d, "Craterhoof Behemoth", "Creature — Beast", &[]);
        card(&mut d, "Ancient Tomb", "Land", &["ramp"]);
        d.add("x", "Not Looked Up", Some("Instant".into()));
        d.change_basic("Forest", 30);

        let f = fill(&d);
        let names = |c: Category| f.cards.get(c.label()).cloned().unwrap_or_default();
        assert_eq!(names(Category::Ramp), ["Ramp And Draw", "Sol Ring"], "the land isn't counted as ramp");
        assert_eq!(names(Category::Draw).len(), 3);
        assert_eq!(names(Category::Targeted), ["Swords to Plowshares"]);
        assert_eq!(names(Category::Mass), ["Wrath of God"], "a wipe isn't also targeted");
        assert_eq!(names(Category::Plan), ["Craterhoof Behemoth"]);
        assert_eq!(f.count(Category::Lands), 31);
        assert_eq!(f.unknown, 1);
    }

    fn scry(name: &str, type_line: &str) -> Card {
        serde_json::from_value(serde_json::json!({ "id": name, "name": name, "type_line": type_line })).unwrap()
    }

    fn plan(name: &str, type_line: Option<&str>) -> Pick {
        Pick {
            id: name.into(),
            name: name.into(),
            type_line: type_line.map(Into::into),
            image: String::new(),
            note: String::new(),
        }
    }

    /// One ramp, one draw and one plan card short; a card that's both ramp
    /// and draw should be chosen over two single-job cards, even ones played
    /// more; lands and cards already in never come back.
    #[test]
    fn complete_prefers_two_job_cards() {
        let mut d = Deck::new("c", "Cmd");
        d.auto_basics = false;
        d.set_land_target(35);
        d.change_basic("Forest", 35); // land target met
        card(&mut d, "Sol Ring", "Artifact", &["ramp"]);
        let targets = Targets { lands: 35, ramp: 2, draw: 1, targeted: 0, mass: 0, plan: 1 };
        let tagged: HashMap<&'static str, Vec<Card>> = [
            (
                Category::Ramp.label(),
                vec![scry("Sol Ring", "Artifact"), scry("Arcane Signet", "Artifact"), scry("Ramp Draw", "Creature")],
            ),
            (Category::Draw.label(), vec![scry("Rhystic Study", "Enchantment"), scry("Ramp Draw", "Creature")]),
        ]
        .into();
        let edhrec: EdhrecPlay =
            [("Arcane Signet".to_string(), (0.9, 0.0)), ("Rhystic Study".to_string(), (0.9, 0.0))].into();
        let pool = vec![
            plan("Rhystic Study", None),
            plan("Command Tower", Some("Land")),
            plan("Craterhoof", None),
            plan("Second Plan", None),
        ];
        let c = complete(&d, &fill(&d), &targets, &tagged, &edhrec, &pool, &PlanRoles::new(), &|_| true, None);
        let names: Vec<&str> = c.picks.iter().map(|p| p.name.as_str()).collect();
        // The gaps first (two-job card, then the plan card), then the rest
        // to fill toward 100: a plan card before anything that would push
        // the full draw and ramp categories over their targets.
        assert_eq!(names, ["Ramp Draw", "Craterhoof", "Second Plan", "Rhystic Study", "Arcane Signet"]);
        assert!(c.still_short.is_empty());
        assert!(!c.out_of_room);
        assert_eq!(c.basics, 0);
    }

    /// Plenty of candidates: it stops at exactly 100, adding the missing
    /// lands as basics when automatic basics are off.
    #[test]
    fn complete_fills_to_exactly_100() {
        let mut d = Deck::new("c", "Cmd");
        d.auto_basics = false;
        d.set_land_target(36);
        d.change_basic("Forest", 30); // 6 lands short
        let targets = Targets { lands: 36, ramp: 1, draw: 0, targeted: 0, mass: 0, plan: 0 };
        let many: Vec<Card> = (0..200).map(|i| scry(&format!("Card {i}"), "Artifact")).collect();
        let tagged: HashMap<&'static str, Vec<Card>> = [(Category::Ramp.label(), many)].into();
        let c = complete(&d, &fill(&d), &targets, &tagged, &EdhrecPlay::new(), &[], &PlanRoles::new(), &|_| true, None);
        assert_eq!(c.basics, 6);
        assert_eq!(d.count() + c.picks.len() as u32 + c.basics, 100);
    }

    /// With the Budget switch on, nothing it turns down is suggested or
    /// added, and a tagged card turned down never sneaks back in as a plan
    /// card through the plan pool.
    #[test]
    fn complete_respects_budget() {
        let mut d = Deck::new("c", "Cmd");
        d.change_basic("Forest", 36);
        let targets = Targets { lands: 36, ramp: 1, draw: 0, targeted: 0, mass: 0, plan: 1 };
        let tagged: HashMap<&'static str, Vec<Card>> =
            [(Category::Ramp.label(), vec![scry("Mana Crypt", "Artifact"), scry("Mind Stone", "Artifact")])].into();
        let pool = vec![plan("Mana Crypt", None), plan("The Great Henge", None), plan("Cheap Plan", None)];
        let cheap = |id: &str| !matches!(id, "Mana Crypt" | "The Great Henge");
        let c = complete(&d, &fill(&d), &targets, &tagged, &EdhrecPlay::new(), &pool, &PlanRoles::new(), &cheap, None);
        let mut names: Vec<&str> = c.picks.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["Cheap Plan", "Mind Stone"]);
        let shown = picks(&tagged[Category::Ramp.label()], &d, &EdhrecPlay::new(), &cheap);
        assert_eq!(shown.len(), 1);
        assert!(plan_picks(pool, &d, &tagged, &PlanRoles::new(), &cheap).iter().all(|p| p.name == "Cheap Plan"));
    }

    /// Deck value: 3 slots, $10 left. The best card ($8) can't be taken,
    /// since the two cheapest others ($1 + $2) would then cost $11; it picks
    /// so that all 3 slots fill within $10.
    #[test]
    fn complete_fits_the_deck_value() {
        let mut d = Deck::new("c", "Cmd");
        d.auto_basics = false;
        d.set_land_target(25);
        d.change_basic("Forest", 25);
        for i in 0..71 {
            card(&mut d, &format!("Plan {i}"), "Creature", &[]);
        }
        assert_eq!(d.count(), 97);
        let targets = Targets { lands: 25, ramp: 0, draw: 0, targeted: 0, mass: 0, plan: 0 };
        let tagged: HashMap<&'static str, Vec<Card>> = [(
            Category::Ramp.label(),
            vec![scry("Eight", "Artifact"), scry("Five", "Artifact"), scry("Two", "Artifact"), scry("One", "Artifact"), scry("Unpriced", "Artifact")],
        )]
        .into();
        // Most played first: the dearest is the most played.
        let edhrec: EdhrecPlay = [("Eight", 0.9), ("Five", 0.8), ("Two", 0.2), ("One", 0.1), ("Unpriced", 1.0)]
            .into_iter()
            .map(|(n, s)| (n.to_string(), (s, 0.0)))
            .collect();
        let price = |id: &str| match id {
            "Eight" => Some(8.0),
            "Five" => Some(5.0),
            "Two" => Some(2.0),
            "One" => Some(1.0),
            _ => None,
        };
        let money = Money { left: 10.0, price: &price, basic_price: 0.0 };
        let c = complete(&d, &fill(&d), &targets, &tagged, &edhrec, &[], &PlanRoles::new(), &|_| true, Some(money));
        let mut names: Vec<&str> = c.picks.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["Five", "One", "Two"], "fills all 3 within $10");
        assert!((c.spend - 8.0).abs() < 0.001);
        assert!(!c.out_of_money);

        // $2.50 buys only two of the cheapest: it stops short, and says why.
        let money = Money { left: 2.5, price: &price, basic_price: 0.0 };
        let c = complete(&d, &fill(&d), &targets, &tagged, &edhrec, &[], &PlanRoles::new(), &|_| true, Some(money));
        let mut names: Vec<&str> = c.picks.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        // Two cards would be at least $1 + $2 = $3: only one fits, and then
        // the more played of those that fit ($2 "Two" over $1 "One").
        assert_eq!(names, ["Two"]);
        assert!(c.out_of_money && !c.out_of_room);
    }

    /// A plan-pool card that really is ramp (the tag searches missed it) is
    /// a ramp candidate, not a plan card: it isn't suggested as a plan card,
    /// and Complete deck counts it toward ramp.
    #[test]
    fn looked_up_roles_reclassify_plan_candidates() {
        let mut d = Deck::new("c", "Cmd");
        d.set_land_target(36);
        d.change_basic("Forest", 36);
        let targets = Targets { lands: 36, ramp: 1, draw: 0, targeted: 0, mass: 0, plan: 1 };
        let tagged: HashMap<&'static str, Vec<Card>> = HashMap::new();
        let pool = vec![plan("Ruby, Daring Tracker", None), plan("Real Plan", None)];
        let roles: PlanRoles = [
            ("Ruby, Daring Tracker".to_string(), vec!["ramp".to_string()]),
            ("Real Plan".to_string(), vec![]),
        ]
        .into();
        let shown = plan_picks(pool.clone(), &d, &tagged, &roles, &|_| true);
        assert_eq!(shown.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Real Plan"]);
        // With room for just these two, Ruby fills ramp and Real Plan fills plan.
        for i in 0..61 {
            card(&mut d, &format!("Filler {i}"), "Creature", &["draw"]);
        }
        assert_eq!(d.count(), 98);
        let c = complete(&d, &fill(&d), &targets, &tagged, &EdhrecPlay::new(), &pool, &roles, &|_| true, None);
        let mut names: Vec<&str> = c.picks.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["Real Plan", "Ruby, Daring Tracker"]);
        assert!(c.still_short.is_empty(), "{:?}", c.still_short);
    }

    /// With every target met, the last slots go to the card with the best
    /// synergy for this commander that doesn't push a full category over,
    /// not to the most played ramp staple.
    #[test]
    fn filling_past_targets_avoids_overfull_categories() {
        let mut d = Deck::new("c", "Cmd");
        d.set_land_target(36);
        d.change_basic("Forest", 36);
        card(&mut d, "Ramp 1", "Artifact", &["ramp"]);
        for i in 0..61 {
            card(&mut d, &format!("Plan {i}"), "Creature", &[]);
        }
        assert_eq!(d.count(), 99, "room for one more");
        let targets = Targets { lands: 36, ramp: 1, draw: 0, targeted: 0, mass: 0, plan: 1 };
        let tagged: HashMap<&'static str, Vec<Card>> = [(Category::Ramp.label(), vec![scry("Staple", "Artifact")])].into();
        let edhrec: EdhrecPlay =
            [("Staple".to_string(), (0.9, 0.05)), ("Synergy Plan".to_string(), (0.3, 0.6))].into();
        let pool = vec![plan("Synergy Plan", None)];
        let c = complete(&d, &fill(&d), &targets, &tagged, &edhrec, &pool, &PlanRoles::new(), &|_| true, None);
        assert_eq!(c.picks.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Synergy Plan"]);
    }

    /// A full deck with removal to spare and plan cards short (James's
    /// H.E.R.B.I.E. deck, 2026-12-03, in miniature): the swaps cut the
    /// removal past its target, least played first, and never a card whose
    /// cut would leave a category short (the ramp spell that's also removal,
    /// with ramp at its target).
    #[test]
    fn rebalance_swaps_extra_removal_for_plan_cards() {
        let mut d = Deck::new("c", "Cmd");
        d.set_land_target(36);
        d.change_basic("Forest", 36);
        card(&mut d, "Ramp Removal", "Artifact", &["ramp", "removal"]);
        for i in 0..5 {
            card(&mut d, &format!("Removal {i}"), "Instant", &["removal"]);
        }
        for i in 0..57 {
            card(&mut d, &format!("Plan {i}"), "Creature", &[]);
        }
        assert_eq!(d.count(), 100);
        // Targeted 6 / 3, plan 57 / 60, ramp 1 / 1.
        let targets = Targets { lands: 36, ramp: 1, draw: 0, targeted: 3, mass: 0, plan: 60 };
        let edhrec: EdhrecPlay = (0..5).map(|i| (format!("Removal {i}"), (i as f32 / 10.0, 0.0))).collect();
        let pool = vec![plan("New A", None), plan("New B", None), plan("New C", None), plan("New D", None)];
        let swaps = rebalance(&d, &fill(&d), &targets, &edhrec, pool, None);
        let pairs: Vec<(&str, &str)> = swaps.iter().map(|(c, p)| (c.as_str(), p.name.as_str())).collect();
        assert_eq!(pairs, [("Removal 0", "New A"), ("Removal 1", "New B"), ("Removal 2", "New C")]);
    }

    /// With room left, Complete deck adds the plan cards: no swaps.
    #[test]
    fn rebalance_leaves_room_to_complete_deck() {
        let mut d = Deck::new("c", "Cmd");
        d.set_land_target(36);
        d.change_basic("Forest", 36);
        for i in 0..5 {
            card(&mut d, &format!("Removal {i}"), "Instant", &["removal"]);
        }
        let targets = Targets { lands: 36, ramp: 0, draw: 0, targeted: 1, mass: 0, plan: 30 };
        let swaps = rebalance(&d, &fill(&d), &targets, &EdhrecPlay::new(), vec![plan("New A", None)], None);
        assert!(swaps.is_empty());
    }

    /// The plan search backs EDHREC's pool up: Complete deck reaches for
    /// it once the pool is spent, rather than overfilling removal.
    #[test]
    fn plan_search_backs_up_the_pool() {
        let mut d = Deck::new("c", "Cmd");
        d.set_land_target(36);
        d.change_basic("Forest", 36);
        for i in 0..61 {
            card(&mut d, &format!("Plan {i}"), "Creature", &[]);
        }
        assert_eq!(d.count(), 98, "room for two");
        let targets = Targets { lands: 36, ramp: 0, draw: 0, targeted: 0, mass: 0, plan: 63 };
        let tagged: HashMap<&'static str, Vec<Card>> = [
            (Category::Targeted.label(), vec![scry("More Removal", "Instant")]),
            (Category::Plan.label(), vec![scry("Searched Plan", "Creature")]),
        ]
        .into();
        let pool = vec![plan("Pool Plan", None)];
        let c = complete(&d, &fill(&d), &targets, &tagged, &EdhrecPlay::new(), &pool, &PlanRoles::new(), &|_| true, None);
        assert_eq!(c.picks.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Pool Plan", "Searched Plan"]);
        let shown = plan_picks(pool, &d, &tagged, &PlanRoles::new(), &|_| true);
        assert_eq!(shown.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Pool Plan", "Searched Plan"]);
    }

    /// Deck value spreads the money: with $4 for 4 slots, the $3 favourite
    /// isn't the first pick (it would leave 33 cents a slot); once cheap
    /// cards have filled most slots, what's left can afford it.
    #[test]
    fn deck_value_spreads_the_money() {
        let mut d = Deck::new("c", "Cmd");
        d.auto_basics = false;
        d.set_land_target(25);
        d.change_basic("Forest", 25);
        for i in 0..70 {
            card(&mut d, &format!("Have {i}"), "Creature", &["draw"]);
        }
        assert_eq!(d.count(), 96, "4 slots");
        let targets = Targets { lands: 25, ramp: 0, draw: 0, targeted: 0, mass: 0, plan: 4 };
        let pool: Vec<Pick> = ["Dear", "C1", "C2", "C3", "C4", "C5"].iter().map(|n| plan(n, None)).collect();
        let edhrec: EdhrecPlay = [("Dear".to_string(), (0.9, 0.9))].into();
        let price = |id: &str| Some(if id == "Dear" { 3.0 } else { 0.2 });
        let money = Money { left: 4.0, price: &price, basic_price: 0.0 };
        let c = complete(&d, &fill(&d), &targets, &HashMap::new(), &edhrec, &pool, &PlanRoles::new(), &|_| true, Some(money));
        let names: Vec<&str> = c.picks.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names.len(), 4);
        assert_ne!(names[0], "Dear", "{names:?}");
        assert!(c.spend <= 4.0 + 0.001, "spent {}", c.spend);
    }

    /// Basics that count toward the budget: the ones Complete deck will add
    /// are paid for first, so the cards picked leave room for them.
    #[test]
    fn complete_pays_for_the_basics_to_come() {
        let mut d = Deck::new("c", "Cmd");
        d.auto_basics = false;
        d.set_land_target(26); // one land still to come
        d.change_basic("Forest", 25);
        for i in 0..71 {
            card(&mut d, &format!("Plan {i}"), "Creature", &[]);
        }
        let targets = Targets { lands: 26, ramp: 0, draw: 0, targeted: 0, mass: 0, plan: 0 };
        let tagged: HashMap<&'static str, Vec<Card>> = [(
            Category::Ramp.label(),
            vec![scry("Eight", "Artifact"), scry("Five", "Artifact"), scry("Two", "Artifact"), scry("One", "Artifact")],
        )]
        .into();
        let edhrec: EdhrecPlay = [("Eight", 0.9), ("Five", 0.8), ("Two", 0.2), ("One", 0.1)]
            .into_iter()
            .map(|(n, s)| (n.to_string(), (s, 0.0)))
            .collect();
        let price = |id: &str| match id {
            "Eight" => Some(8.0),
            "Five" => Some(5.0),
            "Two" => Some(2.0),
            "One" => Some(1.0),
            _ => None,
        };
        let run = |basic_price: f32| {
            let money = Money { left: 10.0, price: &price, basic_price };
            let c = complete(&d, &fill(&d), &targets, &tagged, &edhrec, &[], &PlanRoles::new(), &|_| true, Some(money));
            let mut names: Vec<String> = c.picks.iter().map(|p| p.name.clone()).collect();
            names.sort_unstable();
            (names, c.basics, c.spend)
        };
        // Basics free: $10 on two cards, Eight and Two.
        let (names, basics, spend) = run(0.0);
        assert_eq!((names, basics), (vec!["Eight".to_string(), "Two".to_string()], 1));
        assert!((spend - 10.0).abs() < 0.001, "spent {spend}");
        // A basic at $2: $8 for the cards, so Eight no longer fits beside one.
        let (names, basics, spend) = run(2.0);
        assert_eq!((names, basics), (vec!["Five".to_string(), "Two".to_string()], 1));
        assert!((spend - 9.0).abs() < 0.001 && spend <= 10.0, "spent {spend}, the basic included");
    }

    #[test]
    fn roles_to_categories() {
        let r = |v: &[&str]| categories_for(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(r(&["ramp", "draw"]), [Category::Ramp, Category::Draw]);
        assert_eq!(r(&["removal", "wipe"]), [Category::Mass], "a wipe isn't also targeted");
        assert_eq!(r(&["removal"]), [Category::Targeted]);
        assert_eq!(r(&[]), [Category::Plan]);
    }

    /// Room is 100 minus the deck minus lands still to come.
    #[test]
    fn complete_stops_at_100_keeping_room_for_lands() {
        let mut d = Deck::new("c", "Cmd");
        d.auto_basics = false;
        d.set_land_target(36);
        d.change_basic("Forest", 34); // 2 lands still to come
        for i in 0..62 {
            card(&mut d, &format!("Plan {i}"), "Creature", &[]);
        }
        // 1 + 62 + 34 = 97, minus 2 for lands: room for 1.
        let targets = Targets { lands: 36, ramp: 3, draw: 0, targeted: 0, mass: 0, plan: 0 };
        let tagged: HashMap<&'static str, Vec<Card>> =
            [(Category::Ramp.label(), vec![scry("A", "Artifact"), scry("B", "Artifact"), scry("C", "Artifact")])].into();
        let c = complete(&d, &fill(&d), &targets, &tagged, &EdhrecPlay::new(), &[], &PlanRoles::new(), &|_| true, None);
        assert_eq!(c.picks.len(), 1);
        assert!(c.out_of_room);
        assert_eq!(c.still_short, vec![(Category::Ramp, 2)]);
        assert_eq!(c.basics, 2);
    }

    #[test]
    fn picks_rank_this_commanders_cards_first() {
        let mut d = Deck::new("c", "Cmd");
        d.add("sr", "Sol Ring", None);
        let candidates =
            vec![scry("Sol Ring", "Artifact"), scry("Arcane Signet", "Artifact"), scry("Cultivate", "Sorcery"), scry("Cmd", "Creature")];
        let edhrec: EdhrecPlay = [("Cultivate".to_string(), (0.4, 0.1)), ("Arcane Signet".to_string(), (0.9, 0.0))].into();
        let p = picks(&candidates, &d, &edhrec, &|_| true);
        let names: Vec<&str> = p.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Arcane Signet", "Cultivate"], "in deck and the commander left out; most played first");
        assert!(p[0].note.contains("90%"));
    }

    #[test]
    fn plan_picks_skip_other_categories_and_lands() {
        let d = Deck::new("c", "Cmd");
        let tagged: HashMap<&'static str, Vec<Card>> = [("Ramp", vec![scry("Cultivate", "Sorcery")])].into();
        let pick = |name: &str, t: Option<&str>| Pick {
            id: name.into(),
            name: name.into(),
            type_line: t.map(String::from),
            image: String::new(),
            note: String::new(),
        };
        let pool = vec![pick("Cultivate", None), pick("Rogue's Passage", Some("Land")), pick("Craterhoof Behemoth", None)];
        let names: Vec<String> = plan_picks(pool, &d, &tagged, &PlanRoles::new(), &|_| true).into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["Craterhoof Behemoth"]);
    }

    /// Hits Scryfall: `cargo test live_suggestion -- --ignored`.
    #[test]
    #[ignore]
    fn live_suggestion_searches() {
        let id: Vec<String> = ["G", "W"].iter().map(|s| s.to_string()).collect();
        let s = crate::scryfall::block(load_suggestions(&id, Some(1.0))).unwrap();
        for cat in [Category::Ramp, Category::Draw, Category::Targeted, Category::Mass, Category::Plan] {
            let cards = &s[cat.label()];
            assert!(cards.len() >= 20, "{}: only {}", cat.label(), cards.len());
            // How many a card cap of $1 leaves (what Budget would allow).
            let cheap = cards.iter().filter(|c| c.prices.usd.as_deref().and_then(|p| p.parse::<f32>().ok()).is_some_and(|p| p < 1.0)).count();
            println!("{}: {} cards, {cheap} under $1", cat.label(), cards.len());
            assert!(cards.iter().all(|c| c.color_identity.iter().all(|x| x == "G" || x == "W")));
            let top: Vec<&str> = cards.iter().take(4).map(|c| c.name.as_str()).collect();
            println!("{}: {top:?}", cat.label());
        }
    }

    #[test]
    fn command_zone_numbers() {
        assert_eq!(Targets::default(), COMMAND_ZONE);
        let t = COMMAND_ZONE;
        assert_eq!(t.lands + t.ramp + t.draw + t.targeted + t.mass + t.plan, 108, "9 more than 99: overlap");
    }

    /// Hits Scryfall: `cargo test live_roles -- --ignored`.
    #[test]
    #[ignore]
    fn live_roles() {
        let names: Vec<String> =
            ["Sol Ring", "Rhystic Study", "Swords to Plowshares", "Wrath of God", "Craterhoof Behemoth"]
                .iter()
                .map(|s| s.to_string())
                .collect();
        let roles = crate::scryfall::block(look_up_roles(&names)).unwrap();
        assert!(roles["Sol Ring"].contains(&"ramp".to_string()));
        assert!(roles["Rhystic Study"].contains(&"draw".to_string()));
        assert!(roles["Swords to Plowshares"].contains(&"removal".to_string()));
        assert!(roles["Wrath of God"].contains(&"wipe".to_string()));
        println!("{roles:?}");
    }
}
