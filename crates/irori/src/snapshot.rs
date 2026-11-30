//! Screenshots of the whole window without a display: the real `AppShell` over
//! a backend with an in-memory store, drawn by GPUI's offscreen renderer.
//!
//! ```text
//! IRORI_SNAPSHOT_OUT=/tmp/shots IRORI_SNAPSHOT_LINKS=irori://library,irori://settings/wine \
//!   IRORI_SNAPSHOT_THEMES=dark,light IRORI_SNAPSHOT_LANGS=en,de \
//!   cargo test -p irori snapshot -- --ignored --nocapture
//! ```
//!
//! One PNG is written per link, theme and language, named
//! `<link>-<theme>-<lang>.png`. Links are the `irori://` ones Irori opens
//! (`irori://game/<runner>/<app>` shows a game's page); the games are the
//! ones in [`MemoryStore`]. Sizes are `WIDTHxHEIGHT` in logical pixels.
//!
//! `IRORI_SNAPSHOT_BP_SYSTEMS` adds emulated games and opens Big Picture's
//! Systems tab (`irori://bigpicture`): `carousel` for the systems, or a system
//! id such as `sms` for its games, in the layout `IRORI_SNAPSHOT_BP_LAYOUT`
//! names (`list`, `grid` or `spotlight`); `home` opens Home in the layout
//! `IRORI_SNAPSHOT_BP_HOME` names (`console`, …). The emulated games come with
//! favourites, playtime, last played dates and achievement totals.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use gpui_kit::component::TitleBar;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, HeadlessAppContext, WindowBounds, WindowDecorations,
    WindowOptions, px, size,
};
use irori_core::settings::ThemePreference;
use irori_core::{
    DynStore, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LaunchRequest, LoginFlow, OpContext, Outcome, Paths, RemoveArgs, Runner, Store,
    UpdateRequest, UserInfo, async_trait,
};
use irori_services::Backend;
use irori_ui::{Route, models::models, nav};

use crate::cli::Cli;
use crate::shell::{self, AppShell};
use crate::{stores, strings};

/// A store with a fixed catalogue, so screens have something to show.
struct MemoryStore {
    games: Vec<Arc<GameInfo>>,
}

impl MemoryStore {
    fn new(roms: bool) -> Arc<Self> {
        let titles: [(&str, &str, bool); 12] = [
            ("1", "Alan Wake", false),
            ("2", "Celeste", true),
            ("3", "Hades", true),
            ("4", "Inside", false),
            ("5", "Outer Wilds", true),
            ("6", "Disco Elysium: The Final Cut", true),
            (
                "7",
                "The Legend of Heroes: Trails in the Sky the 3rd",
                false,
            ),
            ("8", "Return of the Obra Dinn", true),
            ("9", "Stardew Valley", false),
            ("10", "Hollow Knight", true),
            ("11", "Baldur's Gate 3", false),
            ("12", "Pentiment", true),
        ];
        let mut games: Vec<Arc<GameInfo>> = titles
            .into_iter()
            .map(|(app, title, installed)| {
                let install = installed.then(|| irori_core::InstalledInfo {
                    install_path: format!("/nonexistent/irori-snapshots/{app}"),
                    ..Default::default()
                });
                Arc::new(
                    GameInfo {
                        runner: Some(Runner::Gog),
                        app_name: app.into(),
                        title: title.into(),
                        is_installed: installed,
                        installable: true,
                        install,
                        ..Default::default()
                    }
                    .finalize(),
                )
            })
            .collect();
        if roms {
            games.extend(rom_games());
        }
        Arc::new(Self { games })
    }
}

/// `days` ago as an RFC 3339 timestamp at noon UTC.
fn days_ago(days: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = (now / 86_400).saturating_sub(days) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T12:00:00Z")
}

/// What the user played in the ROM fixtures: favourites, playtime, last
/// played and recent games, so Big Picture's lists show them.
fn rom_user_data(backend: &Backend) {
    use irori_core::{GameId, PlaytimeRecord};
    let id = |app: &str| GameId::new(Runner::Emulation, app);
    // (app, minutes, days ago, favourite)
    let played: [(&str, u64, u64, bool); 8] = [
        ("nes-2", 200, 0, false),
        ("sms-17", 125, 3, true),
        ("sms-4", 252, 5, true),
        ("sms-0", 40, 9, false),
        ("sms-16", 730, 12, true),
        ("sms-19", 90, 20, false),
        ("sms-5", 25, 40, false),
        ("snes-0", 310, 2, false),
    ];
    backend.userdata.update(None, |d| {
        for (app, minutes, ago, favourite) in played {
            let key = id(app).key();
            d.playtime.insert(
                key.clone(),
                PlaytimeRecord {
                    total_minutes: minutes,
                    last_played: Some(days_ago(ago)),
                    ..Default::default()
                },
            );
            if favourite {
                d.favourites.insert(key.clone());
            }
            d.recent.push(key);
        }
        d.recent
            .sort_by_key(|k| std::cmp::Reverse(d.playtime[k].last_played.clone()));
    });
}

/// Recorded achievement totals of a few fixture games, written where the
/// backend reads them.
fn write_achievements() {
    let games: serde_json::Value = serde_json::json!({
        "games": {
            "emulation:nes-2": {"total": 40, "unlocked": 18, "points_total": 400, "points_unlocked": 180},
            "emulation:sms-17": {"total": 32, "unlocked": 14, "points_total": 300, "points_unlocked": 135},
            "emulation:sms-4": {"total": 40, "unlocked": 21, "points_total": 410, "points_unlocked": 200},
        }
    });
    let path = Paths::get().state_dir().join("achievements.json");
    std::fs::create_dir_all(path.parent().expect("state folder")).expect("state folder");
    std::fs::write(path, games.to_string()).expect("achievements written");
}

/// Games of a few systems, for the Systems page of Big Picture (shown only
/// when `IRORI_SNAPSHOT_BP_SYSTEMS` is set).
fn rom_games() -> Vec<Arc<GameInfo>> {
    let systems: [(&str, &[&str]); 3] = [
        (
            "sms",
            &[
                "Action Fighter",
                "Aerial Assault",
                "After Burner",
                "Air Rescue",
                "Alex Kidd in Miracle World",
                "Alex Kidd in Shinobi World",
                "Alex Kidd: The Lost Stars",
                "Alien Storm",
                "Alien Syndrome",
                "Altered Beast",
                "Fantasy Zone",
                "Golden Axe Warrior",
                "Golvellius",
                "Kenseiden",
                "Lord of the Sword",
                "Miracle Warriors",
                "Phantasy Star",
                "Power Strike",
                "Psycho Fox",
                "R-Type",
                "Shinobi",
                "Space Harrier",
                "Wonder Boy III: The Dragon’s Trap",
                "1943",
            ],
        ),
        ("snes", &["Super Metroid", "F-Zero", "Chrono Trigger"]),
        (
            "nes",
            &["Kirby’s Adventure", "Mega Man 2", "Adventure Island II"],
        ),
    ];
    systems
        .into_iter()
        .flat_map(|(system, titles)| {
            titles.iter().enumerate().map(move |(i, title)| {
                let app = format!("{system}-{i}");
                Arc::new(
                    GameInfo {
                        runner: Some(Runner::Emulation),
                        app_name: app.clone(),
                        title: (*title).into(),
                        system: Some(system.into()),
                        is_installed: true,
                        install: Some(irori_core::InstalledInfo {
                            install_path: format!("/nonexistent/irori-snapshots/{app}"),
                            ..Default::default()
                        }),
                        developer: Some("Compile".into()),
                        publisher: Some("Sega".into()),
                        genres: vec!["Platformer".into()],
                        release_date: Some("1988-06-01".into()),
                        description: Some(
                            "A short description of the game, as the library knows it.".into(),
                        ),
                        ..Default::default()
                    }
                    .finalize(),
                )
            })
        })
        .collect()
}

#[async_trait]
impl Store for MemoryStore {
    fn runner(&self) -> Runner {
        Runner::Gog
    }
    async fn init(&self) -> Result<()> {
        Ok(())
    }
    fn user(&self) -> Option<UserInfo> {
        Some(UserInfo {
            account_id: "1".into(),
            display_name: "Tester".into(),
        })
    }
    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }
    async fn login(&self, _: &str) -> Result<UserInfo> {
        bail!("not supported")
    }
    async fn logout(&self) -> Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.games.clone()
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.games.iter().find(|g| g.app_name == app_name).cloned()
    }
    async fn extra_info(&self, _: &str) -> Result<ExtraInfo> {
        Ok(ExtraInfo::default())
    }
    async fn install_info(
        &self,
        _: &str,
        _: InstallPlatform,
        _: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        bail!("not supported")
    }
    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(&self, _: &str, _: &InstallRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn update(&self, _: &str, _: &UpdateRequest, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn repair(&self, _: &str, _: OpContext) -> Result<Outcome> {
        bail!("not supported")
    }
    async fn uninstall(&self, _: &str, _: RemoveArgs) -> Result<()> {
        bail!("not supported")
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> Result<()> {
        bail!("not supported")
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> Result<()> {
        bail!("not supported")
    }
    async fn launch(&self, _: &str, _: &LaunchRequest, _: OpContext) -> Result<LaunchPlan> {
        bail!("not supported")
    }
}

/// `IRORI_SNAPSHOT_<name>` as a comma-separated list, or `default`.
fn list(name: &str, default: &str) -> Vec<String> {
    std::env::var(format!("IRORI_SNAPSHOT_{name}"))
        .unwrap_or_else(|_| default.into())
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn window_size() -> (f32, f32) {
    let value = list("SIZE", "1280x800").remove(0);
    value
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .unwrap_or_else(|| panic!("IRORI_SNAPSHOT_SIZE must look like 1280x800, not {value:?}"))
}

/// The route an `irori://` link opens, as the command line reads it.
fn route_of(link: &str) -> Route {
    let cli = Cli::parse([link.to_string()]);
    match (cli.open, cli.route) {
        (Some(id), _) => Route::Game(id),
        (None, Some(route)) => route,
        (None, None) if cli.big_picture => Route::BigPicture,
        (None, None) => panic!("{link:?} opens no screen"),
    }
}

fn file_stem(link: &str, theme: &str, language: &str) -> String {
    let name: String = link
        .trim_start_matches("irori://")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("{name}-{theme}-{language}")
}

fn isolate_paths() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let root = std::env::temp_dir().join(format!("irori-snapshots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        Paths::init(Paths::under(&root));
    });
}

/// Run every part of the app's start that decides what a screen looks like.
fn init_app(backend: &Backend, cx: &mut gpui_kit::App) {
    gpui_kit::init(cx);
    irori_ui::init(backend.clone(), cx);
    irori_ui::i18n::register(strings::CATALOGS);
    irori_ui::hooks::install(stores::hooks(), cx);
    irori_ui::art_picker::install(irori_library::open_art_picker_dialog, cx);
    irori_bigpicture::init(cx);
    irori_library::init(cx);
    irori_manage::init(cx);
    irori_settings::init(cx);
    irori_game::init(cx);
    irori_game::install_hooks(stores::game_hooks(), cx);
}

fn settle(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
    for round in 0..20 {
        // Timers (a focused game's details, the backdrop following the
        // focus) run on the test clock.
        if round == 5 {
            cx.advance_clock(Duration::from_millis(500));
        }
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            let _ = window.draw(cx);
        })
        .expect("window is open");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
#[ignore = "writes screenshots; see the module docs"]
fn snapshot() {
    isolate_paths();
    let out = PathBuf::from(
        std::env::var("IRORI_SNAPSHOT_OUT").unwrap_or_else(|_| "irori-snapshots".into()),
    );
    std::fs::create_dir_all(&out).expect("output folder");
    let (width, height) = window_size();

    let text_system = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(
        text_system,
        Arc::new(gpui_kit::assets::AllAssets),
        gpui_platform::current_headless_renderer,
    );
    cx.allow_parking();
    let systems = std::env::var("IRORI_SNAPSHOT_BP_SYSTEMS").ok();
    if systems.is_some() {
        write_achievements();
    }
    let store: DynStore = MemoryStore::new(systems.is_some());
    let expected = 12
        + if systems.is_some() {
            rom_games().len()
        } else {
            0
        };
    let backend = Backend::start_for_tests(move |_, _| vec![store]).expect("backend starts");
    if systems.is_some() {
        rom_user_data(&backend);
    }
    cx.update(|cx| init_app(&backend, cx));
    let deadline = Instant::now() + Duration::from_secs(10);
    while cx.update(|cx| models(cx).library.read(cx).snapshot.len()) != expected {
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "the library never loaded");
        std::thread::sleep(Duration::from_millis(10));
    }

    for link in list("LINKS", "irori://library") {
        for theme in list("THEMES", "dark") {
            let preference = match theme.as_str() {
                "dark" => ThemePreference::Dark,
                "light" => ThemePreference::Light,
                other => panic!("IRORI_SNAPSHOT_THEMES takes dark or light, not {other:?}"),
            };
            for language in list("LANGS", "en") {
                // Through the settings, as the user would: the shell re-applies
                // the stored preferences whenever the window's appearance changes.
                backend.settings.update_app(|app| {
                    app.ui.theme = preference;
                    app.ui_language = language.clone();
                });
                let wanted = (preference, language.clone());
                let deadline = Instant::now() + Duration::from_secs(5);
                while cx.update(|cx| {
                    let app = &models(cx).settings.read(cx).app;
                    (app.ui.theme, app.ui_language.clone()) != wanted
                }) {
                    cx.run_until_parked();
                    assert!(Instant::now() < deadline, "the settings never changed");
                    std::thread::sleep(Duration::from_millis(10));
                }
                irori_ui::i18n::set_language(&language);
                if let Some(request) = &systems {
                    // `carousel` shows the Systems tab, anything else opens
                    // that system's games in `IRORI_SNAPSHOT_BP_LAYOUT`.
                    let layout = std::env::var("IRORI_SNAPSHOT_BP_LAYOUT").unwrap_or_default();
                    let home = std::env::var("IRORI_SNAPSHOT_BP_HOME").unwrap_or_default();
                    backend.settings.update_app(|app| {
                        app.ui.big_picture_system_layout = layout;
                        app.ui.big_picture_layout = home;
                    });
                    if request != "home" {
                        let system = (request != "carousel").then(|| request.clone());
                        cx.update(|cx| irori_bigpicture::show_systems(system, cx));
                    }
                }
                let route = route_of(&link);
                let (window, _) = cx
                    .update(|cx| {
                        if let Some(tab) = Cli::parse([link.clone()]).stores_tab {
                            irori_manage::request_stores_tab(&tab, cx);
                        }
                        nav::navigator(cx).update(cx, |n, cx| n.replace(route.clone(), cx));
                        let prefs = models(cx).settings.read(cx).app.ui.clone();
                        irori_ui::theme::apply(&prefs, None, cx);
                        let options = WindowOptions {
                            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                                Default::default(),
                                size(px(width), px(height)),
                            ))),
                            window_decorations: Some(WindowDecorations::Client),
                            window_background: irori_ui::glass::window_background(
                                shell::initial_glass(&route, cx),
                            ),
                            focus: false,
                            show: false,
                            ..TitleBar::window_options()
                        };
                        gpui_kit::open_window(options, cx, |window, cx| {
                            cx.new(|cx| AppShell::new(window, cx))
                        })
                    })
                    .expect("window opens");
                settle(&mut cx, window);
                let image = cx.capture_screenshot(window).expect("screenshot");
                let path = out.join(format!("{}.png", file_stem(&link, &theme, &language)));
                image.save(&path).expect("png written");
                println!("{}", path.display());
                cx.update_window(window, |_, window, _| window.remove_window())
                    .expect("window closes");
                cx.run_until_parked();
            }
        }
    }
}
