# Save locations, engines B

Researched 2026-11-21 against each project's own source at the named tag, plus
its own docs. "Unconfirmed" marks anything I could not read in primary sources.
I ran no emulator. Paths marked "derived" apply the Flatpak convention
(`XDG_*_HOME` = `~/.var/app/<id>/{config,data,cache}`,
https://docs.flatpak.org/en/latest/conventions.html) to code that reads `XDG_*`.
They are not observed paths.

Releases read:

| Engine | Release | Source |
| --- | --- | --- |
| Eden | v0.2.1 | https://git.eden-emu.dev/eden-emu/eden/src/tag/v0.2.1 |
| Cemu | v2.6 | https://github.com/cemu-project/Cemu/tree/v2.6 |
| RPCS3 | v0.0.43 | https://github.com/RPCS3/rpcs3/tree/v0.0.43 |
| shadPS4 | v.0.21.0 | https://github.com/shadps4-emu/shadPS4/tree/v.0.21.0 |
| Vita3K | rolling `continuous`; master 54aefe5 (2026-11-21) | https://github.com/Vita3K/Vita3K |
| ScummVM | v2026.4.0 | https://github.com/scummvm/scummvm/tree/v2026.4.0 |
| MAME | mame0289 | https://github.com/mamedev/mame/tree/mame0289 |
| PCSX2 | v2.8.2 | https://github.com/PCSX2/pcsx2/tree/v2.8.2 |
| DOSBox Staging | v0.83.1 | https://github.com/dosbox-staging/dosbox-staging/tree/v0.83.1 |
| Flycast core | v2.7 | https://github.com/flyinghead/flycast/tree/v2.7 |

I did not confirm that the libretro buildbot's Flycast core matches v2.7.

## Verdicts

| Engine | Spec layout | Spec tier holds? | Finding that matters |
| --- | --- | --- | --- |
| Eden | `learned`, root `nand/user/save`, depth 3 | Mostly. See the user-ID problem | Default user UUID is random per install, so a zip restored on another computer lands under a user folder Eden there doesn't use. |
| Cemu | `learned`, root `<mlc01>/usr/save`, depth 2 | Yes | Keyed by *base* title ID (update and DLC share the save). Persistent ID `80000001` is stable across computers. |
| RPCS3 | `learned`, root `dev_hdd0/home/<usr>/savedata`, depth 1 | Yes | `dev_hdd0/game/<TITLEID>` is installed content (patches, DLC) and must not be synced. |
| shadPS4 | `learned`, root `<home>/<userId>/savedata`, depth 1 | Yes | Default user IDs are 1000–1003 in this release, so the user-ID folder is version-dependent. |
| Vita3K | `learned`, root `<pref>/ux0/user/<uid>/savedata`, depth 1 | Yes | Default user ID `00`. The pref path moves with a config key and the portable folder. |
| ScummVM | `launchArg` `--savepath=<dir>` | Yes | File names are keyed by *target* (game ID), not the ROM name. A per-game folder avoids collisions. |
| MAME | `launchArg` (`-nvram_directory`, `-diff_directory`, …) | Yes | Today every `nvram/`, `cfg/`, `sta/`, `diff/` lands in the **ROM folder**, because Irori sets the working directory to it. |
| PCSX2 | tier 3 | Yes | The default cards are two shared 8 MB files. A folder card plus `learned` is the cheaper per-game setup. |
| DOSBox Staging | tier 3 | Yes | Saves are written into the mounted game folder. Only an overlay mount separates them. |
| Flycast core | tier 3 | Yes | Default VMUs sit in the *system* folder, not the save folder. The per-game option is a core option Irori doesn't set. |

Irori already places folders for **Eden only**
(`assets/engines/eden.json`: `dataDir`, `configDir`). The other engines in this
file have no `dataDir` or `configDir`. A shared resolver therefore needs new
manifest templates. Verified templates are listed per engine.

### Irori's portable rule vs real behaviour

`launch.rs:269-283` treats `<engine_dir>/user` as portable and spawns with
`cwd = rom_dir` (`launch.rs:~490`). Two engines look for `user` relative to the
**current directory**, not the executable:

- **Eden** on Linux and macOS (`path_util.cpp` Reinitialize: `GetCurrentDir() / PORTABLE_DIR`).
  `GetCurrentDir` is the process cwd (`src/common/fs/fs.cpp:572`). On Windows it uses the
  exe directory.
- **shadPS4** on every OS (`path_util.cpp:90`: `std::filesystem::current_path() / PORTABLE_DIR`).

Launched by Irori, neither reads `<engine_dir>/user`. They use the XDG, AppData
or Application Support folder. The resolver would put the save root in the wrong
place for a portable Eden or shadPS4 on Linux or macOS. Windows Eden is correct.
Fix by following the engine's rule: the resolver must treat portable as "`user`
in the cwd Irori will use". Alternatively Irori sets cwd to `engine_dir`.
Either is a decision for the spec.

Cemu, RPCS3, Vita3K and PCSX2 use the executable's directory (not cwd), so
`engine_dir` is right for them. Their markers differ (`portable/` folder,
`portable.txt` file). See each section.

---

## Eden (Switch), v0.2.1

**Root** (`path_util.cpp` Reinitialize,
https://git.eden-emu.dev/eden-emu/eden/src/tag/v0.2.1/src/common/fs/path_util.cpp,
constants in `src/common/fs/fs_paths.h`: `EDEN_DIR "eden"`, `PORTABLE_DIR "user"`, `NAND_DIR "nand"`):

| Install | Data root (`EdenDir`) |
| --- | --- |
| Linux, macOS | `$XDG_DATA_HOME/eden`, else `~/.local/share/eden`. macOS uses the same branch (no `__APPLE__` case), which matches `eden.json` `dataDir`. |
| Windows | `%APPDATA%\eden` (Roaming) |
| Portable, Windows | `<exe dir>\user` if it exists |
| Portable, Linux/macOS | `<cwd>/user` if it is a directory (cwd, not exe dir; see above) |
| Flatpak `dev.eden_emu.eden` | derived: `~/.var/app/dev.eden_emu.eden/data/eden`. Irori's `own_folder` yields this. |

Config is `$XDG_CONFIG_HOME/eden` (Linux, macOS), `%APPDATA%\eden\config` (Windows), and `<user>/config` when portable.

I could not read the Flathub launcher script (`eden-launcher`, 404 on GitHub
raw). The manifest
(https://github.com/flathub/dev.eden_emu.eden/blob/master/dev.eden_emu.eden.yml)
shows no `XDG` override, but I did not read the script. Unconfirmed.

**Save folder** (`src/core/file_sys/savedata_factory.cpp:108-147`; `SaveDir` = `NAND_DIR`):

- Account and device saves: `<root>/nand/user/save/0000000000000000/<user-id as 32 hex>/<TITLEID 16 hex upper>`.
  Keyed by title ID. Depth below `nand/user/save`: 3.
- "Future" layout, used if it already exists: `<root>/nand/user/save/account/<uuid>/<TITLEID & ~0xFF>/0`
  and `…/device/<TITLEID & ~0xFF>/0` (`GetFutureSaveDataPath`, lines 26-54). Depth 3 to the title,
  4 to the `0` leaf. Both layouts can coexist. The title-level folder is the unit to learn.
- Cache saves: `nand/user/save/cache/<TITLEID>` (depth 2). `nand/system/save/...` is system data, not game saves.
- Eden writes a size file into each save folder (`WriteSaveDataSize`). It changes whenever Eden touches the save.

**User ID.** On first run Eden creates one profile with `UUID::MakeRandom()`
(`src/core/hle/service/acc/profile_manager.cpp:55-60`). The `<user-id>` folder
therefore differs per install. A zip of `0000…/<userid>/<TITLEID>` unpacked on
another computer sits under an ID that computer's profile doesn't have, and the
game won't see it. The spec's claim that a new computer restores "without
knowing the title ID" holds for the title ID but not for the user ID. This is
*unconfirmed as a runtime failure* (I did not run it). The code path says it
would. A mitigation is a spec decision: strip the user level on upload and
re-attach it on download to the one local user folder.

**Settings that move it:** `nand_directory` in Eden's `qt-config.ini` (Qt UI, `[Data Storage]`). Unconfirmed in this pass; I did not read the config code.

**Layout:** `learned`, root `<root>/nand/user/save`, depth 3 (title level). Tier 2 holds, with the user-ID caveat.

---

## Cemu (Wii U), v2.6

Paths (`src/gui/CemuApp.cpp` `DeterminePaths`, three `#if` blocks,
https://github.com/cemu-project/Cemu/blob/v2.6/src/gui/CemuApp.cpp):

| Install | User data root |
| --- | --- |
| Linux | `$XDG_DATA_HOME/Cemu`, else `~/.local/share/Cemu` (config in `$XDG_CONFIG_HOME/Cemu`) |
| macOS | `wxStandardPaths::GetUserDataDir()` with app name `Cemu`. Expected `~/Library/Application Support/Cemu`. The path comes from wxWidgets, not Cemu code, so unconfirmed. |
| Windows | `%APPDATA%\Cemu` (`GetAppDataRoamingPath() / "Cemu"`). A `settings.xml` beside the exe makes the exe dir the root (legacy mode). |
| Portable | `<exe dir>\portable` (Windows, Linux), the `.AppImage`'s parent `portable` (when `APPIMAGE` is set), or the `.app`'s parent `portable` (macOS). Needs the build flag `CEMU_ALLOW_PORTABLE`; I did not check that the release builds set it. |
| Flatpak `info.cemu.Cemu` | derived: `~/.var/app/info.cemu.Cemu/data/Cemu`. Manifest has no XDG override: https://github.com/flathub/info.cemu.Cemu/blob/master/info.cemu.Cemu.yml |

**MLC** (`src/config/ActiveSettings.cpp:242-267`): `-m/--mlc <dir>` on the command line
(`LaunchSettings.cpp:64,149-156`), else `mlc_path` in `settings.xml`, else `<user data>/mlc01`.

**Save folder.** `ActiveSettings::GetMlcPath("usr/save/{:08x}/{:08x}/user/{:08x}", titleHigh, titleLow, persistentId)`
(`src/gui/TitleManager.cpp:490`, `SaveInfo.cpp:15-16`):

- `<mlc01>/usr/save/<titleIdHigh 8 hex>/<titleIdLow 8 hex>/` holds `meta/` (including `saveinfo.xml`) and
  `user/<persistentId>/` plus `user/common/`.
- It is keyed by the **base** title ID (`src/Cafe/TitleList/GameInfo.h:121` uses `GetBaseTitleId()`), so an update or DLC shares the save.
- Persistent ID for the first account is `80000001` (Cemu's default account). I did not read the code that fixes it, so treat "stable across computers" as likely, not confirmed.
- Depth below `<mlc01>/usr/save`: 2 (`00050000/101c9500`). The whole title folder is the unit.

**Layout:** `learned`, root `<mlc01>/usr/save`, depth 2. Tier 2 holds. `-m` is an
alternative: Irori could pass a per-game MLC, but that holds the whole Wii U
system tree, so I don't recommend it.

---

## RPCS3 (PS3), v0.0.43

**Config root = `$(EmulatorDir)`** (`Utilities/File.cpp:2500-2580`,
https://github.com/RPCS3/rpcs3/blob/v0.0.43/Utilities/File.cpp; `vfs_config.h:12-13`):

| Install | Root |
| --- | --- |
| Linux | `$XDG_CONFIG_HOME/rpcs3/`, else `~/.config/rpcs3/` |
| macOS | `~/Library/Application Support/rpcs3/` |
| Windows | the exe's directory. A `RPCS3_CONFIG_DIR` environment variable is read first; its exact semantics I did not trace. |
| Portable | `<exe dir>/portable/` if it exists, on every OS (checked before everything else). Whether `get_executable_dir()` resolves to the AppImage's folder or its mount: unconfirmed. |
| Flatpak `net.rpcs3.RPCS3` | derived: `~/.var/app/net.rpcs3.RPCS3/config/rpcs3/`. Manifest has no XDG override: https://github.com/flathub/net.rpcs3.RPCS3/blob/master/net.rpcs3.RPCS3.yaml |

`dev_hdd0` defaults to `$(EmulatorDir)dev_hdd0/`. It is changeable in `config/vfs.yml`
(`/dev_hdd0/` key) and the Qt VFS dialog, so a user can move it. `emulator_dir` there can also move `$(EmulatorDir)`.

**Save folder** (`rpcs3/Emu/System.cpp:634`, `cellSaveData.cpp:312,792`):
`<dev_hdd0>/home/<userId 8 digits>/savedata/<dirName>/`. The game chooses `<dirName>`. In
practice it starts with the title ID (`dirNamePrefix '*'` lists names starting with
`Emu.GetTitleID()`, `cellSaveData.cpp:825`), but nothing enforces it.

- Default user `00000001`. Per-user, so other profiles have their own folder.
- Depth below `home/<usr>/savedata`: 1 (one folder per save). A game may have several.
- Not saves, do not sync:
  - `dev_hdd0/game/<TITLEID>/` is the HDD game-data area: PSN games, installed patches and DLC (`System.cpp:803-807,1990,2101` treat its entries as installed games). Some games also keep game-data saves there. I did not confirm which, per game, so it can't be separated from installed content.
  - `dev_hdd0/savedata/vmc` holds PS2 Classics virtual cards, shared.
  - `home/<usr>/trophy/`, `exdata/` are trophies and licences.

**Layout:** `learned`, root `dev_hdd0/home/<usr>/savedata`, depth 1. Tier 2 holds.

---

## shadPS4 (PS4), v.0.21.0

**User dir** (`src/common/path_util.cpp:88-110`,
https://github.com/shadps4-emu/shadPS4/blob/v.0.21.0/src/common/path_util.cpp;
`path_util.h:35-56`, `PORTABLE_DIR "user"`, `HOME_DIR "home"`, `GAMEDATA_DIR "data"`):

| Install | User dir |
| --- | --- |
| Portable, any OS | `<cwd>/user` if it exists. **cwd, not exe dir** (see above). |
| Linux | `$XDG_DATA_HOME/shadPS4`, else `~/.local/share/shadPS4` |
| macOS | `~/Library/Application Support/shadPS4` |
| Windows | `%APPDATA%\shadPS4` (code uses `CSIDL_APPDATA`; a comment above it claims it creates the portable dir instead, which the code doesn't do) |
| Flatpak `net.shadps4.shadPS4` | exists on Flathub, but it ships the Qt *launcher* (`command: net.shadps4.shadPS4.sh` runs `shadPS4QtLauncher`): https://github.com/flathub/net.shadps4.shadPS4/blob/master/net.shadps4.shadPS4.yaml. Whether `flatpak run net.shadps4.shadPS4 <game>` starts a game, and where its data goes, is unconfirmed. `shadps4.json` lists no Flatpak source today. |

**Save folder** (`src/core/libraries/save_data/save_instance.cpp:47-57`, `savedata.cpp:474`):
`<home>/<userId>/savedata/<game serial>/<dirName>/`, with `<home>` = `<user dir>/home`
unless `general.home_dir` is set in `config.json` (`src/core/emulator_settings.cpp:179-184`).

- Keyed by the game's serial (e.g. `CUSA00001`). `<dirName>` is chosen by the game, with `sce_sys/param.sfo` inside; `sce_sdmemory[N]` for SaveDataMemory (`save_memory.cpp:83-98`).
- User IDs: the default users are 1000–1003 (`src/core/user_manager.cpp:246-279`). Which one is the default I did not trace. Older releases used `1`, so the user-ID folder is **version-dependent**; unconfirmed beyond this tag.
- Depth below `home/<userId>/savedata`: 1 (serial), with the dirNames inside it.
- `<user dir>/data` is mounted as the game's `/data` (`src/emulator.cpp:621`). Whether games keep progress there: unconfirmed.

**Layout:** `learned`, root `<home>/<userId>/savedata`, depth 1. Tier 2 holds.

---

## Vita3K (PS Vita), master 54aefe5

`vita3k/app/src/app_init.cpp:248-418`
(https://github.com/Vita3K/Vita3K/blob/master/vita3k/app/src/app_init.cpp);
org and app name are both `Vita3K` (`vita3k/CMakeLists.txt:1-2`).

The Vita file system root is `pref-path` (`config.h:182`):

| Install | `pref-path` default |
| --- | --- |
| Linux | `<shared>/Vita3K` where `<shared>` = `$XDG_DATA_HOME/Vita3K`, else `~/.local/share/Vita3K`. Result: `~/.local/share/Vita3K/Vita3K`. |
| macOS | `~/Library/Application Support/Vita3K/Vita3K/fs`. Uses the folder without `fs` only if `ux0` already exists there (lines 307-316). Config and cache move into the same folder unless a `config.yml` sits in the app bundle. |
| Windows | `SDL_GetPrefPath("Vita3K","Vita3K")`, i.e. `%APPDATA%\Vita3K\Vita3K` per SDL's documented behaviour. Unconfirmed in this pass (SDL source not read). |
| Portable | `<portable>/fs`, where `<portable>` = `<exe dir>/portable` (Windows, Linux), the `$APPIMAGE` file's folder + `portable`, or four levels above the macOS bundle executable, i.e. beside the `.app` |
| Flatpak | none on Flathub (`org.vita3k.Vita3K`: 404 on https://flathub.org/api/v2/appstream/) |

`pref-path` in `config.yml` overrides it, unless the install is portable
(`config.cpp:318-322, 505-507`). Config is `$XDG_CONFIG_HOME/Vita3K` on Linux.

**Save folder** (`vita3k/io/src/io.cpp:150-175`):
`<pref-path>/ux0/user/<user_id>/savedata/<savedata folder>/`.
`<user_id>` is `00` by default (the `user-id` config key). The folder name is the
app's `savedata` field in the app list (`apps_list.cpp:680`), normally the title ID.
Depth below `ux0/user/<uid>/savedata`: 1. Installed games live in `ux0/app/<TITLEID>`
and must not be synced. Unconfirmed: `savedata` can differ from the title ID for some
apps, and trophies/`data` sit elsewhere.

**Layout:** `learned`, root `<pref>/ux0/user/<uid>/savedata`, depth 1. Tier 2 holds.

---

## ScummVM, v2026.4.0

**Default save folder** (`backends/saves/posix/posix-saves.cpp`, `backends/saves/windows/windows-saves.cpp`,
`backends/platform/sdl/macosx/macosx.cpp:129-137`, `macosx_wrapper.mm:68-77`;
https://github.com/scummvm/scummvm/tree/v2026.4.0):

| Install | `savepath` default |
| --- | --- |
| Linux | `$XDG_DATA_HOME/scummvm/saves`, else `~/.local/share/scummvm/saves`. If `~/.scummvm` exists as a directory it wins (legacy). |
| macOS | `~/Library/Application Support/ScummVM/Savegames`. A config that had games before the migration flag keeps `~/Documents/ScummVM Savegames`. |
| Windows | `%APPDATA%\ScummVM\Saved games` |
| Windows, portable | `<exe dir>\Saved games` when `scummvm.ini` sits beside the exe (`win32.cpp:342,403-413`) |
| Flatpak `org.scummvm.ScummVM` | derived: `~/.var/app/org.scummvm.ScummVM/data/scummvm/saves`. The wrapper (`scummvm_wrapper.py`) only edits `scummvm.ini` defaults and `exec`s ScummVM: https://github.com/flathub/org.scummvm.ScummVM |

Config: `~/.config/scummvm/scummvm.ini` (Linux, `posix.cpp:114-165`), `~/Library/Preferences/ScummVM Preferences` (macOS, `macosx.cpp:246`), `%APPDATA%\ScummVM\scummvm.ini` (Windows).

**What moves it.**

- `--savepath=PATH` (`base/commandLine.cpp:171,960`) is a transient setting and beats everything.
- `savepath=` in a game's `scummvm.ini` section.
- Environment variable `SCUMMVM_SAVEPATH`, weaker than the flag but stronger than the default (`posix-saves.cpp`). Linux and macOS.

**Naming.** The default pattern is `<target>.s##` (`MetaEngine::getSavegameFile`, `engines/metaengine.cpp:55-70`),
or `<target>.###` for engines with `kSimpleSavesNames`. `<target>` is the game's config
section name (the game ID under `--auto-detect`), **not the ROM name**. Some engines
write other names or extra files (thumbnails, metadata); unconfirmed per engine.
So a `files` pattern from the ROM stem can't work. A per-game `--savepath` folder keeps
every game's files apart, and the folder is the unit.

**Flatpak note:** the launch gets `--savepath=<engine_home>/…`. Irori adds `--filesystem` only for dirs in `shared`
(`launch.rs:292`). The save dir must be added there, or the sandbox may deny it. The Flathub ScummVM has `--filesystem=home`, so this works when `engine_home` is under the user's home. Unconfirmed on other layouts.

**Layout:** `launchArg`. Tier 2 holds.

---

## MAME, mame0289

**Defaults are relative to the working directory**
(https://github.com/mamedev/mame/blob/mame0289/docs/source/commandline/commandline-all.rst
and `src/emu/emuopts.cpp:59-64`): `cfg`, `nvram`, `inp`, `sta`, `diff`. Each is "a directory … in the
current working directory", created automatically. `launch.rs` spawns MAME with `cwd = rom_dir`, so
today every machine's nvram, config and state land in `<rom dir>/nvram`, `cfg`, `sta` and `diff`.
This is in effect regardless of OS or Flatpak.

The ini search path is `$HOME/.mame;.;ini` (Linux), `$HOME/Library/Application Support/mame;$HOME/.mame;.;ini`
(macOS) and `.;ini;ini/presets` (Windows), from the `-inipath` entry in the same doc.
Flatpak `org.mamedev.MAME`: `--persist=.mame` and `--filesystem=home`
(https://github.com/flathub/org.mamedev.MAME/blob/master/org.mamedev.MAME.yaml). Its `~/.mame` is
`~/.var/app/org.mamedev.MAME/.mame` (derived).

**Options that move it** (same doc): `-nvram_directory`, `-cfg_directory`, `-state_directory`,
`-diff_directory`, `-input_directory`, `-homepath` (Lua plugin data).

**What each holds, and naming:**

- `nvram` (EEPROM, NVRAM, flash): `nvram/<machine>[_<biosnum>]` for the root device, or
  `nvram/<machine>[_<bios>]/[<software>/]<device tag>` for device NVRAM (`src/emu/machine.cpp:1179-1209`).
  Software cartridges with battery saves write `nvram/<machine>/<softname>.nv` (`src/emu/diimage.cpp:561-612`).
  Suppressed by `-nonvram_save`.
- `diff/<…>.dif`: hard-disk writes over a compressed CHD (`src/devices/imagedev/harddriv.cpp:196-200`).
- `cfg/<machine>.cfg`: input mappings, DIP switches, **bookkeeping statistics (coin counters)** (`src/emu/config.cpp:85-114`; docs). Mixed settings, not progress. `cfg/default.cfg` is shared.
- `sta/<machine>/<slot>.sta`: save states (`machine.cpp:1647-1652`).
- High scores via the `hiscore` plugin: `<first homepath entry>/hiscore/<romname>.hi` (`plugins/hiscore/init.lua:27,214-216`). Only when that plugin is enabled.

**Layout:** `launchArg`. Pass `-nvram_directory` and `-diff_directory` at least, per game
under the engine's Irori home. Add `-homepath` if hi-scores should travel (the plugin must be on).
Whether `cfg` and `sta` count as saves is a spec decision. The keying is the machine
(ROM file stem), which Irori already passes. Tier 2 holds.

---

## PCSX2 (PS2), v2.8.2

**Data root** (`pcsx2/Pcsx2Config.cpp:2170-2275`,
https://github.com/PCSX2/pcsx2/blob/v2.8.2/pcsx2/Pcsx2Config.cpp):

| Install | `DataRoot` |
| --- | --- |
| Windows | `%USERPROFILE%\Documents\PCSX2` (known folder Documents) |
| Linux | `$XDG_CONFIG_HOME/PCSX2` if absolute, else `~/.config/PCSX2` |
| macOS | `~/Library/Application Support/PCSX2` |
| Portable | `portable.ini` or `portable.txt` beside the executable (`ShouldUsePortableMode`), or `-portable`. The data root is then `<exe dir>` plus the path inside `portable.txt` (empty by default). |
| `-datapath <dir>` | `<dir>/PCSX2` (`QtHost.cpp:2136-2137`); ignored when portable |
| Flatpak `net.pcsx2.PCSX2` | derived: `~/.var/app/net.pcsx2.PCSX2/config/PCSX2` (manifest has no XDG override: https://github.com/flathub/net.pcsx2.PCSX2/blob/master/net.pcsx2.PCSX2.yml) |

`Irori`'s `pcsx2.json` has `portableMarker` `portable.ini` (Windows only) and a `biosDir`.
The `biosDir` shows Irori already treats `~/.config/PCSX2` as the Linux root.

**Memory cards.** Folder `memcards/` under the data root (`[Folders] MemoryCards`, default `memcards`, `Pcsx2Config.cpp:2288,2314`).

- Defaults: slot 1 `Mcd001.ps2`, slot 2 `Mcd002.ps2`; multitap slots `Mcd-Multitap<port>-Slot<nn>.ps2` (`MemoryCardFile.cpp:247-249`).
  Both slots are shared by all games. A file card is one image, so one game's save can't be separated from another's.
- Config keys: `[MemoryCards] Slot1_Enable`, `Slot1_Filename`, `Slot2_*`, `Multitap1_Slot2_*` … (`Pcsx2Config.cpp:2058-2078`).
- **Per-game override.** Per-game ini `gamesettings/<serial>_<CRC32 upper hex>.ini` (`VMManager.cpp:812-818`).
  The Memory Cards settings page is not hidden for per-game settings (`SettingsWindow.cpp:168`; only the Folders page is). So a per-game `[MemoryCards] Slot1_Filename` is possible.
  Irori would have to know serial and disc CRC, which it doesn't parse. Unconfirmed that the per-game layer is honoured for `[MemoryCards]` at runtime.
- **Folder memory cards.** A directory containing `_pcsx2_superblock` is a card (`MemoryCardFile.cpp:35,922-929`).
  Its subdirectories are the saves, named by the game, usually starting with the game's region serial; each holds `_pcsx2_meta_directory`/`_pcsx2_index` files.
  PCSX2 presents only entries whose name contains the running game's serial: `FileMcd_EmuOpen` calls `SetFiltering(true)` and `Sio.cpp` re-indexes by serial (`MemoryCardFile.cpp:606-616,816-830`, `MemoryCardFolder.cpp:424-440,483-489`).
  The setting key `McdFolderAutoManage` appears only in the fullscreen UI (`FullscreenUI_Settings.cpp:3628`); I found no reader of it in the core. Effect unconfirmed.
- There is no command-line switch for the card (the CLI lists `-portable`, `-datapath`, `-bios`, `-statefile`, `-gameargs`, … in `QtHost.cpp:2120-2140`).

**Layout:** tier 3. Two workable per-game setups:

1. Set slot 1 to a **folder card** once for the engine (the user makes one with
   PCSX2's "Convert memory card" or "Create → Folder" dialog; I did not verify that
   Irori can write the setting itself). Then `learned`, root `<memcards>/<card>.ps2`,
   depth 1. The unit is each save directory; skip `_pcsx2_*` root files. Spec
   claims "needs a per-game setup first" and this setup is the smallest one. It is
   the engine-level setup, not per game, so the tier still holds.
2. Per-game ini with a per-game file card. Needs serial and CRC. Not recommended.

The spec's tier 3 holds. A Flatpak install needs its `memcards/` path in the sandbox:
it is inside `~/.var/app/net.pcsx2.PCSX2/config/PCSX2`, which Irori can read.

---

## DOSBox Staging, v0.83.1

**Where game writes go.** DOSBox mounts a host directory as a DOS drive and
writes straight to it (`website/docs/0.83/manual/using-dosbox-staging/storage.md`,
https://github.com/dosbox-staging/dosbox-staging/blob/v0.83.1/website/docs/0.83/manual/using-dosbox-staging/storage.md).
Without an overlay, saves land **inside the game folder**, next to the game's files.
`launch.rs` passes the game path (or `--conf`) as the argument, so the same applies.

**Overlay mounts** (`storage.md:348-360`; `mount.cpp:1577-1623`; `-t overlay`):

```
mount C /path/to/game
mount C /path/to/saves -t overlay
```

"Modified files are stored in the overlay folder on the host, leaving the original drive data unchanged."

- The base drive must be mounted first (`PROGRAM_MOUNT_OVERLAY_NO_BASE`).
- Overlay and base must both use absolute or both relative paths (`…REL_ABS`, `drive_overlay.cpp` error 1).
- Names inside the overlay folder are uppercase 8.3, plus special `DBOVERLAY_*` files for deletions and renames (`drive_overlay.cpp:37-41,371,1136`). The overlay folder is the save, flat. Zip the folder whole.
- The "same filesystem" message is shown for error code 2, which the constructor raises only when the overlay equals the base (`drive_overlay.cpp:376-381`). I found no filesystem comparison, so overlay on another disk should work. Unconfirmed at runtime.
- Needs a `.conf` with `[autoexec]` (Irori would generate one per game) or the user's own. Irori's `launch.rs` already passes `--conf` for `.conf` games.

**Config and portable** (`src/misc/cross.cpp:60-200`, `configuration.md:25-27`): `~/.config/dosbox/dosbox-staging.conf` (Linux, XDG),
`~/Library/Preferences/DOSBox/dosbox-staging.conf` (macOS), `%LOCALAPPDATA%\DOSBox\dosbox-staging.conf` (Windows).
Portable when `dosbox-staging.conf` sits beside the executable. Flatpak `io.github.dosbox-staging`: `--filesystem=home`
(https://github.com/flathub/io.github.dosbox-staging/blob/master/io.github.dosbox-staging.yml); config derived under `~/.var/app/io.github.dosbox-staging/config/dosbox`.
None of this moves the save location; only mounts do.

**Layout:** tier 3, per-game setup = overlay folder under the engine's Irori home, `learned` unnecessary: the whole
overlay folder is the save. Spec tier holds. The alternative, `learned` over the game folder itself, mixes saves with install files
and would break on read-only or store-managed installs, so I don't recommend it.

---

## Flycast libretro core, v2.7

**Default: shared.** With the core option `flycast_per_content_vmus = disabled` (default), all games share up to 8 VMU files
`vmu_save_<A1|A2|B1|B2|C1|C2|D1|D2>.bin` in `<system_directory>/dc/`
(`shell/libretro/oslib.cpp:38-63`: `game_dir_no_slash` + `/vmu_save_<port>.bin`;
`libretro.cpp:2246-2247`: `<system dir>/dc`;
option text `libretro_core_options.h:1165-1177`:
https://github.com/flyinghead/flycast/blob/v2.7/shell/libretro/libretro_core_options.h).
That is the **system** folder (Irori: `system_directory` from `managed_settings`), not `savefile_directory`.
`dc_nvmem.bin`, `dc_flash.bin` (console settings) sit in the same folder. Shared.

**Per-game** (`flycast_per_content_vmus`):

- `VMU A1`: a file for port A1 only, in `<save dir>/`.
- `All VMUs`: all eight ports, per game.
- File name: `<gameId>.<port>.bin`, where `gameId` = `settings.content.gameId` with `" /\:*?|<>"` replaced by `_`
  (`oslib.cpp:42-56`). The legacy name `<content name>.<port>.bin` is **read only** (as fallback when the `gameId` file
  doesn't exist), never written for new saves. So a `files` pattern from the ROM stem would only match old files.
  Where `gameId` comes from (disc header product number) I did not verify. Fallback when it is empty or the platform isn't a console: `<content name>.<port>.bin`.
- `<save dir>` is the RetroArch `savefile_directory` (`RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY`, `libretro.cpp:2250-2254`). RetroArch's sort-by-core and sort-by-content settings change the folder, which the spec says managed settings pin.
- Irori sets no core options today (`crates/engines/src/retroarch.rs` writes only the config file). Setting the option means writing RetroArch's per-core options file, which I did not verify the path of.

**Layout:** tier 3, as the spec says. Once the core option is on, `learned` fits: root = the pinned `savefile_directory`, depth 1, matching `*.<A1..D2>.bin`
(entries from other cores share the folder, so the glob matters). `files` from the stem does not.
The tier holds. A Flatpak RetroArch isn't affected since Irori passes explicit directories.

---

## Notes for the spec

1. Eden's user-ID folder (random per install) and shadPS4's user IDs (version-dependent) break "restore on a new computer" for the zip form unless the user level is handled.
2. Portable detection for Eden (Linux, macOS) and shadPS4 (all) is relative to cwd, which is a different rule from Irori's `engine_dir/user`.
3. MAME already writes into the ROM folder today; `launchArg` fixes that as a side effect.
4. ScummVM's `--savepath` folder must be in the Flatpak `shared` list.
5. Only Eden has `dataDir`/`configDir` templates. For the others, verified values:

| Engine | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Cemu | `{xdg_data}/Cemu` | `{app_data}/Cemu` (wx, unconfirmed) | `{app_data}/Cemu` |
| RPCS3 | `{xdg_config}/rpcs3` | `{app_data}/rpcs3` | exe dir |
| shadPS4 | `{xdg_data}/shadPS4` | `{app_data}/shadPS4` | `{app_data}/shadPS4` |
| Vita3K | `{xdg_data}/Vita3K/Vita3K` | `{app_data}/Vita3K/Vita3K/fs` | `{app_data}/Vita3K/Vita3K` (unconfirmed) |
| PCSX2 | `{xdg_config}/PCSX2` | `{app_data}/PCSX2` | `{home}/Documents/PCSX2` (known folder, not `{app_data}`) |

   Irori's `{app_data}` is `dirs::data_dir()`: `%APPDATA%` on Windows and `~/Library/Application Support` on macOS.
