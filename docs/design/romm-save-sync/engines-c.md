# Save locations: Gopher64, AnyPS5, Mupen64Plus, M64Py, DeSmuME

Sources are each project's code at a named tag, or official docs. Items I
read in code but did not run are marked **(unconfirmed by run)**. Nothing here
was executed. Manifest ids: `gopher64`, `anyps5`, `mupen64plus`, `m64py`,
`desmume`.

Tags read:

| Engine | Tag | Commit |
| --- | --- | --- |
| Gopher64 | `v1.2.2` | f2c595e6 |
| AnyPS5 | `v0.1.5` | 62bd7dd6 |
| mupen64plus-core, mupen64plus-ui-console | `2.6.0` | b0d68c20, 1a68327f |
| M64Py (mupen64plus-ui-python) | `0.3.0` | caba7427 |
| DeSmuME | `release_0_9_13` | 08b6fade |

## Summary

| Engine | Tier | Layout | Needs beyond the spec |
| --- | --- | --- | --- |
| Gopher64 | 2 | `learned`, root `<data_dir>/gopher64/saves`, depth 1 | none |
| AnyPS5 | 1 after a prerequisite | `files`, root = relink output dir, `_sd/**` + `_sd_mem/**` | a `{relink_dir}` root token; `relink::start_over` must keep the saves |
| Mupen64Plus | 2 | `launchArg`: `--set Core[SaveSRAMPath]=<dir>` plus `--nosaveoptions` | none. Fallback: `learned` with an extension filter |
| M64Py | 2 | `learned`, root `<UserData>/save`, depth 1, saves only (no states) | an include/exclude filter on `learned` |
| DeSmuME | 1 | `files`: `<battery dir>/<ROM stem>.dsv` | the `.dsv` is DeSmuME-only; no other RomM client reads it |

Two spec gaps found:

- `learned` needs an include filter (extensions or globs). Mupen64Plus and
  M64Py keep states in the same folder as saves, and states are out of scope.
- `files` roots need a way to name a folder that is not an emulator's own
  (AnyPS5's relink output).

---

## Gopher64

Saves are one file per game and type, under `saves/`.

**Folder** (`dirs` crate, or a portable marker). Source:
<https://github.com/gopher64/gopher64/blob/v1.2.2/src/ui.rs#L215-L238>

| Install | Save folder |
| --- | --- |
| Linux | `$XDG_DATA_HOME/gopher64/saves`, else `~/.local/share/gopher64/saves` |
| macOS | `~/Library/Application Support/gopher64/saves` |
| Windows | `%APPDATA%\gopher64\saves` (Roaming) |
| Flatpak `io.github.gopher64.gopher64` | `~/.var/app/io.github.gopher64.gopher64/data/gopher64/saves` |
| Portable (`portable.txt` beside the executable) | `<exe dir>/portable_data/data/saves` |

- The first three rows come from the `dirs` 7.0 `data_dir` table:
  <https://docs.rs/dirs/7.0.0/dirs/fn.data_dir.html>
- Flatpak: the manifest grants no filesystem access, so `$XDG_DATA_HOME` is
  `~/.var/app/<id>/data`.
  - Manifest finish-args:
    <https://raw.githubusercontent.com/flathub/io.github.gopher64.gopher64/master/io.github.gopher64.gopher64.yaml>
  - XDG mapping, in footnote 3:
    <https://docs.flatpak.org/en/latest/sandbox-permissions.html>
- Irori's managed install is a bare binary with no `portable.txt`, so it uses
  the regular folder. Irori shouldn't create the marker, because it would tie
  saves to the version folder.
- `saves/` and `states/` are separate folders, so a depth-1 `learned` over
  `saves/` never sees states.
  <https://github.com/gopher64/gopher64/blob/v1.2.2/src/ui/storage.rs#L203-L205>

**Naming:** `<prefix>-<game_hash>.<ext>`.
<https://github.com/gopher64/gopher64/blob/v1.2.2/src/ui/storage.rs#L200-L252>

- `prefix` is the ROM header title (bytes 0x20..0x34) with everything outside
  `[a-zA-Z0-9_ -]` removed, falling back to the 3-character game id.
  <https://github.com/gopher64/gopher64/blob/v1.2.2/src/ui/storage.rs#L187-L196>
- `game_hash` is the uppercase hex SHA-256 of the whole ROM after normalising
  it to big-endian z64 order. A v64 or n64 dump hashes the same as its z64.
  - Hash: <https://github.com/gopher64/gopher64/blob/v1.2.2/src/device/cart/rom.rs#L137>
    and `#L184-L192`
  - Byte swap: <https://github.com/gopher64/gopher64/blob/v1.2.2/src/device.rs#L162-L186>
- Extensions: `.eep`, `.sra`, `.fla`, `.mpk`, `.img` (SD card), `.romsave`.
  A game writes only the files its save type needs. `.romsave` is a postcard
  encoding, so it is Gopher64-only.
- The key is the ROM's content hash, not the file stem. Two dumps of the same
  game don't share saves. Matching the files would need Irori to hash and
  swap the ROM, which `files` can't do, so `learned` is the fit.

**Command line:** no option moves the save folder. The options are `--fullscreen`,
`--widescreen`, `--overclock` and a few more.
<https://github.com/gopher64/gopher64/blob/v1.2.2/src/lib.rs#L20-L60>

**Tier and layout:** tier 2, `learned`, root `{data_dir}/gopher64/saves`,
depth 1.

- The root comes from the Flatpak sandbox folder or a portable `portable_data`
  folder where those apply.
- A game has several files, so the upload is a zip. No other RomM client reads
  these files, so the slot is Gopher64's own.

---

## AnyPS5 (relinker)

AnyPS5 is a relinker, not an emulator. Irori converts the game into a native
program and runs it. The game's own save-data calls then write inside the
program's working directory.

**Folder:** relative paths, resolved against the working directory.

- The save root is the literal `_sd`.
  <https://github.com/boykopovar/AnyPS5/blob/v0.1.5/core/libs/prx/libSceSaveData.native/Export.cpp#L50-L58>
- Layout under the working directory:
  - `_sd/<dirName>` plus the sidecars `_sd/<dirName>.param` and
    `_sd/<dirName>.blocks`. The two sidecars are `param_path` (`#L333-L335`)
    and `blocks_path` (`#L459-L461`), both in the file above.
  - `_sd_mem/u<user>/slot<n>.bin` and `.param`: the save-data memory blob,
    described at `#L202-L215`.
  - Backups and restore staging: `_sd_backup`, `_sd_backup_tmp`,
    `_sd_backup_old`, `_sd_restore_tmp`, `_sd_restore_old` (`#L491-L495`).
  - Description of the `_sd_backup`/restore folders:
    <https://github.com/boykopovar/AnyPS5/blob/v0.1.5/docs/dev/debt/libSceSaveData.native.md>
- Only the running title's saves exist.
  `sceSaveDataMount` of another title is `NotImplemented`
  (`Export.cpp#L2271-L2273`).
- Nothing in the user docs or the environment table
  (<https://github.com/boykopovar/AnyPS5/blob/v0.1.5/docs/dev/ENVIRONMENT.md>)
  relocates the folder. The only save variable is `ANYPS5_FREE_SPACE`.
- In Irori the working directory is the relink output dir,
  `<data>/engines/relinked/anyps5/<md5(game folder path)[..8]>/`.
  - `crates/engines/src/launch.rs`: `spec.cwd = Some(out.dir)`.
  - `crates/engines/src/relink.rs`: `output()`.
  - So the saves are `<out dir>/_sd/...`, on Linux and Windows alike
    (AnyPS5 builds exist for both).
  - Cwd-relative resolution is read from code, not run. **(unconfirmed by run)**
- macOS can't run converted games, so it has no saves. `EngineUnavailable`
  already covers this.
- No Flatpak, no portable mode.

**Key:** none. The output dir is per game folder and the saves are the
running title's, so every `_sd*` entry in it belongs to that game. The dir
hash comes from the folder path, so it differs between computers. Sync
records are per ROM and engine, so that doesn't matter.

**Blocker to fix before syncing: Irori deletes the saves.**

- `relink::start_over` does `remove_dir_all(&out.dir)` whenever the program,
  modules or engine change (see the stamp in `relink.rs`). That wipes `_sd*`.
  This is an existing data-loss risk today, independent of sync.
- A sync design must either move `_sd*` aside and back across a reconversion,
  or keep the saves outside the dir that is cleared.
- Order matters: restore from RomM only after the output dir exists, but
  before the launch.

**Tier and layout:** tier 1 after the prerequisite. `files` with root
`{relink_dir}` and patterns `_sd/**`, `_sd_mem/**`. Leave out the staging
folders; `_sd_backup` is optional. Several files, so the upload is a zip.

- Flag the engine as experimental in the saves panel, as it already is.
- Alternative: "not synced" until the reconversion fix lands.

---

## Mupen64Plus (core `2.6.0` + `mupen64plus-ui-console`)

**Folder:** `<UserData>/save/`. The core's default save-RAM path is
`ConfigGetUserDataPath()` plus `save/`.
<https://github.com/mupen64plus/mupen64plus-core/blob/2.6.0/src/main/main.c#L146-L160>

| Install | UserData |
| --- | --- |
| Linux | `$XDG_DATA_HOME/mupen64plus/`, else `~/.local/share/mupen64plus/`. [files_unix.c#L193-L210](https://github.com/mupen64plus/mupen64plus-core/blob/2.6.0/src/osal/files_unix.c#L193-L210) |
| macOS | `~/Library/Application Support/Mupen64Plus/`. [files_macos.c](https://github.com/mupen64plus/mupen64plus-core/blob/2.6.0/src/osal/files_macos.c#L190-L219) |
| Windows | `%APPDATA%\Mupen64Plus\`. Data, config and cache are the same folder. [files_win32.c#L150-L200](https://github.com/mupen64plus/mupen64plus-core/blob/2.6.0/src/osal/files_win32.c#L150-L200) |

- The Irori manifest has no Flatpak source for it, and no portable mode
  exists in the core.
- The config option `Core[SaveSRAMPath]` overrides the folder. Its default is
  empty, meaning `<UserData>/save`.
  <https://github.com/mupen64plus/mupen64plus-core/blob/2.6.0/src/main/main.c#L433-L441>

**Naming:** `<save name>.<ext>`.
<https://github.com/mupen64plus/mupen64plus-core/blob/2.6.0/src/main/main.c#L162-L257>

- Extensions: `.eep`, `.sra`, `.fla`, `.mpk` (one file for all controller
  paks), and `<gb rom>.<n>.sav` for Transfer Pak cartridges.
- `<save name>` depends on `Core[SaveFilenameFormat]`. The default is `1`
  (automatic):
  - Known ROM: `<goodname[:32]>-<MD5[:8]>`. The goodname comes from the
    shipped `mupen64plus.ini`.
  - Unknown ROM: `<header name>-<MD5[:8]>`, or `unknown-<MD5[:8]>`.
  - Format `0`: just the header name, bytes 0x20..0x34 with trailing blanks
    trimmed.
  - `:<>"/\|?*` becomes `_`.
- MD5 is of the whole ROM in big-endian order.
  <https://github.com/mupen64plus/mupen64plus-core/blob/2.6.0/src/main/rom.c#L160-L172>
- A legacy file `<goodname>.<ext>` that already exists, with a size above
  zero, wins over the new name.
- The key is not the ROM file stem, and it depends on the ini database. Irori
  can't build the name without parsing ROMs and the ini, so `learned` or
  `launchArg`.
- Save states share the folder: `<name>.st<N>` (and `.pj<N>` for Project64
  states). They live at `SaveStatePath`, default also `<UserData>/save`.
  <https://github.com/mupen64plus/mupen64plus-core/blob/2.6.0/src/main/savestates.c#L96-L107>

**Command line that moves it:**
`--set Core[SaveSRAMPath]=<dir>`.

- ui-console documents `--set (param-spec)`, format `ParamSection[ParamName]=Value`:
  <https://github.com/mupen64plus/mupen64plus-ui-console/blob/2.6.0/src/main.c#L385>
- It is applied before the ROM loads (`#L697` and `#L793`).
  **(unconfirmed by run)**
- **Pitfall:** `l_SaveOptions` is 1 by default, and the options given on the
  command line are then written to `mupen64plus.cfg`
  (`main.c#L82`, `#L986-L992`, `#L1139`, `#L1154`). Without
  `--nosaveoptions` (`#L392`, `#L557`) a per-game `--set` would permanently
  rewrite the user's own config. Irori's manifest passes `--fullscreen` and
  `--osd` without it today, so they are already persisted. Not in scope here.
- The states keep going to `SaveStatePath`, so the game's own folder holds
  only saves. Existing saves in the default folder are not seen from the
  per-game folder: a first launch starts empty, unless Irori seeds it.

**Tier and layout:** tier 2, `launchArg`:
`--nosaveoptions --set Core[SaveSRAMPath]=<game save dir>`.

- Several files for some games, so the upload is a zip. A game with one file
  uploads that file as it is.
- Fallback if `--set` is unwanted: `learned`, root `<UserData>/save`, depth 1,
  with an include list `*.eep, *.sra, *.fla, *.mpk, *.sav`.

---

## M64Py (`0.3.0`)

M64Py is a Python front end that loads `libmupen64plus`. It uses the core's
folders and the core's naming. The front end contributes no save logic of its
own. The saves are produced by whichever core library it loads.

**Folder:** the core's `ConfigGetUserDataPath()`, plus `save/`.

- M64Py reads the path from the core and never overrides it; there are no
  `ConfigOverrideUserPaths`, `SaveSRAMPath` or `SaveStatePath` calls in the
  source.
  <https://github.com/mupen64plus/mupen64plus-ui-python/blob/0.3.0/src/m64py/core/config.py#L228-L246>
  and
  <https://github.com/mupen64plus/mupen64plus-ui-python/blob/0.3.0/src/m64py/frontend/mainwindow.py#L436-L450>
- It starts the core with a null config dir and a shared-data dir from the
  library's path.
  <https://github.com/mupen64plus/mupen64plus-ui-python/blob/0.3.0/src/m64py/core/core.py#L154-L159>

| Install | Save folder |
| --- | --- |
| Linux | `$XDG_DATA_HOME/mupen64plus/save`, else `~/.local/share/mupen64plus/save` |
| macOS | `~/Library/Application Support/Mupen64Plus/save` |
| Windows | `%APPDATA%\Mupen64Plus\save` |
| Flatpak `net.sourceforge.m64py.M64Py` | `~/.var/app/net.sourceforge.m64py.M64Py/data/mupen64plus/save` |

- The first three rows are the core's rules, as for Mupen64Plus above.
- Flatpak: the manifest has no `--filesystem`
  (<https://raw.githubusercontent.com/flathub/net.sourceforge.m64py.M64Py/master/net.sourceforge.m64py.M64Py.yml>),
  so `$XDG_DATA_HOME` is the sandbox's `data` folder. XDG mapping:
  <https://docs.flatpak.org/en/latest/sandbox-permissions.html>
  (footnote 3). The path is inferred from those two sources; I did not check
  that M64Py's bundled core follows XDG. **(unconfirmed by run)**
- M64Py's own settings live in
  `$XDG_CONFIG_HOME/m64py/m64py.conf` (`%APPDATA%`, `~/Library/Preferences`).
  <https://github.com/mupen64plus/mupen64plus-ui-python/blob/0.3.0/src/m64py/platform.py#L19-L60>
  They hold no save path.
- It shares the folder, and so the saves, with Mupen64Plus when both use the
  same core. Irori could therefore store one record for the two engines, but
  the spec keys records by engine. Keep them separate.

**Naming:** the core's: `<goodname[:32]>-<MD5[:8]>.<ext>` by default.
Same keying as Mupen64Plus above. The version of the loaded core decides
the exact rule. **(unconfirmed for the core a given system provides)**

**Command line:** `m64py [ROM]` and `-v/--verbose` only
(`src/m64py/opts.py#L23`). Nothing moves saves, and no `--set`.

**Tier and layout:** tier 2, `learned`, root `{xdg_data}/mupen64plus/save`
(Flatpak sandbox folder where it applies), depth 1, with the include list
`*.eep, *.sra, *.fla, *.mpk, *.sav` so states are never uploaded.

- Caveat: a user changing `SaveSRAMPath` in `mupen64plus.cfg` (shared with
  Mupen64Plus) moves the saves elsewhere and Irori can't know. Report that
  case as "not synced" only if Irori reads the key, which this tier does not
  do. Accept it.

---

## DeSmuME (`release_0_9_13`)

One `.dsv` file per ROM, keyed by the ROM file stem.

**Naming:** `<battery dir>/<ROM file name without extension>.dsv`.

- Name: `path.getpathnoext(BATTERY, ...)` plus `.dsv`.
  <https://github.com/TASEmulators/desmume/blob/release_0_9_13/desmume/src/mc.cpp#L230-L234>
- The stem is the ROM's file name without extension, with invalid characters
  scrubbed.
  <https://github.com/TASEmulators/desmume/blob/release_0_9_13/desmume/src/path.cpp#L462-L481>
- `<stem>.dsv.bak` appears when `backupSave` is on (`mc.cpp#L245`).
- If no `.dsv` exists, DeSmuME imports `<stem>.sav` (raw or no$gba) beside
  it and writes a `.dsv` (`mc.cpp#L270-L300`).
- `.dsv` is DeSmuME's own format: raw save data plus a footer. The project
  documents it:
  <https://github.com/TASEmulators/desmume/blob/release_0_9_13/desmume/README.WIN>
  (lines 277 and 289).
  RomM's browser player and other clients use plain `.sav`, so they don't
  read it. Converting is out of scope.
- The ROM stem is a good key. Irori renames nothing: the ROM is downloaded
  under RomM's file name, and the same name is used on every computer.

**Folder:** `PathInfo` `BATTERY`.

| Install | Battery folder |
| --- | --- |
| Linux (GTK and CLI) | `$XDG_CONFIG_HOME/desmume/`, else `~/.config/desmume/` (the `.dsv` sits right in it) |
| Flatpak `org.desmume.DeSmuME` | `~/.var/app/org.desmume.DeSmuME/config/desmume/` |
| Windows | `<exe dir>\Battery\` by default; `desmume.ini` `[PathSettings] Battery=` overrides it |
| macOS | not applicable: Irori's manifest installs no macOS build |

- Linux: on non-Windows hosts every path key defaults to the module path, and
  that is `g_get_user_config_dir()/desmume`.
  <https://github.com/TASEmulators/desmume/blob/release_0_9_13/desmume/src/path.cpp#L192-L212>
  and `#L215-L242`. The GTK sources never call `setpath`, so nothing
  overrides it.
- Windows: `.\Battery` relative to the module directory, where `desmume.ini`
  also lives.
  <https://github.com/TASEmulators/desmume/blob/release_0_9_13/desmume/src/frontend/windows/winutil.cpp#L68-L88>
  Keys: `path.h#L71-L89`.
- Flatpak: no `--filesystem` in the manifest
  (<https://raw.githubusercontent.com/flathub/org.desmume.DeSmuME/master/org.desmume.DeSmuME.json>),
  so the config home is the sandbox's `config` folder
  (<https://docs.flatpak.org/en/latest/sandbox-permissions.html>, footnote 3).
  Irori's Flatpak launch adds `--filesystem` only for the ROM folder.
- Windows has no installer: the build is a portable zip (the manifest looks
  for `DeSmuME*.exe`), so "portable" is the normal case. The `Battery` folder
  is beside the executable of the Irori-managed version, so an engine update
  starts empty unless Irori reads the previous version's folder or the user
  keeps an `.ini` override. **(unconfirmed: depends on whether Irori leaves
  old versions on disk)**

**Command line:** no option sets the battery folder; the GTK and CLI options
cover only `--save-type` (the emulated save chip), `--windowed-fullscreen`
and similar.
<https://github.com/TASEmulators/desmume/blob/release_0_9_13/desmume/src/frontend/posix/gtk/main.cpp#L403>

**Tier and layout:** tier 1, `files`, folder as in the table, pattern
`{rom_stem}.dsv`.

- The folder is shared with DeSmuME's other config files, so a `files`
  pattern (never `learned`) is the right, narrow match. On Linux `.dsv.bak`
  stays out.
- The RomM-side slot is its own (`.dsv`), not the plain-`.sav` slot.

---

## Needs from the spec

1. `learned`: an include filter, since Mupen64Plus and M64Py keep states
   beside saves.
2. `files` root tokens for the relink output dir (`{relink_dir}`) and the
   Windows exe folder (DeSmuME's `Battery`).
3. A `launchArg` form that can add several arguments, including
   `--nosaveoptions`.
4. AnyPS5 only: keep `_sd*` across `relink::start_over`, or leave it
   "not synced".
