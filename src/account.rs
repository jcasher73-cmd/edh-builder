//! Accounts: signing in (email and password, Discord or Google) and keeping
//! decks in the account, so they follow you to any browser, with a public
//! link for any deck. The server is `api/index.php`, published beside the
//! app (see its header for how sign-in and storage work).
//!
//! Signed out, decks stay in this browser as before. Signing in copies the
//! browser's decks into the account (where the account has no newer copy),
//! and from then on every save goes to both: the browser at once, the
//! account a moment later. Opening a deck checks the account for a newer
//! copy saved from another device. Between two copies the later save wins.

use crate::deck::{self, Deck};
use crate::net;
use crate::scryfall::{self, Card};
use crate::touch_keyboard::note;
use eframe::egui::{self, RichText};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;

/// Where the app lives, for public links.
const SITE: &str = "https://mtgjim.com/edh/";

#[derive(Debug, Clone, Deserialize)]
pub struct User {
    pub name: String,
    pub email: Option<String>,
    /// How this account can sign in: "email", "discord", "google".
    #[serde(default)]
    pub via: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Me {
    pub user: Option<User>,
    /// The sign-in ways the server has set up.
    #[serde(default)]
    pub providers: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeckInfo {
    pub slug: String,
    pub commander_name: String,
    pub cards: u32,
    pub saved_at: u64,
    pub public_id: Option<String>,
}

fn field<T: DeserializeOwned>(mut v: serde_json::Value, name: &str) -> Result<T, String> {
    serde_json::from_value(v[name].take()).map_err(|e| format!("the server's reply didn't make sense: {e}"))
}

pub async fn me() -> Result<Me, String> {
    serde_json::from_value(net::api("a=me", None).await?).map_err(|e| e.to_string())
}

pub async fn sign_in(email: String, password: String) -> Result<User, String> {
    field(net::api("a=login", Some(&json!({ "email": email, "password": password }))).await?, "user")
}

pub async fn sign_up(email: String, password: String, name: String) -> Result<User, String> {
    let body = json!({ "email": email, "password": password, "name": name });
    field(net::api("a=signup", Some(&body)).await?, "user")
}

pub async fn forgot(email: String) -> Result<(), String> {
    net::api("a=forgot", Some(&json!({ "email": email }))).await.map(|_| ())
}

pub async fn reset(token: String, password: String) -> Result<User, String> {
    field(net::api("a=reset", Some(&json!({ "token": token, "password": password }))).await?, "user")
}

pub async fn sign_out() -> Result<(), String> {
    net::api("a=logout", Some(&json!({}))).await.map(|_| ())
}

pub async fn decks() -> Result<Vec<DeckInfo>, String> {
    field(net::api("a=decks", None).await?, "decks")
}

/// The account's copy of a deck, if it has one.
pub async fn get_deck(slug: &str) -> Result<Option<Deck>, String> {
    field(net::api(&format!("a=deck&slug={}", urlencoding::encode(slug)), None).await?, "deck")
}

/// Saves the deck in the account. `Ok(false)`: the account already had a
/// newer copy (saved from another device) and kept it.
pub async fn put_deck(deck: &Deck) -> Result<bool, String> {
    let body = json!({ "slug": deck.slug(), "saved_at": deck.saved_at, "deck": deck });
    let kept: String = field(net::api("a=deck_put", Some(&body)).await?, "kept")?;
    Ok(kept == "yours")
}

pub async fn delete_deck(slug: String) -> Result<(), String> {
    net::api("a=deck_delete", Some(&json!({ "slug": slug }))).await.map(|_| ())
}

/// Turns a deck's public link on or off; its id when on.
pub async fn set_public(slug: String, on: bool) -> Result<Option<String>, String> {
    field(net::api("a=deck_public", Some(&json!({ "slug": slug, "on": on }))).await?, "public_id")
}

/// A public deck, its owner's name, and its commander.
pub async fn public_deck(id: String) -> Result<(Deck, String, Card), String> {
    let v = net::api(&format!("a=public&id={}", urlencoding::encode(&id)), None).await?;
    let owner: String = field(v.clone(), "owner")?;
    let deck: Deck = field(v, "deck")?;
    let card = scryfall::card(&deck.commander_id).await?.ok_or("its commander couldn't be found on Scryfall")?;
    Ok((deck, owner, card))
}

/// Copies this browser's decks into the account where the account has no
/// copy or an older one. How many were copied.
pub async fn copy_browser_decks(local: Vec<Deck>) -> Result<usize, String> {
    let server: HashMap<String, u64> = decks().await?.into_iter().map(|d| (d.slug, d.saved_at)).collect();
    let mut copied = 0;
    for mut d in local {
        if d.cards.is_empty() {
            continue;
        }
        if d.saved_at == 0 {
            // Saved before decks carried a time: older than anything since.
            d.saved_at = 1;
        }
        if server.get(&d.slug()).is_none_or(|&t| t < d.saved_at) && put_deck(&d).await? {
            copied += 1;
        }
    }
    Ok(copied)
}

pub fn public_link(id: &str) -> String {
    format!("{SITE}#pub={id}")
}

/// What came back from the server, for the app to act on.
pub enum Msg {
    Me(Result<Me, String>),
    /// Signed in, signed up, or a new password set.
    Signed(Result<User, String>),
    SignedOut,
    ForgotSent(Result<(), String>),
    List(Result<Vec<DeckInfo>, String>),
    /// The browser's decks were copied into the account: how many.
    Copied(Result<usize, String>),
    Uploaded { slug: String, saved_at: u64, result: Result<bool, String> },
    /// The account's copy of the open deck (`None`: it has none).
    Checked { slug: String, result: Result<Option<Deck>, String> },
    /// A deck from My decks, ready to open with its commander.
    Opened(Result<(Deck, Card), String>),
    PublicSet { slug: String, result: Result<Option<String>, String> },
    Deleted(Result<(), String>),
    /// A public link's deck, its owner, its commander.
    PublicDeck(Result<(Deck, String, Card), String>),
}

#[derive(PartialEq)]
pub enum Mode {
    SignIn,
    SignUp,
    /// Choosing a new password from an emailed link.
    Reset(String),
}

pub struct State {
    /// Who's signed in; `None` while asking the server.
    pub me: Option<Result<Me, String>>,
    pub sign_in_open: bool,
    pub decks_open: bool,
    pub mode: Mode,
    pub email: String,
    pub password: String,
    pub password2: String,
    pub name: String,
    pub busy: bool,
    /// The Sign in window's last result: (is it good news, text).
    pub message: Option<(bool, String)>,
    /// The account's decks; `None` while loading.
    pub list: Option<Result<Vec<DeckInfo>, String>>,
    /// My decks' last result or problem.
    pub list_note: Option<String>,
    /// The deck whose Delete was clicked once (click again to delete).
    pub confirm_delete: Option<String>,
    /// Per deck: the `saved_at` the account is known to have. A deck isn't
    /// uploaded until the account's copy has been checked.
    pub in_account: HashMap<String, u64>,
    pub uploading: bool,
    pub upload_error: Option<String>,
    /// After a failed upload, not before this (ms since 1970).
    pub retry_at: u64,
}

impl State {
    pub fn new() -> Self {
        State {
            me: None,
            sign_in_open: false,
            decks_open: false,
            mode: Mode::SignIn,
            email: String::new(),
            password: String::new(),
            password2: String::new(),
            name: String::new(),
            busy: false,
            message: None,
            list: None,
            list_note: None,
            confirm_delete: None,
            in_account: HashMap::new(),
            uploading: false,
            upload_error: None,
            retry_at: 0,
        }
    }

    pub fn user(&self) -> Option<&User> {
        self.me.as_ref()?.as_ref().ok()?.user.as_ref()
    }

    pub fn signed_in(&self) -> bool {
        self.user().is_some()
    }

    fn providers(&self) -> &[String] {
        self.me.as_ref().and_then(|m| m.as_ref().ok()).map(|m| m.providers.as_slice()).unwrap_or(&[])
    }

    pub fn set_user(&mut self, user: Option<User>) {
        let providers = self.providers().to_vec();
        self.me = Some(Ok(Me { user, providers }));
        self.in_account.clear();
        self.list = None;
    }
}

/// What a click in the account windows asks for.
pub enum Action {
    SignIn,
    SignUp,
    Forgot,
    Reset(String),
    /// Off to Discord or Google.
    Provider(String),
    Refresh,
    /// Open a deck: from the account (by slug) or this browser.
    Open { slug: String, local: Option<Deck> },
    Delete { slug: String, commander_name: String },
    Public { slug: String, on: bool },
}

impl User {
    /// "jim@example.com, with Discord or email"
    pub fn describe(&self) -> String {
        let ways: Vec<&str> = self.via.iter().map(|v| provider_label(v)).collect();
        let who = self.email.as_deref().unwrap_or(&self.name);
        if ways.is_empty() {
            who.to_string()
        } else {
            format!("{who}, with {}", ways.join(" or "))
        }
    }
}

fn provider_label(p: &str) -> &str {
    match p {
        "discord" => "Discord",
        "google" => "Google",
        _ => "email",
    }
}

/// The Sign in window (also: create an account, choose a new password).
pub fn sign_in_window(ctx: &egui::Context, st: &mut State, window: egui::Window) -> Option<Action> {
    let mut action = None;
    let mut open = st.sign_in_open;
    window.open(&mut open).show(ctx, |ui| {
        if let Mode::Reset(token) = &st.mode {
            let token = token.clone();
            ui.label("Choose a new password (at least 8 characters).");
            note(ui.add(egui::TextEdit::singleline(&mut st.password).password(true).hint_text("New password")));
            note(ui.add(egui::TextEdit::singleline(&mut st.password2).password(true).hint_text("The same again")));
            let ready = st.password.len() >= 8 && st.password == st.password2;
            if ui.add_enabled(ready && !st.busy, egui::Button::new("Set password and sign in")).clicked() {
                action = Some(Action::Reset(token));
            }
            if !st.password2.is_empty() && st.password != st.password2 {
                ui.colored_label(crate::theme::warn(), "The two passwords don't match.");
            }
        } else {
            let providers = st.providers().to_vec();
            for p in providers.iter().filter(|p| *p != "email") {
                let label = format!("Sign in with {}", provider_label(p));
                if ui.add_sized([260.0, 32.0], egui::Button::new(RichText::new(label).size(16.0))).clicked() {
                    action = Some(Action::Provider(p.clone()));
                }
            }
            if providers.len() > 1 {
                ui.add_space(6.0);
                ui.label(RichText::new("Or with your email:").weak());
            }
            let signing_up = st.mode == Mode::SignUp;
            if signing_up {
                note(ui.add(egui::TextEdit::singleline(&mut st.name).hint_text("Your name (shown on public decks)")));
            }
            note(ui.add(egui::TextEdit::singleline(&mut st.email).hint_text("Email")));
            let pw = note(ui.add(egui::TextEdit::singleline(&mut st.password).password(true).hint_text(if signing_up {
                "Password (at least 8 characters)"
            } else {
                "Password"
            })));
            let enter = pw.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ready = !st.busy && st.email.contains('@') && !st.password.is_empty();
            ui.horizontal(|ui| {
                if signing_up {
                    if ui.add_enabled(ready, egui::Button::new("Create account")).clicked() || (ready && enter) {
                        action = Some(Action::SignUp);
                    }
                    if ui.link("I already have an account").clicked() {
                        st.mode = Mode::SignIn;
                        st.message = None;
                    }
                } else {
                    if ui.add_enabled(ready, egui::Button::new("Sign in")).clicked() || (ready && enter) {
                        action = Some(Action::SignIn);
                    }
                    if ui.link("Create an account").clicked() {
                        st.mode = Mode::SignUp;
                        st.message = None;
                    }
                }
            });
            if !signing_up && ui.link("Forgot password?").clicked() {
                if st.email.contains('@') {
                    action = Some(Action::Forgot);
                } else {
                    st.message = Some((false, "Type your email above first.".into()));
                }
            }
        }
        if st.busy {
            ui.spinner();
        }
        if let Some((good, text)) = &st.message {
            let colour = if *good { crate::theme::info() } else { crate::theme::error() };
            ui.colored_label(colour, text);
        }
    });
    st.sign_in_open = open && st.sign_in_open;
    action
}

/// "5 minutes ago", "3 days ago".
fn ago(saved_at: u64) -> String {
    let mins = deck::now_ms().saturating_sub(saved_at) / 60_000;
    match mins {
        0 => "just now".into(),
        1..=59 => format!("{mins} min ago"),
        60..=1439 => format!("{} h ago", mins / 60),
        _ => format!("{} days ago", mins / 1440),
    }
}

/// My decks: the account's decks when signed in, else this browser's.
pub fn decks_window(ctx: &egui::Context, st: &mut State, window: egui::Window) -> Option<Action> {
    let mut action = None;
    let mut open = st.decks_open;
    window.open(&mut open).show(ctx, |ui| {
        if let Some(user) = st.user() {
            ui.label(format!("Saved in your account ({}): on any device you sign in on.", user.name));
            if ui.small_button("Refresh").clicked() {
                action = Some(Action::Refresh);
            }
        } else {
            ui.label("Saved in this browser only.");
            if ui.link("Sign in to keep them in your account and share them.").clicked() {
                st.sign_in_open = true;
            }
        }
        if let Some(note) = &st.list_note {
            ui.colored_label(crate::theme::info(), note);
        }
        ui.separator();
        // (slug, commander, cards, saved_at, public id, the browser's copy)
        let rows: Vec<(String, String, u32, u64, Option<String>, Option<Deck>)> = if st.signed_in() {
            match &st.list {
                None => {
                    ui.spinner();
                    return;
                }
                Some(Err(e)) => {
                    ui.colored_label(crate::theme::error(), format!("Couldn't load your decks: {e}"));
                    return;
                }
                Some(Ok(list)) => list
                    .iter()
                    .map(|d| (d.slug.clone(), d.commander_name.clone(), d.cards, d.saved_at, d.public_id.clone(), None))
                    .collect(),
            }
        } else {
            let mut local = Deck::all_saved();
            local.retain(|d| !d.cards.is_empty());
            local.sort_by_key(|d| std::cmp::Reverse(d.saved_at));
            local.into_iter().map(|d| (d.slug(), d.commander_name.clone(), d.count(), d.saved_at, None, Some(d))).collect()
        };
        if rows.is_empty() {
            ui.label(RichText::new("No decks yet: pick a commander and add a card.").weak());
            return;
        }
        let signed_in = st.signed_in();
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            for (slug, name, cards, saved_at, public_id, local) in rows {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Open").clicked() {
                        action = Some(Action::Open { slug: slug.clone(), local });
                    }
                    ui.label(RichText::new(&name).strong());
                    let when = if saved_at > 1 { format!(", saved {}", ago(saved_at)) } else { String::new() };
                    ui.label(RichText::new(format!("{cards} cards{when}")).weak());
                });
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(12.0);
                    if signed_in {
                        let mut public = public_id.is_some();
                        if ui
                            .checkbox(&mut public, "Public link")
                            .on_hover_text("Anyone with the link sees this deck as it is now, and as you change it")
                            .changed()
                        {
                            action = Some(Action::Public { slug: slug.clone(), on: public });
                        }
                        if let Some(id) = &public_id {
                            if ui.button("Copy link").on_hover_text(public_link(id)).clicked() {
                                ui.ctx().copy_text(public_link(id));
                                st.list_note = Some(format!("Copied the link to {name}."));
                            }
                        }
                    }
                    let asked = st.confirm_delete.as_deref() == Some(slug.as_str());
                    let label = if asked { "Really delete?" } else { "Delete" };
                    let b = ui.add(egui::Button::new(RichText::new(label).color(crate::theme::error())));
                    if b.clicked() {
                        if asked {
                            st.confirm_delete = None;
                            action = Some(Action::Delete { slug: slug.clone(), commander_name: name.clone() });
                        } else {
                            st.confirm_delete = Some(slug.clone());
                        }
                    }
                });
                ui.separator();
            }
        });
    });
    st.decks_open = open;
    action
}

#[cfg(test)]
mod tests {
    #[test]
    fn replies_parse() {
        let me: super::Me = serde_json::from_str(
            r#"{"user":{"name":"Jim","email":"j@example.com","via":["email","discord"]},"providers":["email","discord"]}"#,
        )
        .unwrap();
        assert_eq!(me.user.unwrap().via, ["email", "discord"]);
        let out: super::Me = serde_json::from_str(r#"{"user":null,"providers":["email"]}"#).unwrap();
        assert!(out.user.is_none());
        let list: Vec<super::DeckInfo> = super::field(
            serde_json::json!({"decks":[{"slug":"atraxa","commander_name":"Atraxa","cards":100,"saved_at":1764460000000u64,"public_id":null}]}),
            "decks",
        )
        .unwrap();
        assert_eq!((list[0].cards, list[0].public_id.is_none()), (100, true));
        assert_eq!(super::public_link("abc"), "https://mtgjim.com/edh/#pub=abc");
    }
}
