# RomM save sync: verified facts (issue 01, part A)

Method: RomM source read from GitHub tags with `raw.githubusercontent.com/rommapp/romm/<tag>/…`,
RomM's docs at docs.romm.app, and the source of two RomM clients, Argosy (`rommapp/argosy-launcher`
v2.20.5, commit `f287e8a`) and Grout (`rommapp/grout` tag `v5.4.1.0`). Latest stable RomM at the
time of reading is **5.4.1**; **5.5.0** exists only as `5.5.0-alpha.1…3`. Links below use
`R=https://raw.githubusercontent.com/rommapp/romm`.

Bottom line for the spec: everything Irori needs (negotiate, sessions, device-tracked saves,
confirm download, device-bound tokens) is in **5.0.0**, so the 5.0 floor stands. Several
behaviours differ between 5.0.0 and 5.4.1; those are listed per question.

---

## 1. First release with negotiate and device-tracked saves

| Feature | First tag | Evidence |
| --- | --- | --- |
| Devices, `device_id` on `/api/saves`, `/downloaded`, `/track`, `/untrack` | `4.7.0-alpha.1` (absent in `4.6.1`) | `$R/4.6.1/backend/endpoints/device.py` 404; `$R/4.7.0-alpha.1/backend/endpoints/device.py` 200 |
| `POST /api/sync/negotiate`, sync sessions | `4.9.0-alpha.1` (absent in `4.8.1`) | `$R/4.8.1/backend/endpoints/sync.py` 404; `$R/4.9.0-alpha.1/backend/endpoints/sync.py` 200 |
| Pairing on `(rom_id, slot)` instead of file name | `4.9.0` final (alpha.1 pairs on `file_name`) | `$R/4.9.0/backend/endpoints/sync.py` (`slot_not_null`) |
| Device-bound client tokens, `device_id` optional in negotiate | `5.0.0-alpha.1` | `$R/5.0.0-alpha.1/backend/endpoints/sync.py` (`request.state.device_id`); `$R/5.0.0/backend/endpoints/device_auth.py` |
| `rom_ids` scope on negotiate | `5.3.0` | `$R/5.3.0/backend/endpoints/sync.py` |
| `delete` action, `restore_unlisted`, `emulators` filter, `content_hash` on upload and on `/downloaded` | `5.4.0` | `$R/5.4.0/backend/endpoints/sync/__init__.py`, `$R/5.4.0/backend/handler/sync/comparison.py` |
| Layout listing and conversion on download | `5.5.0-alpha.2` only; not in any stable release | see Q4 |

**Answer: not later than 5.0.** Irori's device flow (`/api/auth/device/*`, 5.0+) already implies a
server that has all of it. No version bump is needed for the saves panel's message.

### Endpoints (5.0.0 unless noted)

Source: `$R/5.0.0/backend/endpoints/sync.py`, `…/saves.py`, `…/responses/sync.py`.
Docs: <https://docs.romm.app/5.4.0/developers/device-sync-protocol/> (the page for 5.0.0 describes a
different, never-shipped protocol; it does not match the 5.0.0 code, so trust the code and the 5.4.0 page).

| Method and path | Scope(s) required | Notes |
| --- | --- | --- |
| `POST /api/sync/negotiate` | `assets.read` + `devices.read` | body below |
| `POST /api/sync/sessions/{id}/complete` | `devices.write` | `{operations_completed, operations_failed, play_sessions?}` |
| `GET /api/sync/sessions`, `GET /api/sync/sessions/{id}` | `devices.read` | |
| `GET /api/saves?rom_id=&platform_id=&device_id=&slot=` | `assets.read` | `device_id` also needs `devices.read` or 403 |
| `GET /api/saves/{id}?device_id=` | `assets.read` | |
| `GET /api/saves/{id}/content?device_id=&session_id=&optimistic=true` | `assets.read` | `device_id` also needs `devices.read`; `optimistic=false` skips the sync mark |
| `POST /api/saves/{id}/downloaded` | `devices.write` | JSON `{"device_id": "...", "content_hash": "..."}`; `content_hash` optional, 5.4.0+ |
| `POST /api/saves?rom_id=…` (multipart) | `assets.write` | `device_id` also needs `devices.write` or 403 |
| `PUT /api/saves/{id}?device_id=` | `assets.write` | in-place replace, no conflict guard |
| `POST /api/saves/{id}/track`, `/untrack` | `devices.write` | body `{"device_id"}` |
| `POST /api/devices` | `devices.write` | idempotent registration; Irori's device flow already creates the device |

Scope strings: `assets.read`, `assets.write`, `devices.read`, `devices.write`
(`$R/5.0.0/backend/handler/auth/constants.py`). All four are needed. `devices.write` is for
`/downloaded` and session completion; `devices.read` for negotiate and for passing `device_id` to a
download or save listing.

A user approving the pairing may untick scopes (`device_auth.approve` keeps only
`requested ∩ approved ∩ user scopes`; `$R/5.0.0/backend/endpoints/device_auth.py`), so a granted
token can lack any of them. The token response lists the granted scopes, so Irori can detect it.

Negotiate request (`$R/5.0.0/backend/endpoints/sync.py` `ClientSaveState`, `SyncNegotiatePayload`):

```json
{ "device_id": "<uuid, optional with a bound token>",
  "saves": [ { "rom_id": 1234, "file_name": "Game.srm", "slot": "autosave", "emulator": "mgba",
               "content_hash": "<md5>", "updated_at": "2026-04-18T09:42:01Z", "file_size_bytes": 8192 } ] }
```

5.3.0+ adds `rom_ids: [int]`; 5.4.0+ adds `restore_unlisted: bool` and `emulators: [str]|null`
(`$R/5.4.1/backend/endpoints/sync/__init__.py` `SyncNegotiatePayload`).

Response (`$R/5.0.0/backend/endpoints/responses/sync.py`):

```json
{ "session_id": 42,
  "operations": [ { "action": "upload|download|conflict|no_op", "rom_id": 1234, "save_id": 99|null,
                    "file_name": "…", "slot": "…", "emulator": "…|null", "reason": "…",
                    "server_updated_at": "…", "server_content_hash": "…" } ],
  "total_upload": 0, "total_download": 1, "total_conflict": 0, "total_no_op": 0 }
```

5.4.0+ adds action `delete` (the slot was emptied on the server; `save_id` null) and `total_delete`.
Irori must treat an unknown action as "do nothing".

Shape facts that affect the design:

- **Negotiate is account-wide, not per ROM** before 5.3.0. Without `rom_ids` it returns a download
  operation for every slotted save of the user that the device has not synced
  (`$R/5.0.0/backend/endpoints/sync.py`, "Check for current saves the client didn't mention").
  Irori must send `rom_ids` (5.3.0+; Argosy does, `RomMSyncNegotiatePayload.romIds`) or filter the
  operations to the ROM it is syncing. Both Argosy (`planForGame`) and Irori's spec filter client-side.
- **Each negotiate cancels the device's other open sessions** in 5.0.0–5.3.0
  (`cancel_active_sessions`, `$R/5.3.0/backend/endpoints/sync.py`). Completing a cancelled session
  returns 400 (`complete_sync_session`). The 5.4.0 docs say several sessions may be open at once, and
  5.4.1's `sync/__init__.py` no longer calls `cancel_active_sessions` (whether a handler cancels
  elsewhere is **unconfirmed**). Irori should treat a 400/404 on complete as harmless and never fail
  a sync for it.
- A device with `sync_enabled=false` gets 400 from negotiate; an unknown device 404.
  Devices made by the device flow are `sync_mode=api`, `sync_enabled=true` by default
  (`$R/5.0.0/backend/models/device.py`, `device_auth.py`).

---

## 2. Negotiate comparison rules and the device id

Source: `$R/5.0.0/backend/handler/sync/comparison.py` (`compare_save_state`) and
`$R/5.0.0/backend/endpoints/sync.py`. Unchanged in 5.1–5.3. 5.4.0 adds baseline hashes and `delete`
(`$R/5.4.1/backend/handler/sync/comparison.py`).

Pairing: a client save is matched to the server's **newest** save with the same `(rom_id, slot)`
(slotted rows only). A `null` slot never pairs: it always yields `upload`.

For a paired save, in order (5.0.0):

1. Device has marked the save untracked → `no_op`.
2. `client_hash == server_hash` (both present) → `no_op`.
3. Device has a `last_synced_at` for that server save:
   - both `client.updated_at > synced` and `server.updated_at > synced` → `conflict`
   - only client changed → `upload`
   - only server changed → `download`
   - neither → `no_op`
4. No sync history: newer client mtime → `upload`; newer server `updated_at` → `download`;
   equal mtimes but different hashes → `conflict`; else `no_op`.

Unpaired:

- Client has a save for `(rom, slot)` the server lacks → `upload`.
- Server has a slotted save the client did not list: device never synced it → `download`;
  device synced it and it changed since → `download`; synced and unchanged → omitted (read as
  "the client deleted it").

5.4.0+ refinements: a matching `last_sync_hash`/`last_sync_server_hash` baseline can only *remove* a
conflict, never create one; a client holding a version the server removed gets `download`, or `delete`
if the slot is empty. Timestamps are compared in UTC.

Consequences for Irori:

- `updated_at` is the local file mtime. A download that rewrites the local file bumps its mtime past
  `last_synced_at`, so the next negotiate would read the client as "changed" unless the
  `content_hash` equals the server's (rule 2) or the 5.4+ baseline matches. Send the hash always, and
  confirm downloads with `content_hash` on 5.4+.
- The comparison needs the client's hash to be RomM's hash (Q5).

### Does a device-bound token still need the device id?

- **Negotiate: no.** `device_id = payload.device_id or request.state.device_id`; 400 only when both
  are missing (`$R/5.0.0/backend/endpoints/sync.py` lines ~118–136; 5.4.1 uses `token_device_id`).
  A bound token that names another device gets 404 in 5.4+ (`require_token_device`,
  `$R/5.5.0-alpha.3/backend/utils/auth.py`).
- **Save endpoints: yes, as a query param.** `POST /api/saves`, `GET /api/saves`, `GET /api/saves/{id}`
  and `GET /api/saves/{id}/content` take `device_id` as a query parameter and do **not** fall back to
  the token's device (`_resolve_device` returns `None` when it is empty;
  `$R/5.0.0/backend/endpoints/saves.py`, `$R/5.4.1/…/saves.py`). Without it the upload runs with no
  device: no 409 guard, no `origin_device_id`, no `device_save_sync` row. `POST /downloaded` requires
  `device_id` in the JSON body (`Body(..., embed=True)`).
- The docs sentence "a bound token identifies its device on every call, so sync endpoints can leave
  out `device_id`" (<https://docs.romm.app/5.4.0/developers/client-api-tokens/>) is true for negotiate
  only. Irori should always send `device_id` (Argosy and Grout both always do:
  `RomMApi.uploadSaveWithDevice`, `UploadSaveQuery.DeviceID`).
- `session_id` (query on upload and download, from negotiate's `session_id`) only increments the
  session's completed counter; it is optional.

---

## 3. Slot, `emulator` and `core` values

- **Slot for automatic one-file saves is `autosave`.** RomM's frontend constant:
  `export const AUTOSAVE_SLOT = "autosave"`, commented "The slot sync clients (Argosy, Tender) file
  automatic progress under. A null slot is an archival manual upload that is never paired with
  devices" (`$R/5.4.1/frontend/src/services/api/save.ts`; present since 5.3.0). Argosy:
  `AUTOSAVE_SLOT_NAME = "autosave"` (`app/src/main/kotlin/com/nendo/argosy/data/repository/SaveSyncApiClient.kt`
  at v2.20.5); Grout: `DefaultSaveSlot = "autosave"` (`settings/config.go` at `v5.4.1.0`). Both let the
  user create further named slots; both pass `autocleanup=true`, `autocleanup_limit=10` only for
  `autosave`. RomM's player does the same (`autocleanup: slot === AUTOSAVE_SLOT`,
  `$R/5.4.1/frontend/src/views/Player/EmulatorJS/utils.ts`).
- **Browser player `emulator`:** `window.EJS_core`, the EmulatorJS core name chosen from the
  platform's list, e.g. `gba: ["mgba"]`, `snes: ["snes9x"]`, `gb: ["gambatte","mgba"]`
  (`$R/5.4.1/frontend/src/utils/index.ts` `_EJS_CORES_MAP`; `…/Player/EmulatorJS/utils.ts`,
  `…/Player.vue`). It is the libretro core name in lowercase, with no `_libretro`. File name:
  `<rom fs_name_no_ext>.srm`; the player never sets `core`
  (`sessionSaveFile`, `$R/5.4.1/frontend/src/services/api/save.ts`).
- **Argosy `emulator`:** for a libretro-hosted core, the core id (`mgba`, `snes9x`, …;
  `mupen64plus_next_gles2/3` folded to `mupen64plus_next`); otherwise the emulator id such as `dolphin`
  (`EmulatorRegistry.toServerEmulator`, `…/data/emulator/EmulatorRegistry.kt` at v2.20.5). File name
  `<rom base name>.<ext of the local save>` (`computeUploadFileName`; a folder or bundle uploads as
  `.zip`).
- **Grout `emulator`:** the **directory name** of the emulator's save folder on the device
  (`filepath.Base(ls.EmulatorDir)`, `saves/flow.go` at `v5.4.1.0`), `"PPSSPP"` for a PSP `SAVEDATA`
  folder, `"unknown"` when none. Not normalised, so it is capitalised however the CFW names it.
- **`core`:** RomM 5.0.0–5.4.1 has **no `core` field on a save**; `emulator` is the only tag. 5.5.0-alpha.2+
  adds `core`, `emulator_version`, `core_version` query params on `POST /api/saves`
  (`$R/5.5.0-alpha.3/backend/endpoints/saves.py`, "The libretro core that wrote the save"). The spec's
  "`core` for RetroArch" cannot be stored on 5.0–5.4: put the libretro core in `emulator` (as RomM's
  player and Argosy do) and only add `core` when a server accepts it. Unknown query params on
  `POST /api/saves` are ignored by FastAPI, so sending `core` to an older server is harmless, but it
  would be silently dropped. **Unconfirmed:** whether 5.5.0 final keeps these names (alpha only).
- `emulator` doubles as a **folder name on the server**: saves live at
  `<user>/saves/<platform fs slug>/<rom id>/<emulator>/<file>`
  (`build_saves_file_path`, `$R/5.4.1/backend/handler/filesystem/assets_handler.py`). 5.4.1 caps it at
  50 characters (`EMULATOR_MAX_LENGTH`, `$R/5.4.1/backend/models/assets.py`) and rejects names that
  aren't usable verbatim as one folder name with 400 (`check_emulator_folder_name`,
  `$R/5.4.1/backend/utils/uploads.py`; the exact rule in `is_emulator_folder_name` is
  **unconfirmed**, not read). 5.0.0 has neither check. Use ids of letters, digits, `_`, `-`, ≤ 50.
- 5.4.0+ negotiate has an `emulators` request filter: when sent, only server saves whose `emulator` is
  in the list are paired or offered. RomM's browser sends its own core. Irori should send
  `emulators: [<its engine id>]` on 5.4+ so a Grout/Argosy save in the same `autosave` slot but from a
  different emulator is never downloaded into the wrong engine. On 5.0–5.3 this filter does not exist;
  pairing is on `(rom_id, slot)` alone, so **slot names must differ per incompatible format** (the
  spec already says this). **Unconfirmed:** that all clients use the same slot name for the same
  format; they do not coordinate beyond `autosave`.

Recommendation: one-file battery save → slot `autosave`, `emulator` = RetroArch core name for
RetroArch cores, otherwise the engine id. File name `<ROM stem>.srm` (or the core's extension).
This is what RomM's player and Argosy produce, so they interoperate for the same core.

---

## 4. RomM's save conversion

- **Not in any stable release.** `GET /api/saves/layouts` and the `core`, `option`, `profile`,
  `companion` query params on `GET /api/saves/{id}/content` first appear in `5.5.0-alpha.2`
  (absent in `5.4.1` and `5.5.0-alpha.1`, present in alpha.2 and alpha.3: `restore_layouts` is in
  `…/endpoints/saves.py` at those two tags only). Source:
  `$R/5.5.0-alpha.3/backend/endpoints/saves.py` (`get_save_layouts` at `/layouts`,
  `ConversionParams`, `download_save`, `merge_save_into_container` = `POST /{id}/content`).
- **Layouts listing:** `GET /api/saves/layouts?platform=<RomM platform slug>`, scope `assets.read`,
  returns `[{id, platform, options:[…], region_option, profiles: bool, needs_existing: bool}]`, the
  libretro default first; `id` is the value passed as `core`. 400 when the platform isn't
  convertible, 503 when conversion is disabled (`SigilService.is_enabled()`).
  (`SaveLayoutSchema`, `$R/5.5.0-alpha.3/backend/endpoints/responses/assets.py`.)
- **Conversion on download:** `GET /api/saves/{id}/content?core=<layout id>&option=key:value&profile=…&companion=<save id>`.
  Returns one raw file (path in `X-Save-Path`) or a zip of save-root-relative paths; refusals are
  409/400/422/503 with a JSON `detail` (`_restored_response`, `_REFUSAL_STATUS`).
  `POST /api/saves/{id}/content?container_path=…` merges a save into a client-supplied shared card.
- **Engine behind it:** the Python `sigil` library (`adapters/services/sigil.py`,
  `sigil_restore.py`). Platforms it restores: psp, psx, ps2, psvita, switch, 3ds, wii, wiiu, gamecube,
  dreamcast, ps3, n64, gb, gbc, saturn, segacd. Xbox/Xbox 360 are read-only. NES, SNES, Genesis,
  SMS, Game Gear, 32X, GBA and NDS are "native": the stored file is already what every emulator reads,
  so no conversion (`SIGIL_RESTORE_PLATFORM_SLUGS`, `NATIVE_SAVE_PLATFORM_SLUGS`,
  `$R/5.5.0-alpha.3/backend/adapters/services/sigil.py`).
- Argosy v2.20.5 already uses it (`SigilSaveHandler`, `data/sync/platform/`).

Does "saves aren't converted between emulators" stand? **Yes for the first implementation.**
Reasons: it needs RomM ≥ 5.5 (alpha today); it is optional on the server (503 when disabled); its
semantics (profiles, companion saves, containers) are a feature of their own. Note for the spec: on
5.5+ the server could convert, so the decision is "Irori doesn't ask for conversion", not "can't".
A later ticket could add `core=` on download for tier-2 games. Out of scope now; record it in
"Further notes".

Also in 5.5.0-alpha: saves are modelled as snapshots/channels (`db_snapshot_handler`,
`_slot_moved_on(…, emulator, core)`), so slot 409 checks also scope by emulator and core. **Unconfirmed**
how that changes negotiate; re-verify when 5.5.0 is released.

---

## 5. Content hash, naming, and the upload request

### Hash

- **MD5 (hex, lowercase) of the file's bytes.** Source: `_compute_file_hash`,
  `$R/5.0.0/backend/handler/filesystem/assets_handler.py` (`hashlib.md5`). Docs: "`content_hash` is an
  MD5 hex digest of the file" (<https://docs.romm.app/5.4.0/developers/device-sync-protocol/>).
- **Zips are hashed by their entries, not their bytes.** If `zipfile.is_zipfile(path)`: sort entry
  names, skip names ending in `/`, build lines `"<name>:<md5 of entry bytes>"`, join with `"\n"`, MD5
  that string (`_compute_zip_hash` in 5.0.0; `hash_zip_contents` in 5.4.1,
  `$R/5.4.1/backend/handler/filesystem/assets_handler.py`). Any file for which `is_zipfile` is true is
  hashed this way, including a `.srm` that happens to be a zip. RomM's player reimplements it
  (`$R/5.4.1/frontend/src/v2/utils/saveSync/hash.ts`), and Grout hashes directory saves with a
  composite hash of its own (`hashing.ComputeDirsCompositeHashStat`), so it can't be compared with
  server hashes for folders. **Consequence:** Irori's deterministic-archive requirement is only needed
  for byte-stable uploads; the hash is stable across different zip encodings of the same entries.
  Irori must implement this entry hash for archive saves and plain MD5 otherwise. Directory entries
  (names ending `/`) are skipped. The hash is `None` if the file can't be read.
- Hash is stored at upload by the server (`scan_save(..., should_hash=True)`); 5.4.0+ also stores the
  client-reported `content_hash` query param as the device's baseline (`_record_device_sync`).

### Naming and tags

- Filename: `saveFile.filename` from the multipart part, sanitised: invalid characters become `-` or
  are dropped, NULs removed, trimmed, empty → 400 (`sanitize_filename`,
  `$R/5.0.0/backend/utils/filesystem.py`; `sanitize_asset_filename`, 5.4.1). No path components are
  kept.
- **A slotted upload gets a UTC timestamp tag appended to the stored name**: `Game.srm` →
  `Game [2026-04-18_09-42-01].srm`; any existing ` [YYYY-MM-DD_HH-MM-SS]` tag is replaced first
  (`_apply_datetime_tag`, `$R/5.0.0/backend/endpoints/saves.py`; `apply_datetime_tag` +
  `reserve_version_name` in `$R/5.4.1/backend/handler/asset_store.py`, which uses **server local
  time** and moves forward a second on a name clash, so two uploads in one second never collide).
  An upload **without** a slot keeps its name and overwrites a save of the same name for that ROM and emulator.
  A slotted upload never overwrites: each upload is a new row (a version) in the slot.
  The response `file_name` is the tagged name; `file_name_no_tags` (5.0.0 `BaseAsset`) is the
  tag-stripped name.
- Downloads are served with the tagged `file_name` as `Content-Disposition`; **Irori must not write
  the tagged name locally**. It must write to the emulator's own expected file name and strip the tag
  with the regex ` \[\d{4}-\d{2}-\d{2}_\d{2}-\d{2}-\d{2}\]` (RomM's own `DATETIME_TAG_PATTERN`).
  Argosy also strips these (`ROMM_TIMESTAMP_TAG`).
- The negotiate response's `file_name` is likewise the server's (tagged) name for download and conflict
  operations, and the client's own name for uploads.
- Retention: per slot, `autocleanup=true&autocleanup_limit=N` keeps the newest N versions (default 10,
  capped by `MAX_AUTOCLEANUP_LIMIT` and an optional server-wide `MAX_SAVES_PER_SLOT`, 5.4.0+).
  Without it a slot grows without bound.
- Identical-content dedupe: a slotted upload whose hash equals an existing version in the slot
  returns that existing row and deletes the new file, unless `overwrite=true`
  (`get_save_by_content_hash`, 5.0.0 `add_save`). So an upload of unchanged bytes is a cheap no-op.
- "Tags" in RomM's sense: there is no tag field on a save. The only tagging is the filename timestamp
  above, the `emulator` string (also a folder), and the `slot`. (5.4.x also has `labels` and
  `is_favorite` set through `PUT /api/saves/{id}/labels`; Irori needn't use them.)

### Upload request

`POST /api/saves` (scope `assets.write`; + `devices.write` when `device_id` is set):

| Where | Name | Meaning |
| --- | --- | --- |
| query | `rom_id` (required) | RomM ROM id |
| query | `emulator` | string, also the server folder; max length checked |
| query | `slot` | max 255 chars; absent = archival, never paired |
| query | `device_id` | marks the device synced to this version and enables the 409 guard |
| query | `content_hash` | 5.4.0+: client MD5, stored as the device baseline |
| query | `session_id` | optional; counts toward the negotiated session |
| query | `overwrite` (bool, default false) | skips the 409 guard and the hash dedupe |
| query | `autocleanup`, `autocleanup_limit` | slot retention |
| multipart | `saveFile` (required) | the file; the part's filename is used |
| multipart | `screenshotFile` | optional |

Sources: `$R/5.0.0/backend/endpoints/saves.py` `add_save`; `$R/5.4.1/…` adds `content_hash`;
Argosy `RomMApi.uploadSaveWithDevice`; Grout `romm.UploadSaveQuery` + `UploadSaveWithQuery`
(`saveFile` form field, `qs:` tags `rom_id,device_id,slot,emulator,overwrite,autocleanup,autocleanup_limit`).
Response: `SaveSchema` with `id`, `file_name`, `file_name_no_tags`, `file_size_bytes`, `content_hash`,
`slot`, `emulator`, `updated_at`, `device_syncs`.

**409 behaviour** (only when `device_id` is sent and `overwrite=false`):

- With a `slot`: if the slot has any save and this device has no sync row for the slot's **latest**
  save, or synced it before that save's `updated_at` → **409** `"Slot has a newer save since your last sync"`.
  This includes the device's *first* upload to a slot another device filled.
- Without a `slot`: 409 `"Save has been updated since your last sync"` only when a save of the same file
  name exists and changed after this device's last sync.
- On 409 the file is not stored. The docs' advice: negotiate and download, or resolve, then retry with
  `overwrite=true`. Argosy and Grout both map 409 to a conflict prompt
  (`SaveUploader.kt`, `resolveUploadConflict` in `saves/flow.go`).
- Without `device_id` there is no guard at all, and nothing is recorded for the device: this is
  how a forced upload would be done, but prefer `overwrite=true` with the device id so the device's sync
  row is still written.

### Download

`GET /api/saves/{id}/content?device_id=…&session_id=…&optimistic=false`, then
`POST /api/saves/{id}/downloaded` with `{"device_id": …, "content_hash": <md5 of the bytes written>}`.
Default `optimistic=true` marks the device synced at serve time, before the client has written the
file, which the spec rules out; Grout sends `optimistic=false` for the same reason
(`SaveContentQuery`, `romm/saves.go`). The download is a plain `FileResponse` of the stored file. For
folder saves it is the stored zip.
The 5.0.0 `confirm_download` takes only `device_id`; `content_hash` is ignored there (extra body field).
