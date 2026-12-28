# Local changes to preserve

Upstream: `https://github.com/irori-app/irori.git`, branch `main`.
Initial record covers the ten local commits after
`60058b9da144b413cc7d0157bd5796925625d5a7`, through
`647e5b13a6c51826f6359bdce79e328fe32f46a4`.

Preserve the behaviours below when replaying upstream. An upstream implementation
may replace a local implementation when it preserves the behaviour and passes its
checks. Overlapping paths alone are not grounds to skip a change. A proposed
behaviour change these entries do not settle needs a decision.

The checks below are for replays affecting each entry; they are not a record of
tests already run. Use isolated test data and stand-in servers, never real store
accounts or the user's library. Keep the corresponding documentation and all
19 translation catalogs with the behaviour they describe.

## RomM is the fork's own store

RomM runs as its own store (`crates/store-romm`, protocol client `crates/romm`).
Upstream ships a different RomM source inside its emulation store, with API
token sign-in, manual sync and downloads; it has none of the save sync,
firmware, updates, playtime, queued installs or library-folder play below, so
the fork does not take it. `irori-game` and `irori-manage` use `irori-romm`
directly (`DIRECT_STORE_DEPS` in `check_architecture.py`), and upstream's RomM
methods are stripped from `store_ports`. Upstream's replaces the fork's only once it is
comparable and no feature recorded here would be lost.

- Paths: `crates/store-romm/`, `crates/romm/`, `crates/store-emulation/src/romm/` (upstream only).
- Check: `test ! -e crates/store-emulation/src/romm` and `cargo test --locked -p irori-romm -p irori-romm-api`.
- Upstream changes: skip upstream's RomM source, its settings, UI and locale keys, including changes to them inside shared files; both use `crates/romm`, so never take upstream's files there. Port the parts of a mixed commit that are not about RomM. Upstream's per-platform RomM download folders and zip extraction are part of that source. When upstream's source gains save sync or other features recorded below, compare again and ask. Upstream's RomM mark belongs to the fork's store: `StoreLogo::Romm` stands for `Runner::Romm`.

## RomM sign-in and offline library

Users can connect their own RomM 5.0+ server, approve Irori in their browser and
browse the supported ROM library offline. Device identity survives sign-ins;
credentials use Irori's secrets storage. Downloaded games remain listed and
playable after sign-out or removal from the server.

- Paths: `crates/romm/`, `crates/store-romm/`, `crates/feature-manage/src/login/`, `crates/feature-manage/src/accounts.rs`, `crates/feature-manage/src/accounts/` (the RomM detail pane is `accounts/detail.rs`), `crates/feature-manage/src/stores.rs`, `crates/feature-manage/locales/`, `crates/irori/src/stores.rs`, `Cargo.toml`, `Cargo.lock`.
- Check: `cargo test --locked -p irori-romm-api -p irori-romm`; `xvfb-run -a cargo test --locked -p irori-manage romm_signs_in_once_approved_in_the_browser` on Linux.
- Upstream changes: port authentication, API and library fixes while retaining self-hosted server addresses, reverse-proxy prefixes, offline access and downloaded games after sign-out. Do not replace browser approval with a password or a bundled server.
- Local commits: `a9f182d2c610f17664d1228c0c51bc1a31eb6bc1`, `565ca4a208dbc1b0e6d5db7f4796a4289beaab26`, `444fb8a3`.

## RomM downloads for every supported system

RomM lists platforms Irori emulates and downloads every game file in its server
folder layout, preserving disc companions and nested folders. The launch selects
a playlist before individual discs, the appropriate console program, a DOS
program or the ScummVM folder. Manuals, patches and unrelated extras stay on the
server. Downloads resume, obey speed limits and verify available hashes; updates
follow file revisions and respect pinned versions. Earlier single-file install
records keep reading without a spurious update.

- Paths: `crates/store-romm/`, `crates/romm/src/model.rs`, `crates/engines/src/systems.rs`, `crates/store-emulation/src/scan.rs`.
- Check: `cargo test --locked -p irori-romm -p irori-romm-api -p irori-engines -p irori-emulation`.
- Upstream changes: port download, import, update and file-selection fixes without narrowing platform coverage, losing companion files or breaking saved installs. Keep the per-system updates and DLC exception below.
- Local commits: `a9f182d2c610f17664d1228c0c51bc1a31eb6bc1`, `565ca4a208dbc1b0e6d5db7f4796a4289beaab26`.

## ROM launch behaviour across stores

RomM games and locally scanned ROMs use the same emulator selection and launch
behaviour: BIOS checks, game and system choices, version pins, missing RetroArch
cores and launch notices. Both are treated as ROMs, so PC-only Wine, prefixes,
sandboxing, mods, save backups, compatibility lookups and automatic PC copy
matching do not apply to them.

A ROM game's settings leave out what an emulator never uses and open on the GPU
section: no Wine & Proton or Tools sections, no Wine-only fields (DXVK FPS HUD,
Wine Wayland, FSR, NVAPI, DLSS/FSR4/XeSS upgrades, verbose logs), and no
program, language, offline mode or How it starts. Launch arguments, Gamescope, GPU
choice, wrappers, environment variables and before-launch scripts remain.
Graphics mods (ReShade, RenoDX) are not offered.

- Paths: `crates/core/src/runner.rs`, `crates/core/src/settings/`, `crates/engines/src/play.rs`, `crates/store-emulation/src/lib.rs`, `crates/store-romm/src/lib.rs`, `crates/runtime/src/`, `crates/services/src/copies.rs`, `crates/services/src/discord.rs`, `crates/services-mods/src/mods.rs`, `crates/extras/src/`, `crates/feature-game/src/page/`, `crates/feature-backups-ui/src/save_backups.rs`, `crates/irori/src/export.rs`, `crates/feature-settings/src/form/controls.rs`, `crates/feature-settings/src/game_view.rs`, `crates/settings-registry/src/`, `crates/services-media-tuning/src/reshade.rs`, `crates/feature-settings/src/form/frame_rate.rs`, `crates/feature-library/src/view/menu_header.rs`, `crates/feature-library/src/dialogs/edit_game.rs`, `crates/services/src/{prefixes,facts}.rs`, `crates/services/src/games/executables.rs`, `crates/services/src/store_facts/`.
- Check: `cargo test --locked -p irori-core -p irori-engines -p irori-emulation -p irori-romm -p irori-runtime -p irori-services -p irori-extras`; `xvfb-run -a cargo test --locked -p irori-ui -p irori-game -p irori` on Linux, leaving ignored tests disabled; `xvfb-run -a cargo test --locked -p irori-settings -- an_emulated_games_settings_leave_out_what_they_never_use game_settings_search_surfaces_non_form_pages`; `cargo test --locked -p irori-services-media-tuning emulated_games_take_no_graphics_mods`.
- Upstream changes: port shared emulator fixes for both stores; retain the `romm` runner identity and ROM-specific treatment when upstream adds or changes runner-dependent behaviour. Mark new game settings that act only through Wine, Proton, DXVK or VKD3D with `.wine_only()`, and add new program or launch-command fields to the ROM exclusion in `form/controls.rs`.
- Launch code upstream adds to `crates/store-emulation/src/lib.rs` belongs in `irori_engines::play::launch_plan`; preparation only one store needs (eXo collections) passes a `play::Prepare` hook instead.
- Local commits: `a9f182d2c610f17664d1228c0c51bc1a31eb6bc1`, `f0642cf4`, `23b90525`, `f74a7d42`, `6fef6286`.

## Big Picture follows upstream's design

Big Picture takes upstream's layout and navigation: header, hint bar, game page,
Options view, pickers, Perf Studio and triggers. The fork adds its features into
that design (entries below) and can revisit their placement later. ROM games'
Options leave out Compatibility, Post-FX, Saves and Mods.

- Paths: `crates/feature-bigpicture/`.
- Check: `xvfb-run -a cargo test --locked -p irori-bigpicture`, including `a_rom_games_options_leave_out_what_an_emulator_never_uses`.
- Upstream changes: take upstream's design without asking; move the fork's additions to the matching place in it instead of keeping a replaced layout.

## Big Picture system filter

The Library tab offers a controller- and mouse-accessible System chip when games
have systems. It cycles through the systems present in catalog order and back
to Any system. Systems visible only in PIN-locked hidden games are not offered,
and a selected system resets when it disappears.

- Paths: `crates/ui-bigpicture/src/model.rs`, `crates/feature-bigpicture/src/view/`, `crates/feature-bigpicture/locales/`.
- Check: `cargo test --locked -p irori-ui-bigpicture the_system_chip_offers_the_library_systems_in_catalog_order`; `xvfb-run -a cargo test --locked -p irori-bigpicture` on Linux. Manually cycle System with a controller and mouse in a library containing ROMs, then lock its hidden games and check the choices.
- Upstream changes: retain filtering, dynamic chip navigation and hidden-game privacy while taking Big Picture fixes or layout changes. The chips run Show, Sort, Install, System, Search; upstream tests that step across the chips need one more step for System, and upstream tests that count the library include the fork's three ROM fixtures.
- Local commit: `dd78e927cd446a090526afd74f999744012c670d`.

## Nintendo Switch through Eden

Switch ROMs are discovered locally and through RomM and play with experimental
Eden builds from the project's own release server. Users can also use detected
installs. Lutris imports map yuzu and Eden to Eden and Cemu to the Wii U engine.

- Paths: `assets/engines/eden.json`, `assets/engines/systems.json`, `crates/engines/src/lib.rs`, `crates/engines/src/manifest.rs`, `crates/engines/src/releases.rs`, `crates/engines/src/launch.rs`, `crates/store-romm/src/lib.rs`, `crates/extras/src/lutris_import/`, `docs/design/engines.md`, `website/src/`.
- Check: `cargo test --locked -p irori-engines -p irori-romm`; `cargo test --locked -p irori-extras maps_emulators_to_systems_and_engines`.
- Upstream changes: port emulator and release-discovery fixes while retaining Switch, official Eden release downloads, supported hosts and import mappings. An equivalent source implementation may replace the local Forgejo handling.
- Local commit: `2d693f29fb5d83c865bbc427f08d4e103a2843c9`.

## BIOS and firmware from the user's RomM server

After an install and before the first launch of a system each run, Irori fetches
only missing BIOS or firmware from the user's RomM server into the BIOS folder.
Known digests take priority, otherwise missing files may match by name; the
newest matching firmware archive is selected. Existing user files stay intact.
Firmware failures do not fail the install or launch; missing permission raises
one actionable notice without signing the account out.

Eden receives keys and unpacks firmware before launch into its correct native,
Flatpak or portable data folder. Only firmware previously installed by Irori is
replaced; the user's own firmware stays intact.

- Paths: `crates/engines/src/bios.rs`, `crates/engines/src/bios/link.rs`, `crates/engines/src/firmware.rs`, `crates/engines/src/launch.rs`, `crates/engines/src/manifest.rs`, `crates/romm/`, `crates/store-romm/src/firmware.rs`, `crates/store-romm/src/install.rs`, `crates/store-romm/src/lib.rs`, `crates/irori/locales/`, `assets/engines/eden.json`, `assets/engines/systems.json`.
- Check: `cargo test --locked -p irori-romm-api -p irori-romm -p irori-engines`, including permission refusal, missing BIOS selection and Eden firmware tests.
- Upstream changes: port fixes without adding public BIOS or ROM download sources, replacing user firmware or turning optional firmware access into an account or game failure. Keep old tokens usable when they lack `firmware.read`. Upstream BIOS-folder changes (managed and per-system folders) go through `bios::roots`, which keeps the shared BIOS folder that RomM firmware lands in first.
- Local commit: `4e4b0dd49d9a68c996cbe43130fa8c76849038b8`.

## RomM updates and DLC through Eden

Switch downloads include RomM's update and DLC categories alongside the game.
The emulator opens the base game and reads the content folder for that launch.
Only the previous folder Irori added is removed from Eden's configuration;
user-listed folders, unrelated settings and line endings are preserved. Importing
a base game does not require optional update or DLC files.

- Paths: `assets/engines/eden.json`, `assets/engines/systems.json`, `crates/engines/src/content.rs`, `crates/engines/src/launch.rs`, `crates/engines/src/manifest.rs`, `crates/engines/src/systems.rs`, `crates/romm/src/model.rs`, `crates/store-romm/`, `crates/store-emulation/src/lib.rs`.
- Check: `cargo test --locked -p irori-engines -p irori-romm-api -p irori-romm -p irori-emulation`.
- Upstream changes: port content and configuration fixes while retaining download/update tracking, base-game selection and ownership of only Irori's added folder. Do not start downloading unrelated RomM extras.
- Local commit: `76b682da670ed9cfc250b81836943762e3448e2f`.

## Emulator logos on ROM covers

ROM covers at least 7 rem wide show the chosen emulator's logo when its manifest
provides one. The logo follows the game's choice or system default, updates with
library and settings changes, and loads through the existing art store. Smaller
covers and non-ROM games do not gain a logo.

- Paths: `assets/engines/`, `crates/engines/src/manifest.rs`, `crates/services/src/engine_icons.rs`, `crates/services/src/tests.rs`, `crates/ui/src/models.rs`, `crates/ui/src/components/cover.rs`.
- Check: `cargo test --locked -p irori-services rom_covers_show_the_logo_of_the_emulator_that_plays_them`. With ROM artwork loaded, inspect large covers in light and dark themes, change a game's emulator and check the logo changes; check compact rows remain clear.
- Upstream changes: port art and cover fixes while preserving correct emulator selection, off-thread lookup and optional, fetched project logos. Keep the logo clear of generated cover titles.
- Local commit: `04feea708785a452345be593c8c163a524be1018`.

## Dreamcast, Neo Geo CD and PlayStation Vita

Local ROM discovery and RomM include Dreamcast, Neo Geo CD and Vita. RetroArch's
Flycast and NeoCD cores play the first two; Vita3K is available as an experimental
engine for Vita. Lutris imports recognize the two new RetroArch cores.

- Paths: `assets/engines/retroarch.json`, `assets/engines/vita3k.json`, `assets/engines/systems.json`, `crates/engines/src/lib.rs`, `crates/store-romm/src/`, `crates/extras/src/lutris_import/`, `docs/design/engines.md`, `website/src/`.
- Check: `cargo test --locked -p irori-engines -p irori-romm`; `cargo test --locked -p irori-extras maps_emulators_to_systems_and_engines`.
- Upstream changes: port system, core and emulator fixes while retaining discovery, RomM slug mappings, import support and experimental status for Vita3K.
- Local commits: `6129d32b190d3a4259ae4db1630bcd4cd5de550a`, `5c50324e`.

## Repository agent skills

The repository carries coding, Rust and fork-maintenance skills for its agent
tools, including reference material, evaluation fixtures and the replay helper's
tests. The project skill configuration keeps those tools available to maintainers.
The fork-maintenance skill strips upstream issue and pull-request references from
picked and ported commit messages. The orqen-managed workflow skills,
`setup-tooling` and orqen's `extends` presets were removed.

- Paths: `.agents/skills/`, `orqen.yaml` (`.claude/skills/` holds untracked links generated from it).
- Check: `bun test ./.agents/skills/maintain-github-fork/scripts/upstream.test.ts`; confirm the skill files and configured skill names remain available for each agent tool.
- Upstream changes: preserve local skills and their supporting files when taking repository tooling changes; reconcile a replacement skill's behaviour rather than deleting local tooling because upstream lacks it. The upstream documentation checker validates the bundled upstream skills. Symlinked skills and skills marked `source: local` follow their own documentation conventions. Do not restore the removed symlinked skills, `setup-tooling` or `extends` from older fork history.
- Local commits: `a33a92a122030ae1c6fcb5505d6fe4cc73cc9595`, `cbce387b`, `c423c3f6`.

## Headless screen snapshots

Maintainers can render real application routes to PNG without a display using
an isolated in-memory backend. The ignored snapshot test accepts route, theme,
language, size and output-folder settings and keeps normal application startup
and tests unchanged. It uses GPUI's offscreen renderer without introducing a
second application binary. It initialises every feature crate as the app does,
skips Big Screen's startup splash and first-run welcome and renders with reduced
motion. `IRORI_SNAPSHOT_BP_OPEN` (`menu` or `power_mode`, one per run)
opens Big Picture's quick menu or its power mode row over a stand-in computer
with every power mode and a charging battery;
`IRORI_SNAPSHOT_LOOKS`, `IRORI_SNAPSHOT_WATCHES`, `IRORI_SNAPSHOT_CLICK` and
`IRORI_SNAPSHOT_TYPE` seed and open emulator Looks and watched deals, and the
`irori://game-settings/...`, `irori://deal/...` and `irori://settings/<section>/<tab>`
links render those screens.

- Paths: `crates/irori/src/snapshot.rs`, `crates/irori/src/main.rs`, `crates/irori/Cargo.toml`, `Cargo.lock`, `.agents/skills/irori-screenshots/`, `.gitignore`, `AGENTS.md`.
- Check: `IRORI_SNAPSHOT_OUT=/tmp/irori-fork-snapshots IRORI_SNAPSHOT_LINKS=irori://library,irori://game/gog/3,irori://bigpicture IRORI_SNAPSHOT_THEMES=dark,light IRORI_SNAPSHOT_LANGS=en,de cargo test --locked -p irori snapshot -- --ignored --nocapture`; inspect the resulting PNGs. This fixture does not exercise RomM, emulator logos or controller filtering.
- Upstream changes: adapt the harness to shell, routing, GPUI and dependency changes while retaining isolated headless rendering and its environment-variable interface. Keep it test-only and preserve the screenshot skill and instructions. `BpOpen::PowerMode` moves to the quick menu's Performance tab and presses Down once per row above Power mode; update that count when upstream adds or removes rows.
- Local commits: `647e5b13a6c51826f6359bdce79e328fe32f46a4`, `36b81bd41bc926bed9c094c57bc2f804400ed303`, `d95515dc`, `42652fbe`, `7a62ae09`, `6046dc34`.

## Split documentation and agent skills

The fork keeps the per-topic documents in `docs/`, the design notes, `DESIGN.md`
and the `irori-*` agent skills that upstream folded into `AGENTS.md`,
`docs/ARCHITECTURE.md` and `docs/RELEASING.md`. Records here, code comments and
`check_agent_docs.py` point at them.

- Paths: `AGENTS.md`, `DESIGN.md`, `docs/`, `.agents/skills/irori-*`, `.github/scripts/check_agent_docs.py`.
- Check: `python3 .github/scripts/check_agent_docs.py`.
- Upstream changes: port changes upstream makes to its consolidated documents into the fork's matching topic document, and crate-layer changes into both `docs/ARCHITECTURE.md` and `docs/GRAPHS.md`. Skip deletions of documents or skills that something still uses, and checks that forbid them.

## Blueline design sources

Maintainers have editable Irori Day and Night design tokens, the current
design file (`.blueline/Untitled.ble`) with its artwork, and a list of snapshot
routes. The earlier per-screen mockup files were replaced by that design file.
The project MCP configuration lets maintainers open the sources with Blueline.

- Paths: `.blueline/`, `.mcp.json`.
- Check: confirm the Blueline library, mockups, artwork, route list, and `blueline-cli` MCP entry are present. Render `irori://bigpicture` through the snapshot check above.
- Upstream changes: preserve the editable design sources and their assets while taking application UI changes. Keep the snapshot routes working when navigation changes.
- Local commits: `36b81bd41bc926bed9c094c57bc2f804400ed303`, `eac35eb0a9bb90957831817313047df0354e8e5d`, `a4df10d0d3fcbfecbe72fe2391e5f11e97874fbb`, `c3a335d8`, `0c240630`.

## Big Picture Systems and Console home

Players can browse consoles in the Systems tab and open their games with a
controller, mouse or keyboard. The Systems view keeps the focused game across
list, grid and spotlight layouts. Console home offers a horizontal filter strip
and system artwork. Hidden games stay protected by the library PIN. The Blueline
design keeps it editable.

- Paths: `crates/feature-bigpicture/` (including `model/tests.rs` and `view/launch/tests.rs`), `crates/core/src/settings/`, `crates/irori/src/`, `assets/systems/`, `.blueline/`.
- Check: `xvfb-run -a cargo test --locked -p irori-bigpicture`; render Big Picture with the headless snapshot check above.
- Upstream changes: port overlay, appearance, navigation and controller improvements while preserving system browsing, the Console home layout and the local controls in those views. The header gains only the Systems tab and the system battery. Triggers are `PrevTrigger`/`NextTrigger` on every layout; Y is Search and Start is Menu as upstream names them.
- Local commits: `a8d23d8a`, `5c56b7de`, `e4a4a868`, `e5692f65`, `708622a2`.

## RomM save sync

When enabled for a game, Irori fetches newer saves before play and uploads the
player's saves after exit. The same game supports manual sync and explicit
conflict resolution. A download keeps up to five previous copies for recovery.
Single battery saves remain readable by other RomM clients where supported.
Multi-file saves stay in emulator-specific slots. Irori keeps other games'
saves intact, can learn per-game paths from an emulator, and offers per-game
memory cards for PCSX2. Missing save permission leaves the account signed in
and lets the player continue playing. The game's saves panel shows its status.

- Paths: `crates/romm/`, `crates/store-romm/`, `crates/engines/`, `assets/engines/`, `crates/core/src/paths.rs`, `crates/services/src/`, `crates/feature-game/`, `crates/feature-settings/`, `crates/feature-manage/`, `crates/irori/`, `docs/design/romm-save-sync.md`, `docs/design/romm-save-sync/`, `docs/design/engines.md`.
- Check: `cargo test --locked -p irori-romm-api -p irori-romm -p irori-engines -p irori-services`; `xvfb-run -a cargo test --locked -p irori-game -p irori-settings` on Linux.
- Upstream changes: port emulator, launch and cloud-save fixes while keeping per-game sync across the existing engines, conflict resolution, recovery copies and compatibility with existing RomM slots and local records.
- Local series: `ba2053fa` through `abc8b686`. The upstream test fixtures retain save tracking through `0f15a660`.

## Windows launch and install options

Players can choose per-store install folders, opt out of NTSync, enter Wine DLL
overrides, run a before-launch script alongside the game, and choose lsfg-vk or
MAKO frame generation. Lutris imports and scripts keep their Wine DLL overrides
and use the prefix created by the script when none is specified. Xbox games
receive the WinHTTP dependency in the prefix where Wine loads it.

- Paths: `crates/core/src/settings/`, `crates/core/src/dll_override.rs`, `crates/extras/src/lutris_import/`, `crates/runtime/`, `crates/scripts/`, `crates/services/`, `crates/feature-settings/`, `crates/store-xbox/`.
- Check: `cargo test --locked -p irori-core -p irori-extras -p irori-runtime -p irori-scripts -p irori-services -p irori-xbox` on Linux.
- Upstream changes: take equivalent implementations and port differences that preserve saved settings, Wine precedence and Lutris import behaviour.
- Local commit: `b75b18d8` also contains the fork's earlier port of upstream `73aeba14`.

## Fork review ownership

The fork keeps its existing review ownership when replaying upstream governance.

- Paths: `.github/CODEOWNERS`.
- Check: `test ! -e .github/CODEOWNERS`.
- Upstream changes: skip assignments to upstream maintainers. Keep the fork's own review ownership.

## Upstream community and review automation

The fork does not run upstream's Discord translation workflow, which depends on
upstream's Discord service and secrets, or its UI review gate, which blocks pull
requests on screenshots or a second maintainer's approval.

- Paths: `.github/workflows/`, `.github/scripts/`.
- Check: `test ! -e .github/workflows/discord-i18n.yml -a ! -e .github/workflows/deals-feed.yml`.
- Upstream changes: skip both, including later changes to them.

## Project license

The fork adopts upstream's GPL-3.0-or-later project license. Cargo, the README,
Nix and release packaging identify the same license. Third-party notices keep
their own licensing information.

- Paths: `LICENSE`, `Cargo.toml`, `README.md`, `CONTRIBUTING.md`, `flake.nix`, `deny.toml`, `packaging/`, `THIRD-PARTY-NOTICES.md`.
- Check: `python3 -m unittest discover -s packaging -p 'test_*.py'` and confirm that Cargo uses `GPL-3.0-or-later` and Nix uses `gpl3Plus`.
- Upstream changes: take fixes that keep project license notices and packaging metadata consistent.

## Achievement guide links

Locked achievements on a game page offer "Find a guide", which opens a web
search in the user's browser naming the game, the console for a ROM game, and
the achievement. Unlocked achievements and hidden ones the user has not revealed
get no link, so nothing is spoiled. The link appears on hover and keyboard
focus; Irori never fetches the search itself.

- Paths: `crates/extras/src/web_images.rs`, `crates/feature-game/src/page/achievements/`, `crates/feature-game/locales/`, `SECURITY.md`, `docs/FEATURES.md`.
- Check: `cargo test --locked -p irori-extras achievement_guide_url_searches_game_and_achievement`; `xvfb-run -a cargo test --locked -p irori-game -- guide` on Linux.
- Upstream changes: port achievements layout, filter and reveal changes. Keep the link limited to visible locked achievements, opened only in the browser, keyboard-reachable and labelled. Keep the `SECURITY.md` DuckDuckGo note when upstream edits web-search domains.
- Local commits: `2cf5a9f1`, `53e3da5a`.

## Cloud copy before a forced upload

Before a forced upload replaces a GOG or Epic game's cloud saves, Irori keeps
them in Earlier saves as a cloud copy, within a 1 GiB cap, including for games
on secondary store accounts. Only once the copy is kept does the upload go
ahead. If the copy fails, nothing is uploaded and a dialog explains the cause
(unreachable, too large, other) and offers Try again, or Upload anyway after
confirming the cloud saves will be lost. The game page, game settings and the
sync before play all use this dialog. A cloud copy restores like any earlier
save. RomM games are unaffected.

- Paths: `crates/core/src/store.rs`, `crates/core/src/install.rs`, `crates/services/src/games.rs`, `crates/services-backups/src/save_snapshots.rs`, `crates/services/src/accounts.rs`, `crates/gog/src/saves.rs`, `crates/store-gog/src/`, `crates/epic/src/`, `crates/store-epic/src/`, `crates/depot/src/lib.rs`, `crates/ui/src/save_conflict.rs`, `crates/feature-game/src/`, `crates/feature-settings/src/saves.rs`, the `ui`, `feature-game` and `feature-settings` locales, `SECURITY.md`, `docs/FEATURES.md`.
- Check: `cargo test --locked -p irori-services-backups -- cloud_backup_tests a_cloud_copy_records`; `cargo test --locked -p irori-gog -p irori-epic cloud_copy`; `cargo test --locked -p irori-gog-api downloads_every_file_within_the_cap`; `cargo test --locked -p irori-epic-api a_download_over_the_cap_is_refused`; `xvfb-run -a cargo test --locked -p irori-game a_forced_upload_without_a_cloud_copy_asks_what_to_do` on Linux.
- Upstream changes: port GOG and Epic sync, save-location and dialog fixes, keeping the copy before every forced upload, the cap, the stop when the copy fails and the explicit skip. Forward `Store::download_cloud_saves` through any upstream store wrapper (the account store's forwarding is `crates/services/src/accounts/forward.rs`). Keep `SnapshotOrigin` defaulting to device so existing snapshots read. Do not bring back wording that a forced upload's loss can't be undone.
- Local commits: `926e0a0c`, `ffcd56ea`, `9749529d`, `742a70c6`, `9b5fa1dd`.

## Continue from a save state

A ROM game's page lists the save states its emulator wrote, newest first, with
date, slot and picture, and one click starts the game from that state.
RetroArch states load in the core that made them, from Irori's folder or, with
"own settings", read-only from the user's own states folder. DuckStation and
PCSX2 states are found by disc serial; multi-disc games list states by
playlist. The newest state appears as "Continue from <time>" in Play with, and
Big Picture lists the states at the top of the game's Options → Manage tab,
reloaded after a session or failed launch. Library cards still start normally. States are
hidden and refused while RetroAchievements hardcore is on, and a deleted state
stops the launch with a plain reason. Covers local ROMs and RomM.

- Paths: `crates/core/src/launch.rs`, `crates/core/src/game.rs`, `crates/core/src/store.rs`, `crates/engines/src/{retroarch,states,launch,play,cheevos,manifest}.rs`, `assets/engines/{duckstation,pcsx2}.json`, `crates/store-emulation/src/lib.rs`, `crates/store-romm/src/lib.rs`, `crates/services/src/{games,accounts}.rs`, `crates/feature-game/src/page/`, `crates/feature-library/src/launch.rs`, `crates/ui-bigpicture/src/model.rs`, `crates/feature-bigpicture/src/view/`, `crates/ui/src/dates.rs`, the feature-game and feature-bigpicture locales, `SECURITY.md`, `docs/FEATURES.md`.
- Check: `cargo test --locked -p irori-engines -- state hardcore`; `cargo test --locked -p irori-emulation state`; on Linux `xvfb-run -a cargo test --locked -p irori-game -- continue a_deleted_state`, `cargo test --locked -p irori-ui-bigpicture continue_rows`, `xvfb-run -a cargo test --locked -p irori-bigpicture the_page_lists_save_states` and `xvfb-run -a cargo test --locked -p irori-library a_save_state_never_makes_a_card_ask`.
- Upstream changes: port engine, RetroArch settings and launch fixes while keeping the managed savestate-sorting and thumbnail keys, `--entryslot` and the manifest's `states.load` arguments, the state's core winning, and the hardcore refusal. Never write to the user's own RetroArch settings or states. `Store::launch_options` takes `&GameSettings` and `Store::save_states` exists locally: adapt upstream stores and callers rather than dropping Continue. Keep Continue out of card choices and the remembered launch option.
- Local commits: `592fc3ed`, `b3d5d092`, `06b18ef3`, `20159f51`, `03135e20`, `e31af9fa`, `b7782919`, `9e160413`, `32480f55`, `e925ac71`.

## Power mode and system battery

On Linux with power-profiles-daemon, Big Picture's quick menu (Performance tab)
switches between Power saver, Balanced and Performance. Upstream's in-game
overlay drawer has no power mode row. A game can have
its own power mode, applied at launch and restored when the last game exits
(a mode changed by hand during play is kept; after a crash the previous mode
returns at next start). Big Picture's header shows the battery level and
charging state from UPower signals, without polling. Everything hides where the
system lacks power modes or a battery, and in Steam's Game Mode. A failed switch
shows a notice and never blocks a launch.

- Paths: `crates/services/src/power_profiles/`, `crates/services/src/system_battery/`, `crates/services/src/{lib,games}.rs`, `crates/core/src/settings/game.rs`, `crates/settings-registry/src/`, `crates/ui-bigpicture/src/model.rs`, `crates/feature-bp-overlay/src/quick_access/`, `crates/feature-bigpicture/src/{view/power_mode.rs,view/system_battery.rs,view/chrome.rs}`, `packaging/flatpak/app.irori.Irori.yml`, the feature-bigpicture, feature-settings and irori locales, `docs/RUNTIME_AND_STORES.md`, `docs/FEATURES.md`, `docs/RELEASE_QA.md`.
- Check: `cargo test --locked -p irori-services -- power_profiles system_battery`; on Linux `xvfb-run -a cargo test --locked -p irori-bigpicture -- power_mode battery` and `xvfb-run -a cargo test --locked -p irori-settings power_mode_is_stored_per_game_and_resets`; render `IRORI_SNAPSHOT_BP_OPEN=menu` and then `=power_mode` through the snapshot check.
- Upstream changes: port quick menu, header and launch-session changes while keeping the controls, the header battery, the `iroriPowerMode` key, the crash restore from `state/power-mode.json` and the Flatpak `--system-talk-name` entries. Keep the `PowerProfiles` and `BatterySource` seams so tests never touch the real system. Apply a game's mode only to sessions Irori owns.
- Local commits: `c1f3ebb7`, `0725f04b`, `94323d33`, `baa2ddf0`, `7c18669a`, `d95515dc`, `24a77631`, `c6efcd6d`.

## Emulator Looks per system and per game

Each system with Looks offers Sharp, Smooth, CRT or Handheld LCD in its
platform dialog on the Emulators page, with a sensible default, and a ROM game can override it in its
Graphics settings with a reset. RetroArch plays Looks through its own bundled
shader presets for the active video driver; Irori never downloads shaders and a
missing preset plays as Sharp. PCSX2, DuckStation, PPSSPP and Dolphin offer
Sharp and Smooth; Irori sets only the preset's keys in the file each emulator
reads, never for "own settings" games. If RetroArch can't load a CRT or LCD
shader, the Diagnostics card offers to switch to Sharp and retry.

- Paths: `assets/engines/systems.json`, `assets/engines/{dolphin,duckstation,pcsx2,ppsspp}.json`, `crates/engines/src/{look,settings_files,launch,play,manifest,systems,cheevos}.rs`, `crates/engines/src/retroarch/look.rs`, `crates/core/src/settings/`, `crates/services/src/engines.rs`, `crates/troubleshoot/`, `crates/feature-emulators/src/emulators/`, `crates/feature-settings/src/{form,registry}/`, `crates/ui/src/fix.rs`, the affected locales, `crates/irori/src/snapshot.rs`, `docs/FEATURES.md`, `docs/design/engines.md`, `SECURITY.md`.
- Check: `cargo test --locked -p irori-engines -- look settings_files cheevos`; `cargo test --locked -p irori-core a_game_look_overrides_the_default_and_unset_inherits`; `cargo test --locked -p irori-services -- a_systems_look_is_kept_until_reset_to_its_default a_game_can_choose_a_look_only_where_its_emulator_applies_one`; `cargo test --locked -p irori-troubleshoot offers_sharp_after_a_retroarch_shader_failure`; on Linux `xvfb-run -a cargo test --locked -p irori-settings -- a_games_look_is_stored_per_game_and_resets a_games_look_is_found_by_what_it_does`, `xvfb-run -a cargo test --locked -p irori-emulators emulators::look` and `xvfb-run -a cargo test --locked -p irori-ui findings_and_fixes_have_non_empty_labels`.
- Upstream changes: port emulator, RetroArch launch, manifest and troubleshooting fixes while keeping `iroriSystemLooks` and `iroriLook`, game over system over default precedence, mapped-keys-only writes, the Sharp fallback and no shader downloads. Upstream folder-resolution changes in `crates/engines/src/cheevos.rs` belong in `crates/engines/src/settings_files.rs`. Reconcile any upstream shader or scaling option with the Look so a launch never writes competing values; upstream troubleshooting moves keep `LaunchHint::Shader` and `Fix::UseSharpLook`.
- Local commits: `a8e5367a`, `b6d2f586`, `3085d25a`, `00550f2c`, `4751472e`, `840b1582`, `8650eca8`, `3d48503c`, `a257354b`, `42652fbe`, `944b3bb2`.

## Xbox Cloud Gaming play

Game Pass Ultimate members can stream Xbox Cloud Gaming games: Play with offers
"Play in the cloud", which opens the game's xbox.com play page in the default
browser, and these games carry a "Cloud Gaming" tag. When no copy can run here,
cloud play becomes the main action on the game page and in Big Picture; a card's
Play never streams. Cloud play is disabled offline, and a metered connection
gets a one-time data notice first. The cloud catalog is read only during the
Ultimate member's Xbox refresh, and a failed lookup keeps the last known set.

- Paths: `crates/msstore/src/catalog/browse.rs`, `crates/store-xbox/src/{lib,library,game_pass,store_impl}.rs`, `crates/core/src/game.rs`, `crates/core/src/settings/app.rs`, `crates/ui/src/cloud.rs`, `crates/services/src/lib.rs`, `crates/feature-game/src/`, `crates/ui-bigpicture/src/model.rs`, `crates/feature-bigpicture/src/view/`, `crates/feature-library/src/launch.rs`, the affected locales, `docs/FEATURES.md`.
- Check: `cargo test --locked -p irori-xbox library::tests`; on Linux `xvfb-run -a cargo test --locked -p irori-game cloud`, `xvfb-run -a cargo test --locked -p irori-ui-bigpicture play_in_the_cloud` and `xvfb-run -a cargo test --locked -p irori-library a_cloud_option_never_makes_a_card_ask_or_replace_the_local_game`.
- Upstream changes: port Xbox store, membership, catalog and launch-option fixes. Keep cloud play out of remembered and card launches, the browser hand-off with no embedded web engine, offline and metered handling, and the catalog fetch inside the refresh. An upstream cloud-play feature may replace this one if it preserves that behaviour.
- Local commits: `809539c6`, `97d17b8e`.

## Deal price watch and GOG wishlist import

Users can watch any deal or search result in Deals, from its card or the price
comparison panel. The Watched tab lists each game's best current price with
one-click unwatch and the deals for it. Once a day, while Deals is on
and Irori is online and not on a spared metered connection, Irori alerts when a
watched game reaches its lowest price ever (GG.deals with the user's key) or a
target price (also without a key, from Steam and GOG listings). Each drop alerts
once and opens Deals on that game. Watches are user data that follow sync and
backups, and games that join the library stop being watched. The GOG wishlist
can be imported or watched daily; games the user unwatched stay off.

- Paths: `crates/services/src/price_watch.rs`, `crates/services/src/price_watch/`, `crates/services/src/{lib,userdata,accounts}.rs`, `crates/services-backups/src/backup.rs`, `crates/services-backups/src/sync/merge.rs`, `crates/extras/src/discounts/`, `crates/extras/src/util.rs`, `crates/core/src/{events,store}.rs`, `crates/core/src/settings/app.rs`, `crates/gog/src/wishlist.rs`, `crates/store-gog/src/wishlist.rs`, `crates/feature-discover/src/deals.rs`, `crates/feature-discover/src/deals/`, `crates/feature-manage/src/stores.rs`, `crates/ui/src/{nav,system_notify}.rs`, `crates/irori/src/{pages,snapshot}.rs`, the affected locales, `SECURITY.md`, `docs/FEATURES.md`.
- Check: `cargo test --locked -p irori-services -- price_watch the_wishlists_of_every_account_are_one`; `cargo test --locked -p irori-services-backups watched_prices`; `cargo test --locked -p irori-extras -- discounts::owned discounts::current`; `cargo test --locked -p irori-gog wishlist`; on Linux `xvfb-run -a cargo test --locked -p irori-discover deals::watch` and `xvfb-run -a cargo test --locked -p irori-ui a_deal_notice_opens_deals_on_that_game`.
- Upstream changes: port Deals, GG.deals and GOG fixes, keeping the watch list in synced and backed-up user data, `state/price-check.json` local, the daily and network gating, one alert per drop and the GOG token inside the store (`Store::wishlist`). Upstream Deals owned and historical-low rules belong in `crates/extras/src/discounts/owned.rs`; changes to upstream's `irori_extras::discounts::gog_wishlist` belong in `crates/gog/src/wishlist.rs`. A Deals redesign must keep the watch toggle and the Watched list reachable; the toggle sits on the deal cards and the comparison panel (`deals/sections.rs` and `deals/comparison_panel.rs` call `watch_toggle`) and the list is the Watched tab (`deals/watch.rs`). Deals follow upstream's IsThereAnyDeal hub; upstream's local wishlist, Steam/GOG wishlist sync and price alerts (`deals_wishlist`) are not taken, because the price watch is the fork's version of them. GG.deals stays only as the watch's price source and its key dialog (`deals/ggdeals_dialog.rs`); upstream's hub does not show GG.deals prices. Skip upstream's `deals-feed` workflow, and its Discord translation workflow (`discord-i18n.yml`, `discord_i18n.py`), which needs upstream's service and secrets.
- Local commits: `8f883ddf`, `9380aae5`, `f5445b0d`, `54e06672`, `53476b52`, `3199ad80`, `5d0a1ddf`.

## ROM versions as one library entry

With combined copies on, regional, revision, translated and hacked versions of
one ROM that a ROM store lists for the same system appear as one library entry;
ROMs never combine with store games, and discs, Switch updates and DLC stay
apart. The default version is the installed one, then the user's chosen copy,
then official before translations before hacks, retail before pre-releases, the
best preferred region and the newest revision. Preferred regions follow the
system locale until reordered in Settings, with a reset. RomM and local ROMs
show the same region, revision, release-kind and disc badges.

- Paths: `crates/engines/src/rom_names.rs`, `crates/services/src/copies.rs`, `crates/services/src/{library,lib}.rs`, `crates/services/src/library/tests.rs`, `crates/core/src/rom_regions.rs`, `crates/core/src/settings/app.rs`, `crates/store-emulation/src/{lib,scan}.rs`, `crates/store-romm/src/lib.rs`, `crates/ui/src/copies.rs`, `crates/feature-settings/src/form/preferred_regions.rs`, `crates/settings-registry/src/`, `crates/feature-library/src/view/menus.rs`, `crates/feature-game/src/page/`, the affected locales, `docs/ARCHITECTURE.md`, `docs/FEATURES.md`, `docs/design/engines.md`.
- Check: `cargo test --locked -p irori-services -- copies changing_the_preferred_regions_changes_the_default_rom_version`; `cargo test --locked -p irori-engines rom_names`; `cargo test --locked -p irori-core rom_regions`; `cargo test --locked -p irori-emulation -- scans_each_version_of_a_game_with_its_badges discs_kept_apart_say_which_disc_they_are`; `cargo test --locked -p irori-romm badges_the_release_kind_and_disc_a_rom_is_named_for`; on Linux `xvfb-run -a cargo test --locked -p irori-ui copies` and `xvfb-run -a cargo test --locked -p irori-settings preferred_regions_save_the_whole_order_and_reset_to_the_system`.
- Upstream changes: port library-grouping, copy and ROM-scanning fixes, keeping this grouping scope and order, the user's split and default-copy overrides and the group-copies preference. Upstream changes to `crates/store-emulation/src/names.rs` belong in `crates/engines/src/rom_names.rs`. Upstream callers of `copies::group` and `copies::group_with_enrichment` pass the store priority and then the preferred regions (`&[]` in tests and benches); keep `iroriPreferredRegions` (empty follows the locale).
- Local commits: `8e9c156e`, `a66767d7`, `6a0b3d20`, `ad3dd86d`.

## RomM playtime and play status

When a RomM game exits, Irori sends the session's start, end and duration to the
user's RomM 5.0+ server; unsent sessions wait (newest 100) and go on a later
refresh to the account they were played on. A play status the user sets or
undoes is written to RomM's status and backlog/now-playing flags, never read
back. Both writes need `roms.user.write`: new sign-ins ask for it, and an older
sign-in gets one notice with Approve again. A refusal never signs the account
out, and nothing is sent while working offline.

- Paths: `crates/romm/src/{api,lib}.rs`, `crates/store-romm/src/{playtime,records,store_impl}.rs`, `crates/store-romm/tests/offline.rs`, `crates/core/src/{game,store}.rs`, `crates/services/src/{userdata,lib,play_status,accounts}.rs`, `crates/irori/src/shell.rs`, `crates/irori/src/shell/notices.rs`, `crates/irori/locales/`, `docs/FEATURES.md`.
- Check: `cargo test --locked -p irori-romm-api compares_server_versions`; `cargo test --locked -p irori-romm -- tests::playtime working_offline_sends_nothing_and_keeps_the_playtime`; `cargo test --locked -p irori-services a_store_hears_each_play_status_the_user_sets`.
- Upstream changes: port play-status, user-data and session-tracking changes while every user status change still reaches `Store::set_play_status` in order and `Store::after_exit` still gets the session length. Keep `PlayStatus` in `irori-core`, re-exported by services.
- Local commits: `efb2a976`, `dd01e9ac`, `96d16794`, `8a70a31a`.

## Play from the RomM library folder

A RomM user can point Irori at RomM's library folder on this computer or a
mounted share. ROMs whose files all match the server's size and SHA-1 play from
there without a download; anything else downloads as before. Irori only reads
the folder: uninstall forgets the game and leaves its files; deletions, moves,
imports, downloads and install folders inside it are refused; DOS games and
games whose emulator saves beside them get a downloaded copy; emulators start
outside it. If a file changes or a share is unmounted, Play offers Download a
copy or Choose folder.

- Paths: `crates/store-romm/src/{library,records,install,store_impl}.rs`, `crates/core/src/{fs_guard,store,launch}.rs`, `crates/engines/src/saves.rs`, `crates/services/src/games.rs`, `crates/feature-manage/src/{romm_folder,accounts}.rs`, `crates/feature-game/src/manage.rs`, `crates/feature-bigpicture/src/view/overlay.rs`, `crates/feature-library/src/view/bulk.rs`, `crates/ui/src/library_folder_problem.rs`, `crates/irori/src/main.rs`, the affected locales, `SECURITY.md`, `docs/FEATURES.md`, `docs/ARCHITECTURE.md`.
- Check: `cargo test --locked -p irori-romm tests::library_folder`; `cargo test --locked -p irori-services downloading_a_copy_forgets_the_library_folder_game_and_queues_it`. By hand, uninstall a library-folder game from its page, bulk uninstall and Big Picture, and confirm its files stay.
- Upstream changes: send upstream uninstall, move, import, install-folder and cleanup changes through `fs_guard::ensure_writable` and the folder recorded by `OtherLaunchers::set_read_only`. Keep uninstall dialogs following `Store::keeps_files` and the `LibraryFolderProblem` recovery actions. Never let a cleanup path delete inside the folder.
- Local commits: `19054ce9`, `96d16794`.

## RomM installs queued for this device

With RomM 5.4+, Irori tells the server this computer accepts installs. Each
library refresh in the app takes games queued with "Install on device", adds
them to the normal download queue and reports each outcome back (done, already
installed, failed). These installs respect automatic-update hours and the
metered rule; a command-line run leaves them for the app. Older servers,
servers with installs off and offline sessions are never asked.

- Paths: `crates/romm/src/{installs,api}.rs`, `crates/store-romm/src/{installs,records,store_impl}.rs`, `crates/core/src/store.rs`, `crates/services/src/{requested_installs,downloads,updates,lib}.rs`, `SECURITY.md`, `docs/FEATURES.md`, `docs/ARCHITECTURE.md`.
- Check: `cargo test --locked -p irori-romm tests::installs`; `cargo test --locked -p irori-services requested_install`.
- Upstream changes: port refresh, download-queue and auto-update changes while requested installs are queued only from a successful refresh, held by `auto_update_hold`, and reported through `Store::install_ended` when finished, failed or cancelled (not paused). Keep both hooks inert for other stores.
- Local commits: `411b32c8`, `96d16794`.

## Source problems on cards, the library and Big Picture

Every store refresh, launcher scan, ROM folder, eXo collection, RomM account and
launcher import keeps its last outcome: complete, partial, failed, or not
checked offline. Its card or row explains a problem in plain language with one
fix (Sign in again, Try again, Choose folder, Grant access, Open folder) and Copy
details with credentials removed. A newly failing source raises one notice that
opens its card; opening Stores selects the store that needs attention. While problems exist, the Library header shows one warning
button and Big Picture's quick menu lists Sources with problems for a controller
to fix. Nothing shows while everything reads cleanly. This replaces the old
expired-login notice.

- Paths: `crates/core/src/{source_status,store,events}.rs`, `crates/services/src/{sources,accounts,lib,engines}.rs`, `crates/store-steam/`, `crates/store-xbox/src/lib.rs`, `crates/store-launchers/src/`, `crates/store-emulation/src/`, `crates/store-romm/`, `crates/ui/src/{source_problems,system_notify,models,nav}.rs`, `crates/ui/src/hooks/`, `crates/ui/src/components/source_warning.rs`, `crates/feature-manage/src/` (importers in `accounts/{detail,importers,rail,actions,model}.rs` and `accounts/detail/`, launchers in `launchers/cards.rs`, ROM folders on the Emulators page's Game folders card), `crates/feature-library/src/view/sources.rs`, `crates/feature-bigpicture/src/view/sources.rs`, `crates/irori/src/{import_tests,lutris,stores,pages,headless}.rs`, `crates/feature-import-dialogs/src/heroic_import.rs`, `crates/feature-emulators/src/`, the affected locales.
- Check: `cargo test --locked -p irori-core -- errors_become_reasons_and_fixes details_keep_the_cause_without_credentials`; `cargo test --locked -p irori-services -- a_failed_refresh_is_told_once_until_the_source_recovers a_folder_is_told_once_followed_between_refreshes_and_forgotten_when_removed refreshing_one_account_keeps_another_accounts_problem`; `cargo test --locked -p irori-emulation -- an_unreadable_exo_catalog_is_reported a_missing_folder_outside_the_flatpak_sandbox_needs_access a_drives_system_folders_are_not_unreadable_roms`; `cargo test --locked -p irori-steam a_library_on_a_missing_drive_leaves_the_scan_partial`; `cargo test --locked -p irori-xbox a_failed_game_pass_catalog_leaves_the_library_partial`; on Linux `xvfb-run -a cargo test --locked -p irori-manage -- a_store_card_says_why_it_could_not_refresh a_stores_request_shows_the_store_that_needs_attention an_importer_says_why_games_are_missing a_launcher_card_says_what_could_not_be_read the_romm_card_says_why_a_refresh_failed`, `xvfb-run -a cargo test --locked -p irori-emulators rom_folder_rows_say_what_could_not_be_read`, `xvfb-run -a cargo test --locked -p irori-ui -- only_short_reads_with_something_on_screen_are_problems a_source_notice_opens_that_sources_card`, `xvfb-run -a cargo test --locked -p irori-library a_source_that_failed_gets_one_entry_that_opens_its_card`, `xvfb-run -a cargo test --locked -p irori-bigpicture a_controller_reaches_failed_sources_and_retries_them` and `xvfb-run -a cargo test --locked -p irori -- a_failing_import_stays_on_its_launcher_until_a_clean_one unreadable_launcher_files_leave_its_import_partial games_that_could_not_be_added_leave_the_import_partial`.
- Upstream changes: when upstream changes store refresh, login expiry, scanners or importers (including a Stores/Accounts redesign), record the outcome through `Store::refresh_status`, `folder_statuses`, `note_refresh`, `note_scan` and `note_import`, and keep each card's problem text and fix. A store needing attention is the one `accounts::model::needs_attention` picks when Stores opens. Do not bring back the `note_login` expired-login notice. A new store, launcher or import source gets a status and message.
- Local commits: `6604bfaa`, `d2177035`, `bad0991e`, `aaec7e88`, `31c7ae42`, `0531ae69`.

## Screenshots as lossless WebP

Save screenshots as PNG in the desktop Big Screen settings, under In game (on by
default, `iroriScreenshotsPng`), and a matching Big Picture quick-menu switch let players
save Irori's own screenshots as lossless WebP with the same pixels and colour
profile. The PNG is removed only once the WebP is in place, and kept when WebP
can't hold the picture exactly, above 40 million pixels, or when writing fails.
Other screenshots are never converted. The longer quick menu keeps the
controller's selection on screen and leaves mouse-wheel scrolling alone.

- Paths: `crates/core/src/settings/app.rs`, `crates/services/src/capture/`, `crates/services/src/lib.rs`, `crates/settings-registry/src/{fields_controller,layout,options}.rs`, `crates/settings-registry/src/layout/preferences.rs`, `crates/ui-bigpicture/src/model.rs`, `crates/feature-bigpicture/src/view/`, `crates/feature-settings/src/layout.rs`, the feature-settings and feature-bigpicture locales, `docs/OVERLAY_AND_CAPTURE.md`, `docs/FEATURES.md`.
- Check: `cargo test --locked -p irori-services capture::save_tests`; on Linux `xvfb-run -a cargo test --locked -p irori-settings store_and_platform_specific_rows_follow_their_context` and `xvfb-run -a cargo test --locked -p irori-bigpicture the_quick_menu_follows_the_selection_and_leaves_the_wheel_alone`.
- Upstream changes: port capture changes by having each platform capturer return a `Picture` that goes through `capture::save::save`. Keep PNG the default and `iroriScreenshotsPng`. Keep the quick-menu selection scrolling when upstream adds entries.
- Local commits: `a6d99dde`, `8504b9f4`, `7a62ae09`, `2da08554`.

## PCSX2 first launch and USB accessories

The first PCSX2 game started without "own settings" skips PCSX2's setup wizard:
Irori runs PCSX2 once with `-testconfig` so it writes its defaults, then marks
the wizard done only in a file carrying PCSX2's settings version. When a game
that uses them starts, plugged-in Buzz! buzzers, SingStar microphones or the
Logitech USB Microphone are put in a free USB port with bindings. Irori frees
the ports it set up when the accessory is unplugged or another game starts, and
leaves user-configured ports and an unwritten `PCSX2.ini` alone.

- Paths: `crates/engines/src/pcsx2_usb.rs`, `crates/engines/src/pcsx2_usb/`, `crates/core/src/audio_inputs.rs`, `crates/core/src/audio_inputs/`, `crates/engines/src/pcsx2_defaults.rs`, `crates/engines/src/{launch,play,custom,relink,saves}.rs`, `crates/engines/Cargo.toml`, `Cargo.lock`, `crates/store-emulation/src/lib.rs`, `crates/store-romm/src/lib.rs`, `SECURITY.md`, `docs/FEATURES.md`.
- Check: `cargo test --locked -p irori-engines -- pcsx2_usb pcsx2_defaults`. By hand, plug in a Buzz! or SingStar adapter, start a matching then a non-matching game and check `[USB1]`/`[USB2]`.
- Upstream changes: port PCSX2 manifest, settings-file and launch changes, keeping the defaults run after `portable::prepare` and before any settings write, `GameFile::title` filled by every store, and writes limited to free or Irori-written USB sections. With own settings on, none of this runs. Prefer an upstream first-run or USB implementation that keeps these guarantees. Core Audio and WASAPI microphone listing lives in `irori_core::audio_inputs` (a shared `Microphone` type), and `irori-engines` carries no Windows or macOS audio dependencies; port upstream changes to that listing there.
- Local commits: `5b692952`, `f8ba86b1`, `4e425aae`, `ad7b6eb8`, `bd23ee0e`.

## Riffmaster guitars in PCSX2

Starting a Guitar Hero game in PCSX2 (without "own settings") with PDP
Riffmaster guitars plugged in maps them to controller ports: one guitar takes
port 1, two take ports 1 and 2. The player's previous pad bindings are saved and
restored by the next game. `scripts/riffmaster-wizard.sh` captures a mapping by
hand.

- Paths: `crates/engines/src/pcsx2_usb.rs`, `crates/engines/src/pcsx2_usb/guitar.rs`, `scripts/riffmaster-wizard.sh`, `SECURITY.md`, `docs/FEATURES.md`.
- Check: `cargo test --locked -p irori-engines -- pcsx2_usb`. By hand, start a Guitar Hero game with one and with two guitars, then another game, and check `[Pad1]`/`[Pad2]`.
- Upstream changes: port PCSX2 launch and input changes, keeping the bindings limited to Guitar Hero titles and plugged-in guitars, and the user's pads saved and restored. An upstream guitar mapping may replace this one if it preserves that.
- Local commits: `3b7635a0`, `1ec73962`.

## Settings tab links and window inventory

`irori://settings/<section>/<tab>` opens Settings on that tab, and
`irori://settings` still opens General. On Windows,
`website/scripts/screenshots/inventory.ps1` walks a running Irori through every
page, settings tab, one game page per store and Big Picture, saving each window
as a PNG.

- Paths: `crates/irori/src/cli.rs`, `website/src/content/docs/en/links-and-cli.md`, `website/scripts/screenshots/inventory.ps1`, `.agents/skills/irori-screenshots/SKILL.md`.
- Check: `xvfb-run -a cargo test --locked -p irori parses_flags_and_urls`; render `IRORI_SNAPSHOT_LINKS=irori://settings/general/window` through the snapshot check.
- Upstream changes: upstream's `cli.rs` now parses the link; keep the `<section>/<tab>` path when upstream changes link parsing or settings routing (including settings sub-tab reorganisations). Update the script's `$settings` tab list and runner names when sections, tabs or stores change.
- Local commits: `6046dc34`, `7501caae`.

## Size ratchet baseline for fork modules

`check_agent_docs.py` passes with the fork's own code: modules the fork grew
past upstream's baseline, or past the 800-line ceiling, are listed at their
size when the ratchet arrived, so they can only shrink.

`check_architecture.py`'s ratchets (lint suppressions, large functions, silent
discards, feature-to-store dependencies including `irori-romm`) likewise list
the fork's own code.

- Paths: `.github/scripts/*_baseline.json`.
- Check: `python3 .github/scripts/check_agent_docs.py` and `python3 .github/scripts/check_architecture.py`.
- Upstream changes: take upstream's baseline reductions and removals, keeping the fork's larger count for a file the fork grew. When a replay leaves a fork module over its entry, split it or record the size in a follow-up commit.
- Local commit: `59ced01a`.
