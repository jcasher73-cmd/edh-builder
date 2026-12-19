# EDH Builder

A deck-building tool for Magic: The Gathering Commander, in Rust + egui, for
the browser: **https://mtgjim.com/edh/**, made for a Discord server and
friends, with accounts, share links and phone support.

**The website is the deck builder; the desktop app is only the Mana Pool
inventory tool** (decided 2026-12-02; before that, from 2026-11-29, the
desktop app had both but only the web was worked on). Both build from this
one crate: on the desktop the builder is compiled (and tested by
`cargo test`) but never shown, so the desktop window opens straight onto your
inventory.

## Run it

From this folder:

    cargo run

The browser build compiles with `cargo build --target wasm32-unknown-unknown`
(after `rustup target add wasm32-unknown-unknown`); `trunk serve` runs it as a
page locally.

The browser version is live at **https://mtgjim.com/edh/** (HostGator).
`.\publish-hostgator.ps1` release-builds it with Trunk into a temporary folder
(so `dist\` and `index.html` are untouched) and hands it to
`..\hostgator-publish.ps1`, which uploads, swaps it in and checks every live
file matches. `hostgator.htaccess` serves `.wasm` with the type browsers
require, compresses it, and makes browsers check for a newer copy on each
visit. wasm-opt (`data-wasm-opt="z"` in `index.html`) shrinks the release
build; Trunk downloads it on first use.

What differs between the two (everything else is shared):

- *Network*: the desktop runs each lookup on its own thread with blocking
  requests; the browser uses its own `fetch`. Both go through `net.rs`, which
  keeps requests 100 ms apart.
- *Saving*: `storage.rs` keeps decks and settings as files under
  `%APPDATA%\EDH Builder\` on the desktop, and in the browser's local storage
  on the web.
- *What each shows*: the website is the deck builder; the desktop app is
  **My inventory** and nothing else (it uses your Mana Pool seller login,
  which must never be in a web page). `InventoryApp` at the bottom of
  `main.rs` is the whole desktop window.

### Giving someone a copy of the desktop app

Written 2026-12-01 for handing it to a friend who sells on Mana Pool.

1. `cargo build --release` here, then send them
   `target\release\edh-builder.exe`, zipped (it's about 10 MB, right at
   Discord's free upload limit). It's the whole app: the icon and logo are
   built in, there's no installer, and they don't need Rust.
2. They put it anywhere and double-click it. The file isn't signed, so the
   first run shows "Windows protected your PC": **More info → Run anyway**.
3. The one thing it needs from outside is `VCRUNTIME140.dll` (Microsoft's
   C runtime), which nearly every Windows 10/11 PC already has. If it says
   that DLL is missing: install the "Visual C++ Redistributable (x64)".
4. Its settings go to their own `%APPDATA%\EDH Builder\`; nothing of yours
   goes with the file.

**Connecting their Mana Pool store**:

1. On manapool.com: **Seller → Integrations → Mana Pool API** → create an
   access token (`mpat_…`).
2. Either type their Mana Pool email and the token into the app
   (kept in memory only, so again each time the app opens), or set them once
   in PowerShell and the tab connects by itself (close and reopen the app
   first; `setx` reaches only programs started afterwards):

       setx MANAPOOL_EMAIL "their@email.com"
       setx MANAPOOL_ACCESS_TOKEN "mpat_..."

3. The token can change their live prices and quantities: keep it private,
   and if it leaks, delete it in Mana Pool and make a new one.

**Pull lists from the stock bot** can mix shops (every connected shop's
listings are in `/deck`). The same CSV works in both copies: **Add or remove
cards… → Remove** takes off the rows that match the store it's logged into
and lists the others as "Not in your inventory", leaving them alone.

The desktop app doesn't use EDH Builder accounts.

## Accounts and saved decks

The **Sign in** button (top right) offers Discord, Google, or an email and
password (with *Create an account* and *Forgot password?*, which emails a
link to choose a new one). Signed out, decks stay in the browser as before.

**Welcome on page load** (2026-11-29): opened plainly and signed out, the
page starts with the sign-in window in the middle, titled *Welcome*, with
**Continue as guest** and a *Don't ask again on this browser* box
(remembered as `guest-ok.json` in browser storage). It isn't shown when the
page was opened from a share link, a public deck link, a password-reset or
sign-in link, or the owner's feedback link.

Users are numbered in the order they join (`users.id`, auto-increment) and
each has a `created_at` time, so the first users can be listed with
`SELECT id, name, email, created_at FROM users ORDER BY id LIMIT 5`.

- Signing in copies the browser's decks into the account (unless the account
  has a newer copy), and from then on each save goes to the browser at once
  and to the account a moment later. Opening a deck picks up a newer copy
  saved on another device; between two copies the later save wins.
- **My decks** lists the account's decks (or, signed out, this browser's):
  Open, Delete (click twice), and **Public link**: anyone with the link
  (`…/edh/#pub=…`) opens the deck as it is now, so it follows your changes.
  Opening one gives the viewer their own copy, like a share link; their own
  deck for that commander is kept aside. Unticking makes the old link stop
  working.

### Suggestions / issues

A **Suggestions / issues** button in the menu bar (*Feedback* on phones)
lets anyone, signed in or not, send a suggestion or report a problem, with
an optional reply address (a signed-in user's is filled in). The app adds
where they were (tab, commander, card count). Each one is saved in the
database first, then emailed to `admin_email` from the server's settings,
with Reply-To set to the sender's address. Limit: 10 per hour per address.

Signed in as `admin_email`, your account menu shows **Feedback inbox (N
new)**: everything sent, newest first, with *Mark done*, *Reopen*, *Copy
email* and *Delete*, and a note on any whose email didn't go out. The
emails link to `…/edh/#feedback`, which opens the inbox (after signing in).

### The server

`api/index.php` (PHP 8.2, MySQL), published with the app into
`mtgjim.com/edh/api/` by `.\publish-hostgator.ps1`, which then checks it
answers. Its settings are in `~/edh-config.php` on HostGator: outside the
website, readable only by the account, never uploaded or in git. It holds the
database login (database and user `coppepub_edh`, made 2026-11-29 with a
generated password nobody has seen) and the Discord and Google app keys.
Tables are created on first use.

- Passwords are stored as bcrypt hashes; sessions as an HttpOnly cookie for
  the app's folder (only its SHA-256 is stored), 90 days.
- Anything that changes data must be a POST with the header `X-EDH: 1`, which
  another site's form can't send.
- Limits: 10 sign-ins per email per 15 minutes, 10 new accounts per address
  per hour, 3 reset emails per email per hour, 500 decks per account.
- A Discord or Google sign-in whose verified email already has an account
  joins that account.

### Turning on Discord and Google sign-in

Each needs an app registered once, by the site's owner. Until its two keys
are in `~/edh-config.php`, its button just doesn't show.

- **Discord**: discord.com/developers/applications -> New Application ->
  OAuth2. Add the redirect `https://mtgjim.com/edh/api/?a=oauth_done&p=discord`.
  Copy the *Client ID* and *Client Secret* (Reset Secret shows it once).
- **Google**: console.cloud.google.com -> a new project -> APIs & Services ->
  OAuth consent screen (External; app name EDH Builder; scopes email,
  profile, openid; then Publish app) -> Credentials -> Create credentials ->
  OAuth client ID -> Web application. Authorized redirect URI
  `https://mtgjim.com/edh/api/?a=oauth_done&p=google`. Copy the client ID and
  secret.

Put them in `discord_id`, `discord_secret`, `google_id` and `google_secret`
in `~/edh-config.php` (cPanel's File Manager can edit it; show hidden files
isn't needed, it's in the home folder).

## What it does so far

**The landing page** (`home.rs`, 2026-12-03) is what the site opens on
(unless a share or public-deck link opens a deck): five big buttons,
*Build an EDH deck* (the Deck builder), *Create a card list* (the Card list
page), *Import a deck* (the Import window), *What's my precon missing?* and
*What's my set missing?*. *🏠* at the left of the menu
bar goes back to it.

**The Card list page** (`cardlist.rs`, 2026-12-03): collect cards with no
commander, for a wishlist, trade binder or shopping list.
- *Find cards* takes any Scryfall search (`t:dragon c:r mv<=4`), with a
  link to Scryfall's syntax page and a few example searches; results come
  most played first, one page of up to 175, each with **+** and its price.
- *🗻 Lands* opens every land type the Mana base window has (any-colour,
  triomes, shocks, the seven two-colour cycles, fetches, Pathways, MDFCs),
  in all colours since a list has no commander, each folded, with Add all
  and a tick per land. (`manabase::land_types()` lists them from the same
  constants the Mana base window uses.)
- The list (right; a second tab on a phone): name it, − / + / × per card,
  card count and price, *Copy as text* (`1 Sol Ring` lines), and *💳 Mana
  Pool* / *💳 TCGplayer* carts (the same links as the Buy window).
  Several lists can be kept (*Open…*, *New list*, *Delete*); they live in
  this browser's storage (`lists/<time>.json`), not in the account.
- *📥 Paste a list* (2026-12-10) adds a pasted list to the open one, any
  format the Import window reads, counts as written (it isn't a deck, so
  `12 Lightning Bolt` stays 12, repeated lines add up, and basics are
  cards). `importer::resolve_list` looks cards up as Import does; a name
  that misses goes to Scryfall's fuzzy lookup, then to the nearest name in
  Scryfall's catalogue (one slip per four letters, swapped letters count
  once; a tie between two cards is not guessed). The window lists each
  correction ("Sol Rnig → Sol Ring"); lines still unmatched are kept with the
  list as *Did Not Find* ("2 Name", to copy, fix and paste again) until
  cleared. A typo one slip from two real cards takes Scryfall's pick:
  "Lightning Blot" came back as Lightning Blow, not Lightning Bolt — which
  is why every correction is shown.

**What's My Precon Missing?** (`missing.rs`, 2026-12-19; the name is
for now): pick a Commander precon, add the cards you have, and see the
difference.
- The precons (left; a tab on a phone) are listed *By deck* or *By
  commander* (one row per commander, partners each get one, A–Z), searched
  ignoring case and accents ("vox" finds Võx).
- Your cards: paste, *📂 Open a file…* or drop one on the page; anything the
  Import window reads (plain or Moxfield/Arena text, CSV from ManaBox,
  Moxfield, Archidekt, Deckbox, TCGplayer, Mana Pool). No look-ups:
  both lists go through `importer::parse` and cards match by name (front
  face, ignoring case and accents), or with *Match exact printing* by set
  code and collector number (basics, which Import counts by name, still
  match by name). *Ignore basic lands* is on by default.
- The answer: how many are missing and a have/missing bar, then *Missing*
  (*Copy*, *Copy with printings*, *💳 Mana Pool*, *💳 TCGplayer*), *You
  have* and *Not in this precon*. Names link to Scryfall.
- The deck, the list and the options are kept on this device
  (`precon-missing.json`). `missing::tests::every_precon_is_complete_against_itself`
  checks every precon against its own list in both modes.

**What's My Set Missing?** (`setmissing.rs`, 2026-12-19): pick a Magic
set, add the cards you have, and see which of its printings you still need,
one of each collector number.
- The sets are Scryfall's `/sets`, paper only, without tokens, art cards,
  minigames and Alchemy; search by name, code or year. A set's printings
  come from one search (`e:<code> unique:prints include:extras`, every
  page, with progress), kept for the visit.
- Your cards: the same box as the precon tool (paste, open or drop, any
  format Import reads). A line with this set's code and number counts for
  that printing; a name-only line (and basics, which Import keeps by name)
  fills the first printing of that name still missing, marked *by name*.
  Lines from other sets are counted, not listed; lines with this set's code
  and a number it doesn't have are listed to check. Extra copies count once.
- *Main set only* keeps numbers 1 to the set's size ("123/281"), leaving
  out showcase, borderless and other variants. Scryfall has that size for
  older sets only (not MKM, BLB, Foundations...), so the rest come from
  MTGJSON's baseSetSize in `assets/set_sizes.json` (compiled in, 7 KB);
  `python tools/make_set_sizes.py` refreshes it when new sets come out.
- The answer: missing and have counts with a bar, a rarity filter, *Missing*
  (*Copy* as `1 Name (SET) 123`, *Copy names*) and *You have*; names link to
  the printing on Scryfall. The set, the list and *Main set only* are kept
  on this device (`set-missing.json`). The ignored
  `setmissing::tests::live_a_real_set` checks MKM against Scryfall.

The **menu bar** across the top holds the major options: *🏠* (home),
*Deck builder*, *Card list*, *Precon missing?*, *Set missing?*;
the four deck views *List*, *Table*, *Stacks* and *Grid* (each opens the
Deck view in that layout; not on the home page, which has no deck to view,
2026-12-04); the deck's tools
*Mana base…*, *Build your deck…* and *Share…* (greyed out until a
commander is picked; they work from the builder and the deck view); and
*📥 Import* and the account at the right, then the MTG Jim logo
(`assets/logo.png`, built into the app; made from the original artwork
with its white background cleared and margins cropped, 110 x 128 px). On a phone it wraps onto two or
three lines.

**The account** (top right) is *Sign in* and *My decks*, or once signed
in the member's name (with their profile picture in front of it, if they
have one) opening a menu: **Add / Change profile picture…**, *Remove
profile picture*, *My decks*, *Sign out*. A picture is any JPEG or PNG
(`pick.rs` opens the phone's photo picker or the computer's file dialog);
the app crops it square from the middle and shrinks it to 128 x 128 PNG
before sending it (a few KB), and the server keeps it in its own `avatars`
table, refusing anything but a PNG of at most 256 x 256 (`a=avatar_put`).
It comes back with the account (`a=me`, as base64).

**The colour button** floats in the screen's lower right corner over every
page (2026-12-04; it was *🎨 Colours* in the menu bar): a circle shading
through the colour wheel's hues, with an eye drawn on it. Hovering it, or
tapping it on a phone, grows a wheel above it: *Light mode*, *Dark mode*, or
*Red-green mode* (dark, with blue for good and orange for problems instead
of green and red, and colour-blind-safe pips). The choice is remembered.
All meaningful colours live in `theme.rs`.

Next to the logo, the site's totals: **registered users** and **decks saved
in accounts** (the public `api/?a=stats`; asked at start, after a sign-up,
save or delete, and every 2 minutes).

**The guided view** (`guide.rs`, added 2026-11-29): under the menu bar in
the Deck builder, six steps, *1 Pick a commander › 2 Set your budget ›
3 Pick a theme › 4 Fix your mana base › 5 Build your deck › 6 Complete
your deck* (on a phone, two rows of three), and a line saying what to do
on the current one, with a button that does it. Clicking a step opens what
it's about (the commander panel, the budget, the theme page, Mana base,
Build your deck, the Finish page). Picking a commander moves to step 2
(step 6 if its deck is already full); closing Mana base on step 4, or
Build your deck on step 5, moves on. Each step has its own colour, blue
moving to green (blue to bluish green in Red-green mode): the current
step's button is filled with it, the bar is tinted with it, and a strip
along the bar's bottom fills as steps get done. Only the step you're on is
open.

**Two commanders** (`partner.rs`, 2026-12-04): a commander with
*Partner*, *Partner with X*, a *Partner—group* (Friends forever,
Character select, Father & son, Survivors), *Choose a Background* or
*Doctor's companion*, or that is a *Time Lord Doctor*, gets a section on
the commander screen (step 1, under the search, as soon as it's picked;
James, 2026-12-04): what it can pair with, and **Choose a partner / Background**, a
list of the cards it may have (most played first, with a filter: any other
commander with plain Partner, 57 on 2026-12-04; just X; another of the
same group, which Scryfall also tags plain Partner, so the rules text
decides; any of the 30 Backgrounds; any of the 17 Doctors for a companion,
or the 27 companions for a Doctor), each with **+ Add**. Picking such a
commander keeps the guide on step 1 (and a phone on the Commanders tab)
instead of moving on to the budget, and the step line says to choose one or
skip it, then Next; a commander without the option moves on as before. The
one chosen shows there with
**Remove**, and is kept in the deck's file (`partner`). It sits in the
command zone beside the commander everywhere: the deck panel, the deck
view, the deck picture and every export (the second line, in Moxfield's and
Archidekt's command zone). It counts toward the 100, its colours join the
commander's (basics, Mana base, the Template's searches, the colour
warnings), and its price and Game Changer status count too. EDHREC's
suggestions come from the pair's own page (`commanders/<one>-<other>`:
two partners in alphabetical order, a Background second; EDHREC redirects
the other order), or the commander's own if the pair has none. An imported
list's second commander becomes the partner: the commander's Partner with
card wherever it is listed, or the one card that has Partner (or is a
Background); with two candidates neither is guessed.

**Step 3, Pick a theme** (2026-12-04) is a page of the commander's
themes on EDHREC (its page's `panels.taglinks`: Syr Konrad has 76, from
Mill in 440 decks down to themes of a single deck), most decks first, the
first 18 with *Show all*. The one picked is saved with the deck (`theme`
in its file), and from then on the deck's suggestions come from EDHREC's
page for that commander *and theme* (`/commanders/<name>/<theme>.json`,
the same lists from that theme's decks only): *Cards that work with it*,
the Template's plan cards and Complete deck all follow it. Syr Konrad's top
card is Gray Merchant of Asphodel over all his decks and Mindcrank in his
Self-Mill ones (2026-12-04). *Any theme* uses all of them. A new deck starts
on the theme its commander was searched by, if the commander has it.
*Cards that work with it* says which theme it's showing, with **Change**.
Beside the themes (2026-12-10) a scrollable side note shows the commander:
its picture, cost, type and rules text, then Scryfall's rulings
(`/cards/{id}/rulings`: Wizards' official rulings and Scryfall's notes,
dated, which is where changed wording is explained) and a link to its
Scryfall page. A partner, Background or Doctor's companion follows under its
own heading, the same way; the deck keeps only an outline of it, so its whole
card is fetched by id (`App::card_notes`, once per card). On a phone the note
is a fold above the themes.
Done steps are outlined with a ✔ (not ✓, which egui's
fonts lack and draw as an empty box). The steps guide rather than gate: the menu
bar's tools still work at any time.

1. **Pick a commander.** Nothing is listed until you choose: colour identity
   (exactly, or within), a **Theme**, and/or a name or any Scryfall search
   syntax (e.g. `o:tokens`, `t:dragon`), then press **Find commanders**
   (or Enter in the text box). It lists cards that may legally lead a
   Commander deck (Scryfall's `is:commander legal:commander`, so banned
   cards never appear), most played first.
   *Theme* is EDHREC's list of deck themes (421, most decks first: Tokens,
   +1/+1 Counters, Aristocrats...), with a filter box. With one chosen, the
   list is the commanders EDHREC's decks of that theme play most (about
   30): from that colour identity's own theme page with *Exactly these*,
   or the theme's overall page narrowed to *Within these*.
   **Pick a random commander** chooses one at random from everything the
   choices match (not just the ones listed), via Scryfall's random card
   search; with no choices, any commander. While it picks, a wheel of
   matching commanders spins, then slows and lands on the pick; **STOP**
   takes whichever commander is in the middle at that moment instead.
   **🆕 Preview new commanders (N)** shows when Scryfall has commanders
   that are revealed but not legal yet (Scryfall marks a card not legal
   until its release date; the search is `is:commander -legal:commander
   date>=today`). It swaps the list for those, soonest release first, each
   with its release date and set; you can build with one before it's out.
   Finding commanders again goes back to the search's list.
2. **Cards that work with it.** Pick a commander and it shows EDHREC's suggestions
   with synergy and play rate, sortable by category. If EDHREC has no page for that
   commander, it falls back to the most-played cards inside its colour identity.
   **Budget: No / Yes** limits the list to cards that fit a budget, with a
   Price column, under one of two **constraints**:
   - *Card value* (default $1): every card costs less than the amount.
   - *Deck value* (default $100): the whole deck (commander included,
     basics not, as the deck panel totals it) costs no more than the amount.
     The list shows cards that fit in what's left, and the bar shows what the
     deck costs so far. An optional **Card limit** (tick it; default $5)
     also keeps every card under that price, so one card can't take most of
     the budget; Complete deck honours both.
   The price is the printing **+** would add, non-foil (else its cheapest
   finish), at the chosen price source; cards with no known price are
   hidden. The budget also applies to the Template's suggestions, Complete
   deck and the Mana base. The settings are remembered.
   They are set on the guide's Budget step only (2026-12-03); here one
   line says what the budget is (*Budget: Yes, cards under $1.00 each.*)
   with **Change**, which goes back to that step.
   The commander's picture above the list is a small thumbnail in the web
   version (full size on the desktop); click it to enlarge or shrink it.
   On the guide's Budget step none of this is shown: only the step bar,
   with the budget settings and ‹ Previous / Next › (2026-12-03).
   The screens where you pick cards (the commander list, this list,
   Build your deck, Mana base) use larger text than the rest:
   `theme::card_text`, 15 px against egui's 12.5.
3. **Your deck** (right-hand panel). Click **+** next to any suggestion to add
   it; a card already in shows ✓ (one copy of each, Commander's singleton
   rule). Cards whose text allows more (Relentless Rats, Tempest Hawk,
   Dragon's Approach: any number; Nazgûl: nine; Seven Dwarves: seven) get
   **− n +** in the panel, and right-click in the Deck view, up to their
   limit; pasted lists and share links keep their copies. Cards are grouped by type and count toward 100, commander included;
   the count turns green at exactly 100 and red over it. Each commander keeps
   its own deck, saved after every change to `%APPDATA%\EDH Builder\decks\`,
   so picking a commander again brings its deck back.

   Click a card in the deck to pick its **version**: every paper printing,
   newest first, with set, number, year and price (hover one to see it), and
   **Non-foil / Foil / Etched** for the finishes that printing was made in.
   The deck shows each card's set and number, and ★ for foil or etched.

   **Mana base…** (menu bar) opens a page of land checkboxes;
   a ticked box means that land is in the deck. It fills the screen under
   the step bar, with **✕ Close** at its top right (a floating window until
   2026-12-03):
   - *Total lands* slider (25-45, starts at 38). With "Fill the rest with
     basics automatically" ticked (the default), basics are kept at the total
     minus your other lands, split evenly across the commander's colours.
     The deck panel's basic − / + always work: pressing one sets basics by
     hand (it unticks automatic, keeping the numbers it had), and its own
     **Automatic** box beside "Basic lands" turns it back on. (Until
     2026-11-29 the buttons were greyed out while automatic was on, which
     read as broken.) Spell/land MDFCs aren't counted as lands but are shown
     beside the count.
   - *Any-colour lands*: Command Tower, Exotic Orchard, Path of Ancestry,
     City of Brass, Mana Confluence, Forbidden Orchard, Spire of Industry,
     Ancient Ziggurat, Grand Coliseum, Tarnished Citadel (for commanders of
     two or more colours), and Three Tree City, Cavern of Souls, Plaza of
     Heroes, Unclaimed Territory, Secluded Courtyard (for every commander),
     each with a note on what it does.
   - *Triomes* (Ikoria and Streets of New Capenna) whose three colours all fit
     the commander, with an "Add all" box. Not shown for a commander with
     fewer than three colours.
   - *Shock lands* whose two colours both fit, with an "Add all" box. Not
     shown for a mono-colour or colourless commander.
   - The same, each with a line on when it enters untapped, for *Original
     dual lands* (their Revised printings, the cheapest on paper), *Battlebond
     lands*, *Fast lands*, *Slow lands*, *Check lands*, *Battle lands (tango
     lands)* and *Verge lands*.
   - *Fetch lands* that find at least one of the commander's colours, with an
     "Add all" box: mono-green gets all four that find a Forest.
   - *Pathways*: the land // land modal double-faced cards (counted as
     lands), apart from the MDFCs since 2026-12-03.
   - *MDFCs*: the spell // land modal double-faced cards inside the
     commander's colours, most played first (not counted as lands).
   - *Utility lands*: EDHREC's ten most played for this commander.
   - *Mana rocks*: the 20 most played rocks in the commander's
     colours (across all Commander decks, via Scryfall Tagger's `mana-rock`
     tag; sacrifice altars, which the tag also covers, are left out).
   Every land type folds: click its name to open it (James, 2026-12-03).
   A closed type shows how many it has and how many are in the deck, and a
   search opens every type with a match. The window has no scroll bar (the
   wheel or a swipe scrolls it), and double-faced cards show their front
   name only, the whole name on hover: a long one in the "Lands in your
   deck" column used to push the window to nearly the screen's width
   (`long_mdfc_names_dont_widen_the_window` measures it).
   With **Budget: Yes**, every section shows only cards within budget, and
   the rocks and utility lands are the most played ones that are.
   Every land and rock shows its price beside it (non-foil, at the chosen
   price source; "?" until it's known).

   **Price**: the deck panel shows the deck's total, with a **Prices from**
   chooser (remembered between runs), and Stats… adds the five most expensive
   cards and any the store has no price for. Each card is priced at the
   version and finish picked for it (foil at the foil price), commander
   included, basic lands not. US dollars.
   - *TCGplayer*: market price via Scryfall, fetched fresh each time a deck is
     opened (two requests for a whole deck), never saved.
   - *Mana Pool*: the cheapest current listing in that finish.
   - *Card Kingdom*: its retail price.

   Mana Pool and Card Kingdom each publish one list of every card's price
   (about 68 MB, roughly 20 s to download). It's fetched the first time that
   store is picked and kept for a day in `%APPDATA%\EDH Builder\prices\`.
   The web version greys these two out (too big for a browser, and Mana
   Pool's doesn't allow it); the code to use them dates from when the
   desktop app had the builder, and is not reachable now. If a store's list can't be
   loaded, Budget judges cards by TCGplayer's prices instead and says so.
   Star City Games publishes no price list and bars automated searches, so
   instead each card's Version window has a **Look up on Star City Games**
   link that opens its search in your browser.

   **💾 Save your deck** (step 4's line and the top of Build your deck,
   full deck or not; 2026-12-03) saves it and opens a window with its
   link: a member's short public link (as on step 5) and, for anyone, the
   share link that holds the whole deck.

   **Build your deck…** (step 3 of the guide; it was *Template…*, then
   *Building the Deck…*) is one page, filling the screen like Mana base
   (2026-12-03), with two panes, side by side (one at a time, by tabs, on a phone):
   the **Template** (below), and **Cards by type** (`bytype.rs`): every card
   EDHREC suggests for the commander under Creatures, Instants, Sorceries,
   Artifacts, Enchantments, Planeswalkers, Lands (EDHREC's own type lists;
   cards only in its mixed lists, like Top Cards, go under Other), best
   synergy first, each with its synergy, share of decks, price and a **+**.
   Budget hides what it doesn't allow, and says how many are hidden.
   The same pane sits beside the **deck view** too (a panel on the right; a
   window on a phone), switched with **+ Cards by type** in the menu bar.

   The **Template** compares the deck with The Command Zone's deckbuilding
   template (episode 658, "Commander Deckbuilding Template for the New Era",
   2025): 38 lands, 10 ramp, 12 card advantage, 12 targeted disruption, 6 mass
   disruption, about 30 plan cards. Each row shows target, count, a progress
   bar and how many are still needed, and lists the cards in it. The targets
   add up to more than 99 on purpose: a card that does two jobs counts for
   both. Targets can be changed per deck (with a reset), and a button sets the
   Mana base land total to the template's. Categories come from Scryfall
   Tagger's crowd-sourced function tags (`otag:ramp`, `card-advantage`,
   `removal`, `board-wipe`), looked up once per card and saved with the deck;
   removal that's also a board wipe counts as mass disruption only, and
   non-land cards with none of those are plan cards.

   For each category the deck is short on, the window suggests up to 10
   cards with a **+** to add them. Ramp, card advantage and disruption come
   from one Scryfall search each for the most-played cards with that tag in
   the commander's colours, the ones this commander's EDHREC decks play put
   first (with how many of its decks run them). Plan cards come from EDHREC's
   best-synergy cards for the commander, leaving out lands and anything in the
   other categories, then (since 2026-12-03) a fifth Scryfall search: the
   most-played cards in the commander's colours with none of the four tags.
   That backs EDHREC up under a budget, when few of its cards are cheap
   enough and Complete deck used to fill plan slots with more removal
   (H.E.R.B.I.E.: 29 / 12 targeted, 9 / 30 plan). With a card price limit
   on, the limit goes in that search (`usd<=`), as only 21 of its first 175
   cards were under $1 without it; it is searched again when the limit
   changes. Short on lands points to Mana base. Cards already in the
   deck are never suggested.

   **Swap N for plan cards** shows when plan cards are short, other
   categories are over their targets, and the deck has no room for Complete
   deck to add them. Each swap takes out a card whose categories all stay at
   their targets without it (from the category furthest over, the card this
   commander's EDHREC decks play least first; never a multiple-copy card) and
   adds a plan card in its place. *What it would swap* lists them. With a
   deck value budget, an added card may cost no more than the money left
   plus what the cuts free.

   **Complete deck (adds N)** fills the deck to 100. Its candidates are the
   full suggestion lists (not just the 10 shown) and, for plan cards, every
   card EDHREC lists for the commander (not just the top 100 by synergy).
   When the window opens it first checks what those plan candidates really
   do (about 10-20 s, once per commander), so a card Scryfall's category
   searches missed (Ruby, Daring Tracker is ramp) is counted as what it is.
   It then picks one card at a time: first the card that fills the most
   still-short categories (so one card that's ramp and draw beats two that
   do one job each), then the one that pushes the fewest full categories
   further over (a category already at 16/10 is avoided harder than one at
   10/10), ties going to the card this commander's EDHREC decks play most.
   Once every target is met, the rest are the cards with the best synergy
   with this commander that don't overfill ramp, draw or removal. Room is
   kept for the lands the Mana base total still needs: with automatic
   basics off, those are added as basics in the commander's colours. Hover
   the button to see what it would add; a line below says if a target still
   can't be met, and why.
   It waits until every card in the deck is sorted into categories.
   With **Budget: Yes** on the Cards page, the Template's suggestions and
   Complete deck follow it too (unknown prices left out), and a note above
   the suggestions says so. With *Deck value*, Complete deck only takes a
   card if the cheapest of the remaining suggestions could still fill the
   rest of the deck with the money left after it, so the finished deck fits
   the budget; if even the cheapest cards can't reach 100, it fills as many
   as the money allows and says so. It also spreads the money: a pick may
   cost up to twice the average left per open slot (unless nothing under
   that fills as many gaps), so a few dear cards early can't leave only the
   cheapest bulk for the rest. Checked on Minsc & Boo, 2026-11-29: $40 gave
   12/12 card advantage, 12/12 targeted, 6/6 mass, 13/10 ramp, 37 plan
   cards; a very tight $25 can't find enough cheap plan cards (19/30).

   **📊 Stats** (beside the card count in the deck panel and the deck view,
   and on step 4's line once the deck is full; it left the menu bar
   2026-11-29) shows the mana curve (0-6 and 7+) and average mana value of the
   non-land cards (commander left out), and for each of the commander's
   colours the coloured symbols in your spells' costs beside the lands that
   make that colour. It also has:
   - *Game Changers*: how many cards from Wizards' Game Changers list are in
     the deck (commander included), which are, which of them are Permanent
     Fast Mana, and the lowest Commander bracket that allows them (as of the
     2026-12-14 update): none in 1-2 (Exhibition, Battlecruiser), up to 3 and
     no Permanent Fast Mana in 3 (Clash), up to 6 with at most 3 Permanent
     Fast Mana in 4 (High-Power), any in 5 (Unlimited). Also shown in the
     deck panel as a badge (white, yellow, orange or red for any bracket,
     3+, 4+ or 5), with a **GC** tag on each one.
   - *Challenge* (at the top, once the deck has all 100 cards): how hard
     the deck is to play against, from **1 (Easy)** to **11 (Yikes)**, also
     shown as a badge in the deck panel and on the Finish page (click it
     for the reasons). It adds up three parts (`src/challenge.rs`):
     1. *Bracket floor*: the lowest bracket Wizards' rules allow for these
        cards: Game Changers and Permanent Fast Mana as above, plus
        two-card combos, more than one extra-turn card and mass land
        denial, which Commander Spellbook finds. Bracket 1-2 gives 3,
        Bracket 3 gives 5, Bracket 4 gives 7 and Bracket 5 gives 9.
     2. *Power*, -2 to +1: whether it plays below or above that bracket.
        Tutors (Scryfall Tagger), fast mana, a fast two-card combo, lots of
        interaction (removal, board wipes and counterspells, 18 or more)
        and a low curve push it up; a high curve with little of those
        pulls it down.
     3. *Salt*, +1: EDHREC's average salt per card, how many cards score 2
        or more, or a salty combo (Commander Spellbook's combo salt).
     Calibrated on 2026-12-14 so the bundled precons come out at 2-4 and
     cEDH and stax lists at 10-11. It's a guide for the pre-game talk, not
     a rule.
   - *Salt*: the deck's total EDHREC salt score (each card's 0-4 score added
     up, commander included), the average per card, and the five saltiest.

   **Share…** (menu bar) shows the deck in a choice of formats, with
   **Copy** and **Save file** (a download in the browser, your Downloads
   folder on the desktop) and *Leave out basic lands*:
   - *Moxfield CSV*: Moxfield's CSV columns, with set, number and foil/etched.
   - *Moxfield text*: `1 Sol Ring (CMM) 410 *F*`, for Moxfield's Bulk Edit or
     import box; the commander is the first line.
   - *Archidekt*: `1x Sol Ring (cmm) 410 [Ramp]`, each card under its
     template category and the commander marked for the command zone.
   - *Plain list*: `1 Sol Ring`, for EDHREC, TappedOut, MTGGoldfish or chat.
   - *Share link*: a `https://mtgjim.com/edh/#deck=…` link (about 2,300
     characters for a full deck) holding the commander and any partner or
     Background (since 2026-12-12; older links left it out), every card's
     printing and finish, the basics and the land total. Nothing is
     uploaded; the deck is in the link. Opening it goes straight into the
     deck view; if you already had a different deck for that commander,
     it's kept aside with a **Restore my previous deck** button.
   - *Deck image*: every card's picture in one JPEG, ten across, commander
     first, one of each basic type (about 1.5 MB, 10-15 s to make).
   - *TCGplayer*, *Card Kingdom* (Deck Builder), *Mana Pool* (mass entry):
     `1 Sol Ring` lists to buy the deck, basics left out. Mana Pool and
     TCGplayer also get **💳 Open a cart on …**, which opens the store in a
     new tab with the list filled in: Mana Pool's `add-deck?deck=<base64>`
     link (the one its API hands out) and TCGplayer's Mass Entry with the
     list in `c=`, lines joined by `||`. Card Kingdom has no such link.
   Cards are written at the printing and finish picked for them; basics
   (which have no printing here) by name only.

   **📥 Import** (top right) opens a deck from a pasted list or share link:
   Moxfield text, Archidekt, MTGO/Arena (with Commander / Deck /
   Sideboard headings; sideboard and maybeboard are skipped) or plain
   `1 Sol Ring` lines. A deck's link works too (`src/deck_url.rs`): an
   Archidekt or Moxfield deck (each card's own printing and foil; Moxfield
   often refuses, and then it says to paste Moxfield's export instead), an
   EDHREC deck (`edhrec.com/deckpreview/…`) or commander page (its average
   deck), or an EDH Builder public link. Archidekt, Moxfield and EDHREC's
   deck pages are fetched through the site's own server (`api/?a=deck_page`,
   which only builds those three sites' deck addresses from a checked id).
   **📂 Open a file…** (or dropping a file on the
   window) reads a .txt list or a spreadsheet (.csv, comma, semicolon or
   tab) exported from Moxfield, Archidekt, ManaBox, Deckbox, TCGplayer, Mana
   Pool, Card Kingdom and the like; a pasted CSV is read the same way. Its
   columns are found by header under each site's names (ported from Card
   Mastering's `app/stock/formats.py`), so each card comes in as its exact
   printing: Scryfall ID, else set code and collector number, with foil or
   etched; a Category/Board/Tags column of Commander marks the commander,
   and Maybeboard/Sideboard rows are skipped. Every card is looked up on
   Scryfall by ID or set and number where given (a Scryfall ID it doesn't
   know falls back to the sheet's set and number; a printing's name must
   agree, else it's looked up by name), else by name. The commander is the one the list marks, or else the first card
   that can be one, changeable in a drop-down. It shows what wasn't found,
   any cards outside the commander's colours, and warns before replacing a
   saved deck for that commander. A list with basics keeps them as given
   (automatic basics off); one without has them filled in.

   Its second tab, **📦 Commander precons**, searches every official
   Commander precon (206 on 2026-12-03, 2011 to the Star Trek decks) by
   deck, commander, set or year ("riku cmd", "atraxa 2025"); *Open* reads
   that deck's list like a paste, with every card as the printing in the
   box. The list is `assets/precons.json` (570 KB, 170 KB compressed),
   served beside the page and fetched only when the tab is first opened;
   `python tools/make_precons.py` rebuilds it from the Playground's
   `precons/precons.json` (refresh that first with its `fetch_precons.py`
   when new precons come out). `precons::tests::every_precon_parses_to_100`
   checks the file; the ignored `live_every_precon_resolves` looks every
   card up on Scryfall (all 206 resolved, 2026-12-03, after teaching the
   importer MTGJSON's "Front // Back" names for meld cards).

4. **Deck view** (List / Table / Stacks / Grid in the menu bar; Group by
   and Sort by above the deck). The whole deck, full width, shown the ways
   the big deck sites do, mixed together:
   - *List*: grouped text with mana cost and price beside each card, flowing
     into columns (like MTGGoldfish).
   - *Table*: one row per card: quantity, name, type, cost, mana value,
     version, finish, price, salt, Game Changer (like Moxfield's table).
   - *Stacks*: overlapping card images in a column per group; hover a card to
     see it whole, and large beside it (like Moxfield's and Archidekt's stacks).
   - *Grid*: every card's image, grouped (like Moxfield's visual spoiler).

   **Group by** type, mana value, colour, template category (each card under
   its first category, like Archidekt's categories) or nothing; **sort by**
   name, mana value or price. Group headings show card count and price.
   Basics show once with a count (×12). Right-click a card to pick its
   version or remove it. The view, grouping and sort are remembered between
   runs, in `%APPDATA%\EDH Builder\deck-view.json`.

5. **My inventory** (the desktop app). Your Mana Pool store: search by name or set
   code (as you type a name, a dropdown suggests matching card names from your
   store: ↑/↓ and Enter or Tab to pick, Esc to close, or click one), filter
   singles/sealed, sort by price, quantity or value. Type a new
   price or quantity into any row; edits turn blue (red if not valid yet).
   Nothing is sent until you press **Review & apply**, which lists every change
   old -> new and flags price cuts of 50%+ and listings going to zero. Only the
   fields you changed are sent.

   **Add or remove cards…** is the bulk tool. Choose a spreadsheet (.xlsx,
   .xls, .ods or .csv; Excel's first sheet), drop one on the window, or paste
   one, then press **Add to my stock** or **Remove from my stock**.

   - *The sheet*: a header row (a title row or two above it is fine), with a
     **Quantity** column (or Qty / Count) and either a **Scryfall ID** column
     or **Set Code** + **Collector Number** columns (or Set / Edition and
     Number / Card Number). **Finish** (or Foil / Printing), **Condition**
     and **Language** are read if there, as names or codes ("Foil", "Yes",
     "Lightly Played", "lightly_played", "LP", "Japanese", "ja"), and default
     to non-foil, NM, English. The stock bot's pull list, Manabox's export
     and TCGplayer-style "Near Mint Foil" conditions all read.

     So does TCGplayer's **Scan & Identify export** ("Matched to Catalog"),
     which has no set code or Scryfall ID. Its "TCGplayer ID" is a SKU, which
     Scryfall doesn't know. Its rows go by **Card Name + Card #**, and the
     **Set Name** decides between printings that share a number. TCGplayer's
     bracketed extras ("(0388) (Showcase)"), "Flavor Name - Card Name" and
     unaccented names ("Lorien", "Nazgul") are handled.

     Some promos carry TCGplayer's own numbers: MagicFest, WPN and
     "Unique and Miscellaneous Promos" are "#1", "#2". Those can't be placed
     and are listed for you to add by hand. On a 2,128-card scan
     (2026-12-11), 51 rows were left unplaced.

     If the sheet has a price column (**Listing Price** / Price Each / Price),
     it's used only as a check. A row whose price is more than 3× and $5 away
     from the market price of the printing it was placed on is held back as
     possibly the wrong printing. The case that prompted this: a $4 MagicFest
     Counterspell "#2" landed on Scryfall's $91 Counterspell #2. Name-only
     rows work for Add; Remove still needs a set code or Scryfall ID.

     A row Mana Pool
     couldn't take (an unknown condition, say) stops the read and names the
     row. Details in `src/sheet.rs`.
   - *Add*: a card you have a listing for (same printing, finish, condition
     and language, even at quantity 0) goes onto it at its price. Anything
     else becomes a **new listing at Mana Pool's market price** (etched cards,
     which have no market price there, use the lowest near-mint etched
     listing). Cards with no market price, ones it can't tell the printing of,
     and ones whose sheet price is far from market are listed and left out. Review shows the new listings with their
     prices and total before anything is sent.
   - *Remove*: takes off exactly the listings on the sheet. A row asking for
     more than you have is left alone and listed. Remove also takes a pasted
     Archidekt or Moxfield deck link, an EDH Builder link (`#pub=` or
     `#deck=`), or a deck list: a deck's cards come from your copies of its
     exact printing and finish first, then the cheapest other copy; basic
     lands and one-of-a-kind listings are left alone (`src/deck_link.rs`).

   Either way the inventory is reloaded first, then the same Review opens.

   Log in with `MANAPOOL_EMAIL` and `MANAPOOL_ACCESS_TOKEN` environment
   variables, or type them into the tab (kept in memory only). Create the token
   in Mana Pool under Seller -> Integrations -> Mana Pool API.

Hover any card name to see the card: a large picture (340 px wide, smaller
on a small screen) appears straight away, always at the same spot: against
the right edge of the screen for a name on the left half, against the left
edge for one on the right half, centred top to bottom, so it never covers
the name and stays on screen.

## Data sources

- **Scryfall** (api.scryfall.com): card data and images. Requests are spaced 100 ms
  apart, per Scryfall's guidelines.
- **Mana Pool** (manapool.com/api/v1): your seller inventory. Written against
  API spec v0.65.0 (2026-11-23), which says it may change without notice; new
  listings (`POST /seller/inventory/scryfall_id`) and market prices
  (`GET /products/singles`) added 2026-12-02 from the spec at
  `manapool.com/api/docs/v1/openapi.json`.
- **EDHREC** (json.edhrec.com): synergy data, and each card's salt score (from
  the card's own page, one request per card added). Not an official API; if
  suggestions or salt break, run `cargo test -- --ignored` to check whether its
  format changed.
- Game Changers come from Scryfall's `game_changer` flag, which follows
  Wizards' list. The flag doesn't give a card's category, so the 12
  Permanent Fast Mana cards are listed in `src/stats.rs`
  (`PERMANENT_FAST_MANA`); update it when Wizards changes that category.
- The Challenge rating asks Commander Spellbook
  (`backend.commanderspellbook.com/estimate-bracket`, one request per
  deck) for mass land denial, extra turns and combos, and Scryfall Tagger
  for tutors (`otag:tutor`, leaving out `otag:tutor-land`) and
  counterspells (`otag:counterspell`, which the template's `removal` tag
  doesn't cover). In the browser the Commander Spellbook request
  goes through the site's own `api/?a=bracket`, as Commander Spellbook
  doesn't allow calls from other sites' pages. Thresholds are constants at
  the top of `rate` in `src/challenge.rs`.

## Still to come

Legality checks beyond count and singleton (banned cards, colour identity of cards added by hand),
import/export, versions for the commander and basic lands.
