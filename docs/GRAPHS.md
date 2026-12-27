# Architecture Graphs

Canonical Mermaid diagrams for Irori's workspace crate hierarchy, reactive state loop, launch pipeline, download and deletion safety pipeline, and Rust 2018+ submodule split convention.

Every active workspace crate in root `Cargo.toml` must appear in Graph 1, and every explicit repository path referenced in backticks must exist on disk. Automated CI checks in `.github/scripts/check_agent_docs.py` enforce both rules on every pull request.

## 1. Strict workspace crate hierarchy

Dependencies flow strictly downward. Protocol crates never depend directly on `irori-core`, `irori-services` and its `irori-services-*` satellites drive stores through `DynStore`, and `feature-*` crates stay decoupled from each other (cross-feature UI flows route through `irori_ui::{gamepad,hooks}` and shell events).

```mermaid
flowchart TD
    subgraph Foundation["1. Foundation and transfer"]
        Secrets["irori-secrets (crates/secrets)"]
        Core["irori-core (crates/core)"]
        HelperIpc["irori-helper-ipc (crates/helper-ipc)"]
        RichText["irori-rich-text (crates/rich-text)"]
        Depot["irori-depot (crates/depot)"]
    end

    subgraph Protocols["2. Protocol, archive, and companion crates"]
        EpicApi["irori-epic-api (crates/epic)"]
        GogApi["irori-gog-api (crates/gog)"]
        AmazonApi["irori-amazon-api (crates/amazon)"]
        ItchApi["irori-itch-api (crates/itch)"]
        GameJoltApi["irori-gamejolt-api (crates/gamejolt)"]
        SteamApi["irori-steam-api (crates/steam)"]
        RetroApi["irori-retroachievements-api (crates/retroachievements)"]
        XboxApi["irori-xbox-api (crates/xbox)"]
        MsStoreApi["irori-msstore-api (crates/msstore)"]
        Msixvc["irori-msixvc (crates/msixvc)"]
        RecompApi["irori-recomp-api (crates/recomp)"]
        PsnApi["irori-psn-api (crates/psn)"]
        RommApi["irori-romm-api (crates/romm)"]
        Tact["irori-tact (crates/tact)"]
        BattlenetApi["irori-battlenet-api (crates/battlenet)"]
        GogGalaxy["irori-gog-galaxy (crates/gog-galaxy)"]
        LaunchersData["irori-launchers-data (crates/launchers)"]
    end

    subgraph Domain["3. Runtime and domain engines"]
        Runtime["irori-runtime (crates/runtime)"]
        Framegen["irori-framegen (crates/framegen)"]
        Engines["irori-engines (crates/engines)"]
        Extensions["irori-extensions (crates/extensions)"]
        Packs["irori-packs (crates/packs)"]
        Scripts["irori-scripts (crates/scripts)"]
        Mods["irori-mods (crates/mods)"]
        Reshade["irori-reshade (crates/reshade)"]
        AppUpdate["irori-app-update (crates/app-update)"]
        Ludusavi["irori-ludusavi (crates/ludusavi)"]
        MediaHls["irori-media-hls (crates/media-hls)"]
        Sunshine["irori-sunshine (crates/sunshine)"]
        WebDownloads["irori-web-downloads (crates/web-downloads)"]
        FileAchievements["irori-file-achievements (crates/file-achievements)"]
        Sync["irori-sync (crates/sync)"]
        Extras["irori-extras (crates/extras)"]
        Gamepad["irori-gamepad (crates/gamepad)"]
        SteamController["irori-steam-controller (crates/steam-controller)"]
        Troubleshoot["irori-troubleshoot (crates/troubleshoot)"]
        Rtss["irori-rtss (crates/rtss)"]
        WinSandbox["irori-windows-sandbox (crates/windows-sandbox)"]
        Platform["irori-platform (crates/platform)"]
    end

    subgraph StoreAdapters["4a. Store adapters"]
        StoreEpic["irori-epic (crates/store-epic)"]
        StoreGog["irori-gog (crates/store-gog)"]
        StoreAmazon["irori-amazon (crates/store-amazon)"]
        StoreZoom["irori-zoom (crates/store-zoom)"]
        StoreItch["irori-itch (crates/store-itch)"]
        StoreGameJolt["irori-gamejolt (crates/store-gamejolt)"]
        StoreXbox["irori-xbox (crates/store-xbox)"]
        StoreBattleNet["irori-battlenet (crates/store-battlenet)"]
        StoreSteam["irori-steam (crates/store-steam)"]
        StoreLaunchers["irori-launchers (crates/store-launchers)"]
        StoreEmulation["irori-emulation (crates/store-emulation)"]
        StoreRomm["irori-romm (crates/store-romm)"]
        StoreRecomp["irori-recomp (crates/store-recomp)"]
        StorePsn["irori-psn (crates/store-psn)"]
        StoreSideload["irori-sideload (crates/store-sideload)"]
        StoreExtension["irori-store-extension (crates/store-extension)"]
    end

    subgraph BackendFacade["4b. Backend facade and service satellites"]
        Services["irori-services (crates/services)"]
        SvcBackups["irori-services-backups (crates/services-backups)"]
        SvcMods["irori-services-mods (crates/services-mods)"]
        SvcEmulation["irori-services-emulation (crates/services-emulation)"]
        SvcDiscover["irori-services-discover (crates/services-discover)"]
        SvcMediaTuning["irori-services-media-tuning (crates/services-media-tuning)"]
        SvcPrefixes["irori-services-prefixes (crates/services-prefixes)"]
    end

    subgraph UiAndBinaries["5. Shared UI, feature crates, and binaries"]
        UiKit["irori-ui-kit (crates/ui-kit)"]
        Ui["irori-ui (crates/ui)"]
        UiBp["irori-ui-bigpicture (crates/ui-bigpicture)"]
        PrefixUi["irori-prefix-ui (crates/prefix-ui)"]
        SettingsRegistry["irori-settings-registry (crates/settings-registry)"]
        FeatBackupsUi["irori-backups-ui (crates/feature-backups-ui)"]
        FeatLib["irori-library (crates/feature-library)"]
        FeatImportDialogs["irori-import-dialogs (crates/feature-import-dialogs)"]
        FeatStats["irori-stats (crates/feature-stats)"]
        FeatGame["irori-game (crates/feature-game)"]
        FeatManage["irori-manage (crates/feature-manage)"]
        FeatDownloads["irori-downloads (crates/feature-downloads)"]
        FeatOnboarding["irori-onboarding (crates/feature-onboarding)"]
        FeatMods["irori-feature-mods (crates/feature-mods)"]
        FeatDiscover["irori-discover (crates/feature-discover)"]
        FeatEmulators["irori-emulators (crates/feature-emulators)"]
        FeatWine["irori-wine (crates/feature-wine)"]
        FeatBpOverlay["irori-bp-overlay (crates/feature-bp-overlay)"]
        FeatBpTuning["irori-bp-tuning (crates/feature-bp-tuning)"]
        FeatBpStore["irori-bp-store (crates/feature-bp-store)"]
        FeatBp["irori-bigpicture (crates/feature-bigpicture)"]
        FeatSettings["irori-settings (crates/feature-settings)"]
        FeatExtensions["irori-extensions-ui (crates/feature-extensions)"]
        FeatHud["irori-hud (crates/feature-hud)"]
        FeatGfxTuning["irori-graphics-tuning (crates/feature-graphics-tuning)"]
        FeatController["irori-controller (crates/feature-controller)"]
        AppBin["irori (crates/irori)"]
        SignInBin["irori-sign-in (crates/sign-in)"]
        BnetGameLoginBin["irori-bnet-gamelogin (crates/bnet-gamelogin)"]
        ExtHostBin["irori-ext-host (crates/ext-host)"]
        SessionBin["irori-session (crates/session)"]
    end

    Core --> Depot
    Tact --> BattlenetApi
    BattlenetApi --> StoreBattleNet
    Core --> StoreBattleNet
    Secrets --> StoreBattleNet
    Core --> PrefixUi
    Ui --> PrefixUi
    Services --> PrefixUi
    Runtime --> PrefixUi
    Core --> SettingsRegistry
    Ui --> SettingsRegistry
    Services --> SettingsRegistry
    Runtime --> SettingsRegistry
    PrefixUi --> FeatSettings
    PrefixUi --> FeatWine
    SettingsRegistry --> FeatSettings
    HelperIpc --> GogGalaxy
    HelperIpc --> Extensions
    HelperIpc --> ExtHostBin
    GogGalaxy --> AppBin
    Extensions --> AppBin
    SvcBackups --> FeatStats
    Ui --> FeatExtensions
    Core --> FeatExtensions
    Services --> FeatExtensions
    Extensions --> FeatExtensions
    Packs --> FeatExtensions
    FeatExtensions --> AppBin
    SteamController --> Gamepad
    SteamController --> FeatBpOverlay
    SteamController --> FeatController
    Secrets --> Extensions
    Platform --> Extensions
    WinSandbox --> Extensions
    Extensions --> StoreExtension
    StoreExtension --> AppBin
    Packs --> AppBin
    Packs --> Ui
    Packs --> UiBp
    Packs --> SvcBackups
    Ui --> FeatImportDialogs
    Core --> FeatImportDialogs
    Services --> FeatImportDialogs
    Runtime --> FeatImportDialogs
    Engines --> FeatImportDialogs
    Extras --> FeatImportDialogs
    Scripts --> FeatImportDialogs
    FeatImportDialogs --> AppBin
    Secrets --> GogApi
    Depot --> EpicApi
    Depot --> GogApi
    Depot --> AmazonApi

    Core --> Domain
    Depot --> Runtime
    Depot --> Framegen
    Framegen --> Runtime
    Depot --> Engines
    Depot --> Scripts
    Depot --> Mods
    Depot --> Reshade
    Depot --> AppUpdate
    Depot --> Ludusavi
    Depot --> WebDownloads
    Secrets --> WinSandbox
    Runtime --> Engines
    Runtime --> Scripts
    Runtime --> Reshade
    Runtime --> AppUpdate
    Runtime --> Ludusavi
    Runtime --> Sunshine
    Runtime --> WebDownloads
    Runtime --> Rtss
    Runtime --> Platform
    SteamApi --> FileAchievements
    Extras --> Troubleshoot

    Core --> StoreAdapters
    Secrets --> StoreAdapters
    Depot --> StoreAdapters
    Protocols --> StoreAdapters
    Domain --> StoreAdapters

    Core --> BackendFacade
    Secrets --> BackendFacade
    Depot --> BackendFacade
    SteamApi --> BackendFacade
    Domain --> BackendFacade
    StoreAdapters -. "DynStore / MultiAccountStore via stores.rs" .-> BackendFacade

    Services --> SvcBackups
    Services --> SvcMods
    Services --> SvcDiscover
    Services --> SvcMediaTuning
    Services --> SvcPrefixes
    Services --> SvcEmulation
    SvcEmulation --> UiBp
    UiKit --> Ui
    RichText --> Ui
    Ui --> UiBp
    Services --> Ui
    MediaHls --> Services
    Services --> UiBp
    SvcMediaTuning --> Ui
    SvcMediaTuning --> UiBp
    Core --> Ui
    Core --> UiBp
    Runtime --> Ui
    Engines --> Ui
    Engines --> UiBp
    Extras --> Ui
    Gamepad --> Ui
    Platform --> Ui
    Reshade --> UiBp

    UiBp --> FeatBpOverlay
    UiBp --> FeatBpTuning
    UiBp --> FeatBpStore
    UiBp --> FeatBp
    Ui -- "models + focus_zones + hooks" --> FeatBpOverlay
    Ui -- "models + focus_zones + hooks" --> FeatBpTuning
    Ui -- "models + focus_zones + hooks" --> FeatBpStore
    Core --> FeatBpOverlay
    Core --> FeatBpTuning
    Core --> FeatBpStore
    Services --> FeatBpOverlay
    Services --> FeatBpTuning
    Services --> FeatBpStore
    SvcMediaTuning --> FeatBpOverlay
    SvcMediaTuning --> FeatBpTuning
    SvcMods --> FeatBpStore
    SvcMods --> FeatBp
    SvcBackups --> FeatBpStore

    Ui -- "models + focus_zones + hooks" --> FeatBackupsUi
    Core --> FeatBackupsUi
    SvcBackups --> FeatBackupsUi
    Runtime --> FeatBackupsUi
    SvcBackups --> FeatBp
    SvcBackups --> FeatGame
    SvcBackups --> FeatOnboarding
    SvcBackups --> FeatSettings
    SvcDiscover --> FeatBp
    SvcDiscover --> FeatDiscover
    SvcDiscover --> FeatGame
    SvcMediaTuning --> FeatController
    SvcMediaTuning --> FeatGfxTuning
    SvcMediaTuning --> FeatHud
    SvcMediaTuning --> FeatSettings
    SvcEmulation --> FeatEmulators
    SvcEmulation --> FeatSettings
    SvcEmulation --> FeatBp
    SvcMods --> FeatMods
    SvcMods --> FeatGame
    SvcMods --> FeatGfxTuning
    SvcMods --> FeatSettings
    SvcPrefixes --> FeatBpTuning
    SvcPrefixes --> FeatGame
    SvcPrefixes --> FeatImportDialogs
    SvcPrefixes --> FeatLib
    SvcPrefixes --> FeatSettings
    SvcPrefixes --> FeatWine
    Ui -- "models + focus_zones + hooks" --> FeatLib
    Ui -- "models + focus_zones + hooks" --> FeatStats
    Ui -- "models + focus_zones + hooks" --> FeatGame
    Ui -- "models + focus_zones + hooks" --> FeatManage
    Ui -- "models + focus_zones + hooks" --> FeatDownloads
    Ui -- "models + focus_zones + hooks" --> FeatOnboarding
    Ui -- "models + focus_zones + hooks" --> FeatMods
    Ui -- "models + focus_zones + hooks" --> FeatDiscover
    Ui -- "models + focus_zones + hooks" --> FeatEmulators
    Ui -- "models + focus_zones + hooks" --> FeatWine
    Ui -- "models + focus_zones + hooks" --> FeatBp
    Ui -- "models + focus_zones + hooks" --> FeatSettings
    Ui -- "models + focus_zones + hooks" --> FeatHud
    Ui -- "models + focus_zones + hooks" --> FeatGfxTuning
    Ui -- "models + focus_zones + hooks" --> FeatController
    Core --> FeatLib
    Core --> FeatStats
    Core --> FeatGame
    Core --> FeatManage
    Core --> FeatDownloads
    Core --> FeatOnboarding
    Core --> FeatMods
    Core --> FeatDiscover
    Core --> FeatEmulators
    Core --> FeatWine
    Core --> FeatBp
    Core --> FeatSettings
    Core --> FeatHud
    Core --> FeatGfxTuning
    Core --> FeatController
    Services --> FeatLib
    Services --> FeatStats
    Services --> FeatGame
    Services --> FeatManage
    Services --> FeatDownloads
    Services --> FeatOnboarding
    Services --> FeatMods
    Services --> FeatDiscover
    Services --> FeatEmulators
    Services --> FeatWine
    Services --> FeatBp
    Services --> FeatSettings
    Services --> FeatHud
    Services --> FeatGfxTuning
    Services --> FeatController
    Domain --> FeatLib
    Domain --> FeatGame
    Domain --> FeatManage
    Extras --> FeatOnboarding
    Extras --> FeatDiscover
    Mods --> FeatMods
    Engines --> FeatEmulators
    Extras --> FeatEmulators
    Runtime --> FeatEmulators
    Runtime --> FeatWine
    Domain --> FeatSettings
    Runtime --> FeatHud
    Runtime --> FeatGfxTuning
    Reshade --> FeatGfxTuning
    Runtime --> FeatController
    Engines --> FeatStats
    Engines --> FeatBp

    Core --> AppBin
    Secrets --> AppBin
    Runtime --> AppBin
    Engines --> AppBin
    Extras --> AppBin
    Ui --> AppBin
    FeatBackupsUi --> AppBin
    FeatLib --> AppBin
    FeatStats --> AppBin
    FeatGame --> AppBin
    FeatManage --> AppBin
    FeatDownloads --> AppBin
    FeatOnboarding --> AppBin
    FeatMods --> AppBin
    FeatDiscover --> AppBin
    FeatEmulators --> AppBin
    FeatWine --> AppBin
    FeatBpOverlay --> AppBin
    FeatBpTuning --> AppBin
    FeatBpStore --> AppBin
    FeatBp --> AppBin
    FeatSettings --> AppBin
    FeatHud --> AppBin
    FeatGfxTuning --> AppBin
    FeatController --> AppBin
    StoreAdapters --> AppBin
    BackendFacade --> AppBin
    SignInBin -- "linked on macOS/Windows; separate process on Linux" --> AppBin
```

Vendored `[patch.crates-io]` crates excluded from workspace lints: `crates/gpui-pre-windows`, `crates/gpui-pre-linux`, and `crates/gilrs-core`. Detailed crate responsibilities live in [docs/ARCHITECTURE.md](ARCHITECTURE.md).

## 2. Reactive UI, Backend, Store, and EventBus loop

GPUI views never block on I/O and never subscribe to raw `Event::LibraryChanged`. Backend tasks run on the dedicated `irori-io` Tokio runtime, rebuild `Arc<LibrarySnapshot>` with a 30 ms debounce, and emit `Event::LibraryUpdated(rev)` before the batched model pump notifies GPUI observers.

```mermaid
sequenceDiagram
    participant View as GPUI View (UI thread)
    participant Bridge as irori_ui::run
    participant Backend as Backend (irori-io Tokio)
    participant Store as DynStore (crates/store-*)
    participant Bus as EventBus (broadcast 1024)
    participant Pump as UI Event Pump (crates/ui/src/models.rs)
    participant Model as LibraryModel / StatusModel

    View->>Bridge: irori_ui::run(cx, async move { backend.refresh(...).await })
    Bridge->>Backend: Spawn future on irori-io runtime
    Backend->>Store: store.refresh(full)
    Store->>Bus: emit(Event::LibraryChanged(runner))
    Backend->>Backend: Debounce 30 ms, filter !is_dlc, merge overrides, sort LibrarySnapshot
    Backend->>Bus: emit(Event::LibraryUpdated(revision))
    Bus->>Pump: Drain queued events in batch
    Pump->>Model: Update model once per batch and cx.notify()
    Model->>View: cx.observe callback recomputes derived view state
    View->>View: Render::render (pure layout, zero I/O, zero sorting)
```

## 3. Game launch and session monitoring pipeline

`Backend::launch` in `crates/services/src/games.rs` orchestrates save sync, runtime preparation, mod deployment, process spawning, and event-driven exit tracking (`pidfd_open` with `poll` on Linux, zero polling at idle).

```mermaid
flowchart TD
    Start["Backend::launch (crates/services/src/games.rs)"] --> Check["Busy check + verify game files (GameFilesMissing)"]
    Check --> SaveDown["Cloud save pre-launch sync (SAVE_SYNC_TIMEOUT 3 min)"]
    SaveDown --> Prep["irori_runtime::prepare_launch (crates/runtime)"]

    subgraph RuntimePrep["Environment and containment"]
        Prep --> NativeOrWine["Select native binary, Wine/Proton/CrossOver/GPTK, or umu"]
        NativeOrWine --> Sandbox["Optional bubblewrap sandbox (crates/runtime/src/sandbox.rs)"]
        Sandbox --> EnvCompose["Compose DLL overrides, HUD env, and GAMEID"]
    end

    EnvCompose --> PreScript["Run before-launch script (waited or alongside)"]
    PreScript --> StorePlan["store.launch -> LaunchPlan"]

    subgraph ExecutionKind["Launch target"]
        StorePlan --> DirectExec["Direct native or Wine executable"]
        StorePlan --> EmuExec["Emulator command (crates/engines + BIOS link)"]
        StorePlan --> ExtWatch["External client URI + GameWatch (Steam, Battle.net, Xbox)"]
    end

    DirectExec --> DeployMods["Apply mods and graphics mods (crates/mods, crates/reshade)"]
    EmuExec --> Spawn["Pre-game programs + process::spawn + alongside programs"]
    ExtWatch --> Spawn
    DeployMods --> Spawn

    Spawn --> PersistRun["Record PID + start time in state/running.json"]
    PersistRun --> Watch["Event-driven session watch (pidfd_open/poll, overlay, replay, playtime)"]
    Watch --> PostExit["After-launch script, cloud save upload, mod restore, Event::GameExited"]
```

## 4. Download, install, update, and safe deletion pipeline

`crates/services/src/downloads.rs` persists a single-worker queue in `state/downloads.json`, accounts for per-disk space via `crates/services/src/download_space.rs`, delegates bytes to specialized engines, and routes every recursive deletion through `crates/core/src/fs_guard.rs`.

```mermaid
flowchart LR
    Queue["Downloads queue (crates/services/src/downloads.rs)"] --> Space["Disk space check (crates/services/src/download_space.rs)"]

    Space --> DepotPath["irori-depot: parallel chunks, resume, delta diff, digest verify"]
    Space --> MsixvcPath["irori-msixvc: streaming XVD/NTFS, AES-XTS, checkpoints"]
    Space --> ScriptPath["irori-scripts: typed Lutris plan, Approvals consent, confined rollback"]

    DepotPath --> Commit["Atomic state write (crates/core/src/json_store.rs)"]
    MsixvcPath --> Commit
    ScriptPath --> Commit

    Commit --> Guard["Uninstall / prefix / cache cleanup -> fs_guard::ensure_deletable"]
```

## 5. Rust 2018+ submodule split pattern

When a `.rs` file approaches 600 to 800 lines, split it into a thin `<area>.rs` sibling facade plus cohesive `<area>/*.rs` submodules instead of growing a monolith or breaking external import paths. Real examples on `main` include `crates/core/src/settings.rs` + `crates/core/src/settings/`, `crates/feature-settings/src/form.rs` + `crates/feature-settings/src/form/`, `crates/feature-library/src/view.rs` + `crates/feature-library/src/view/`, and `crates/feature-hud/src/hud/panel.rs` + `crates/feature-hud/src/hud/panel/`.

```mermaid
flowchart LR
    subgraph Before["Growing module (600 to 800+ lines)"]
        Monolith["Monolithic module (for example crates/core/src/settings.rs before split)"]
    end

    subgraph After["Rust 2018+ facade + cohesive submodules (under 600 to 800 lines each)"]
        Facade["crates/core/src/settings.rs (thin facade: mod declarations + pub use re-exports)"]
        App["crates/core/src/settings/app.rs (AppSettings schema)"]
        Game["crates/core/src/settings/game.rs (GameSettings schema)"]
        Overrides["crates/core/src/settings/overrides.rs (sparse GameSettingsOverrides)"]
        PrefsUi["crates/core/src/settings/prefs.rs + crates/core/src/settings/ui.rs"]
        Tests["crates/core/src/settings/tests.rs (offline unit tests)"]
    end

    Monolith --> Facade
    Facade --> App
    Facade --> Game
    Facade --> Overrides
    Facade --> PrefsUi
    Facade --> Tests
    After --> Verify["cargo clippy + cargo test + check_agent_docs.py + pr_rules.py"]
```

For step-by-step refactoring instructions and few-shot XML examples (both GPUI views and domain schemas), load [.agents/skills/irori-submodule-refactor/SKILL.md](../.agents/skills/irori-submodule-refactor/SKILL.md).
