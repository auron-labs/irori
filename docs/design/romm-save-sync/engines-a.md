# Save layouts, engines A: RetroArch, mGBA, melonDS, DuckStation, PPSSPP, Dolphin, Azahar

Date checked: 2026-11-21. Method: shallow clones of each project at the named tag
or commit, read with grep; Flathub manifests from the `flathub/*` repos; Flatpak
sandbox paths from Flatpak's docs. Nothing was run or installed, so every
statement is "the source says", not "observed". Anything not read in source is
marked **UNCONFIRMED**.

Releases read ("current release" = latest tag/release on 2026-11-21):

| Engine | Read at | Why this one |
| --- | --- | --- |
| RetroArch | `v1.22.2` (2025-11-20) | latest tag; Irori's buildbot source tracks stable |
| mGBA | `0.10.5` (2025-03-09) | latest release (`medusa-*` tags are pre-releases) |
| melonDS | `1.1` (2025-11-18) | latest release; Flathub builds master `e099cfdc` instead |
| DuckStation | commit `30184b68946b0c65f620734d250f1cb87a342d3a` = rolling tag `latest` (2026-11-19) | the project only ships a rolling release |
| PPSSPP | `v1.20.4` (2026-05-16) | latest; Flathub builds this tag |
| Dolphin | commit `3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3` = beta `2609b` (2026-11-08) | what `dolphin-emu.org/update/latest/beta` serves; Flathub builds the same commit |
| Azahar | `2126.2` (2026-10-08) | latest stable; `2127.0-rc*` exist as pre-releases |

URL bases used below (replace `B:`):
- RA `https://github.com/libretro/RetroArch/blob/v1.22.2/`
- mGBA `https://github.com/mgba-emu/mgba/blob/0.10.5/`
- melonDS `https://github.com/melonDS-emu/melonDS/blob/1.1/`
- DS `https://github.com/stenzek/duckstation/blob/30184b68946b0c65f620734d250f1cb87a342d3a/`
- PPSSPP `https://github.com/hrydgard/ppsspp/blob/v1.20.4/`
- Dolphin `https://github.com/dolphin-emu/dolphin/blob/3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3/`
- Azahar `https://github.com/azahar-emu/azahar/blob/2126.2/`
- Flatpak sandbox env: https://docs.flatpak.org/en/latest/conventions.html
  (`XDG_CONFIG_HOME=~/.var/app/<id>/config`, `XDG_DATA_HOME=~/.var/app/<id>/data`)

## Summary

| Engine | Save is | Keyed by | Files | Spec layout | Tier holds? |
| --- | --- | --- | --- | --- | --- |
| RetroArch (battery cores) | `<saves>/<core library_name>/<stem>.srm` (+ `.rtc`) | ROM stem + core name | 1 (+1 `.rtc` for RTC carts) | `files` | Yes, **but** Irori does not yet pin the sort keys (see below) |
| mGBA | `<ROM dir>/<stem>.sav` | ROM stem | 1 (RTC lives inside it) | `files` | Yes |
| melonDS | `<ROM dir>/<stem>.sav` | ROM stem | 1 (+1 `.sav` for a GBA-slot cart) | `files` | Yes |
| DuckStation | `<data root>/memcards/<SaveTitle>_1.mcd` | game DB save title (or shared card) | 1 | `learned` (root `memcards`, depth 1) | Yes, with a shared-card caveat |
| PPSSPP standalone | `<memstick>/PSP/SAVEDATA/<GAMEID><savename>/` | game ID prefix chosen by the game | folder, many files | `learned` (root `PSP/SAVEDATA`, depth 1) | Yes |
| PPSSPP core | `<RA saves>/PPSSPP/PSP/SAVEDATA/…` | same | folder | `learned` | Yes; no `.srm` is produced |
| Dolphin | GC: `GC/<REGION>/Card A/*.gci`; Wii: `Wii/title/00010000/<id>/data/` | GCI game code / Wii title ID | GC: 1 `.gci` per save (+ shared header file); Wii: folder | `learned` | Yes, needs two roots (GC and Wii) and a shared-header exclusion |
| Azahar | `sdmc/Nintendo 3DS/<id0>/<id1>/title/00040000/<low>/data/00000001/` | title ID low word | folder, many files | `learned` | Holds only if the save root excludes sibling `content/` |

## Cross-cutting findings for Irori's code

1. **RetroArch sort keys are not pinned today.** `crates/engines/src/retroarch.rs:303-329`
   sets `savefile_directory` and `savestate_directory`, not
   `sort_savefiles_enable`, `sort_savefiles_by_content_enable` or
   `savefiles_in_content_dir`. RetroArch's defaults are `true`, `false`, `false`
   ([config.def.h:917-924](https://github.com/libretro/RetroArch/blob/v1.22.2/config.def.h#L917-L924)),
   and Irori's `retroarch.cfg` is rewritten by RetroArch on exit
   (`config_save_on_exit`) and only the managed keys are re-forced, so a user's
   toggle sticks. The spec's "managed settings pin the keys" needs adding.
2. **Working directory is the ROM folder** (`crates/engines/src/launch.rs:460-464`).
   Dolphin and Azahar on Linux first look for a `user` folder relative to the
   working directory (Dolphin `./user`, Azahar `<cwd>/user/`), which would
   silently move all saves if a ROM folder holds a `user` directory. Unlikely
   but real; not guarded today.
3. **Flatpak sandbox folder.** `own_folder` (`launch.rs:269-284`) maps a template
   to `~/.var/app/<id>/<data|config>/<template's last component>`. That fits Dolphin
   (`data/dolphin-emu`), Azahar (`data/azahar-emu`), PPSSPP (**`config/ppsspp`**, not
   data) and DuckStation (**`config/duckstation`**, not data). The shared
   resolver must let a manifest choose `config` or `data` per engine.
4. **DuckStation's Linux data root uses `XDG_CONFIG_HOME`** when it is set and
   absolute, else `~/.local/share/duckstation`. `assets/engines/duckstation.json`'s
   `biosDir.linux` is `{xdg_data}/duckstation/bios`, which is wrong whenever
   `XDG_CONFIG_HOME` is set in the environment. Same function drives saves.
5. **mGBA/Dolphin/Azahar/PPSSPP/DuckStation/melonDS on Windows**: only DuckStation
   and Dolphin have a `portableMarker` in the manifests. For the others, Irori's
   managed Windows install is non-portable by default (see each section).

---

## RetroArch (v1.22.2)

**Where the file goes.** `runloop_path_set_redirect` builds the directory as
`savefile_directory`, then `/<content parent dir name>` when
`sort_savefiles_by_content_enable`, then `/<core library_name>` when
`sort_savefiles_enable`; it falls back to the content's folder when
`savefile_directory` is empty or `savefiles_in_content_dir` is on
([runloop.c:8178-8266](https://github.com/libretro/RetroArch/blob/v1.22.2/runloop.c#L8178-L8266)).
The file is `<that dir>/<basename>.srm`
([runloop.c:8355-8362](https://github.com/libretro/RetroArch/blob/v1.22.2/runloop.c#L8355-L8362)).

**What keys it.**
- The ROM file name with its last extension removed
  ([runloop.c:8099-8139](https://github.com/libretro/RetroArch/blob/v1.22.2/runloop.c#L8099-L8139)).
  Only the final `.ext` is cut, so `Game v1.1.gba` gives `Game v1.1.srm`. For
  `archive.7z#inner.ext` the stem is `inner`.
- The **core's `library_name`** (not Irori's core id). Read from each core's
  source: `Nestopia`, `Mesen`, `Snes9x`, `bsnes`, `Mupen64Plus-Next`, `Gambatte`,
  `Genesis Plus GX`, `PPSSPP`, `Flycast`, `NeoCD`, `SwanStation`,
  `mGBA` (`project(mGBA)`), `melonDS DS` (`project("melonDS DS")`, note the space).
  URLs: [nestopia](https://github.com/libretro/nestopia/blob/master/libretro/libretro.cpp),
  [mesen](https://github.com/libretro/mesen/blob/master/Libretro/libretro.cpp),
  [snes9x](https://github.com/libretro/snes9x/blob/master/libretro/libretro.cpp),
  [bsnes](https://github.com/libretro/bsnes/blob/master/bsnes/target-libretro/libretro.cpp),
  [mupen64plus-next](https://github.com/libretro/mupen64plus-libretro-nx/blob/develop/libretro/libretro.c),
  [gambatte](https://github.com/libretro/gambatte-libretro/blob/master/libgambatte/libretro/libretro.cpp),
  [genesis_plus_gx](https://github.com/libretro/Genesis-Plus-GX/blob/master/libretro/libretro.c),
  [ppsspp](https://github.com/hrydgard/ppsspp/blob/v1.20.4/libretro/libretro.cpp#L1325),
  [flycast](https://github.com/flyinghead/flycast/blob/master/shell/libretro/libretro.cpp),
  [neocd](https://github.com/libretro/neocd_libretro/blob/master/src/libretro.cpp),
  [mgba](https://github.com/mgba-emu/mgba/blob/0.10.5/CMakeLists.txt#L12) +
  [libretro.c:411](https://github.com/mgba-emu/mgba/blob/0.10.5/src/platform/libretro/libretro.c#L411),
  [melonds-ds](https://github.com/JesseTG/melonds-ds/blob/main/CMakeLists.txt#L21)
  (`main` at `f394adb`, not a tag).
  **UNCONFIRMED:** `mednafen_pce_fast` (the source uses a `MEDNAFEN_CORE_NAME`
  macro I did not expand) and `swanstation` (the file lists three names such as
  `SwanStation` and `SwanStation Debug`; which one a release build reports was not
  read). Core sources above were read at the default branch, not at a release,
  except mGBA and PPSSPP.

**Number of files.** One `.srm` per battery core. Cores that report
`RETRO_MEMORY_RTC` get a second `<stem>.rtc`
([save.c:529-543](https://github.com/libretro/RetroArch/blob/v1.22.2/save.c#L529-L543)).
The mGBA core reports RTC for GB MBC3 carts
([libretro.c:1137-1150](https://github.com/mgba-emu/mgba/blob/0.10.5/src/platform/libretro/libretro.c#L1137-L1150)),
so a GB RTC game has `.srm` + `.rtc`. **A `files` pattern must list `.rtc` too, which
breaks the spec's "exactly one file uploads as is" for those games.** The PPSSPP
core produces no `.srm` (`RETRO_MEMORY_SAVE_RAM` is not served,
[libretro.cpp:1865-1870](https://github.com/hrydgard/ppsspp/blob/v1.20.4/libretro/libretro.cpp#L1865-L1870)).
The melonDS DS core serves `RETRO_MEMORY_SAVE_RAM` for the DS card only
([core.cpp:1166-1180](https://github.com/JesseTG/melonds-ds/blob/main/src/libretro/core/core.cpp#L1166-L1180)).

**Settings that move it.** `savefile_directory`
([configuration.c:1663](https://github.com/libretro/RetroArch/blob/v1.22.2/configuration.c#L1663)),
`sort_savefiles_enable`, `sort_savefiles_by_content_enable`, `savefiles_in_content_dir`
([configuration.c:1803-1809](https://github.com/libretro/RetroArch/blob/v1.22.2/configuration.c#L1803-L1809)).
Defaults `true` / `false` / `false`
([config.def.h:917-924](https://github.com/libretro/RetroArch/blob/v1.22.2/config.def.h#L917-L924)).
Netplay clients add a `.netplay` subfolder
([runloop.c:8319-8332](https://github.com/libretro/RetroArch/blob/v1.22.2/runloop.c#L8319-L8332)).
RetroArch's per-core/per-content override files (the "Overrides" feature in the
libretro docs; page not fetched) may also set these; **UNCONFIRMED** whether they
can set `savefile_directory`.

**What Irori sets today.** `savefile_directory = <data>/engines/home/retroarch/saves`
(`retroarch.rs:309-312`) via `--config <home>/retroarch.cfg`
(`launch.rs:308-322`). Because the config is Irori's own, this holds for managed,
Flatpak and system installs alike; Flatpak is given `--filesystem=<home>`
(`launch.rs:324-328`). With `own_settings` only `system_directory` and
`libretro_directory` are appended (`launch.rs:310-318`): the save folder is the
user's and unknown, matching the spec.

**So in managed mode the path is** `<data>/engines/home/retroarch/saves/<library_name>/<stem>.srm`
on every OS, **if** the two sort keys are pinned (finding 1).

**Own-settings defaults (for the "not synced" message only).** Linux
`$XDG_CONFIG_HOME/retroarch/saves` else `~/.config/retroarch/saves`
([platform_unix.c:1788-1795, 1979](https://github.com/libretro/RetroArch/blob/v1.22.2/frontend/drivers/platform_unix.c#L1788-L1795));
macOS `~/Documents/RetroArch/saves`
([platform_darwin.m:401](https://github.com/libretro/RetroArch/blob/v1.22.2/frontend/drivers/platform_darwin.m#L401));
Flatpak `~/.var/app/org.libretro.RetroArch/config/retroarch/`
(https://docs.libretro.com/guides/cli-intro/ example path). Windows default:
**UNCONFIRMED** (docs say `retroarch.cfg` sits beside `retroarch.exe`, same CLI page).

**Layout.** `files`. Pattern: `<saves>/<library_name>/<stem>.srm` and `.rtc`.
`library_name` has to be manifest data per core (or learned from the core's
`.info` `corename`; **UNCONFIRMED** that `corename` always equals `library_name`).
Tier 1 holds for cores with one battery file; mGBA/Gambatte RTC carts need the `.rtc`.

---

## mGBA (0.10.5)

**Where.** `<ROM dir>/<stem>.sav` by default. The save directory is the base
(ROM) directory unless the `savegamePath` option is set
([directories.c:66-76, 121-138](https://github.com/mgba-emu/mgba/blob/0.10.5/src/core/directories.c#L121-L138)),
file name is `<baseName>.sav`
([core.c:224-233](https://github.com/mgba-emu/mgba/blob/0.10.5/src/core/core.c#L224-L233)).
Qt frontend: `.sav` for player 1, `.sa2`..`.saN` for other multiplayer players
([CoreController.cpp:1217-1233](https://github.com/mgba-emu/mgba/blob/0.10.5/src/platform/qt/CoreController.cpp#L1217-L1233)).

**What keys it.** The ROM path with the final `.ext` removed (`strrchr` on the full
path)
([vfs.c:161-200](https://github.com/mgba-emu/mgba/blob/0.10.5/src/util/vfs.c#L161-L200)).
For a ROM inside an archive, `mDirectorySetOpenPath` passes the **archive's** path
([directories.c:86-114](https://github.com/mgba-emu/mgba/blob/0.10.5/src/core/directories.c#L86-L114)),
so the stem is the archive's, not the inner file's.

**Files.** One. GB MBC3-RTC, HuC3 and TAMA5 state is appended to the same `.sav`
([gb.c:215-253](https://github.com/mgba-emu/mgba/blob/0.10.5/src/gb/gb.c#L215-L253),
[mbc.c:2239](https://github.com/mgba-emu/mgba/blob/0.10.5/src/gb/mbc.c#L2239)).

**Settings that move it.** `savegamePath` in `config.ini`
([config.c:436](https://github.com/mgba-emu/mgba/blob/0.10.5/src/core/config.c#L436)),
the "Save games: same directory as ROM" setting
([SettingsView.cpp:83-92](https://github.com/mgba-emu/mgba/blob/0.10.5/src/platform/qt/SettingsView.cpp#L83-L92)).
Command line `-C savegamePath=<dir>` exists in the shared parser
([commandline.c:135, 296](https://github.com/mgba-emu/mgba/blob/0.10.5/src/feature/commandline.c#L296));
the Qt frontend applies parsed args to its config
([ConfigController.cpp:180-193](https://github.com/mgba-emu/mgba/blob/0.10.5/src/platform/qt/ConfigController.cpp#L180-L193)),
so Irori could force a folder per game. Not run: **UNCONFIRMED** end to end.

**Config location** (only needed to detect a user `savegamePath`):
- Linux and macOS: `$XDG_CONFIG_HOME/mgba` when set and absolute, else `~/.config/mgba`;
  there is **no** macOS-specific branch in this function
  ([config.c:216-270](https://github.com/mgba-emu/mgba/blob/0.10.5/src/core/config.c#L216-L270)).
  Binary name is `mgba` (CMake `BINARY_NAME` default,
  [CMakeLists.txt:18-22](https://github.com/mgba-emu/mgba/blob/0.10.5/CMakeLists.txt#L18-L22)).
- Windows: `%APPDATA%\mGBA`.
- Portable: a `portable.ini` file beside the executable on Windows, and in the
  **current directory** on Linux/macOS (bundle parent when cwd is `/`);
  the config then lives in that folder
  ([config.c:272-310](https://github.com/mgba-emu/mgba/blob/0.10.5/src/core/config.c#L272-L310)).
  Saves still sit beside the ROM, since portable only moves the config.
- Flatpak `io.mgba.mGBA`: `--filesystem=host:rw`
  ([manifest](https://github.com/flathub/io.mgba.mGBA/blob/master/io.mgba.mGBA.json)),
  so ROM-folder saves work; config at `~/.var/app/io.mgba.mGBA/config/mgba`
  (XDG rule above + Flatpak docs).

**Layout.** `files`: `<ROM dir>/<stem>.sav`. Tier 1 holds. Stem follows the
file Irori passes (`{rom}`, `assets/engines/mgba.json`). A zipped ROM would key
by the zip's stem.

---

## melonDS (1.1)

**Where.** `<ROM dir>/<stem>.sav`, built by `getAssetPath`: the folder is
`SaveFilePath` when set, else the ROM's folder
([EmuInstance.cpp:445-485](https://github.com/melonDS-emu/melonDS/blob/1.1/src/frontend/qt_sdl/EmuInstance.cpp#L445-L485)).
Loaded at
[EmuInstance.cpp:1889](https://github.com/melonDS-emu/melonDS/blob/1.1/src/frontend/qt_sdl/EmuInstance.cpp#L1889).

**What keys it.** The ROM file name minus the last `.ext`
([EmuInstance.cpp:1882-1884](https://github.com/melonDS-emu/melonDS/blob/1.1/src/frontend/qt_sdl/EmuInstance.cpp#L1882-L1884)).
A `.zst` suffix is removed first. For a ROM inside an archive the stem is the
**inner** file's name but the folder is the archive's
([EmuInstance.cpp:1774-1856](https://github.com/melonDS-emu/melonDS/blob/1.1/src/frontend/qt_sdl/EmuInstance.cpp#L1774-L1856)).
Extra instances append `.<n>`
([EmuInstance.cpp:176-183](https://github.com/melonDS-emu/melonDS/blob/1.1/src/frontend/qt_sdl/EmuInstance.cpp#L176-L183)).

**Files.** One `.sav` for the DS card. A GBA cart in slot 2 gets its own
`<gba stem>.sav` (`baseGBAAssetName`,
[EmuInstance.cpp:2041-2043, 2048](https://github.com/melonDS-emu/melonDS/blob/1.1/src/frontend/qt_sdl/EmuInstance.cpp#L2041-L2048)).
DSiWare/NAND saves live in the DSi NAND image, not here (**UNCONFIRMED**: not read).

**Settings that move it.** `SaveFilePath` per instance in `melonDS.toml`
([Config.cpp:301](https://github.com/melonDS-emu/melonDS/blob/1.1/src/frontend/qt_sdl/Config.cpp#L301));
`Savestate.RelocSRAM` renames the `.sav` to follow the loaded savestate
([EmuInstance.cpp:759-767, 812-818](https://github.com/melonDS-emu/melonDS/blob/1.1/src/frontend/qt_sdl/EmuInstance.cpp#L759-L767)).

**Config location** (to read `SaveFilePath`): a `portable` **folder** beside the
executable wins; else the Windows build (compiled `WIN32_PORTABLE`, default ON)
uses the executable's folder; else `QStandardPaths::ConfigLocation/melonDS`
([main.cpp:178-211](https://github.com/melonDS-emu/melonDS/blob/1.1/src/frontend/qt_sdl/main.cpp#L178-L211),
[CMakeLists.txt:195-201](https://github.com/melonDS-emu/melonDS/blob/1.1/src/frontend/qt_sdl/CMakeLists.txt#L195-L201)).
`ConfigLocation` is `~/.config` on Linux and `~/Library/Preferences` on macOS
per Qt's docs (https://doc.qt.io/qt-6/qstandardpaths.html, **not fetched here**).
On macOS a `portable` folder is looked for beside the `.app`. The Linux AppImage's
`applicationDirPath` is inside its mount, so a beside-the-AppImage `portable`
folder is probably not seen (**UNCONFIRMED**).
Flatpak `net.kuribo64.melonDS`: `--filesystem=home` and builds master
`e099cfdc` rather than `1.1`
([manifest](https://github.com/flathub/net.kuribo64.melonDS/blob/master/net.kuribo64.melonDS.yml));
Irori passes `--filesystem=<rom dir>` for other folders (`launch.rs:449-451`).
Config would be `~/.var/app/net.kuribo64.melonDS/config/melonDS`.

**Layout.** `files`: `<ROM dir>/<stem>.sav`. Tier 1 holds.

---

## DuckStation (rolling `latest`, commit 30184b6)

**Where.** Memory cards in `<data root>/memcards/` (folder name `memcards`,
[settings.cpp:3091, 3115](https://github.com/stenzek/duckstation/blob/30184b68946b0c65f620734d250f1cb87a342d3a/src/core/settings.cpp#L3115);
can be overridden by `[MemoryCards] Directory`, `settings.cpp:3148`).
Default card 1 type is **PerGameTitle**, card 2 None
([settings.h:661-662](https://github.com/stenzek/duckstation/blob/30184b68946b0c65f620734d250f1cb87a342d3a/src/core/settings.h#L661-L662)).

**What keys it.** Per-game file `memcards/<SanitizedSaveTitle>_<slot>.mcd`
([settings.cpp:2894-2897](https://github.com/stenzek/duckstation/blob/30184b68946b0c65f620734d250f1cb87a342d3a/src/core/settings.cpp#L2894-L2897),
[system.cpp:6344-6540](https://github.com/stenzek/duckstation/blob/30184b68946b0c65f620734d250f1cb87a342d3a/src/core/system.cpp#L6344-L6540)).
The title is the game database's `save_title` (else `title`)
([game_database.cpp:455-458](https://github.com/stenzek/duckstation/blob/30184b68946b0c65f620734d250f1cb87a342d3a/src/core/game_database.cpp#L455-L458)),
found from the disc **serial**; a multi-disc set uses the set's save title unless a
disc-specific card already exists. A disc not in the database with no custom title
falls back to the **shared** card `shared_card_1.mcd`
([system.cpp:6448-6482, 6416-6426](https://github.com/stenzek/duckstation/blob/30184b68946b0c65f620734d250f1cb87a342d3a/src/core/system.cpp#L6448-L6482)).
Other modes the user may pick: `PerGame` (`<serial>_1.mcd`), `PerGameFileTitle`
(`<ROM file title>_1.mcd`, the one mode keyed by ROM name), `Shared`, `None`.
A per-game `gamesettings/<serial>.ini` can override the card type
([system.cpp:6354-6370](https://github.com/stenzek/duckstation/blob/30184b68946b0c65f620734d250f1cb87a342d3a/src/core/system.cpp#L6354-L6370)).

**Files.** One `.mcd` (raw card image) per game and slot; slot 2 is off by default.
The sanitized title cannot be derived without the game database, so `learned`.

**Data root** ([core.cpp:133-226](https://github.com/stenzek/duckstation/blob/30184b68946b0c65f620734d250f1cb87a342d3a/src/core/core.cpp#L133-L226)), in order:
1. Folder of the AppImage (via `$APPIMAGE`) or of the executable, if it holds
   `portable.txt` or `settings.ini`. This is the portable mode; Irori writes
   `portable.txt` for managed **Windows** installs only (`launch.rs:359-368`).
2. Windows: `Documents\DuckStation` if it exists, else `%LOCALAPPDATA%\DuckStation`
   (the source comment says AppData but the code asks for `FOLDERID_LocalAppData`).
3. Linux: `$XDG_CONFIG_HOME/duckstation` if `XDG_CONFIG_HOME` is set and absolute,
   else `~/.local/share/duckstation`.
4. macOS: `~/Library/Application Support/DuckStation`.

**Flatpak.** A third-party Flathub app `org.duckstation.DuckStation` exists; it
wraps the upstream AppImage and grants no filesystem access
([manifest](https://github.com/flathub/org.duckstation.DuckStation/blob/master/org.duckstation.DuckStation.yml)).
`assets/engines/duckstation.json` lists no Flatpak source. If it were added, rule 3
gives `~/.var/app/org.duckstation.DuckStation/config/duckstation` (Flatpak sets
`XDG_CONFIG_HOME`); end to end **UNCONFIRMED**.

**Settings that move it.** `[MemoryCards] Card1Type`, `Card1Path` (shared card
only), `Directory`; per-game ini override; data root rules above. No command-line
way to set them (the option list is `-batch -nogui -bios -fastboot -slowboot
-resume -state -statefile -exe -fullscreen -nofullscreen -bigpicture …`,
[qthost.cpp:3388-3490](https://github.com/stenzek/duckstation/blob/30184b68946b0c65f620734d250f1cb87a342d3a/src/duckstation-qt/qthost.cpp#L3388-L3490)).

**Layout.** `learned`, root `<data root>/memcards`, depth 1 (file entries).
Tier 2 holds. Two caveats for the spec:
- A game the database doesn't know writes to `shared_card_1.mcd`; the diff would
  attribute that shared file to the game. The shared card holds other games'
  saves, so syncing it per game would overwrite them. `learned` needs a way to
  exclude or special-case names matching `shared_card_*.mcd`.
- Multi-disc games share one card under the disc set's title; the learned entry is
  per ROM and would be recorded for each disc, which is fine.

---

## PPSSPP (v1.20.4)

### Standalone

**Where.** `<memstick>/PSP/SAVEDATA/<folder>/`
([PathUtil.cpp:49-75](https://github.com/hrydgard/ppsspp/blob/v1.20.4/Core/Util/PathUtil.cpp#L49-L75);
a memstick folder that is itself named `PSP` is not nested again).

**What keys it.** The save folder is `<gameName><saveName>` where `gameName` and
`saveName` are fields the **game** passes (usually the disc ID, e.g. `ULUS10041`,
plus a game-chosen suffix)
([SavedataParam.cpp:226-282](https://github.com/hrydgard/ppsspp/blob/v1.20.4/Core/Dialog/SavedataParam.cpp#L226-L282)).
PPSSPP only lets a game see folders starting with its own disc ID
([DirectoryFileSystem.cpp:914-921](https://github.com/hrydgard/ppsspp/blob/v1.20.4/Core/FileSystems/DirectoryFileSystem.cpp#L914-L921)).
So the key is the disc ID read from the game's `PARAM.SFO`, plus a game-defined
suffix. Not derivable from the ROM name.

**Files.** One folder per save slot, several files each (`PARAM.SFO`, `ICON0.PNG`,
data files). A game may use several folders. Save states are elsewhere
(`PSP/PPSSPP_STATE`).

**Memstick folder** (`memStickDirectory`):
- Linux: `$XDG_CONFIG_HOME/ppsspp` if set, else `~/.config/ppsspp`
  ([NativeApp.cpp:474-482](https://github.com/hrydgard/ppsspp/blob/v1.20.4/UI/NativeApp.cpp#L474-L482)).
- macOS: the user default `UserPreferredMemoryStickDirectoryPath` if set, else
  `$HOME/.config/ppsspp`; `XDG_CONFIG_HOME` is **not** read
  ([DarwinFileSystemServices.mm:309-322](https://github.com/hrydgard/ppsspp/blob/v1.20.4/Core/Util/DarwinFileSystemServices.mm#L309-L322),
  [NativeApp.cpp:383](https://github.com/hrydgard/ppsspp/blob/v1.20.4/UI/NativeApp.cpp#L383),
  [SDLMain.cpp:625-629](https://github.com/hrydgard/ppsspp/blob/v1.20.4/SDL/SDLMain.cpp#L625-L629)).
  This assumes the SDL macOS build compiles as `PPSSPP_PLATFORM(MAC)`; not run.
- Windows: `<exe dir>\memstick` unless `installed.txt` sits beside the exe, in which
  case the path on its first line, or `Documents\PPSSPP` if empty; falls back to
  `Documents\PPSSPP` when the folder is not writable
  ([Windows/main.cpp:908-955](https://github.com/hrydgard/ppsspp/blob/v1.20.4/Windows/main.cpp#L908-L955)).
  A managed zip has no `installed.txt`, so the code picks `<exe dir>\memstick`
  (writable under Irori's data folder). A copy in `%ProgramFiles%\PPSSPP` (a
  source in `ppsspp.json`) is not writable for the user, so it falls back to
  `Documents\PPSSPP`. A user's own `installed.txt` changes both.
- Flatpak `org.ppsspp.PPSSPP`: `--filesystem=host:ro`, builds tag `v1.20.4`
  ([manifest](https://github.com/flathub/org.ppsspp.PPSSPP/blob/master/org.ppsspp.PPSSPP.yml)).
  `XDG_CONFIG_HOME` is set by Flatpak, so saves go to
  `~/.var/app/org.ppsspp.PPSSPP/config/ppsspp/PSP/SAVEDATA`.
- No command-line option sets the memstick folder (options listed at
  [NativeApp.cpp:568-596](https://github.com/hrydgard/ppsspp/blob/v1.20.4/UI/NativeApp.cpp#L568-L596),
  [SDLMain.cpp:1421-1511](https://github.com/hrydgard/ppsspp/blob/v1.20.4/SDL/SDLMain.cpp#L1421-L1511)).
  The user can change it in the app; where that choice is stored on Linux was
  **not read** (**UNCONFIRMED**).

### libretro core (inside RetroArch)

`memStickDirectory` is the frontend's save directory the core is given, and the
core's other files live in `<system dir>/PPSSPP`
([libretro.cpp:1241-1296](https://github.com/hrydgard/ppsspp/blob/v1.20.4/libretro/libretro.cpp#L1241-L1296)).
RetroArch hands cores the **redirected** save dir (with sorting applied)
([runloop.c:1978-1982](https://github.com/libretro/RetroArch/blob/v1.22.2/runloop.c#L1978-L1982),
[8403](https://github.com/libretro/RetroArch/blob/v1.22.2/runloop.c#L8403)), so with
Irori's managed settings and the default sort the saves are
`<saves>/PPSSPP/PSP/SAVEDATA/<GAMEID><name>/…`. The same sort-key pinning applies.

**Layout.** `learned`, root `<memstick>/PSP/SAVEDATA`, depth 1, for both. Tier 2
holds. Alternatively the entries can be matched by disc-ID prefix once the ID is
learned from the first session; not needed by `learned`.

---

## Dolphin (beta 2609b)

**User folder** (`SetUserDirectory`,
[UICommon.cpp:304-476](https://github.com/dolphin-emu/dolphin/blob/3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3/Source/Core/UICommon/UICommon.cpp#L304-L476)),
overridden by `-u/--user <dir>`
([CommandLineParse.cpp:85](https://github.com/dolphin-emu/dolphin/blob/3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3/Source/Core/UICommon/CommandLineParse.cpp#L85),
[Main.cpp:194](https://github.com/dolphin-emu/dolphin/blob/3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3/Source/Core/DolphinQt/Main.cpp#L194)),
which Irori could use to pin it:
- Windows, in order: `portable.txt` beside the exe or registry `LocalUserConfig`
  → `<exe dir>\User`; registry `UserConfigPath`; existing `Documents\Dolphin Emulator`;
  else `%APPDATA%\Dolphin Emulator`. Irori writes `portable.txt` for managed
  Windows installs (`launch.rs:359-368`), so `<exe dir>\User`.
- macOS: `portable.txt` beside the executable → `User` there; `$DOLPHIN_EMU_USERPATH`;
  else `~/Library/Application Support/Dolphin`
  ([CommonPaths.h:15-32](https://github.com/dolphin-emu/dolphin/blob/3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3/Source/Core/Common/CommonPaths.h#L15-L32)).
- Linux, first match: `./user` **relative to the working directory**; `portable.txt`
  beside the executable; `$DOLPHIN_EMU_USERPATH`; legacy `~/.dolphin-emu` when it
  exists and not in Flatpak; else XDG: user data in
  `$XDG_DATA_HOME/dolphin-emu` (default `~/.local/share/dolphin-emu`), config in
  `$XDG_CONFIG_HOME/dolphin-emu`. Saves are under the data folder.
- Flatpak `org.DolphinEmu.dolphin-emu` takes the XDG branch (it checks
  `/.flatpak-info`): `~/.var/app/org.DolphinEmu.dolphin-emu/data/dolphin-emu`.
  It builds commit `3a5b374`, the same as this read
  ([manifest](https://github.com/flathub/org.DolphinEmu.dolphin-emu/blob/master/org.DolphinEmu.dolphin-emu.yml));
  `--filesystem=host:ro`.

**GameCube.** Slot A defaults to the **GCI folder** card, slot B none
([MainSettings.cpp:133-136](https://github.com/dolphin-emu/dolphin/blob/3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3/Source/Core/Core/Config/MainSettings.cpp#L133-L136)).
Path `<user>/GC/<REGION>/Card A/` with `REGION` ∈ `USA`/`EUR`/`JPN`/`DEV`, chosen by
the **game's region**
([MainSettings.cpp:843-858](https://github.com/dolphin-emu/dolphin/blob/3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3/Source/Core/Core/Config/MainSettings.cpp#L843-L858)).
Each save is one `<makercode>-<gamecode>-<name>.gci`
([GCMemcardDirectory.cpp:59](https://github.com/dolphin-emu/dolphin/blob/3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3/Source/Core/Core/HW/GCMemcard/GCMemcardDirectory.cpp#L59)),
next to a header file `MC_SYSTEM_AREA`
([GCMemcardDirectory.cpp:40, 720](https://github.com/dolphin-emu/dolphin/blob/3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3/Source/Core/Core/HW/GCMemcard/GCMemcardDirectory.cpp#L40)).
All games of a region share the folder. If the user picks a raw card instead:
`GC/MemoryCardA.<REGION>.raw`
([MainSettings.cpp:786-791](https://github.com/dolphin-emu/dolphin/blob/3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3/Source/Core/Core/Config/MainSettings.cpp#L786-L791)),
which is one file for all games (not syncable per game). Settings that move it:
`[Core] SlotA`, `GCIFolderAPath`, `MemcardAPath`.

**Wii.** `<NAND root>/title/<high 8 hex>/<low 8 hex>/data/`
([NandPaths.cpp:63-72](https://github.com/dolphin-emu/dolphin/blob/3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3/Source/Core/Common/NandPaths.cpp#L63-L72)),
NAND root default `<user>/Wii`, set by `[General] NANDRootPath`
([MainSettings.cpp:335](https://github.com/dolphin-emu/dolphin/blob/3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3/Source/Core/Core/Config/MainSettings.cpp#L335)).
The title ID comes from the disc's TMD
([GameFile.cpp:131, 787-790](https://github.com/dolphin-emu/dolphin/blob/3a5b3743b18da3e8f04cbc44f20dc50fbd3a9ef3/Source/Core/UICommon/GameFile.cpp#L787-L790)).
That disc games sit under `00010000/<game ID as hex>` is common knowledge here,
not read from this code: **UNCONFIRMED** in source. Files: a folder with
`banner.bin` plus the game's own files.

**Layout.** `learned`, but **two roots** (one per system): GC `<user>/GC/<REGION>/Card A`
(any region; depth 1, files) and Wii `<user>/Wii/title/00010000` (depth 1, folders).
The spec's single "save root and a depth" per engine does not cover this; the root
needs to be per system (or a list). Tier 2 holds with two additions:
- `MC_SYSTEM_AREA` changes whenever the card header is rewritten and is shared by
  every GC game; it must be excluded from attribution or it is attached to every
  game and re-uploaded with each.
- The GC region folder depends on the game's region, so the root must be a glob
  (`GC/*/Card A`) or learned from the first session.

---

## Azahar (2126.2)

**User folder** (`FileUtil::SetUserPath`,
[file_util.cpp:936-1004](https://github.com/azahar-emu/azahar/blob/2126.2/src/common/file_util.cpp#L936-L1004)):
- Windows: `<exe dir>\user\` if that folder exists, else `%APPDATA%\Azahar`.
  Irori's `azahar.json` has no portable marker and Irori does not create `user`, so
  a managed install uses `%APPDATA%\Azahar`.
- Linux: `<current dir>/user/` if it exists (**Irori's working dir is the ROM
  folder**), else `$XDG_DATA_HOME/azahar-emu` (default `~/.local/share/azahar-emu`);
  config/cache in the XDG config/cache homes
  ([file_util.cpp:896-925](https://github.com/azahar-emu/azahar/blob/2126.2/src/common/file_util.cpp#L896-L925);
  names [common_paths.h:14-47](https://github.com/azahar-emu/azahar/blob/2126.2/src/common/common_paths.h#L14-L47)).
- macOS: the same XDG paths if any of the three folders already exists; otherwise
  `~/Library/Application Support/Azahar`.
- Flatpak `org.azahar_emu.Azahar`: XDG branch, so
  `~/.var/app/org.azahar_emu.Azahar/data/azahar-emu` (end to end **UNCONFIRMED**);
  `--filesystem=host:ro`
  ([manifest](https://github.com/flathub/org.azahar_emu.Azahar/blob/master/org.azahar_emu.Azahar.json)).

**SD card** (`sdmc`): `<user>/sdmc/`, movable with the Qt `sdmc_directory` setting
([config.cpp:501-506](https://github.com/azahar-emu/azahar/blob/2126.2/src/citra_qt/configuration/config.cpp#L501-L506)).

**Save data.** `<sdmc>/Nintendo 3DS/<id0>/<id1>/title/<high>/<low>/data/00000001/`
with `id0 = id1 = 00000000000000000000000000000000`, `<high>` = `00040000` for
cartridge/eShop games
([archive_source_sd_savedata.cpp:21-28](https://github.com/azahar-emu/azahar/blob/2126.2/src/core/file_sys/archive_source_sd_savedata.cpp#L21-L28),
[archive.h:22-24](https://github.com/azahar-emu/azahar/blob/2126.2/src/core/hle/service/fs/archive.h#L22-L24)).
Keyed by the program's title ID low word. A second store of game data, **extdata**,
sits at `<sdmc>/Nintendo 3DS/<id0>/<id1>/extdata/<id>/`, keyed by an extdata ID that
need not match the title ID
([archive_extsavedata.cpp:196-199](https://github.com/azahar-emu/azahar/blob/2126.2/src/core/file_sys/archive_extsavedata.cpp#L196-L199)).
That `<high>` is always `00040000` for games is **UNCONFIRMED** in this code read.
A save is a directory tree of many files.

**Layout.** `learned`. Tier 2 holds only if the root is
`…/title/00040000` with **depth 2 and a `data` suffix** (or the diff is limited to
`*/data`): installed titles keep their `content/` in the same `<low>` folder, which
must never be uploaded as a save. Extdata needs its own root
`…/extdata` (depth 2). The spec's `learned` (root + depth) lacks this
"subfolder after depth" and the two-root case, same as Dolphin.

---

## What this means for the spec

- Tier table: unchanged for all seven; two edits needed to the **layout** text:
  `learned` needs a list of roots (Dolphin GC+Wii, Azahar data+extdata) and an
  exclude list (Dolphin `MC_SYSTEM_AREA`, DuckStation `shared_card_*.mcd`), and a
  sub-path under the depth (Azahar `data`).
- `files` for RetroArch must include `.rtc`; "exactly one file uploads as is"
  does not hold for MBC3 RTC carts under the mGBA or Gambatte cores.
- Pin `sort_savefiles_enable=true`, `sort_savefiles_by_content_enable=false`,
  `savefiles_in_content_dir=false` in `managed_settings`; they are not set today.
- Cross-play slots: mGBA/melonDS standalone `.sav` vs the cores' `.srm` are
  the same kind of battery file by role; byte equality of the two was **not
  checked** (mGBA's core reports 128 KiB for an autodetected GBA save,
  [libretro.c:1160-1170](https://github.com/mgba-emu/mgba/blob/0.10.5/src/platform/libretro/libretro.c#L1160-L1170),
  and the standalone writes the real file).
