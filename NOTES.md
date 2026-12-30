# ricelin-steam: Steam Workshop helper for the Ricelin shell

Fork of `skwd-steam` from skwd-deck (https://github.com/liixini/skwd-deck, MIT, by liixini; commit in
UPSTREAM-COMMIT). It talks to the running Steam client through Steamworks as app 431960 (Wallpaper Engine), so it
uses the user's real account: no API key, no SteamCMD, downloads land in
~/.local/share/Steam/steamapps/workshop/content/431960 (what ~/.config/hypr/scripts/wallpaper-we.sh scans).
While it runs, Steam shows "Playing Wallpaper Engine" (user OK'd this).

## Layout
- helper/: the Cargo project. src/ is upstream's skwd-steam unchanged except: wall_proto types copied into
  src/workshop.rs, binary/usage renamed ricelin-steam. vendor/steamworks = upstream's copy of steamworks-rs 0.13.1
  (stock). Cargo.lock from upstream pins versions. build.rs = upstream (sets RUNPATH $ORIGIN; its libsteam_api.so
  copy step does not work on this Cargo, the PKGBUILD copies the lib instead).
- PKGBUILD: builds from helper/ -> /usr/lib/ricelin-steam/{ricelin-steam,libsteam_api.so}, /usr/bin symlink.
  cargo is from ~/.cargo (no pacman rustup), so makedepends is empty.
- Dev build: `cd helper && cargo build --release && cp "$(find target/release/build -name libsteam_api.so | head -1)" target/release/`

## Commands (upstream, step 1)
- `ricelin-steam inventory <id>...` -> {"account","subscribed":[ids],"installed":{id: folder}}
- `ricelin-steam search '<json>'` -> {"results":[{id,title,preview_url,file_size,subscriptions,tags,workshop:{...}}]}
  or {"error"}. JSON: query, query_type (0 top, 1 newest, 3 trend (default), 9 most subscribed, 21 updated),
  days (1-7, trend), page (1..), tags, excluded_tags. A numeric query = that one item.
  NSFW filter = excluded_tags ["Mature","Questionable","NSFW","Partial Nudity","Nudity","Gore"] (skwd-wall's list).
- `ricelin-steam <id>...` subscribe + download, JSON progress lines on stdout; `ricelin-steam unsub <id>...`.
  NOT yet tested (changes the account): ask the user first.

## Step 1 results (2026-12-15)
- inventory: 29 subscribed = the 29 local folders, all INSTALLED with the right folder. ~0.02 s.
- search: trending, text, by id, page 2 (no overlap), NSFW filter (0 leaks; unfiltered trending page had 22/48
  Mature/Questionable). ~0.02-0.3 s. 11 upstream unit tests pass. Package builds; packaged binary works.
- Gaps to fix in step 2: creator_name is "[unknown]" for most items (Steam only knows cached names; needs
  request_user_information); no total result count; no dependency fetching; one Steam session per command
  (status flicker) -> session mode; additional previews often 0.

## Step 2 (2026-12-15): session mode, names, dependencies, totals -> 0.2.0
- `ricelin-steam session`: JSON lines, protocol documented at the top of helper/src/session.rs. One Steam connection
  for the life of the session; exits when stdin closes (downloads already handed to Steam continue).
  Commands: status, search, details, inventory, subscribe, unsubscribe, quit. Events: ready, error, names, download.
- search.rs: non-blocking start_search/start_details (callbacks feed the session loop); results gain `children`
  (required items) and the page gains `total`/`page`. The one-shot `search` command prints the same shape.
- Creator names: unknown owners are requested (request_user_information) and arrive as a `names` event
  (~0.5 s; 43 of 48 on a trending page).
- Dependencies: on subscribe, the item's Steam children are queued too (both P3 presets list 3151551777 as a
  child); after install, project.json "dependency" is also checked. Download events carry `required_by`.
- Totals: text searches give the real match count ("persona" 6391, page 99 works); browsing without text
  reports the whole Workshop (~3.3M).
- Tested read-only: status, inventory, search (4 kinds), details, names, bad command, clean exit. 13 unit tests.
  subscribe/unsubscribe NOT yet tested live (changes the account; ask the user first).
- Upstream download.rs: Duration::from_mins (newer clippy). build: clippy clean (test-only lint left as upstream).

## Live subscribe/unsubscribe test (2026-12-15, user OK'd)
- Item 3299228616 "Lonely Cat" (11.9 MB). subscribe: subscribing -> downloading 0/38/74/91/100% -> installed in
  3.1 s, folder in the normal workshop dir; wallpaper-we.sh list picked it up unchanged.
- unsubscribe: reply in 0.27 s; Steam deleted the folder ~2 s later. Right after the reply, inventory still
  listed it under "installed" (not "subscribed"): the shell should treat installed-but-unsubscribed as
  "removing" briefly, not as an orphan to trash.
- Library back to 29 subscribed / 29 installed. Dependency download not tested live (needs a preset whose base is
  missing).

## Workshop tab (2026-12-15) - shell side, live in ~/.config/quickshell/pill (not committed)
- Singletons/Workshop.qml (+ qmldir): owns the `ricelin-steam session` Process. hold()/release() from the tab;
  the session stays up while the tab shows or downloads run, then gets {"cmd":"quit"}. State: state
  (missing/idle/starting/ready/error), subscribed, installed, downloads, names, search state (query, sort, kind,
  mature, page, results, total). search(page), subscribe(id), unsubscribe(id, cb), loadRequired(item),
  startSteam() (steam -silent, retries after 6 s). Installed -> Walls.refresh() so Pick lists it.
- App/PageWallpaper.qml: 4th tab "Workshop": Steam status / Start Steam, Search field (Enter or button), Sort
  select (trend/top/newest/most subscribed/updated), Type (All/Scene/Video/Web), Show mature results toggle,
  detail panel (animated preview, creator/subs/votes/updated, tags, required items, progress, Subscribe /
  Show on <monitor> / Unsubscribe (click twice) / Open in Steam / Close, description with Show more),
  results grid (WorkshopGrid: type badge, installed tick, progress bar) and Previous/Next paging.
- shell.qml: route `workshop` -> "wallpaper:Workshop" and IPC `qs -c pill ipc call pill workshop ""`.
- searchDesktop.js: "Steam Workshop" + "Show mature results" entries.
- Verified by screenshot: signed in, trending grid, detail panel of the gndiego preset (creator name, required
  Persona 3 Reload shown as installed, Show on DP-1, Unsubscribe). Closing the window ends the helper.
- Not yet clicked through by the user: subscribing from the tab, paging, filters.

## Library actions in Pick (2026-12-15)
- Right-click a card (or its hover "⋯" button) -> Manage panel above the grid: name, kind, Workshop id, live
  subscription state (Workshop.checkItem asks Steam), and one remove button that needs a second click:
  local file -> Move to trash; Workshop + subscribed -> Unsubscribe (Steam deletes files); Workshop +
  not subscribed -> Delete files (Walls.trashWorkshop, gio trash, only content/431960/<digits> folders).
- Guards: disabled while on any monitor (WallCycle.current), or while an installed preset's project.json
  "dependency" points at it (lists the presets). Steam not running -> warns that only files can go (and
  Steam would redownload a subscribed item), offers Start Steam. Removed items leave the cycling pool.
- Workshop.qml: checkItem, unsubscribeHeld; pending callbacks now get (false, reason) if the session exits.

## Status at end of 2026-12-15 session
User tested and confirmed: Workshop tab, Pick Manage panel, web wallpapers (engine pkgrel 22). Ideas for later,
none requested yet: "update available" badges (item_state NEEDS_UPDATE), retry for failed downloads in Pick,
flag installed items that were removed from the Workshop, bulk remove.

## Genre filter (2026-12-15, user request: "hide anime, only show sci-fi, cars")
- Workshop tab "Genres" row: one chip per Wallpaper Engine genre tag (Workshop.genres, spelled as Steam has them;
  all 25 checked live: every result carries the tag). Click cycles off -> Only (✓, accent) -> Hide (✕, red, struck)
  -> off; right-click toggles Hide; Clear resets. "Vehicle" is labelled "Vehicle (cars)".
- Only tags go into `tags` (Steam requires ALL of them: Sci-Fi + Vehicle = sci-fi vehicles), Hide tags into
  `excluded_tags` (none of them). No helper change: it already passed both (set_match_any_tag(false)).
- Saved in flags.json as wsGenresOnly / wsGenresHide (Flags.qml). Workshop.qml searches again on any change to
  them (chip, Clear, Undo, file edit) while the tab is open (50 ms debounce).
- Verified by screenshot: chip states, results refresh (Sci-Fi + Vehicle, hiding Anime + Girls -> Starcraft, Mass
  Effect, TIE Fighter...). Trending this week gets thin with 2 required genres; Top rated gives more.
- Known, older: Next stays enabled on browse (no text) because Steam's total is the whole Workshop.

## Subscribe "Generic" after network changes (2026-12-15)
- Symptom: search works, subscribe fails instantly with `subscribe failed: Generic`.
- Cause: Steam's connection flapped (Tailscale exit node on/off). connection_log showed
  `RequestWebAccessToken - can't request new access token` / `Failed to get access token for client`; Steam
  reconnected but kept the stale token, so subscribes were refused even back on the LAN. Restarting Steam fixed it.
- Also: with a VPN exit node on, Steam logs on but subscribe is refused.
- Built (pill, same day): Workshop.staleLogin() turns Generic/NoConnection/Timeout/ServiceUnavailable/NotLoggedOn
  subscribe errors into a "sign-in went stale" message + needsRestart; detail panel shows Restart Steam instead
  of Try again; also next to Start Steam in the error row. restartSteam(): stops the helper, steam -shutdown,
  waits for it to exit, setsid steam -silent, reconnects every 5 s (2 min max). Not yet clicked by the user.
- Idea (not built): optionally
  route Steam CM IPs around the Tailscale exit node.

## Tests without Steam (2026-12-30)
- `cargo test` never touches Steam. session.rs keeps what can be tested apart from the connection: parse_request,
  Download::step, read_lines, drain_input.
- tests/no_steam.rs runs the real helper, only inside bubblewrap without home, network, IPC or host processes, so it
  cannot find the Steam client; it is skipped where bubblewrap is missing. Never run it without that sandbox.
- Not covered: Steam going away while a session runs (needs the real client). The session has no check for it: it
  keeps running until stdin closes, and a search under way then may never be answered.
