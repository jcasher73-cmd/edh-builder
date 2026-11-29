# EDH Builder

A desktop deck-building tool for Magic: The Gathering Commander, in Rust + egui.

## Run it

From this folder:

    cargo run

## What it does so far

1. **Find a commander.** Lists every card that may legally lead a Commander deck
   (Scryfall's `is:commander legal:commander`, so banned cards never appear),
   most played first. Filter by colour identity (exactly, or within) and by name
   or any Scryfall search syntax, e.g. `o:tokens`, `t:dragon`.
2. **Cards that work with it.** Pick a commander and it shows EDHREC's suggestions
   with synergy and play rate, sortable by category. If EDHREC has no page for that
   commander, it falls back to the most-played cards inside its colour identity.
3. **Your deck** (right-hand panel). Click **+** next to any suggestion to add
   it; a card already in shows ✓ (one copy of each, Commander's singleton
   rule). Cards are grouped by type and count toward 100, commander included;
   the count turns green at exactly 100 and red over it. Basic lands for the
   commander's colours have − / + buttons. Each commander keeps its own deck,
   saved after every change to `%APPDATA%\EDH Builder\decks\`, so picking a
   commander again brings its deck back.

   **Mana base…** (top of the deck panel) opens a window of land checkboxes;
   a ticked box means that land is in the deck:
   - *Triomes* (Ikoria and Streets of New Capenna) whose three colours all fit
     the commander, with an "Add all" box.
   - *Shock lands* whose two colours both fit, with an "Add all" box.
   - *Fetch lands* that find at least one of the commander's colours, with an
     "Add all" box.
   - *Utility lands*: a drop-down of EDHREC's ten most played for this commander.

4. **My inventory** (tab at the top). Your Mana Pool store: search by name or set
   code (as you type a name, a dropdown suggests matching card names from your
   store: ↑/↓ and Enter or Tab to pick, Esc to close, or click one), filter
   singles/sealed, sort by price, quantity or value. Type a new
   price or quantity into any row; edits turn blue (red if not valid yet).
   Nothing is sent until you press **Review & apply**, which lists every change
   old -> new and flags price cuts of 50%+ and listings going to zero. Only the
   fields you changed are sent.

   Log in with `MANAPOOL_EMAIL` and `MANAPOOL_ACCESS_TOKEN` environment
   variables, or type them into the tab (kept in memory only). Create the token
   in Mana Pool under Seller -> Integrations -> Mana Pool API.

Hover any card name to see the card.

## Data sources

- **Scryfall** (api.scryfall.com): card data and images. Requests are spaced 100 ms
  apart, per Scryfall's guidelines.
- **Mana Pool** (manapool.com/api/v1): your seller inventory. Written against
  API spec v0.65.0 (2026-11-23), which says it may change without notice.
- **EDHREC** (json.edhrec.com): synergy data. Not an official API; if suggestions
  break, run `cargo test -- --ignored` to check whether its format changed.

## Still to come

Legality checks beyond count and singleton (banned cards, colour identity of cards added by hand), deck analysis, import/export,
cheapest printings. Partner / background pairs aren't handled yet.
