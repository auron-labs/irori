# RomM save sync

Status: implemented. What differs from this spec is noted in `engines.md` §3.6.

## Problem Statement

I keep my ROMs on my own RomM server and play them in Irori on more than one
computer, and sometimes in RomM's browser player or another RomM client. Irori
downloads the ROM and starts the right emulator, but my progress stays on the
computer I played on. To continue elsewhere I have to find the emulator's save
folder, work out which files belong to the game, and copy them by hand. Every
emulator keeps saves somewhere else and names them differently, so I often get
it wrong or give up and start over.

RomM already stores saves per game and knows which device last synced them.
Irori doesn't use it.

## Solution

Irori syncs the saves of RomM games with the RomM server, for every emulator
that keeps saves per game.

- With save sync on for a game, Irori fetches newer saves from RomM before the
  game starts and sends mine back after it exits.
- When saves changed both on this computer and on the server, the launch stops
  and Irori asks which saves to keep, as it does for Epic and GOG games.
- I can sync, download or upload by hand from the game page, the game menu and
  the command palette, as for any game with cloud saves.
- I never tell Irori where an emulator keeps its saves. Irori knows, per
  emulator, or learns it the first time I play.
- An emulator that keeps every game's saves in one shared file isn't synced, and
  the game's saves panel says so.
- Saves of cores and emulators whose layout is a single battery file stay plain
  files on the server, so RomM's browser player and other clients can read them.
  RetroArch cores that can also write an `.rtc` file (mGBA, Gambatte) upload a
  zip to a slot of their own, which other clients can't read.

## User Stories

Playing across computers:

1. As a player with two computers, I want the save I made on one to be there
   when I start the game on the other, so that I continue where I stopped.
2. As a player, I want newer saves fetched before the emulator starts, so that I
   never play on from an old save by accident.
3. As a player, I want my saves sent to RomM when the game exits, so that I
   don't have to remember to sync.
4. As a player on a new computer, I want a game's saves restored the first time
   I start it, so that a fresh install of Irori picks up my progress.
5. As a player, I want saves I made before turning sync on to be uploaded the
   first time, so that earlier progress isn't left behind.
6. As a player, I want the launch to wait for the save download and show that it
   is syncing, so that I know why the game hasn't started yet.
7. As a player, I want the sync given up after a few minutes, so that an
   unreachable server never blocks play forever.
8. As a player whose save download failed, I want to be offered "try again" or
   "play anyway", so that I decide whether to risk diverging saves.
9. As a player whose upload failed after a session, I want a notice naming the
   game, so that I know the server doesn't have my latest progress.
10. As a player who is offline, I want the game to start without a sync attempt,
    so that being offline costs nothing.
11. As a player who played offline, I want the next online launch or manual sync
    to send those saves, so that offline progress reaches the server.

Conflicts and safety:

12. As a player whose saves changed on two computers, I want Irori to stop and
    ask which to keep, so that neither is overwritten silently.
13. As a player resolving a conflict, I want to choose "keep this computer's" or
    "keep the server's", so that I control the outcome.
14. As a player, I want a forced download or forced upload from the saves panel,
    so that I can fix a wrong state myself.
15. As a player, I want the copy a download replaced kept for a while, so that a
    wrong restore can be undone.
16. As a player, I want Irori to change only the files that belong to the game
    being synced, so that other games' saves in the same emulator are untouched.
17. As a player, I want a save archive from the server unpacked only inside the
    emulator's save folder, so that a bad or hostile file can't write elsewhere.
18. As a player, I want nothing uploaded while the emulator still runs, so that
    half-written saves never reach the server.
19. As a player who stops a game from Irori, I want its saves synced as after a
    normal exit, so that stopping doesn't lose the session's progress.
20. As a player whose game crashed, I want its saves still uploaded, so that
    progress saved before the crash is kept.

Emulators:

21. As a RetroArch player, I want battery saves of every core Irori installs
    synced, so that cartridge games carry over.
22. As a player of mGBA or melonDS, I want the save beside the ROM synced, so
    that standalone handheld emulators work like RetroArch.
23. As a DuckStation player, I want my game's memory card synced, so that
    PlayStation saves carry over.
24. As a PPSSPP, Dolphin, Azahar, Eden, Cemu, RPCS3, shadPS4 or Vita3K player, I
    want the game's save folder synced without telling Irori its title ID, so
    that title-keyed emulators need no setup.
25. As a ScummVM or MAME player, I want the game's saves kept in a folder of its
    own and synced, so that these engines work too.
26. As a PCSX2 player, I want Irori to offer per-game memory cards and sync
    them, so that PlayStation 2 saves can sync at all.
27. As a DOS player, I want the files a game wrote into its own folder synced,
    so that DOS saves carry over.
28. As a player using xemu, ePSXe or an emulator I added myself, I want the
    saves panel to say these saves aren't synced and why, so that I don't assume
    they are.
29. As a player who uses an emulator's own settings instead of Irori's, I want
    to be told whether its saves can still be found, so that I know if sync
    works with my setup.
30. As a player with a Flatpak or portable emulator, I want its saves found
    where that install keeps them, so that sync works however the emulator was
    installed.
31. As a player who changes a game's emulator, I want the old emulator's saves
    left on the server and not handed to the new one, so that an incompatible
    file never replaces a working save.
32. As a player who pins an emulator version, I want sync to keep working, so
    that pinning has no effect on saves.

Other RomM clients:

33. As a player who also uses RomM's browser player, I want a battery save made
    there to load in RetroArch, so that I can switch between browser and
    desktop. This holds for cores whose layout is a single battery file; the
    RTC-capable cores (mGBA, Gambatte) use a zip in a slot of their own, so the
    browser player doesn't see it.
34. As a player using another RomM client on a handheld, I want Irori's saves to
    show there under the same game, so that all my devices share progress.
35. As a RomM user, I want Irori shown as one device in RomM's device list with
    the time it last synced, so that I can see which computer has which save.

Turning it on, and accounts:

36. As a player, I want one switch per game and a default for all games, so that
    I decide what syncs.
37. As a player, I want to sync one game now from its page, its menu and the
    command palette, so that I can sync without starting the game.
38. As a player signed in before save sync existed, I want one notice asking me
    to sign in again to allow it, so that I understand why saves aren't syncing.
39. As that player, I want to stay signed in and keep playing meanwhile, so that
    a missing permission never locks me out of my library.
40. As a player on an older RomM server, I want sync to stay off with a line
    saying which RomM version it needs, so that I know what to update.
41. As a player whose RomM token was revoked, I want to be asked to sign in
    again once, so that expired sign-ins are handled like the rest of the store.
42. As a player who signs out or points Irori at another server, I want the old
    server's sync records ignored, so that saves are never matched to the wrong
    server.
43. As a player, I want the saves panel to show when the game last synced and
    which emulator's saves it covers, so that I can trust the state.
44. As a Big Picture player with a controller, I want the conflict and failure
    dialogs reachable there, so that I never need a keyboard to start a game.
45. As a player in any of Irori's 19 languages, I want every new message
    translated, so that sync reads like the rest of the app.

Privacy and data:

46. As a privacy-minded user, I want saves sent only to my own RomM server, so
    that nothing leaves my network.
47. As a user sharing logs, I want no token or save content in them, so that I
    can post a log safely.
48. As a user who uninstalls a game, I want its saves left in the emulator and
    on the server, so that removing a ROM never deletes progress.
49. As a user of Irori's own sync between computers, I want RomM's per-computer
    sync records left out of it, so that one computer's baseline never confuses
    another.

## Implementation Decisions

### Scope of "all supported emulators"

Every engine that keeps saves per game is synced. An engine that keeps every
game on one shared card or disk image is not, and the UI says so.

| Tier | Engines | Layout |
| --- | --- | --- |
| 1 | RetroArch cores (`.srm`; a core whose layout also lists `.rtc` is a multi-file layout), mGBA, melonDS, DeSmuME | `files` |
| 2 | DuckStation, PPSSPP and its core, Dolphin, Azahar, Eden, Cemu, RPCS3, shadPS4, Vita3K, Gopher64, M64Py | `learned` |
| 2 | ScummVM, MAME, Mupen64Plus | `launchArg` |
| 3 | PCSX2, DOSBox Staging, the Flycast core | needs a setup first |
| later | AnyPS5 (`files`) | not synced until a reconversion keeps its saves |
| none | xemu, ePSXe, emulators the user added, and any engine whose manifest has no `saves` block | not synced |

xemu and ePSXe were not researched; they stay "not synced" on the assumption
that each keeps every game on one shared image or card (see Unconfirmed).

Locations, keys and sources for every engine are in Verified facts.

AnyPS5 turns a game into a program of its own whose saves sit in the relink
output folder (`_sd`, `_sd_mem`). `relink::start_over` deletes that folder
whenever the program, modules or engine change, so AnyPS5 stays "not synced"
until a reconversion keeps the saves (an existing data-loss bug, see Further
Notes). Then it is tier 1 with a zip upload.

Tier 3 setups, each an engine-level change that asks the user first:

- PCSX2: slot 1 becomes a folder memory card, then `learned` over the card
  folder (depth 1, skipping `_pcsx2_*` files at its root). The default cards are
  two image files shared by all games. Provisional: whether Irori can write the
  card setting itself is unconfirmed.
- DOSBox Staging: the game folder is mounted with an overlay folder below the
  engine's Irori home. The overlay folder is the save and uploads as a zip.
- Flycast core: the core option `flycast_per_content_vmus` is turned on, then
  `learned` over the RetroArch save folder matching `*.<A1..D2>.bin`. The
  default VMUs are shared and sit in the system folder. Provisional: where the
  core's `gameId` comes from and where its per-core options file lives are
  unconfirmed.

### Save layouts are manifest data

- An engine manifest gains an optional `saves` block. An engine without one
  isn't synced. No per-engine code is added beyond the existing `kind` match.
- Three layouts:
  - `files`: a root folder and name patterns built from the ROM's file stem.
    The root is the engine's own folder, the ROM's folder, or (AnyPS5) the
    relink output folder. A pattern may name several files (`<stem>.srm` and
    `<stem>.rtc`) or a tree (`_sd/**`). RetroArch's root adds the core's
    `library_name` as a subfolder (`mGBA`, `melonDS DS`, `Mupen64Plus-Next`),
    kept as data per core.
  - `learned`: one or more save roots (a segment may be a glob, as in Dolphin's
    `GC/*/Card A`) and a depth. Irori records the roots' entries (path, size,
    modified time) before the launch and compares after the exit. Entries at
    that depth that were created or changed are the game's, and are remembered
    per ROM and engine. Used where saves are keyed by a title ID, serial or
    database title, so no disc format has to be parsed. A layout may also set:
    - an include or exclude list of entry names, to leave out files every game
      shares (DuckStation's `shared_card_*.mcd`, Dolphin's `MC_SYSTEM_AREA`) and
      save states kept beside saves (M64Py);
    - a sub-path below the depth, so that only it is the save (Azahar's `data`,
      which keeps the installed title's `content/` out).
  - `launchArg`: the engine takes its save folders on its command line. Irori
    passes one or more arguments naming folders of the game's own below the
    engine's Irori home (Mupen64Plus also needs `--nosaveoptions`, or the
    per-game `--set` is written to the user's own `mupen64plus.cfg`; provisional
    until `--set` is confirmed to apply before the ROM loads). The game
    starts with an empty folder: saves the engine kept in its default folder
    are not seen.
- Learning is skipped for a session that overlapped another session of the same
  engine, because the difference can't be attributed to one game.
- The rule that places an engine's own folders becomes one shared function used
  by the launch command and by save sync. It follows each engine's own rules:
  - The Flatpak sandbox folder is `config` or `data` per engine (PPSSPP,
    DuckStation, RPCS3, PCSX2 and DeSmuME use `config`), so the manifest names
    it.
  - The portable `user` folder is read by some engines beside the program
    (Windows Eden, Azahar and Dolphin's `portable.txt`) and by others relative
    to the working directory, which Irori sets to the ROM's folder: Eden on
    Linux and macOS, shadPS4 everywhere, Dolphin and Azahar on Linux. The
    manifest says which, and the resolver looks where the engine will look.
    Irori's current `<engine folder>/user` rule is wrong for those engines.
- RetroArch's managed settings pin the keys that sort saves:
  `sort_savefiles_enable=true`, `sort_savefiles_by_content_enable=false` and
  `savefiles_in_content_dir=false`. They are not pinned today, and RetroArch
  rewrites its config on exit, so a user's toggle sticks until they are. Then
  `files` paths are the same on every computer. The libretro cores that run
  inside RetroArch (PPSSPP, Flycast) follow the same keys.
- With `iroriEngineOwnSettings` on, RetroArch's save folder is the user's own
  and unknown to Irori: such games report "not synced". Standalone engines keep
  their layout, since their folders don't depend on Irori's settings.

### What is uploaded

- The upload format is a property of the layout, not of how many files it finds
  today. A layout declared as a single battery file (one `files` pattern, such
  as `<stem>.sav` or a core's `<stem>.srm`) uploads that file as it is, under
  its own name, so RomM's browser player and other clients can read it. Every
  other layout always uploads one zip whose entries are relative to the
  layout's root (for `files`, its folder), even when it yields one file at the
  moment (a DuckStation card, say). A new computer restores a zip without
  knowing the title ID. Downloads know plain or zip from the layout.
  Decision: this is the conservative choice, because RomM and its other clients
  know only the plain battery file.
- Consequence for RetroArch: a core whose layout can produce `<stem>.srm` and
  `<stem>.rtc` (research names the mGBA core for GB MBC3 carts, and Gambatte) is
  a multi-file layout, so every game of that core uploads a zip in the core's
  own slot, GBA games included, and doesn't interoperate with RomM's browser
  player.
- Archives are deterministic: entries sorted, fixed times, no permissions. The
  same saves give the same bytes.
- RomM's content hash is MD5 of the file's bytes, except that any file that is
  a zip (a `.srm` too) is hashed by its entries: sorted names, directory
  entries skipped, `<name>:<md5 of entry bytes>` lines joined with `\n`, then
  MD5 of that text. Irori computes this hash for negotiate and uploads, so the
  hash follows content, not zip encoding.
- Unpacking goes through the archive guard for every entry and accepts no links.
  File names from the server are sanitized before they name a local file.
- A download is written under the file name the emulator expects, never the
  server's name: RomM appends ` [YYYY-MM-DD_HH-MM-SS]` to every slotted
  upload's name, and Irori strips it.
- Each upload names its `emulator`: the libretro core name in lowercase without
  `_libretro` (`mgba`, `snes9x`) for RetroArch cores, as RomM's browser player
  and Argosy send, and the engine id for every other engine, limited to
  letters, digits, `_` and `-` and at most 50 characters. Irori sends no `core`:
  RomM has none before 5.5.
- Saves of incompatible formats never share a slot. A slot is derived from the
  layout's format, not the computer. Slot `autosave` is the default slot name
  RomM's player, Argosy and Grout use, so a single-battery-file layout of a
  RetroArch core, mGBA or melonDS goes there. Provisional for mGBA and melonDS:
  their standalone `.sav` shares `autosave` with RetroArch's `.srm` only if the
  two are byte-identical, which was not checked. Every other layout uploads to
  slot `irori-<engine id>`, or `irori-retroarch-<core>` for a RetroArch core
  (`irori-duckstation`, `irori-retroarch-mgba` for the mGBA core's `.srm` plus
  `.rtc` zip). This includes DeSmuME's `.dsv`, a plain file no other client
  reads. The names are Irori's choice; RomM only fixes `autosave`. A slot's
  format is fixed per (emulator value, layout), so an `irori-*` slot never holds
  both a plain file and a zip, and a RetroArch core never shares a slot with a
  standalone engine of the same name.
- A server save in the slot whose format doesn't match the layout (plain file
  against zip, or the reverse) is ignored for that sync and reported. It is
  never unpacked or written.
- Open choice: uploads could set `autocleanup=true` with a limit of 10, as the
  other clients do for `autosave`. Without it a slot grows by one version per
  upload. Not decided; see "Open choices".

### Protocol crate

- The RomM protocol crate gains: list a ROM's saves, upload a save (multipart),
  download a save's content, confirm a download, negotiate, and complete a sync
  session.
- Downloads are non-optimistic: Irori asks for the content with
  `optimistic=false` and confirms a download only after the files are written,
  with the MD5 of what it wrote, so a failed write never marks this device as
  current.
- The requested scopes gain `assets.read`, `assets.write`, `devices.read` and
  `devices.write`. All four are needed. The pairing page lets the user untick
  scopes, so the granted list in the token response is checked.
- Today Irori keeps two things. `<config>/device-id` is a UUID Irori makes on
  first use and sends as `client_device_identifier` when it starts the device
  sign-in, so signing in again replaces this computer in RomM's list. The
  token response's `device_id` is parsed by the crate (`DeviceToken`, empty if
  absent) but dropped: the saved sign-in (`Auth`) holds only the server, the
  token and the user. Sync keeps the response's `device_id` with the saved
  sign-in and sends it in every sync call: a query parameter on every
  `/api/saves` call (the token's device is not used there), and in the body of
  negotiate and of the download confirmation. A sign-in saved before has no
  such id and lacks the new scopes, so the single sign-in-again notice covers
  both. That the token response carries RomM's device id is unconfirmed.
- Negotiate is account-wide before RomM 5.3. Irori always keeps only the
  operations for the ROM it is syncing, and sends `rom_ids` (5.3+) and
  `emulators: [<emulator value>]` (5.4+, so another client's save in the same
  slot from a different emulator is never offered) when the server has them.
  An action Irori doesn't know is ignored, including 5.4's `delete`: Irori never
  deletes local saves because the server's slot was emptied.
- A 400 or 404 when completing a sync session is ignored; before 5.4 each
  negotiate cancels the device's other open sessions.
- A 409 on upload becomes the typed conflict the store maps to `SaveConflict`.
- The crate stays free of Irori concepts and of `unsafe`.

### Store

- The RomM store implements the existing cloud-save contract:
  `supports_cloud_saves`, `default_save_path` and `sync_saves`. No new `Store`
  method is added.
- `sync_saves` resolves the engine exactly as a launch would (the game's choice,
  else the system's default), then its installation, then the save layout.
- Direction mapping:
  - Auto, Download, Upload: ask RomM's negotiate with this computer's file
    hashes and carry out the operations it returns for this ROM.
  - A negotiated conflict, or a refused upload because the server copy moved
    since this device's last sync, returns `SaveConflict`.
  - ForceUpload uploads with overwrite. ForceDownload fetches the server's copy
    regardless of local changes.
- A game with nothing to sync is a successful no-op with a message, never an
  error: an engine without a layout, a `learned` game not played yet with no
  server save, a token without the scopes, a server without the endpoints. The
  automatic sync before a launch must not stop the launch for these.
- A token without the new scopes raises one notice per run asking to sign in
  again and never signs the user out, as the firmware download does.
- A revoked token is `SessionExpired`, as elsewhere in the store.
- RomM games report `cloud_save_enabled` while the account is signed in.
- The store keeps one record per ROM and engine in its config folder: the server
  it belongs to, the server save's id, the content hash last written or
  uploaded, the time, and the entries a `learned` layout found. Records of
  another server are ignored. The file is per computer and stays out of Irori's
  own sync and backups.
- Before a download replaces local saves, the replaced files are copied to a
  folder below Irori's data folder, a few generations per game. Storage cleanup
  offers them.

### Services

- The save-location step stops assuming a Wine prefix: for stores whose games
  are ROMs it passes no path and never writes `savesPath`.
- Everything else is reused unchanged: the download before launch, the upload
  after the session, the timeout, the conflict and failed-download errors, the
  `SyncingSaves` status and the notices.
- The session snapshot a `learned` layout needs is taken by the store when it
  builds the launch plan and compared in its after-exit hook, which already runs
  before the upload.

### UI and settings

- `autoSyncSaves` (Heroic's key, off by default) is the switch, shown for RomM
  games and in the game defaults as today. No new settings key.
- The save-folder field is hidden for ROM games. The saves panel shows the
  emulator whose saves are synced, when they last synced, and, when they aren't,
  the reason.
- Manual sync stays reachable from the saves panel, the game menu and the
  command palette through the existing action.
- New strings go into all 19 catalogs.

### Order of work

1. Verification (done; see Verified facts and Unconfirmed), no code.
2. Protocol crate.
3. Manifest schema, shared folder resolver and the save module in the engines
   crate.
4. Store and services with tier 1.
5. Tier 2, then tier 3, as manifest data plus tests.

## Testing Decisions

A good test here drives a public interface with real files in a temporary folder
and a stand-in RomM server, and asserts what ends up on disk and what the server
received. It never asserts which internal function ran, and never reproduces the
sync rules in the test.

- **Primary seam: the `Store` trait on the RomM store.** The store's existing
  tests already sign in against an in-process server and install a ROM into a
  temp folder. Save sync adds a saves endpoint to that stand-in and tests the
  whole path: play, exit, upload; a newer server save, download; both changed,
  `SaveConflict`; forced directions; a token without the scopes; a server
  without the endpoints; an engine without a layout. Prior art: the store's
  firmware tests ("fetches the BIOS a system lacks", "a game installs when RomM
  refuses its firmware").
- **Save layouts in the engines crate**, as pure functions over a temp folder:
  which files a `files` layout finds, what a `learned` comparison attributes to
  the game, deterministic packing, and unpacking that refuses entries leaving
  the root. Prior art: the engines crate's content-folder and firmware tests.
- **Manifest data.** One test loads every built-in manifest and checks that its
  `saves` block parses and expands on Linux, macOS and Windows. Prior art: the
  test that fails when a built-in option lacks English text.
- **Protocol crate** against the depot test server: request shapes, the
  multipart upload, the confirm call, a 409 becoming a typed conflict. Prior
  art: the crate's library and firmware tests.
- **Services.** One test with the in-memory store whose runner plays ROMs,
  showing that the launch flow calls `sync_saves` without resolving a prefix
  path. Prior art: the services tests' in-memory store, which already has a
  `sync_saves`.
- No test reaches a real RomM server or a real emulator. A check against a live
  server is manual and listed in the pull request.

## Out of Scope

- **Save states.** RomM keeps no per-device record for states and has no
  conflict check for them, and states break between emulator versions.
- **Playtime.** RomM has a play-session endpoint, but it needs another scope.
- **The local ROM library.** Its games have no RomM ROM id. Matching scanned
  ROMs to the server by hash is a separate feature.
- **Converting saves between emulators.** A game switched to another emulator
  starts that emulator's own slot.
- **Engines with one shared card or image** (xemu, ePSXe) and emulators the user
  added.
- **Syncing while the game runs.** Sync happens before the launch and after the
  exit only.
- **RomM's RetroArch WebDAV endpoint.** Irori uses the saves API for every
  engine.

## Verified facts

Read on 2026-11-21 from tagged releases: RomM 5.0.0 to 5.4.1 (5.5.0 exists
only as alpha, used for conversion alone), and each emulator's own source at
the tag named in its research file. Nothing was run. Full citations:

- [`romm-save-sync/romm.md`](romm-save-sync/romm.md)
- [`romm-save-sync/engines-a.md`](romm-save-sync/engines-a.md): RetroArch, mGBA, melonDS,
  DuckStation, PPSSPP, Dolphin, Azahar
- [`romm-save-sync/engines-b.md`](romm-save-sync/engines-b.md): Eden, Cemu, RPCS3, shadPS4,
  Vita3K, ScummVM, MAME, PCSX2, DOSBox Staging, Flycast core
- [`romm-save-sync/engines-c.md`](romm-save-sync/engines-c.md): Gopher64, AnyPS5,
  Mupen64Plus, M64Py, DeSmuME

What could not be read in a primary source is under Unconfirmed.

### RomM

**Minimum release.** RomM 5.0.0 has everything Irori needs, so the 5.0 floor
stands and the saves panel names no later version. First tags:

| Feature | First tag |
| --- | --- |
| Devices, `device_id` on saves, `/downloaded` | 4.7.0-alpha.1 |
| Negotiate and sync sessions | 4.9.0-alpha.1 (pairs on `(rom_id, slot)` from 4.9.0) |
| Device-bound tokens, `device_id` optional on negotiate | 5.0.0-alpha.1 |
| `rom_ids` on negotiate | 5.3.0 |
| `emulators` filter, `delete` action, `content_hash` on upload and confirm | 5.4.0 |
| Layout listing and conversion on download | 5.5.0-alpha.2 only |

RomM's docs page for 5.0.0 describes a protocol that never shipped. Trust the
code and the [5.4.0 page](https://docs.romm.app/5.4.0/developers/device-sync-protocol/).

**Endpoints and scopes** (5.0.0 unless noted):

| Call | Scopes |
| --- | --- |
| `POST /api/sync/negotiate` | `assets.read`, `devices.read` |
| `POST /api/sync/sessions/{id}/complete` | `devices.write` |
| `GET /api/saves?rom_id=&device_id=&slot=`, `GET /api/saves/{id}` | `assets.read`; `device_id` also needs `devices.read` |
| `GET /api/saves/{id}/content?device_id=&session_id=&optimistic=` | `assets.read`; `device_id` also needs `devices.read` |
| `POST /api/saves/{id}/downloaded` (JSON `device_id`, 5.4+ `content_hash`) | `devices.write` |
| `POST /api/saves?rom_id=…` (multipart) | `assets.write`; `device_id` also needs `devices.write` |

Sending `device_id` on a saves listing, download or upload without the matching
`devices.read` or `devices.write` scope is refused with 403; what other missing
scopes return was not recorded. `optimistic` defaults to
true, which marks the device synced when RomM serves the file, before Irori has
written it.

**`device_id`.** Negotiate falls back to the token's device and fails with 400
only when both are missing. The `/api/saves` calls do not fall back: without
`device_id` an upload runs with no device, no 409 guard and no sync record.
`/downloaded` needs it in the body. RomM's docs say a bound token can leave it
out everywhere; that holds for negotiate only. Argosy and Grout always send it.
A device with sync turned off gets 400 from negotiate, an unknown device 404.

**Negotiate.** Request: `device_id` (optional), `saves` (`rom_id`, `file_name`,
`slot`, `emulator`, `content_hash`, `updated_at` = the local modified time,
`file_size_bytes`), and from 5.3 `rom_ids`, from 5.4 `emulators` and
`restore_unlisted`. A client save pairs with the server's newest save of the
same `(rom_id, slot)`; a null slot never pairs and always answers `upload`. For
a pair, in order:

1. The device marked the server save untracked: `no_op`.
2. Same hash on both sides: `no_op`.
3. The device has synced that server save before: both sides changed since,
   `conflict`; only the client, `upload`; only the server, `download`; neither,
   `no_op`.
4. No sync history: newer client time, `upload`; newer server time, `download`;
   equal times and different hashes, `conflict`; else `no_op`.

Unpaired: a client save the server lacks is `upload`. A server save the client
didn't list is `download` when the device never synced it or it changed since;
when the device synced it and it is unchanged, it is left out. From 5.4 a
matching stored baseline hash can only remove a conflict, never create one.
Responses carry `session_id` and operations with `action` (`upload`,
`download`, `conflict`, `no_op`, and from 5.4 `delete`), `save_id`, `file_name`,
`slot`, `emulator`, `server_updated_at` and `server_content_hash`.

Because `updated_at` is the local modified time, a download that rewrites a file
makes it look changed. Sending the hash always, and confirming downloads with
it on 5.4+, prevents a false upload.

**Content hash.** MD5, lowercase hex. A file for which `zipfile.is_zipfile` is
true, whatever its name, is hashed by its entries: sorted names, entries ending
in `/` skipped, lines `<name>:<md5 of entry bytes>` joined with `\n`, then MD5
of that text. RomM's player and Argosy compute the same. Grout hashes folders
its own way, so its folder saves don't compare.

**Upload** (`POST /api/saves`): query `rom_id`, `emulator`, `slot`,
`device_id`, `content_hash` (5.4+), `session_id`, `overwrite`, `autocleanup`,
`autocleanup_limit`; multipart field `saveFile` (the part's file name is used)
and optionally `screenshotFile`. Without a slot the save is archival: it keeps
its name, overwrites a save of the same name, and never pairs with devices. A
slotted upload never overwrites; each is a new version. An upload whose hash
equals a version already in the slot returns that version, unless
`overwrite=true`.

**File names.** The stored name is the sanitized upload name with the server's
time appended (UTC in 5.0, server-local in 5.4.1; a clash bumps a second),
`Game.srm` → `Game [2026-04-18_09-42-01].srm`. Downloads
are served under that name. Irori strips
` \[\d{4}-\d{2}-\d{2}_\d{2}-\d{2}-\d{2}\]` (RomM's own pattern). There is no
other tag on a save; `emulator` doubles as a server folder name
(`saves/<platform>/<rom id>/<emulator>/`).

**409.** Only when `device_id` is sent and `overwrite` is false. With a slot:
the slot holds a save and this device has no sync record for its latest one, or
synced it before it changed; this includes a device's first upload to a slot
another device filled. Without a slot: a save of that name changed after this
device's last sync. The file is not stored. Retry with `overwrite=true` after
the user chooses.

**Slot and `emulator` values other clients use.** Slot `autosave` is the
constant RomM's frontend (5.3+) comments as "the slot sync clients file
automatic progress under"; Argosy and Grout use it as their default slot name
(both let the user add others). RomM's browser player
sends `emulator` = its EmulatorJS core in lowercase (`mgba`, `snes9x`), file
`<ROM name>.srm`, and no `core`. Argosy sends the core id for a libretro core,
otherwise the emulator id (`dolphin`). Grout also syncs folder saves; its
`emulator` is the save folder's name on the device, not normalised, so it is
capitalised however the firmware names it (`PPSSPP`, or `unknown`). From 5.5.0-alpha.2 a save can also carry
`core`, `emulator_version` and `core_version`; 5.0 to 5.4.1 have none, and an
unknown query parameter is ignored. On 5.0 to 5.3 there is no `emulators`
filter, so pairing is on `(rom_id, slot)` alone and the slot must differ per
incompatible format.

### RomM's save conversion

Only in 5.5.0-alpha.2 and 3, not in any stable release. `GET
/api/saves/layouts?platform=` lists layouts (the libretro default first, its
`id` passed as `core`), and `GET /api/saves/{id}/content` takes `core`,
`option`, `profile` and `companion` to return the save converted for another
emulator. It answers 503 when the server has conversion off. It covers psp,
psx, ps2, psvita, switch, 3ds, wii, wiiu, gamecube, dreamcast, ps3, n64, gb,
gbc, saturn and segacd; NES, SNES, Genesis, SMS, Game Gear, 32X, GBA and NDS
need none. Argosy already uses it.

The decision that saves aren't converted between emulators stands: Irori
doesn't request conversion. It needs RomM 5.5, the server may turn it off, and
profiles and companion saves are a feature of their own. A later ticket could
pass `core=` on download for tier 2 games.

### Engine save locations

"Root" is the folder the layout starts from. `<user>` is the engine's data
folder as resolved. Flatpak paths marked (d) are derived from Flatpak's XDG
mapping (`XDG_CONFIG_HOME=~/.var/app/<id>/config`, `XDG_DATA_HOME=…/data`), not
observed. Portable is the engine's own marker; where it reads the working
directory, Irori's working directory is the ROM's folder.

| Engine | Linux | macOS | Windows | Flatpak | Portable |
| --- | --- | --- | --- | --- | --- |
| RetroArch (Irori's config) | `<data>/engines/home/retroarch/saves/<library_name>/` | same | same | same (Irori passes `--filesystem`) | n/a |
| mGBA | `<ROM dir>/<stem>.sav` | same | same | `io.mgba.mGBA`, `host:rw`, so the ROM folder works | `portable.ini` moves config only |
| melonDS | `<ROM dir>/<stem>.sav` | same | same | `net.kuribo64.melonDS`, `home` access | `portable` folder moves config only |
| DuckStation | `$XDG_CONFIG_HOME/duckstation/memcards` if set and absolute, else `~/.local/share/duckstation/memcards` | `~/Library/Application Support/DuckStation/memcards` | `Documents\DuckStation\memcards` if the folder exists, else `%LOCALAPPDATA%\DuckStation\memcards` | third-party `org.duckstation.DuckStation`, no manifest entry; `~/.var/app/org.duckstation.DuckStation/config/duckstation/memcards` (d) | `portable.txt` or `settings.ini` beside the program: `<program dir>/memcards` |
| PPSSPP | `$XDG_CONFIG_HOME/ppsspp` else `~/.config/ppsspp`, then `PSP/SAVEDATA` | user default `UserPreferredMemoryStickDirectoryPath`, else `~/.config/ppsspp` | `<program dir>\memstick` unless `installed.txt`; `Documents\PPSSPP` when not writable | `org.ppsspp.PPSSPP`: `~/.var/app/org.ppsspp.PPSSPP/config/ppsspp/PSP/SAVEDATA` (d) | `<program dir>\memstick` (Windows) |
| PPSSPP core | `<RetroArch saves>/PPSSPP/PSP/SAVEDATA` | same | same | same | n/a |
| Dolphin | first match: `./user` in the working directory; `portable.txt` beside the program; `$DOLPHIN_EMU_USERPATH`; legacy `~/.dolphin-emu` if it exists (not in Flatpak); else `$XDG_DATA_HOME/dolphin-emu` (`~/.local/share/dolphin-emu`) | `portable.txt` beside the program; `$DOLPHIN_EMU_USERPATH`; else `~/Library/Application Support/Dolphin` | in order: `portable.txt` beside the program or registry `LocalUserConfig` (`<program dir>\User`); registry `UserConfigPath`; an existing `Documents\Dolphin Emulator`; else `%APPDATA%\Dolphin Emulator` | `org.DolphinEmu.dolphin-emu`: `~/.var/app/org.DolphinEmu.dolphin-emu/data/dolphin-emu` | `portable.txt` beside the program (every OS); `./user` in the working directory (Linux) |
| Azahar | `./user` in the working directory, else `$XDG_DATA_HOME/azahar-emu` (`~/.local/share/azahar-emu`) | the XDG paths if one of the three folders exists, else `~/Library/Application Support/Azahar` | `%APPDATA%\Azahar` | `org.azahar_emu.Azahar`: `~/.var/app/org.azahar_emu.Azahar/data/azahar-emu` (d; unconfirmed end to end) | `user` beside the program (Windows); `./user` (Linux) |
| Eden | `$XDG_DATA_HOME/eden` (`~/.local/share/eden`) | same | `%APPDATA%\eden` | `dev.eden_emu.eden`: `~/.var/app/dev.eden_emu.eden/data/eden` (d) | `<program dir>\user` (Windows); `./user` in the working directory (Linux, macOS) |
| Cemu | `$XDG_DATA_HOME/Cemu` (`~/.local/share/Cemu`) | `~/Library/Application Support/Cemu` (unconfirmed: the path comes from wxWidgets) | `%APPDATA%\Cemu` | `info.cemu.Cemu`: `~/.var/app/info.cemu.Cemu/data/Cemu` (d) | `portable` folder beside the program, the AppImage or the `.app` (unconfirmed: needs the build flag `CEMU_ALLOW_PORTABLE`) |
| RPCS3 | `$XDG_CONFIG_HOME/rpcs3` (`~/.config/rpcs3`) | `~/Library/Application Support/rpcs3` | the program's folder | `net.rpcs3.RPCS3`: `~/.var/app/net.rpcs3.RPCS3/config/rpcs3` (d) | `portable` folder beside the program (every OS) |
| shadPS4 | `$XDG_DATA_HOME/shadPS4` (`~/.local/share/shadPS4`) | `~/Library/Application Support/shadPS4` | `%APPDATA%\shadPS4` | none usable known | `./user` in the working directory (every OS) |
| Vita3K | `~/.local/share/Vita3K/Vita3K` (`$XDG_DATA_HOME/Vita3K/Vita3K`) | `~/Library/Application Support/Vita3K/Vita3K/fs` | `%APPDATA%\Vita3K\Vita3K` (unconfirmed: SDL's behaviour, not read) | none on Flathub | `<program dir>/portable/fs` (beside the AppImage or `.app` there) |
| ScummVM | default `$XDG_DATA_HOME/scummvm/saves`; Irori passes its own | default `~/Library/Application Support/ScummVM/Savegames`; Irori passes its own | default `%APPDATA%\ScummVM\Saved games`; Irori passes its own | `org.scummvm.ScummVM`, `home` access; default `~/.var/app/org.scummvm.ScummVM/data/scummvm/saves` (d) | `<program dir>\Saved games` (Windows, with `scummvm.ini` beside it) |
| MAME | `nvram/`, `cfg/`, `sta/`, `diff/` in the working directory, so today the ROM's folder; Irori passes its own | same | same | `org.mamedev.MAME`, `home` access | n/a |
| PCSX2 | `$XDG_CONFIG_HOME/PCSX2` (`~/.config/PCSX2`), then `memcards/` | `~/Library/Application Support/PCSX2` | `Documents\PCSX2` | `net.pcsx2.PCSX2`: `~/.var/app/net.pcsx2.PCSX2/config/PCSX2` (d) | `portable.ini` or `portable.txt` beside the program, or `-portable` |
| DOSBox Staging | inside the mounted game folder; an overlay folder when mounted | same | same | `io.github.dosbox-staging`, `home` access | no effect on saves |
| Flycast core | per-game VMUs in `<RetroArch saves>/Flycast/`; the default shared VMUs are in the system folder `dc/` | same | same | same | n/a |
| Gopher64 | `$XDG_DATA_HOME/gopher64/saves` (`~/.local/share/gopher64/saves`) | `~/Library/Application Support/gopher64/saves` | `%APPDATA%\gopher64\saves` | `io.github.gopher64.gopher64`: `~/.var/app/io.github.gopher64.gopher64/data/gopher64/saves` (d) | `portable.txt` beside the program: `<program dir>/portable_data/data/saves` |
| AnyPS5 | `<data>/engines/relinked/anyps5/<hash>/_sd` | not available | same as Linux | none | none |
| Mupen64Plus | `$XDG_DATA_HOME/mupen64plus/save` (`~/.local/share/mupen64plus/save`) | `~/Library/Application Support/Mupen64Plus/save` | `%APPDATA%\Mupen64Plus\save` | none | none |
| M64Py | as Mupen64Plus | as Mupen64Plus | as Mupen64Plus | `net.sourceforge.m64py.M64Py`: `~/.var/app/net.sourceforge.m64py.M64Py/data/mupen64plus/save` (d) | none |
| DeSmuME | `$XDG_CONFIG_HOME/desmume/` (`~/.config/desmume/`) | Irori installs no macOS build | `<program dir>\Battery\` (`desmume.ini` can move it) | `org.desmume.DeSmuME`: `~/.var/app/org.desmume.DeSmuME/config/desmume/` (d) | the Windows zip is portable by nature |

RetroArch with `iroriEngineOwnSettings` on keeps saves in the user's own folder
(Linux `$XDG_CONFIG_HOME/retroarch/saves`, macOS `~/Documents/RetroArch/saves`,
Flatpak `~/.var/app/org.libretro.RetroArch/config/retroarch/`), which is only
used to word the "not synced" message.

| Engine | Key | Layout and root | Primary source |
| --- | --- | --- | --- |
| RetroArch cores | ROM stem and the core's `library_name` | `files`: `<saves>/<library_name>/<stem>.srm` and `.rtc` | [runloop.c v1.22.2](https://github.com/libretro/RetroArch/blob/v1.22.2/runloop.c#L8178-L8266) |
| mGBA | ROM stem (the archive's, for a zipped ROM) | `files`: `<ROM dir>/<stem>.sav` | [directories.c 0.10.5](https://github.com/mgba-emu/mgba/blob/0.10.5/src/core/directories.c#L121-L138) |
| melonDS | ROM stem (the inner file's, for an archive; the folder is the archive's) | `files`: `<ROM dir>/<stem>.sav` | [EmuInstance.cpp 1.1](https://github.com/melonDS-emu/melonDS/blob/1.1/src/frontend/qt_sdl/EmuInstance.cpp#L445-L485) |
| DeSmuME | ROM stem | `files`: `<battery dir>/<stem>.dsv`; `.dsv.bak` is left out | [mc.cpp release_0_9_13](https://github.com/TASEmulators/desmume/blob/release_0_9_13/desmume/src/mc.cpp#L230-L234) |
| AnyPS5 | none: the output folder is per game | `files`: root = relink output folder, `_sd/**` and `_sd_mem/**`; not `_sd_backup*` or `_sd_restore*` | [Export.cpp v0.1.5](https://github.com/boykopovar/AnyPS5/blob/v0.1.5/core/libs/prx/libSceSaveData.native/Export.cpp#L50-L58) |
| DuckStation | the game database's save title (shared card when unknown) | `learned`: `memcards`, depth 1, exclude `shared_card_*.mcd` | [system.cpp](https://github.com/stenzek/duckstation/blob/30184b68946b0c65f620734d250f1cb87a342d3a/src/core/system.cpp#L6344-L6540) |
| PPSSPP and its core | disc ID plus a name the game picks | `learned`: `PSP/SAVEDATA`, depth 1 | [SavedataParam.cpp v1.20.4](https://github.com/hrydgard/ppsspp/blob/v1.20.4/Core/Dialog/SavedataParam.cpp#L226-L282) |
| Dolphin | GC: maker and game code; Wii: title ID | `learned`: `GC/*/Card A` depth 1 (exclude `MC_SYSTEM_AREA`) and `Wii/title/00010000` depth 1 (provisional: the Wii root rests on an unconfirmed title-ID layout). A raw card (`GC/MemoryCardA.<REGION>.raw`) is shared and not synced | [UICommon.cpp](https://github.com/dolphin-emu/dolphin/blob/3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3/Source/Core/UICommon/UICommon.cpp#L304-L476) |
| Azahar | title ID low word | `learned`: `sdmc/Nintendo 3DS/<id0>/<id1>/title/00040000` depth 1, sub-path `data`; and `…/extdata` depth 2 (extdata depth unconfirmed) | [archive_source_sd_savedata.cpp 2126.2](https://github.com/azahar-emu/azahar/blob/2126.2/src/core/file_sys/archive_source_sd_savedata.cpp#L21-L28) |
| Eden | title ID under a user ID (random per install) | `learned`: `nand/user/save`, depth 3 (`0000…/<user id>/<title id>`; the newer `account/<uuid>/<title>/0` layout also exists). Not `cache` or `nand/system`. Provisional: restoring under another install's user ID is unconfirmed (see Open choices) | [savedata_factory.cpp v0.2.1](https://git.eden-emu.dev/eden-emu/eden/src/tag/v0.2.1/src/core/file_sys/savedata_factory.cpp) |
| Cemu | base title ID (update and DLC share it) | `learned`: `<mlc01>/usr/save`, depth 2 | [CemuApp.cpp v2.6](https://github.com/cemu-project/Cemu/blob/v2.6/src/gui/CemuApp.cpp) |
| RPCS3 | a name the game picks, starting with the title ID | `learned`: `dev_hdd0/home/<user>/savedata`, depth 1 (default user `00000001`). Not `dev_hdd0/game` (installed content) or `savedata/vmc` | [File.cpp v0.0.43](https://github.com/RPCS3/rpcs3/blob/v0.0.43/Utilities/File.cpp) |
| shadPS4 | game serial under a user ID | `learned`: `home/<user id>/savedata`, depth 1 | [path_util.cpp v.0.21.0](https://github.com/shadps4-emu/shadPS4/blob/v.0.21.0/src/common/path_util.cpp) |
| Vita3K | the app's `savedata` name, normally the title ID | `learned`: `ux0/user/<user id>/savedata`, depth 1 (user `00`). Not `ux0/app` | [app_init.cpp](https://github.com/Vita3K/Vita3K/blob/master/vita3k/app/src/app_init.cpp) |
| Gopher64 | ROM header title plus SHA-256 of the big-endian ROM | `learned`: `saves`, depth 1; states are in a separate folder | [ui.rs v1.2.2](https://github.com/gopher64/gopher64/blob/v1.2.2/src/ui.rs#L215-L238) |
| M64Py | the core's `<name>-<MD5[:8]>` | `learned`: `<user>/save`, depth 1, include `*.eep`, `*.sra`, `*.fla`, `*.mpk`, `*.sav` (states share the folder). A `SaveSRAMPath` the user set in the shared `mupen64plus.cfg` moves the saves and Irori doesn't read it; accepted | [config.py 0.3.0](https://github.com/mupen64plus/mupen64plus-ui-python/blob/0.3.0/src/m64py/core/config.py#L228-L246) |
| ScummVM | the target (game ID), not the ROM name | `launchArg`: `--savepath=<game folder>`; the folder must be in the Flatpak's allowed folders | [posix-saves.cpp v2026.4.0](https://github.com/scummvm/scummvm/blob/v2026.4.0/backends/saves/posix/posix-saves.cpp) |
| MAME | the machine (ROM stem) | `launchArg`: `-nvram_directory` and `-diff_directory` per game. `cfg` (input, DIP switches, coin counters), `sta` (states) and hi-scores are not synced | [commandline-all.rst mame0289](https://github.com/mamedev/mame/blob/mame0289/docs/source/commandline/commandline-all.rst) |
| Mupen64Plus | `<goodname[:32]>-<MD5[:8]>` | `launchArg`: `--nosaveoptions --set Core[SaveSRAMPath]=<game folder>` (provisional: `--set` applying before the ROM loads is unconfirmed). Fallback: `learned` over `<user>/save` with the M64Py include list | [main.c 2.6.0](https://github.com/mupen64plus/mupen64plus-core/blob/2.6.0/src/main/main.c#L146-L160) |
| PCSX2 (tier 3) | one folder per save in a folder card | `learned` over `memcards/<card>`, depth 1 (provisional: folder-card settings unconfirmed) | [Pcsx2Config.cpp v2.8.2](https://github.com/PCSX2/pcsx2/blob/v2.8.2/pcsx2/Pcsx2Config.cpp) |
| DOSBox Staging (tier 3) | the overlay folder | the whole overlay folder, zipped | [storage.md v0.83.1](https://github.com/dosbox-staging/dosbox-staging/blob/v0.83.1/website/docs/0.83/manual/using-dosbox-staging/storage.md) |
| Flycast core (tier 3) | `<gameId>.<port>.bin` | `learned` over the RetroArch save folder, depth 1, include `*.<A1..D2>.bin` (provisional: per-content VMUs and `gameId` unconfirmed) | [libretro_core_options.h v2.7](https://github.com/flyinghead/flycast/blob/v2.7/shell/libretro/libretro_core_options.h) |

The GBA-slot cartridge of a DS game gets its own melonDS `.sav`; layouts cover
the DS card only.

## Unconfirmed

Not read in a primary source, or read but not run. Decisions that rest on an
item here are provisional, and are marked "provisional" where they appear: the
Dolphin Wii root, Mupen64Plus `--set` before the ROM loads, PCSX2's folder-card
settings, Flycast's per-content VMUs and `gameId`, and a restore under another
install's user ID (Eden). None of these is presented as confirmed.

RomM:

- Whether the device-flow token response carries RomM's device id (Irori's
  crate expects a `device_id` field and tolerates its absence; the research did
  not read RomM's token response) and whether it equals the id the device was
  registered under.
- Whether 5.4.1 still cancels a device's other open sessions anywhere (its
  `sync/__init__.py` no longer does).
- The exact rule by which 5.4+ refuses an `emulator` value (400); Irori sticks
  to letters, digits, `_`, `-` and 50 characters.
- Whether older servers accept `rom_ids` and `emulators` in the negotiate body,
  and how Irori reads the server's version to know when to send them.
- Whether 5.5.0 final keeps `core`, `emulator_version` and `core_version`, and
  how its snapshot and channel model changes negotiate.
- That other RomM clients use the same slot name for the same format beyond
  `autosave`.
- That an mGBA or melonDS `.sav` and a RetroArch core's `.srm` of the same game
  are byte-identical (mGBA's core reports 128 KiB for an autodetected GBA
  save). They share `autosave` and the `emulator` value `mgba`, so that sharing
  is provisional.

RetroArch and cores:

- `library_name` of the `mednafen_pce_fast` and `swanstation` cores, and that
  a core's `.info` `corename` always equals `library_name`. Core sources were
  read at the default branch, not a release (except mGBA, PPSSPP).
- Whether RetroArch's per-core or per-content override files can set
  `savefile_directory`.
- RetroArch's own default save folder on Windows.

Standalone engines, A:

- melonDS: DSiWare and NAND saves; that a `portable` folder beside an AppImage
  is seen; the Qt config folder on macOS (Qt docs not fetched). Flathub builds
  master, not 1.1.
- DuckStation: the Flatpak path end to end.
- PPSSPP: where a user's own memstick choice is stored on Linux; that the macOS
  SDL build takes the macOS branch.
- Dolphin: that Wii disc games sit under `00010000/<game ID as hex>` (common
  knowledge, not read in the code).
- Azahar: the Flatpak path end to end; that `<high>` is always `00040000` for
  games; the extdata root's depth (`…/extdata/<id>/` is read, but "depth 2" was
  noted).
- mGBA: forcing a save folder with `-C savegamePath` end to end (not used).

Standalone engines, B:

- Eden: the Flathub launcher script; `nand_directory` in `qt-config.ini`; that
  a restored save under another install's user ID is not found (not run).
- Cemu: the macOS path (from wxWidgets); that portable builds set
  `CEMU_ALLOW_PORTABLE`; that persistent ID `80000001` is stable across
  computers.
- RPCS3: how `RPCS3_CONFIG_DIR` works; whether the program's folder is the
  AppImage's or its mount; which games keep saves in `dev_hdd0/game`.
- shadPS4: a usable Flatpak command and its data folder; which default user ID
  applies (1000 to 1003 in this release, `1` in older ones); whether games keep
  progress in `<user>/data`.
- Vita3K: the Windows folder (SDL not read); that `savedata` can differ from the
  title ID.
- ScummVM: extra file names some engines write; the Flatpak case with a
  `--savepath` outside the home folder.
- PCSX2: that per-game `[MemoryCards]` settings are honoured; the effect of
  `McdFolderAutoManage`; whether Irori can write the folder-card setting.
- DOSBox Staging: an overlay on another disk at runtime.
- Flycast core: that the buildbot's core matches v2.7; where `gameId` comes
  from; the path of the per-core options file.
- Flatpak paths marked (d) were derived, not observed.

Standalone engines, C:

- AnyPS5: that `_sd` resolves against the working directory (read, not run).
- Mupen64Plus: that `--set` is applied before the ROM loads (read, not run).
- M64Py: that the Flatpak's bundled core follows XDG; the exact naming rule of
  the core a given system provides.
- DeSmuME: whether a managed update leaves the old version's `Battery` folder
  on disk.
- xemu and ePSXe: not researched. That each keeps every game on one shared
  image or card was not verified from primary sources.
- Nothing in any engine research was run; every statement is "the source says".

## Further Notes

Existing bugs found while verifying, out of scope here:

- DuckStation's Linux data root follows `XDG_CONFIG_HOME` when it is set, so
  `assets/engines/duckstation.json`'s `biosDir.linux`
  (`{xdg_data}/duckstation/bios`) is wrong whenever it is set.
- `relink::start_over` deletes AnyPS5's whole output folder, saves included,
  whenever the program, modules or engine change.
- Irori starts engines in the ROM's folder. A `user` folder there takes over
  Dolphin's and Azahar's data folder on Linux (and Eden's and shadPS4's).

On RomM 5.5 the server can convert saves between emulators. The decision is
that Irori doesn't ask for it, not that it can't.

Open choices, with recommendations noted:

- `autoSyncSaves` stays off by default for RomM games, as for every store.
  Turning it on for RomM alone would need a default of its own.
- Replaced saves are kept for a while. How often a `learned` comparison
  attributes the wrong folder in practice is unknown; this is the guard for it.
- Tier 3 engines need Irori to change how the emulator stores saves (PCSX2's
  per-game memory cards). That changes an existing setup and should ask first.
- A zip-format layout goes to the engine's own slot, so RomM's other clients
  never see it. The alternative, zips in `autosave`, mixes formats in one slot.
- User-ID folders. Eden's user ID is random per install and shadPS4's differs
  between releases, so a zip that includes it would restore into a folder the
  other computer doesn't use (read in the code, not run). Recommendation: leave the user-ID level out of the
  archive and put it back on download, under the one user folder that exists
  locally. Not yet decided for computers with several users.
- RetroArch's pinned sort keys change where an existing user's saves go if they
  had turned sorting off: saves already written in another layout are no longer
  found there.
- Upload retention. RomM keeps every upload in a slot unless the upload sets
  `autocleanup`. Recommendation: `autocleanup=true` with a limit of 10, as
  Argosy and Grout do for `autosave`. Not yet decided.
- MAME's `cfg` and `sta` and the `hiscore` plugin's files are left out. Turning
  hi-scores on needs `-homepath` and the plugin enabled.

Docs to update with the implementation: `AGENTS.md` (the RomM and engines
sections), `docs/design/engines.md`, and the README's RomM entry.
