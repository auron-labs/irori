//! Big Picture's derived data: Home's shelves, the Library tab's filters, the
//! rows of the game page, the quick menu, and install defaults. Pure functions
//! over snapshots so they are tested without a window.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::{App, Hsla, SharedString};
use irori_core::{
    BIG_PICTURE_SCALES, GameId, GameInfo, InstallInfo, InstallPlatform, InstallRequest, Runner,
    StatusKind,
};
use irori_services::{
    CategoryIndex, CategoryRef, LibrarySnapshot, PlayStatus, PowerAction, PowerMode, PowerModes,
    UserData,
};
use irori_ui::i18n::{t, t_args};

use crate::layout::{HomeLayout, SystemListLayout};
use crate::text::store_name;
use crate::theme::ShelfKind;
use irori_core::big_picture_prefs::NavSounds;

/// A shelf of games on Home.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RowKind {
    ContinuePlaying,
    Favourites,
    Installed,
    RecentlyAdded,
    PlanToPlay,
    /// Emulated games of one system (a systems catalog id).
    System(&'static str),
    Playing,
    MostPlayed,
    Forgotten,
    PickOfTheDay,
    /// Games of one store, in the Console layout's filter strip.
    Store(Runner),
    /// Every game; only when no other shelf has any.
    All,
    /// A user collection (manual or smart category), by its id or name.
    Category(CategoryRef, SharedString),
}

impl RowKind {
    /// Whether this shelf is a user-created collection rather than a built-in shelf.
    pub fn is_collection(&self) -> bool {
        matches!(self, RowKind::Category(..))
    }

    /// Icon for the shelf or user collection (honoring custom collection icons).
    pub fn icon(&self, user: &UserData) -> IconName {
        match self {
            RowKind::ContinuePlaying => IconName::Clock,
            RowKind::Installed => IconName::HardDrive,
            RowKind::Favourites => IconName::Heart,
            RowKind::RecentlyAdded => IconName::Sparkles,
            RowKind::PlanToPlay => IconName::Bookmark,
            RowKind::All => IconName::LayoutGrid,
            RowKind::Playing => IconName::Play,
            RowKind::MostPlayed => IconName::Trophy,
            RowKind::Forgotten => IconName::Hourglass,
            RowKind::PickOfTheDay => IconName::Sparkles,
            RowKind::Store(_) => IconName::Store,
            RowKind::System(_) => IconName::Gamepad2,
            RowKind::Category(cat, _) => {
                irori_ui::categories::icon_for(cat, user.category_look(cat).icon.as_deref())
            }
        }
    }

    /// Accent tint of a user collection, resolved legibly for the active theme.
    pub fn colour(&self, user: &UserData, cx: &App) -> Option<Hsla> {
        match self {
            RowKind::Category(cat, _) => {
                irori_ui::categories::colour(user.category_look(cat).colour.as_deref(), cx)
            }
            _ => None,
        }
    }

    /// Translated shelf heading.
    pub fn title(&self) -> SharedString {
        match self {
            RowKind::ContinuePlaying => t("bigpicture.shelf.continue_playing"),
            RowKind::Installed => t("bigpicture.shelf.installed"),
            RowKind::Favourites => t("bigpicture.shelf.favourites"),
            RowKind::RecentlyAdded => t("bigpicture.shelf.recently_added"),
            RowKind::PlanToPlay => t("bigpicture.shelf.plan_to_play"),
            RowKind::All => t("bigpicture.shelf.all"),
            RowKind::Playing => t("bigpicture.shelf.playing"),
            RowKind::MostPlayed => t("bigpicture.shelf.most_played"),
            RowKind::Forgotten => t("bigpicture.shelf.forgotten"),
            RowKind::PickOfTheDay => t("bigpicture.shelf.pick_of_the_day"),
            RowKind::Store(runner) => store_name(*runner),
            RowKind::System(id) => irori_engines::systems::get(id)
                .map_or_else(|| SharedString::new_static(id), |s| s.name.clone().into()),
            RowKind::Category(_, name) => name.clone(),
        }
    }

    /// Stable element id prefix of the row.
    pub fn id(&self) -> SharedString {
        SharedString::new_static(match self {
            RowKind::ContinuePlaying => "continue",
            RowKind::Installed => "installed",
            RowKind::Favourites => "favourites",
            RowKind::RecentlyAdded => "recently-added",
            RowKind::PlanToPlay => "plan-to-play",
            RowKind::All => "all",
            RowKind::Playing => "playing",
            RowKind::MostPlayed => "most-played",
            RowKind::Forgotten => "forgotten",
            RowKind::PickOfTheDay => "pick-of-the-day",
            RowKind::Store(runner) => return format!("store-{}", runner.id()).into(),
            RowKind::System(id) => id,
            RowKind::Category(CategoryRef::Manual(name), _) => {
                return format!("category-{name}").into();
            }
            RowKind::Category(CategoryRef::Smart(id), _) => return format!("smart-{id}").into(),
        })
    }
}

/// One shelf and its games, in display order.
#[derive(Debug, Clone)]
pub struct Row {
    pub kind: RowKind,
    pub games: Vec<Arc<GameInfo>>,
}

fn parse_key(key: &str) -> Option<GameId> {
    let (runner, app) = key.split_once(':')?;
    Some(GameId::new(Runner::from_id(runner)?, app))
}

/// Games on the "Recently added" shelf, and on the others that rank games.
const RECENTLY_ADDED: usize = 24;
/// Days without play after which an installed game counts as forgotten.
const FORGOTTEN_DAYS: i64 = 90;

/// The local day a session started, from its RFC 3339 time.
fn played_on(record: Option<&irori_core::PlaytimeRecord>) -> Option<chrono::NaiveDate> {
    let at = record?.last_played.as_deref()?;
    chrono::DateTime::parse_from_rfc3339(at)
        .ok()
        .map(|t| t.with_timezone(&chrono::Local).date_naive())
}

/// Build Home's shelves of `shelves`, in that order (the systems shelf
/// becomes one per system with emulated games), then a shelf per pinned
/// category of either kind (`index` holds the smart ones' games). Hidden
/// games are left out and empty shelves dropped; "All games" stands in when
/// nothing else has a game, so a new library still shows something to play.
pub fn build_rows(
    library: &LibrarySnapshot,
    user: &UserData,
    max_recent: usize,
    shelves: &[ShelfKind],
    index: &CategoryIndex,
) -> Vec<Row> {
    let today = chrono::Local::now().date_naive();
    build_rows_on(library, user, max_recent, shelves, index, today)
}

/// [`build_rows`] as of `today`, which the forgotten games and the pick of
/// the day depend on.
pub fn build_rows_on(
    library: &LibrarySnapshot,
    user: &UserData,
    max_recent: usize,
    shelves: &[ShelfKind],
    index: &CategoryIndex,
    today: chrono::NaiveDate,
) -> Vec<Row> {
    let visible: Vec<&Arc<GameInfo>> = library
        .games
        .iter()
        .filter(|g| !user.hidden.contains(&g.id().key()))
        .collect();
    let by_key: HashMap<String, &Arc<GameInfo>> =
        visible.iter().map(|g| (g.id().key(), *g)).collect();
    let pick = |keep: &dyn Fn(&GameInfo) -> bool| -> Vec<Arc<GameInfo>> {
        visible
            .iter()
            .filter(|g| keep(g))
            .map(|g| (*g).clone())
            .collect()
    };

    let mut rows = Vec::new();
    for shelf in shelves {
        match shelf {
            ShelfKind::ContinuePlaying => rows.push(Row {
                kind: RowKind::ContinuePlaying,
                games: user
                    .recent_keys()
                    .iter()
                    .filter(|k| parse_key(k).is_some())
                    .filter_map(|k| by_key.get(k.as_str()).map(|g| (*g).clone()))
                    .take(max_recent.max(1))
                    .collect(),
            }),
            ShelfKind::Favourites => rows.push(Row {
                kind: RowKind::Favourites,
                games: pick(&|g| user.favourites.contains(&g.id().key())),
            }),
            ShelfKind::Installed => rows.push(Row {
                kind: RowKind::Installed,
                games: pick(&|g| g.is_installed),
            }),
            ShelfKind::RecentlyAdded => {
                let added = |g: &GameInfo| {
                    g.date_added
                        .clone()
                        .or_else(|| user.first_seen.get(&g.id().key()).cloned())
                };
                let mut games: Vec<Arc<GameInfo>> =
                    pick(&|g| added(g).is_some_and(|d| !d.is_empty()));
                games.sort_by(|a, b| {
                    added(b)
                        .cmp(&added(a))
                        .then_with(|| sort_key(a).cmp(&sort_key(b)))
                });
                games.truncate(RECENTLY_ADDED);
                rows.push(Row {
                    kind: RowKind::RecentlyAdded,
                    games,
                });
            }
            ShelfKind::PlanToPlay => rows.push(Row {
                kind: RowKind::PlanToPlay,
                games: pick(&|g| user.play_status(&g.id().key()) == Some(PlayStatus::PlanToPlay)),
            }),
            ShelfKind::Playing => rows.push(Row {
                kind: RowKind::Playing,
                games: pick(&|g| user.play_status(&g.id().key()) == Some(PlayStatus::Playing)),
            }),
            ShelfKind::MostPlayed => {
                let minutes = |g: &GameInfo| {
                    user.playtime
                        .get(&g.id().key())
                        .map_or(0, |p| p.total_minutes)
                };
                let mut games = pick(&|g| minutes(g) > 0);
                games.sort_by(|a, b| {
                    minutes(b)
                        .cmp(&minutes(a))
                        .then_with(|| sort_key(a).cmp(&sort_key(b)))
                });
                games.truncate(RECENTLY_ADDED);
                rows.push(Row {
                    kind: RowKind::MostPlayed,
                    games,
                });
            }
            ShelfKind::Forgotten => {
                let last = |g: &GameInfo| played_on(user.playtime.get(&g.id().key()));
                let cutoff = today - chrono::Duration::days(FORGOTTEN_DAYS);
                let mut games = pick(&|g| g.is_installed && last(g).is_none_or(|d| d < cutoff));
                // Never played first, then the longest untouched.
                games.sort_by(|a, b| {
                    last(a)
                        .cmp(&last(b))
                        .then_with(|| sort_key(a).cmp(&sort_key(b)))
                });
                games.truncate(RECENTLY_ADDED);
                rows.push(Row {
                    kind: RowKind::Forgotten,
                    games,
                });
            }
            ShelfKind::PickOfTheDay => {
                let mut games = pick(&|g| {
                    g.is_installed
                        && !matches!(
                            user.play_status(&g.id().key()),
                            Some(PlayStatus::Beaten | PlayStatus::Abandoned)
                        )
                });
                games.sort_by_key(|g| g.id().key());
                // The same game all day, another the next: a day's number
                // spread over the list.
                let day = u64::from(chrono::Datelike::num_days_from_ce(&today).unsigned_abs());
                let games = match games.len() {
                    0 => Vec::new(),
                    len => {
                        let ix = (day.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) % len as u64;
                        vec![games.swap_remove(ix as usize)]
                    }
                };
                rows.push(Row {
                    kind: RowKind::PickOfTheDay,
                    games,
                });
            }
            ShelfKind::Stores => {
                let mut runners: Vec<Runner> = visible.iter().map(|g| g.id().runner).collect();
                runners.sort_by_key(|r| store_name(*r));
                runners.dedup();
                for runner in runners {
                    rows.push(Row {
                        kind: RowKind::Store(runner),
                        games: pick(&|g| g.id().runner == runner),
                    });
                }
            }
            ShelfKind::Systems => {
                for system in irori_engines::systems::all() {
                    let id = system.id.as_str();
                    rows.push(Row {
                        kind: RowKind::System(id),
                        games: pick(&|g| g.system.as_deref() == Some(id)),
                    });
                }
            }
        }
    }
    // User collections (manual and smart, pinned first then alphabetical)
    // follow the theme's built-in shelves; empty ones are dropped below.
    for (category, name) in user.categories_in_order() {
        rows.push(Row {
            games: irori_ui::categories::games_in(&category, library, user, index),
            kind: RowKind::Category(category, name.into()),
        });
    }
    rows.retain(|r| !r.games.is_empty());
    if rows.is_empty() && !visible.is_empty() {
        rows.push(Row {
            kind: RowKind::All,
            games: pick(&|_| true),
        });
    }
    rows
}

/// The rows of the Console layout's filter strip: recent games, favourites,
/// each store that has games, then each system that has. Hidden games are
/// left out, and empty rows with them.
pub fn build_filter_rows(
    library: &LibrarySnapshot,
    user: &UserData,
    max_recent: usize,
) -> Vec<Row> {
    let visible: Vec<&Arc<GameInfo>> = library
        .games
        .iter()
        .filter(|g| !user.hidden.contains(&g.id().key()))
        .collect();
    let by_key: HashMap<String, &Arc<GameInfo>> =
        visible.iter().map(|g| (g.id().key(), *g)).collect();
    let pick = |keep: &dyn Fn(&GameInfo) -> bool| -> Vec<Arc<GameInfo>> {
        visible
            .iter()
            .filter(|g| keep(g))
            .map(|g| (*g).clone())
            .collect()
    };
    let mut rows = vec![
        Row {
            kind: RowKind::ContinuePlaying,
            games: user
                .recent_keys()
                .iter()
                .filter_map(|k| by_key.get(k.as_str()).map(|g| (*g).clone()))
                .take(max_recent.max(1))
                .collect(),
        },
        Row {
            kind: RowKind::Favourites,
            games: pick(&|g| user.favourites.contains(&g.id().key())),
        },
    ];
    for runner in Runner::ALL {
        if matches!(runner, Runner::Emulation | Runner::Sideload) {
            continue;
        }
        rows.push(Row {
            kind: RowKind::Store(runner),
            games: pick(&|g| g.runner() == runner),
        });
    }
    for system in irori_engines::systems::all() {
        let id = system.id.as_str();
        rows.push(Row {
            kind: RowKind::System(id),
            games: pick(&|g| g.system.as_deref() == Some(id)),
        });
    }
    rows.retain(|r| !r.games.is_empty());
    if rows.is_empty() && !visible.is_empty() {
        rows.push(Row {
            kind: RowKind::All,
            games: pick(&|_| true),
        });
    }
    rows
}

impl RowKind {
    /// Which group of the filter strip the row sits in: recent and
    /// favourites, stores, systems.
    pub fn strip_group(&self) -> u8 {
        match self {
            RowKind::Store(_) => 1,
            RowKind::System(_) => 2,
            _ => 0,
        }
    }

    /// The row's name in the filter strip.
    pub fn strip_label(&self) -> SharedString {
        match self {
            RowKind::ContinuePlaying => t("bigpicture.console.recent"),
            RowKind::System(id) => irori_engines::systems::get(id)
                .map_or_else(|| SharedString::new_static(id), |s| s.short.clone().into()),
            other => other.title(),
        }
    }
}

// ---- Library tab --------------------------------------------------------

/// Which games the Library tab lists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Show {
    #[default]
    All,
    Favourites,
    Store(Runner),
    /// Games the user hid, so they can be found and shown again.
    Hidden,
}

impl Show {
    pub fn label(self) -> SharedString {
        match self {
            Show::All => t("bigpicture.show.all"),
            Show::Favourites => t("bigpicture.show.favourites"),
            Show::Store(runner) => store_name(runner),
            Show::Hidden => t("bigpicture.show.hidden"),
        }
    }
}

/// The Library tab's order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Sort {
    #[default]
    Title,
    RecentlyPlayed,
    MostPlayed,
    RecentlyAdded,
}

impl Sort {
    pub const ALL: [Sort; 4] = [
        Sort::Title,
        Sort::RecentlyPlayed,
        Sort::MostPlayed,
        Sort::RecentlyAdded,
    ];

    pub fn label(self) -> SharedString {
        t(match self {
            Sort::Title => "bigpicture.sort.title",
            Sort::RecentlyPlayed => "bigpicture.sort.recent",
            Sort::MostPlayed => "bigpicture.sort.most_played",
            Sort::RecentlyAdded => "bigpicture.sort.added",
        })
    }
}

/// The Library tab's install filter. Play statuses join it once the library
/// records them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum StatusFilter {
    #[default]
    Any,
    Installed,
    NotInstalled,
}

impl StatusFilter {
    pub const ALL: [StatusFilter; 3] = [
        StatusFilter::Any,
        StatusFilter::Installed,
        StatusFilter::NotInstalled,
    ];

    pub fn label(self) -> SharedString {
        t(match self {
            StatusFilter::Any => "bigpicture.status_filter.any",
            StatusFilter::Installed => "bigpicture.status_filter.installed",
            StatusFilter::NotInstalled => "bigpicture.status_filter.not_installed",
        })
    }

    fn keeps(self, game: &GameInfo) -> bool {
        match self {
            StatusFilter::Any => true,
            StatusFilter::Installed => game.is_installed,
            StatusFilter::NotInstalled => !game.is_installed,
        }
    }
}

/// The Library tab's filter chips, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chip {
    Show,
    Sort,
    Status,
    System,
    Search,
}

impl Chip {
    pub const ALL: [Chip; 5] = [
        Chip::Show,
        Chip::Sort,
        Chip::Status,
        Chip::System,
        Chip::Search,
    ];

    /// The chips shown for `options`: System only when a game has one.
    pub fn shown(options: &ChipOptions) -> Vec<Chip> {
        Chip::ALL
            .into_iter()
            .filter(|c| *c != Chip::System || !options.systems.is_empty())
            .collect()
    }

    pub fn label(self) -> SharedString {
        t(match self {
            Chip::Show => "bigpicture.chip.show",
            Chip::Sort => "bigpicture.chip.sort",
            Chip::Status => "bigpicture.chip.install",
            Chip::System => "bigpicture.chip.system",
            Chip::Search => "bigpicture.chip.search",
        })
    }

    pub fn icon(self) -> IconName {
        match self {
            Chip::Show => IconName::ListFilter,
            Chip::Sort => IconName::ArrowDownUp,
            Chip::Status => IconName::Download,
            Chip::System => IconName::Gamepad2,
            Chip::Search => IconName::Search,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Chip::Show => "bp-chip-show",
            Chip::Sort => "bp-chip-sort",
            Chip::Status => "bp-chip-status",
            Chip::System => "bp-chip-system",
            Chip::Search => "bp-chip-search",
        }
    }
}

/// Everything the Library tab filters and sorts by.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct LibraryFilter {
    pub show: Show,
    pub sort: Sort,
    pub status: StatusFilter,
    /// Only the games of this category, of either kind (the Systems tab's
    /// category sources; the Library tab offers no category chip).
    pub category: Option<CategoryRef>,
    /// Only the games of this system (`snes`, `psx`, …).
    pub system: Option<String>,
    pub query: String,
}

/// What the Library tab's chips offer for this library.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChipOptions {
    pub show: Vec<Show>,
    pub systems: Vec<String>,
}

pub fn chip_options(library: &LibrarySnapshot, user: &UserData) -> ChipOptions {
    ChipOptions {
        show: show_options(library, user),
        systems: system_options(library, user),
    }
}

/// The systems of the library's games, in the catalog's order. Hidden
/// games count only while they aren't locked behind the PIN.
pub fn system_options(library: &LibrarySnapshot, user: &UserData) -> Vec<String> {
    let present: HashSet<&str> = library
        .games
        .iter()
        .filter(|g| !library.hidden_locked || !user.hidden.contains(&g.id().key()))
        .filter_map(|g| g.system.as_deref())
        .collect();
    irori_engines::systems::all()
        .iter()
        .filter(|s| present.contains(s.id.as_str()))
        .map(|s| s.id.clone())
        .collect()
}

/// The system after `current` in `systems`, then none ("Any") again.
pub fn next_system(systems: &[String], current: Option<&str>) -> Option<String> {
    match current.and_then(|c| systems.iter().position(|s| s == c)) {
        None => systems.first().cloned(),
        Some(ix) => systems.get(ix + 1).cloned(),
    }
}

/// What the Show chip offers for this library: every game, favourites, each
/// store when there are several, and hidden games when there are any.
pub fn show_options(library: &LibrarySnapshot, user: &UserData) -> Vec<Show> {
    let mut out = vec![Show::All, Show::Favourites];
    let stores: Vec<Runner> = Runner::ALL
        .into_iter()
        .filter(|r| library.games.iter().any(|g| g.runner() == *r))
        .collect();
    if stores.len() > 1 {
        out.extend(stores.into_iter().map(Show::Store));
    }
    // Hidden games behind the PIN aren't offered (they unlock on the desktop).
    if !library.hidden_locked
        && library
            .games
            .iter()
            .any(|g| user.hidden.contains(&g.id().key()))
    {
        out.push(Show::Hidden);
    }
    out
}

/// The option after `current` in `options`, wrapping to the first.
pub fn cycle<T: PartialEq + Copy>(options: &[T], current: T) -> T {
    let next = options
        .iter()
        .position(|o| *o == current)
        .map_or(0, |i| (i + 1) % options.len().max(1));
    options.get(next).copied().unwrap_or(current)
}

/// Filter a single Home shelf or collection by a case-insensitive multi-word
/// query (matching the same title logic as [`library_games`]).
pub fn filter_row_games(games: &[Arc<GameInfo>], query: &str) -> Vec<Arc<GameInfo>> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return games.to_vec();
    }
    games
        .iter()
        .filter(|g| {
            let title = g.title.to_lowercase();
            words.iter().all(|w| title.contains(w.as_str()))
        })
        .cloned()
        .collect()
}

/// The Library tab's games for `filter`. Hidden games appear only under
/// [`Show::Hidden`]. The search matches every word of the query anywhere in
/// the title, ignoring case.
pub fn library_games(
    library: &LibrarySnapshot,
    user: &UserData,
    filter: &LibraryFilter,
    index: &CategoryIndex,
) -> Vec<Arc<GameInfo>> {
    let words: Vec<String> = filter
        .query
        .split_whitespace()
        .map(str::to_lowercase)
        .collect();
    let mut games: Vec<Arc<GameInfo>> = library
        .games
        .iter()
        .filter(|g| {
            let key = g.id().key();
            let hidden = user.hidden.contains(&key);
            let shown = match filter.show {
                Show::All => !hidden,
                Show::Favourites => !hidden && user.favourites.contains(&key),
                Show::Store(runner) => !hidden && g.runner() == runner,
                Show::Hidden => hidden && !library.hidden_locked,
            };
            shown
                && filter.status.keeps(g)
                && filter
                    .category
                    .as_ref()
                    .is_none_or(|c| irori_ui::categories::in_entry(c, g, library, user, index))
                && filter
                    .system
                    .as_deref()
                    .is_none_or(|s| g.system.as_deref() == Some(s))
                && {
                    let title = g.title.to_lowercase();
                    words.iter().all(|w| title.contains(w.as_str()))
                }
        })
        .cloned()
        .collect();
    let played = |g: &GameInfo| user.playtime.get(&g.id().key());
    let by_title = |a: &Arc<GameInfo>, b: &Arc<GameInfo>| sort_key(a).cmp(&sort_key(b));
    match filter.sort {
        Sort::Title => games.sort_by(by_title),
        Sort::RecentlyPlayed => games.sort_by(|a, b| {
            let last = |g: &GameInfo| played(g).and_then(|p| p.last_played.clone());
            last(b).cmp(&last(a)).then_with(|| by_title(a, b))
        }),
        Sort::MostPlayed => games.sort_by_key(|g| {
            (
                Reverse(played(g).map_or(0, |p| p.total_minutes)),
                sort_key(g),
            )
        }),
        Sort::RecentlyAdded => games.sort_by(|a, b| {
            let added = |g: &GameInfo| {
                g.date_added
                    .clone()
                    .or_else(|| user.first_seen.get(&g.id().key()).cloned())
            };
            added(b).cmp(&added(a)).then_with(|| by_title(a, b))
        }),
    }
    games
}

pub(crate) fn sort_key(game: &GameInfo) -> String {
    if game.sort_title.is_empty() {
        game.title.to_lowercase()
    } else {
        game.sort_title.to_lowercase()
    }
}

// ---- game page ----------------------------------------------------------

/// What the game page needs to know about a game's current state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GameState {
    pub installed: bool,
    pub installable: bool,
    pub playing: bool,
    /// Current operation, if any (installing, launching, verifying…).
    pub busy: Option<StatusKind>,
    /// Queued or downloading in the download queue.
    pub in_queue: bool,
    pub has_update: bool,
    pub favourite: bool,
    pub hidden: bool,
    /// Another launcher (Steam) installs and removes it.
    pub external: bool,
    /// A copy of the game streams in the cloud.
    pub cloud: bool,
    /// Some copy of the game, this one included, is installed or can be
    /// installed here.
    pub local_copy: bool,
    /// Irori may not use the network now.
    pub offline: bool,
}

/// A command that runs through the backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameAction {
    Play,
    /// Play with verbose Wine/Proton logs for this session, showing the log.
    PlayWithLog,
    Stop,
    /// Bring the running game's window to the front.
    BackToGame,
    /// Stop the launch being prepared; the game doesn't start.
    CancelLaunch,
    Install,
    /// Open the game's cloud stream in the browser.
    PlayInCloud,
    CancelDownload,
    Update,
    Uninstall,
}

impl GameAction {
    /// Translated label.
    pub fn label(self) -> SharedString {
        t(match self {
            GameAction::Play => "bigpicture.action.play",
            GameAction::PlayWithLog => "bigpicture.action.play_with_log",
            GameAction::Stop => "bigpicture.action.stop",
            GameAction::BackToGame => "bigpicture.action.back_to_game",
            GameAction::CancelLaunch => "bigpicture.action.cancel_launch",
            GameAction::Install => "bigpicture.action.install",
            GameAction::PlayInCloud => "bigpicture.action.play_in_cloud",
            GameAction::CancelDownload => "bigpicture.action.cancel_download",
            GameAction::Update => "bigpicture.action.update",
            GameAction::Uninstall => "bigpicture.action.uninstall",
        })
    }

    pub fn icon(self) -> IconName {
        match self {
            GameAction::Play => IconName::Play,
            GameAction::PlayWithLog => IconName::ScrollText,
            GameAction::Stop => IconName::CircleStop,
            GameAction::BackToGame => IconName::AppWindow,
            GameAction::CancelLaunch => IconName::X,
            GameAction::Install => IconName::Download,
            GameAction::PlayInCloud => IconName::ExternalLink,
            GameAction::CancelDownload => IconName::X,
            GameAction::Update => IconName::CircleArrowUp,
            GameAction::Uninstall => IconName::Trash,
        }
    }
}

/// The game's main command: Stop while it runs, Cancel launch while its
/// launch is prepared, else Play, Cancel download while it downloads, else
/// Play in the cloud when it streams and no copy runs here, else Install.
pub fn main_action(state: GameState) -> GameAction {
    if state.playing {
        GameAction::Stop
    } else if state.busy == Some(StatusKind::Launching) {
        GameAction::CancelLaunch
    } else if state.installed {
        GameAction::Play
    } else if state.in_queue {
        GameAction::CancelDownload
    } else if state.cloud && !state.local_copy && state.busy.is_none() {
        GameAction::PlayInCloud
    } else {
        GameAction::Install
    }
}

/// A row of the game page's action list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageRow {
    Action(GameAction),
    /// Start from the save state at this place in the list, newest first.
    Continue(usize),
    /// ‹ Windows › — the platform Install picks, for games with several.
    Platform,
    /// 1-click Mods toggle (`On`/`Off`) or profile cycler (`‹ Profile ›` / `Off`),
    /// expandable with Confirm to toggle individual mods inline.
    Mods,
    /// Individual installed mod sub-row (index into `PageExtras::mods.items`)
    /// shown directly under `Mods` when expanded.
    ModItem(usize),
    Favourite,
    Settings,
    /// Show the game's log beside the rows, in place of its details.
    Log,
    /// Under Show log while the log shows: only its errors and warnings.
    LogErrors,
    /// Under Show log while the log shows: keep the lines with some text.
    LogFilter,
    Hidden,
}

impl PageRow {
    /// Stable element id.
    pub fn id(self) -> SharedString {
        match self {
            PageRow::Action(GameAction::Play) => SharedString::new_static("bp-row-play"),
            PageRow::Action(GameAction::PlayWithLog) => {
                SharedString::new_static("bp-row-play-with-log")
            }
            PageRow::Action(GameAction::Stop) => SharedString::new_static("bp-row-stop"),
            PageRow::Action(GameAction::BackToGame) => {
                SharedString::new_static("bp-row-back-to-game")
            }
            PageRow::Action(GameAction::CancelLaunch) => {
                SharedString::new_static("bp-row-cancel-launch")
            }
            PageRow::Action(GameAction::Install) => SharedString::new_static("bp-row-install"),
            PageRow::Action(GameAction::PlayInCloud) => {
                SharedString::new_static("bp-row-play-in-cloud")
            }
            PageRow::Action(GameAction::CancelDownload) => {
                SharedString::new_static("bp-row-cancel-download")
            }
            PageRow::Action(GameAction::Update) => SharedString::new_static("bp-row-update"),
            PageRow::Action(GameAction::Uninstall) => SharedString::new_static("bp-row-uninstall"),
            PageRow::Continue(_) => SharedString::new_static("bp-row-continue"),
            PageRow::Platform => SharedString::new_static("bp-row-platform"),
            PageRow::Mods => SharedString::new_static("bp-row-mods"),
            PageRow::ModItem(ix) => SharedString::from(format!("bp-row-mod-{ix}")),
            PageRow::Favourite => SharedString::new_static("bp-row-favourite"),
            PageRow::Settings => SharedString::new_static("bp-row-settings"),
            PageRow::Log => SharedString::new_static("bp-row-log"),
            PageRow::LogErrors => SharedString::new_static("bp-row-log-errors"),
            PageRow::LogFilter => SharedString::new_static("bp-row-log-filter"),
            PageRow::Hidden => SharedString::new_static("bp-row-hidden"),
        }
    }

    /// Whether the row starts the "Manage" group.
    pub fn starts_manage(self) -> bool {
        matches!(
            self,
            PageRow::Action(GameAction::Uninstall) | PageRow::Hidden
        )
    }

    /// Whether Left and Right change the row's value.
    pub fn has_value(self) -> bool {
        matches!(
            self,
            PageRow::Platform
                | PageRow::Mods
                | PageRow::ModItem(_)
                | PageRow::Favourite
                | PageRow::Log
                | PageRow::LogErrors
                | PageRow::Hidden
        )
    }
}

/// Info tabs shown beside the game page's action list, switched with the
/// shoulder buttons (`LB`/`RB`) when the game log isn't showing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum PagePaneTab {
    #[default]
    Overview,
    Achievements,
    Compatibility,
    Details,
}

impl PagePaneTab {
    pub const ALL: [PagePaneTab; 4] = [
        PagePaneTab::Overview,
        PagePaneTab::Achievements,
        PagePaneTab::Compatibility,
        PagePaneTab::Details,
    ];

    pub fn label(self) -> SharedString {
        t(match self {
            PagePaneTab::Overview => "bigpicture.page.tab.overview",
            PagePaneTab::Achievements => "bigpicture.page.tab.achievements",
            PagePaneTab::Compatibility => "bigpicture.page.tab.compatibility",
            PagePaneTab::Details => "bigpicture.page.tab.details",
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            PagePaneTab::Overview => "bp-pane-overview",
            PagePaneTab::Achievements => "bp-pane-achievements",
            PagePaneTab::Compatibility => "bp-pane-compatibility",
            PagePaneTab::Details => "bp-pane-details",
        }
    }

    /// Move `step` tabs forward (`1`) or back (`-1`), wrapping around [`Self::ALL`].
    pub fn step(self, step: isize) -> Self {
        let len = Self::ALL.len() as isize;
        let ix = Self::ALL.iter().position(|t| *t == self).unwrap_or(0) as isize;
        let next = (ix + step).rem_euclid(len) as usize;
        Self::ALL.get(next).copied().unwrap_or(Self::Overview)
    }
}

/// The game page's rows: the main command (with Play, Play with logs),
/// Update and Cancel download when they apply, the install platform,
/// Favourite, Game settings, Show log (for installed games, which have run
/// or can) with the log's filters under it while `log_shown`, then the
/// "Manage" group (Uninstall, Hidden). An installed game with mods gets a
/// 1-click Mods toggle before Favourite, with inline per-mod sub-rows while
/// `mods_expanded`. `platforms` is how many platforms the game installs for;
/// `states` how many save states Continue lists (one row each, under Play).
pub fn page_rows(
    state: GameState,
    platforms: usize,
    states: usize,
    log_shown: bool,
    mods_count: usize,
    mods_expanded: bool,
) -> Vec<PageRow> {
    let main = main_action(state);
    let mut out = vec![PageRow::Action(main)];
    if state.playing {
        out.push(PageRow::Action(GameAction::BackToGame));
    }
    if main == GameAction::Play {
        out.push(PageRow::Action(GameAction::PlayWithLog));
        out.extend((0..states).map(PageRow::Continue));
    }
    if state.installed && !state.playing && state.has_update && !state.in_queue {
        out.push(PageRow::Action(GameAction::Update));
    }
    if state.in_queue && main != GameAction::CancelDownload {
        out.push(PageRow::Action(GameAction::CancelDownload));
    }
    if main == GameAction::Install && platforms > 1 {
        out.push(PageRow::Platform);
    }
    if mods_count > 0 && state.installed && !state.playing {
        out.push(PageRow::Mods);
        if mods_expanded {
            out.extend((0..mods_count).map(PageRow::ModItem));
        }
    }
    out.extend([PageRow::Favourite, PageRow::Settings]);
    if state.installed || state.playing {
        out.push(PageRow::Log);
        if log_shown {
            out.extend([PageRow::LogErrors, PageRow::LogFilter]);
        }
    }
    if state.installed && !state.playing && !state.external {
        out.push(PageRow::Action(GameAction::Uninstall));
    }
    out.push(PageRow::Hidden);
    out
}

/// Whether `action` can run now, and if not, why (translated).
pub fn disabled_reason(action: GameAction, state: GameState) -> Option<SharedString> {
    let busy = state
        .busy
        .filter(|k| *k != StatusKind::Queued && *k != StatusKind::Playing);
    match action {
        GameAction::Play | GameAction::PlayWithLog | GameAction::Update | GameAction::Uninstall
            if busy.is_some() =>
        {
            Some(t("bigpicture.action.busy"))
        }
        GameAction::Install if !state.installable => Some(t("bigpicture.action.not_installable")),
        GameAction::PlayInCloud if state.offline => Some(t("bigpicture.action.offline")),
        _ => None,
    }
}

// ---- covers -------------------------------------------------------------

/// Whether a click acts: a click on a cover opens its game page at once,
/// so the second click of a double click lands on the page that opened and
/// must not run the row under the pointer (Play, Uninstall).
pub fn click_acts(click_count: usize) -> bool {
    click_count <= 1
}

/// The command a cover runs without opening the game's page (its button
/// under the mouse, and Alt): Play or Install when it can run now. Anything
/// else (Stop, a download, a busy game) is left to the page.
pub fn cover_action(state: GameState) -> Option<GameAction> {
    let main = main_action(state);
    (matches!(main, GameAction::Play | GameAction::Install)
        && disabled_reason(main, state).is_none())
    .then_some(main)
}

/// Platforms the game installs for, in the order the platform row cycles.
pub fn install_platforms(game: &GameInfo) -> Vec<InstallPlatform> {
    game.platforms
        .iter()
        .copied()
        .filter(|p| *p != InstallPlatform::Browser)
        .collect()
}

// ---- quick menu ---------------------------------------------------------

/// Entries of the quick menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItem {
    /// Opens the sources whose games may be missing; listed only while there
    /// are some.
    Sources,
    PauseDownloads,
    ResumeDownloads,
    /// Switches the sound output (Left and Right too); its label names the
    /// output in use, which the view knows.
    SoundOutput,
    /// Cycles Big Picture's interface size; carries the current percent.
    InterfaceSize(u32),
    /// Cycles Home's layout; carries the current one.
    Layout(HomeLayout),
    /// Cycles the layout of a system's games; carries the current one.
    SystemLayout(SystemListLayout),
    /// Cycles the navigation sounds; carries the current choice.
    Sounds(NavSounds),
    /// Switches Irori's screenshots between PNG and WebP; carries whether
    /// they are PNG now.
    ScreenshotsPng(bool),
    /// Opens the theme editor.
    Themes,
    ToggleFullscreen,
    /// Leave Big Picture and open the "Set up emulation" guide.
    SetUpEmulation,
    ExitBigPicture,
    QuitIrori,
    /// Powers off, restarts, sleeps or logs out, after asking.
    Power(PowerAction),
    /// Opens the power mode chooser; carries the mode in use, when known.
    PowerMode(Option<PowerMode>),
}

impl MenuItem {
    /// Translated entry label.
    pub fn label(self) -> SharedString {
        if let MenuItem::InterfaceSize(percent) = self {
            return t_args(
                "bigpicture.menu.interface_size",
                &[("percent", percent.to_string().as_str())],
            );
        }
        if let MenuItem::Sounds(sounds) = self {
            return t_args(
                "bigpicture.menu.sounds",
                &[("sounds", sounds_label(sounds).as_str())],
            );
        }
        if let MenuItem::ScreenshotsPng(png) = self {
            return t_args(
                "bigpicture.menu.screenshots",
                &[("format", if png { "PNG" } else { "WebP" })],
            );
        }
        if let MenuItem::Layout(layout) = self {
            return t_args(
                "bigpicture.menu.layout",
                &[("layout", layout.label().as_str())],
            );
        }
        if let MenuItem::SystemLayout(layout) = self {
            return t_args(
                "bigpicture.menu.system_layout",
                &[("layout", layout.label().as_str())],
            );
        }
        if let MenuItem::PowerMode(Some(mode)) = self {
            return t_args(
                "bigpicture.menu.power_mode",
                &[("mode", power_mode_label(mode).as_str())],
            );
        }
        t(match self {
            MenuItem::InterfaceSize(_)
            | MenuItem::Layout(_)
            | MenuItem::SystemLayout(_)
            | MenuItem::Sounds(_)
            | MenuItem::ScreenshotsPng(_) => {
                unreachable!("handled above")
            }
            MenuItem::Themes => "bigpicture.menu.themes",
            MenuItem::Sources => "bigpicture.sources.title",
            MenuItem::PowerMode(_) => "bigpicture.menu.power_mode_choose",
            MenuItem::SoundOutput => "bigpicture.overlay.output",
            MenuItem::PauseDownloads => "bigpicture.menu.pause_downloads",
            MenuItem::ResumeDownloads => "bigpicture.menu.resume_downloads",
            MenuItem::ToggleFullscreen => "bigpicture.menu.toggle_fullscreen",
            MenuItem::SetUpEmulation => "bigpicture.menu.set_up_emulation",
            MenuItem::ExitBigPicture => "bigpicture.exit",
            MenuItem::QuitIrori => "bigpicture.menu.quit",
            MenuItem::Power(action) => power_label(action),
        })
    }

    pub fn icon(self) -> IconName {
        match self {
            MenuItem::Sources => IconName::TriangleAlert,
            MenuItem::PauseDownloads => IconName::CircleStop,
            MenuItem::ResumeDownloads => IconName::Play,
            MenuItem::SoundOutput => IconName::Volume2,
            MenuItem::PowerMode(_) => IconName::Gauge,
            MenuItem::InterfaceSize(_) => IconName::ZoomIn,
            MenuItem::Layout(_) => IconName::LayoutDashboard,
            MenuItem::SystemLayout(layout) => layout.icon(),
            MenuItem::Sounds(_) => IconName::Music,
            MenuItem::ScreenshotsPng(_) => IconName::Image,
            MenuItem::Themes => IconName::Palette,
            MenuItem::ToggleFullscreen => IconName::Maximize,
            MenuItem::SetUpEmulation => IconName::Joystick,
            MenuItem::ExitBigPicture => IconName::LogOut,
            MenuItem::QuitIrori => IconName::Power,
            MenuItem::Power(PowerAction::PowerOff) => IconName::PowerOff,
            MenuItem::Power(PowerAction::Restart) => IconName::RotateCcw,
            MenuItem::Power(PowerAction::Sleep) => IconName::Moon,
            MenuItem::Power(PowerAction::LogOut) => IconName::DoorOpen,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            MenuItem::Sources => "bp-menu-sources",
            MenuItem::PauseDownloads => "bp-menu-pause",
            MenuItem::ResumeDownloads => "bp-menu-resume",
            MenuItem::SoundOutput => "bp-menu-sound-output",
            MenuItem::PowerMode(_) => "bp-menu-power-mode",
            MenuItem::InterfaceSize(_) => "bp-menu-size",
            MenuItem::Layout(_) => "bp-menu-layout",
            MenuItem::SystemLayout(_) => "bp-menu-system-layout",
            MenuItem::Sounds(_) => "bp-menu-sounds",
            MenuItem::ScreenshotsPng(_) => "bp-menu-screenshots",
            MenuItem::Themes => "bp-menu-themes",
            MenuItem::ToggleFullscreen => "bp-menu-fullscreen",
            MenuItem::SetUpEmulation => "bp-menu-emulation",
            MenuItem::ExitBigPicture => "bp-menu-exit",
            MenuItem::QuitIrori => "bp-menu-quit",
            MenuItem::Power(PowerAction::PowerOff) => "bp-menu-power-off",
            MenuItem::Power(PowerAction::Restart) => "bp-menu-restart",
            MenuItem::Power(PowerAction::Sleep) => "bp-menu-sleep",
            MenuItem::Power(PowerAction::LogOut) => "bp-menu-log-out",
        }
    }
}

/// The catalog key naming a power action, on its menu entry and its
/// confirmation's button.
pub fn power_label(action: PowerAction) -> &'static str {
    match action {
        PowerAction::PowerOff => "bigpicture.menu.power_off",
        PowerAction::Restart => "bigpicture.menu.restart",
        PowerAction::Sleep => "bigpicture.menu.sleep",
        PowerAction::LogOut => "bigpicture.menu.log_out",
    }
}

/// The name of a power mode, in the quick menu and its chooser.
pub fn power_mode_label(mode: PowerMode) -> SharedString {
    t(match mode {
        PowerMode::PowerSaver => "bigpicture.power_mode.power_saver",
        PowerMode::Balanced => "bigpicture.power_mode.balanced",
        PowerMode::Performance => "bigpicture.power_mode.performance",
    })
}

/// The name of a navigation sounds choice.
pub fn sounds_label(sounds: NavSounds) -> SharedString {
    t(match sounds {
        NavSounds::Off => "bigpicture.sounds.off",
        NavSounds::Soft => "bigpicture.sounds.soft",
        NavSounds::Classic => "bigpicture.sounds.classic",
    })
}

/// The navigation sounds after `current`: off, soft, classic, off.
pub fn next_sounds(current: NavSounds) -> NavSounds {
    match current {
        NavSounds::Off => NavSounds::Soft,
        NavSounds::Soft => NavSounds::Classic,
        NavSounds::Classic => NavSounds::Off,
    }
}

/// Quick menu entries given the download queue state, the interface size
/// in percent, Home and Systems layouts, navigation sounds and whether
/// screenshots are PNG.
///
/// Sounds and screenshot format share a tuple, as do power modes and power
/// actions, to stay within clippy's argument limit. The power mode entry appears only when the
/// system offers modes, after Sound output; the power actions the system
/// allows come last, after leaving Big Picture and quitting Irori.
pub fn menu_items(
    has_downloads: bool,
    paused: bool,
    scale: u32,
    layout: HomeLayout,
    system_layout: SystemListLayout,
    (sounds, screenshots_png): (NavSounds, bool),
    (power_modes, power): (Option<&PowerModes>, &[PowerAction]),
) -> Vec<MenuItem> {
    let mut out = Vec::with_capacity(12 + power.len());
    if has_downloads {
        out.push(if paused {
            MenuItem::ResumeDownloads
        } else {
            MenuItem::PauseDownloads
        });
    }
    out.extend([
        MenuItem::InterfaceSize(scale),
        MenuItem::Layout(layout),
        MenuItem::SystemLayout(system_layout),
        MenuItem::Themes,
        MenuItem::Sounds(sounds),
        MenuItem::ScreenshotsPng(screenshots_png),
        MenuItem::ToggleFullscreen,
        MenuItem::SoundOutput,
    ]);
    out.extend(power_modes.map(|modes| MenuItem::PowerMode(modes.active)));
    out.extend([
        MenuItem::SetUpEmulation,
        MenuItem::ExitBigPicture,
        MenuItem::QuitIrori,
    ]);
    out.extend(power.iter().copied().map(MenuItem::Power));
    out
}

/// The interface size after `current` in [`BIG_PICTURE_SCALES`], wrapping
/// back to the smallest.
pub fn next_scale(current: u32) -> u32 {
    BIG_PICTURE_SCALES
        .iter()
        .copied()
        .find(|s| *s > current)
        .unwrap_or(BIG_PICTURE_SCALES[0])
}

/// Platform to install when the user picks no options (see
/// [`GameInfo::default_platform`]).
pub fn default_platform(game: &GameInfo) -> InstallPlatform {
    game.default_platform()
}

/// Install request with default options (see
/// [`InstallRequest::with_defaults`]).
pub fn default_install_request(
    info: &InstallInfo,
    install_dir: &Path,
    platform: InstallPlatform,
) -> InstallRequest {
    InstallRequest::with_defaults(info, install_dir, platform)
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::{PlaytimeRecord, SdlOption};

    fn game(runner: Runner, app: &str, installed: bool) -> Arc<GameInfo> {
        Arc::new(
            GameInfo {
                runner: Some(runner),
                app_name: app.into(),
                title: app.to_uppercase(),
                is_installed: installed,
                installable: true,
                ..Default::default()
            }
            .finalize(),
        )
    }

    fn kinds(rows: &[Row]) -> Vec<RowKind> {
        rows.iter().map(|r| r.kind.clone()).collect()
    }

    /// A library of `games` (with no copies), a user who smart-categorised
    /// the installed ones and manually put "b" in "Later", and its index.
    fn categorised(games: Vec<Arc<GameInfo>>) -> (LibrarySnapshot, UserData, CategoryIndex) {
        let lib = LibrarySnapshot::new(
            1,
            irori_services::copies::Grouped {
                entries: games,
                ..Default::default()
            },
            HashMap::new(),
        );
        let mut user = UserData::default();
        user.categories
            .insert("Later".into(), ["gog:b".to_string()].into());
        let mut ready = irori_services::SmartCategory::new(
            "Ready",
            irori_services::Match::All,
            vec![irori_services::Rule::Installed { installed: true }],
            vec![],
        );
        ready.look.pinned = true;
        user.smart_categories.insert("s-ready".into(), ready);
        let index = CategoryIndex::build(
            Default::default(),
            &lib,
            &user,
            &irori_services::smart_categories::Inputs::default(),
            &chrono::Local,
        );
        (lib, user, index)
    }

    #[test]
    fn user_collections_of_both_kinds_get_shelves_with_custom_icons() {
        let (lib, mut user, index) = categorised(vec![
            game(Runner::Gog, "a", true),
            game(Runner::Gog, "b", false),
            game(Runner::Gog, "c", true),
        ]);
        user.hidden.insert("gog:c".into());
        user.category_looks.insert(
            "Later".into(),
            irori_services::CategoryLook {
                icon: Some("flame".into()),
                ..Default::default()
            },
        );
        // Both pinned smart collections and unpinned manual collections appear,
        // pinned first then alphabetical, with hidden games excluded.
        let rows = build_rows(&lib, &user, 8, &[], &index);
        let smart = CategoryRef::Smart("s-ready".into());
        let manual = CategoryRef::Manual("Later".into());
        assert_eq!(
            kinds(&rows),
            vec![
                RowKind::Category(smart.clone(), "Ready".into()),
                RowKind::Category(manual.clone(), "Later".into()),
            ]
        );
        assert_eq!(titles(&rows[0].games), vec!["A"]);
        assert_eq!(titles(&rows[1].games), vec!["B"]);
        assert_eq!(rows[1].kind.icon(&user), IconName::Flame);
        assert!(rows[1].kind.is_collection());
        assert!(!RowKind::Installed.is_collection());

        // Built-in theme shelves precede user collections.
        let rows = build_rows(&lib, &user, 8, &[ShelfKind::Installed], &index);
        assert_eq!(
            kinds(&rows),
            vec![
                RowKind::Installed,
                RowKind::Category(smart, "Ready".into()),
                RowKind::Category(manual, "Later".into()),
            ]
        );
    }

    fn titles(games: &[Arc<GameInfo>]) -> Vec<&str> {
        games.iter().map(|g| g.title.as_str()).collect()
    }

    #[test]
    fn rows_skip_hidden_and_empty_shelves() {
        let mut lib = LibrarySnapshot::default();
        lib.games = vec![
            game(Runner::Gog, "a", true),
            game(Runner::Gog, "b", false),
            game(Runner::Gog, "c", true),
        ];
        let mut user = UserData::default();
        user.hidden.insert("gog:c".into());
        user.recent = vec!["gog:c".into(), "gog:b".into(), "bogus".into()];
        let rows = build_rows(
            &lib,
            &user,
            8,
            &ShelfKind::DEFAULT,
            &CategoryIndex::default(),
        );
        assert_eq!(
            kinds(&rows),
            vec![RowKind::ContinuePlaying, RowKind::Installed]
        );
        assert_eq!(titles(&rows[0].games), vec!["B"]);
        assert_eq!(titles(&rows[1].games), vec!["A"]);
    }

    #[test]
    fn console_recent_uses_imported_playtime_and_respects_dismissals() {
        let mut lib = LibrarySnapshot::default();
        lib.games.push(game(Runner::Gog, "a", true));
        let mut user = UserData::default();
        user.playtime.insert(
            "gog:a".into(),
            irori_core::PlaytimeRecord {
                last_played: Some("2026-11-20T20:00:00Z".into()),
                ..Default::default()
            },
        );
        assert_eq!(
            build_filter_rows(&lib, &user, 8)[0].kind,
            RowKind::ContinuePlaying
        );
        user.recent_dismissed.insert("gog:a".into());
        assert_eq!(
            kinds(&build_filter_rows(&lib, &user, 8)),
            vec![RowKind::Store(Runner::Gog)]
        );
    }

    #[test]
    fn the_new_shelves_rank_and_pick_their_games() {
        let mut lib = LibrarySnapshot::default();
        lib.games = vec![
            game(Runner::Gog, "a", true),
            game(Runner::Gog, "b", true),
            game(Runner::Legendary, "c", true),
            game(Runner::Gog, "d", false),
        ];
        let mut user = UserData::default();
        let played = |minutes, last: &str| irori_core::PlaytimeRecord {
            total_minutes: minutes,
            last_played: Some(last.into()),
            ..Default::default()
        };
        user.playtime
            .insert("gog:a".into(), played(600, "2026-11-20T20:00:00Z"));
        user.playtime
            .insert("gog:b".into(), played(30, "2026-01-02T20:00:00Z"));
        user.playtime
            .insert("gog:d".into(), played(90, "2026-11-01T20:00:00Z"));
        user.play_status.insert(
            "gog:b".into(),
            irori_services::PlayStatusRecord {
                status: PlayStatus::Playing,
                since: "2026-01-01T00:00:00Z".into(),
            },
        );
        let today = chrono::NaiveDate::from_ymd_opt(2026, 11, 22).unwrap();
        let rows = build_rows_on(
            &lib,
            &user,
            8,
            &[
                ShelfKind::Playing,
                ShelfKind::MostPlayed,
                ShelfKind::Forgotten,
                ShelfKind::PickOfTheDay,
                ShelfKind::Stores,
            ],
            &CategoryIndex::default(),
            today,
        );
        let row = |kind: RowKind| {
            rows.iter()
                .find(|r| r.kind == kind)
                .map(|r| titles(&r.games))
                .unwrap_or_default()
        };
        assert_eq!(row(RowKind::Playing), vec!["B"]);
        assert_eq!(row(RowKind::MostPlayed), vec!["A", "D", "B"]);
        assert_eq!(
            row(RowKind::Forgotten),
            vec!["C", "B"],
            "never played first"
        );
        assert_eq!(row(RowKind::PickOfTheDay).len(), 1);
        let pick = row(RowKind::PickOfTheDay);
        let again = build_rows_on(
            &lib,
            &user,
            8,
            &[ShelfKind::PickOfTheDay],
            &CategoryIndex::default(),
            today,
        );
        assert_eq!(titles(&again[0].games), pick, "the same all day");
        assert!(rows.iter().any(|r| r.kind == RowKind::Store(Runner::Gog)));
        assert!(
            rows.iter()
                .any(|r| r.kind == RowKind::Store(Runner::Legendary))
        );
    }

    #[test]
    fn themes_choose_and_order_the_shelves() {
        let mut lib = LibrarySnapshot::default();
        let mut newer = (*game(Runner::Gog, "new", false)).clone();
        newer.date_added = Some("2026-05-01T00:00:00Z".into());
        lib.games = vec![
            game(Runner::Gog, "a", true),
            game(Runner::Gog, "old", false),
            Arc::new(newer),
            game(Runner::Gog, "never", false),
        ];
        let mut user = UserData::default();
        user.first_seen
            .insert("gog:old".into(), "2025-01-01T00:00:00Z".into());
        user.play_status.insert(
            "gog:old".into(),
            irori_services::PlayStatusRecord {
                status: PlayStatus::PlanToPlay,
                since: "2026-01-01T00:00:00Z".into(),
            },
        );
        let rows = build_rows(
            &lib,
            &user,
            8,
            &[
                ShelfKind::PlanToPlay,
                ShelfKind::RecentlyAdded,
                ShelfKind::Installed,
            ],
            &CategoryIndex::default(),
        );
        assert_eq!(
            kinds(&rows),
            vec![
                RowKind::PlanToPlay,
                RowKind::RecentlyAdded,
                RowKind::Installed
            ]
        );
        assert_eq!(titles(&rows[0].games), vec!["OLD"]);
        assert_eq!(titles(&rows[1].games), vec!["NEW", "OLD"]);
        // No shelves at all still shows every game.
        assert_eq!(
            kinds(&build_rows(&lib, &user, 8, &[], &CategoryIndex::default())),
            vec![RowKind::All]
        );
    }

    #[test]
    fn all_games_stand_in_for_an_empty_home() {
        let mut lib = LibrarySnapshot::default();
        lib.games = vec![
            game(Runner::Gog, "a", false),
            game(Runner::Legendary, "b", false),
        ];
        let rows = build_rows(
            &lib,
            &UserData::default(),
            8,
            &ShelfKind::DEFAULT,
            &CategoryIndex::default(),
        );
        assert_eq!(kinds(&rows), vec![RowKind::All]);
        assert_eq!(rows[0].games.len(), 2);

        let mut user = UserData::default();
        user.favourites.insert("legendary:b".into());
        assert_eq!(
            kinds(&build_rows(
                &lib,
                &user,
                8,
                &ShelfKind::DEFAULT,
                &CategoryIndex::default()
            )),
            vec![RowKind::Favourites]
        );
        assert!(
            build_rows(
                &LibrarySnapshot::default(),
                &user,
                8,
                &ShelfKind::DEFAULT,
                &CategoryIndex::default()
            )
            .is_empty()
        );
    }

    #[test]
    fn the_system_chip_offers_the_library_systems_in_catalog_order() {
        let rom = |app: &str, system: &str| {
            let mut g = (*game(Runner::Emulation, app, true)).clone();
            g.system = Some(system.into());
            Arc::new(g)
        };
        let mut lib = LibrarySnapshot::default();
        lib.games = vec![
            rom("ff7", "psx"),
            rom("metroid", "snes"),
            rom("secret", "n64"),
            game(Runner::Gog, "a", true),
        ];
        let mut user = UserData::default();
        user.hidden.insert("emulation:secret".into());
        assert_eq!(system_options(&lib, &user), ["snes", "n64", "psx"]);
        lib.hidden_locked = true;
        let systems = system_options(&lib, &user);
        assert_eq!(systems, ["snes", "psx"]);
        assert!(Chip::shown(&chip_options(&lib, &user)).contains(&Chip::System));
        assert!(!Chip::shown(&ChipOptions::default()).contains(&Chip::System));

        assert_eq!(next_system(&systems, None).as_deref(), Some("snes"));
        assert_eq!(next_system(&systems, Some("snes")).as_deref(), Some("psx"));
        assert_eq!(next_system(&systems, Some("psx")), None);
        let filter = LibraryFilter {
            system: Some("psx".into()),
            ..Default::default()
        };
        assert_eq!(
            titles(&library_games(
                &lib,
                &user,
                &filter,
                &CategoryIndex::default()
            )),
            vec!["FF7"]
        );
    }

    #[test]
    fn library_filters_sort_and_search() {
        let mut lib = LibrarySnapshot::default();
        lib.games = vec![
            game(Runner::Gog, "charlie", true),
            game(Runner::Legendary, "alpha", false),
            game(Runner::Gog, "bravo two", true),
            game(Runner::Gog, "delta", false),
        ];
        let mut user = UserData::default();
        user.hidden.insert("gog:delta".into());
        user.favourites.insert("gog:charlie".into());
        user.playtime.insert(
            "gog:charlie".into(),
            PlaytimeRecord {
                total_minutes: 30,
                last_played: Some("2026-10-01T10:00:00Z".into()),
                ..Default::default()
            },
        );
        user.playtime.insert(
            "legendary:alpha".into(),
            PlaytimeRecord {
                total_minutes: 90,
                last_played: Some("2026-09-01T10:00:00Z".into()),
                ..Default::default()
            },
        );
        let mut filter = LibraryFilter::default();
        assert_eq!(
            titles(&library_games(
                &lib,
                &user,
                &filter,
                &CategoryIndex::default()
            )),
            vec!["ALPHA", "BRAVO TWO", "CHARLIE"]
        );
        filter.sort = Sort::RecentlyPlayed;
        assert_eq!(
            titles(&library_games(
                &lib,
                &user,
                &filter,
                &CategoryIndex::default()
            )),
            vec!["CHARLIE", "ALPHA", "BRAVO TWO"]
        );
        filter.sort = Sort::MostPlayed;
        assert_eq!(
            titles(&library_games(
                &lib,
                &user,
                &filter,
                &CategoryIndex::default()
            )),
            vec!["ALPHA", "CHARLIE", "BRAVO TWO"]
        );
        filter.status = StatusFilter::Installed;
        assert_eq!(
            titles(&library_games(
                &lib,
                &user,
                &filter,
                &CategoryIndex::default()
            )),
            vec!["CHARLIE", "BRAVO TWO"]
        );
        filter.query = "two  BRA".into();
        assert_eq!(
            titles(&library_games(
                &lib,
                &user,
                &filter,
                &CategoryIndex::default()
            )),
            vec!["BRAVO TWO"]
        );
        let hidden = LibraryFilter {
            show: Show::Hidden,
            ..Default::default()
        };
        assert_eq!(
            titles(&library_games(
                &lib,
                &user,
                &hidden,
                &CategoryIndex::default()
            )),
            vec!["DELTA"]
        );
        let favourites = LibraryFilter {
            show: Show::Favourites,
            ..Default::default()
        };
        assert_eq!(
            titles(&library_games(
                &lib,
                &user,
                &favourites,
                &CategoryIndex::default()
            )),
            vec!["CHARLIE"]
        );
        let epic = LibraryFilter {
            show: Show::Store(Runner::Legendary),
            ..Default::default()
        };
        assert_eq!(
            titles(&library_games(
                &lib,
                &user,
                &epic,
                &CategoryIndex::default()
            )),
            vec!["ALPHA"]
        );

        assert_eq!(
            show_options(&lib, &user),
            vec![
                Show::All,
                Show::Favourites,
                Show::Store(Runner::Legendary),
                Show::Store(Runner::Gog),
                Show::Hidden
            ]
        );
        assert_eq!(
            show_options(&lib, &UserData::default()).last(),
            Some(&Show::Store(Runner::Gog))
        );
        assert_eq!(cycle(&Sort::ALL, Sort::RecentlyAdded), Sort::Title);
        assert_eq!(cycle(&Sort::ALL, Sort::Title), Sort::RecentlyPlayed);
        assert_eq!(cycle(&[Show::All], Show::Hidden), Show::All);
    }

    #[test]
    fn continue_rows_follow_play_newest_first() {
        let installed = GameState {
            installed: true,
            ..Default::default()
        };
        assert_eq!(
            page_rows(installed, 1, 2, false, 0, false)[..4],
            [
                PageRow::Action(GameAction::Play),
                PageRow::Action(GameAction::PlayWithLog),
                PageRow::Continue(0),
                PageRow::Continue(1),
            ]
        );
        let not_installed = GameState::default();
        assert!(
            !page_rows(not_installed, 1, 2, false, 0, false)
                .iter()
                .any(|r| matches!(r, PageRow::Continue(_)))
        );
    }

    #[test]
    fn page_rows_follow_state() {
        let installed = GameState {
            installed: true,
            installable: true,
            has_update: true,
            ..Default::default()
        };
        assert_eq!(
            page_rows(installed, 2, 0, false, 0, false),
            vec![
                PageRow::Action(GameAction::Play),
                PageRow::Action(GameAction::PlayWithLog),
                PageRow::Action(GameAction::Update),
                PageRow::Favourite,
                PageRow::Settings,
                PageRow::Log,
                PageRow::Action(GameAction::Uninstall),
                PageRow::Hidden,
            ]
        );
        // When an installed game has mods, the 1-click Mods row appears right
        // before Favourite, expands inline sub-rows when opened, and hides
        // while the game is already running.
        assert_eq!(
            page_rows(installed, 2, 0, false, 2, false),
            vec![
                PageRow::Action(GameAction::Play),
                PageRow::Action(GameAction::PlayWithLog),
                PageRow::Action(GameAction::Update),
                PageRow::Mods,
                PageRow::Favourite,
                PageRow::Settings,
                PageRow::Log,
                PageRow::Action(GameAction::Uninstall),
                PageRow::Hidden,
            ]
        );
        assert_eq!(
            page_rows(installed, 2, 0, false, 2, true),
            vec![
                PageRow::Action(GameAction::Play),
                PageRow::Action(GameAction::PlayWithLog),
                PageRow::Action(GameAction::Update),
                PageRow::Mods,
                PageRow::ModItem(0),
                PageRow::ModItem(1),
                PageRow::Favourite,
                PageRow::Settings,
                PageRow::Log,
                PageRow::Action(GameAction::Uninstall),
                PageRow::Hidden,
            ]
        );
        assert!(PageRow::Mods.has_value());
        assert!(PageRow::ModItem(0).has_value());
        let playing = GameState {
            playing: true,
            ..installed
        };
        assert_eq!(
            page_rows(playing, 1, 0, false, 2, true)[..2],
            [
                PageRow::Action(GameAction::Stop),
                PageRow::Action(GameAction::BackToGame)
            ]
        );
        assert!(!page_rows(playing, 1, 0, false, 2, true).contains(&PageRow::Mods));
        assert!(
            !page_rows(installed, 1, 0, false, 0, false)
                .contains(&PageRow::Action(GameAction::BackToGame))
        );
        assert!(
            !page_rows(playing, 1, 0, false, 0, false)
                .contains(&PageRow::Action(GameAction::PlayWithLog))
        );
        assert!(page_rows(playing, 1, 0, false, 0, false).contains(&PageRow::Log));
        assert!(
            !page_rows(playing, 1, 0, false, 0, false)
                .contains(&PageRow::Action(GameAction::Uninstall))
        );
        // A launch being prepared can be cancelled from the page's first row.
        let launching = GameState {
            busy: Some(StatusKind::Launching),
            ..installed
        };
        assert_eq!(
            page_rows(launching, 1, 0, false, 0, false)[0],
            PageRow::Action(GameAction::CancelLaunch)
        );
        assert!(disabled_reason(GameAction::CancelLaunch, launching).is_none());
        assert_eq!(cover_action(launching), None);
        let not_installed = GameState {
            installable: true,
            ..Default::default()
        };
        assert_eq!(
            &page_rows(not_installed, 2, 0, false, 2, true)[..2],
            &[PageRow::Action(GameAction::Install), PageRow::Platform]
        );
        assert!(!page_rows(not_installed, 1, 0, false, 2, true).contains(&PageRow::Mods));
        assert!(!page_rows(not_installed, 1, 0, false, 0, false).contains(&PageRow::Platform));
        assert!(!page_rows(not_installed, 1, 0, false, 0, false).contains(&PageRow::Log));
        let queued = GameState {
            in_queue: true,
            installable: true,
            busy: Some(StatusKind::Queued),
            ..Default::default()
        };
        assert_eq!(
            &page_rows(queued, 2, 0, false, 0, false)[..2],
            &[
                PageRow::Action(GameAction::CancelDownload),
                PageRow::Favourite
            ]
        );
        let updating = GameState {
            in_queue: true,
            ..installed
        };
        assert_eq!(
            &page_rows(updating, 1, 0, false, 0, false)[..3],
            &[
                PageRow::Action(GameAction::Play),
                PageRow::Action(GameAction::PlayWithLog),
                PageRow::Action(GameAction::CancelDownload)
            ]
        );
        // The log's filters follow Show log, which a game without a log
        // doesn't have.
        let shown = page_rows(installed, 1, 0, true, 0, false);
        let log = shown.iter().position(|r| *r == PageRow::Log).unwrap();
        assert_eq!(
            &shown[log..log + 3],
            &[PageRow::Log, PageRow::LogErrors, PageRow::LogFilter]
        );
        assert!(!page_rows(not_installed, 1, 0, true, 0, false).contains(&PageRow::LogErrors));
        let steam = GameState {
            external: true,
            ..installed
        };
        assert!(
            !page_rows(steam, 1, 0, false, 0, false)
                .contains(&PageRow::Action(GameAction::Uninstall))
        );

        let verifying = GameState {
            busy: Some(StatusKind::Repairing),
            ..installed
        };
        assert!(disabled_reason(GameAction::Play, verifying).is_some());
        assert!(disabled_reason(GameAction::PlayWithLog, verifying).is_some());
        assert!(disabled_reason(GameAction::Stop, verifying).is_none());
        assert!(disabled_reason(GameAction::Install, GameState::default()).is_some());
    }

    #[test]
    fn play_in_the_cloud_is_the_main_action_only_when_no_copy_runs_here() {
        let cloud = GameState {
            cloud: true,
            ..Default::default()
        };
        assert_eq!(main_action(cloud), GameAction::PlayInCloud);
        assert_eq!(
            page_rows(cloud, 1, 0, false, 0, false)[0],
            PageRow::Action(GameAction::PlayInCloud)
        );
        assert!(
            !page_rows(cloud, 1, 0, false, 0, false)
                .contains(&PageRow::Action(GameAction::PlayWithLog))
        );
        // A copy that is installed or installable keeps its own action.
        let installable = GameState {
            installable: true,
            local_copy: true,
            ..cloud
        };
        assert_eq!(main_action(installable), GameAction::Install);
        let installed = GameState {
            installed: true,
            ..installable
        };
        assert_eq!(main_action(installed), GameAction::Play);
        // Another copy that runs here does too.
        let other_copy = GameState {
            local_copy: true,
            ..cloud
        };
        assert_eq!(main_action(other_copy), GameAction::Install);
        // A download or other operation in flight stays the main action.
        let downloading = GameState {
            in_queue: true,
            busy: Some(StatusKind::Installing),
            ..cloud
        };
        assert_eq!(main_action(downloading), GameAction::CancelDownload);
        let busy = GameState {
            busy: Some(StatusKind::Installing),
            ..cloud
        };
        assert_eq!(main_action(busy), GameAction::Install);
        // No cloud copy, no cloud action.
        assert_eq!(main_action(GameState::default()), GameAction::Install);
    }

    #[test]
    fn play_in_the_cloud_is_disabled_offline() {
        let cloud = GameState {
            cloud: true,
            ..Default::default()
        };
        assert!(disabled_reason(GameAction::PlayInCloud, cloud).is_none());
        let offline = GameState {
            offline: true,
            ..cloud
        };
        assert!(disabled_reason(GameAction::PlayInCloud, offline).is_some());
        assert_eq!(cover_action(cloud), None, "the page offers it");
    }

    #[test]
    fn only_the_first_click_of_a_double_click_acts() {
        assert!(click_acts(1));
        assert!(!click_acts(2));
        assert!(!click_acts(3));
        // Clicks synthesized by assistive tools may carry no count.
        assert!(click_acts(0));
    }

    #[test]
    fn covers_offer_play_or_install_only_when_they_can_run() {
        let installed = GameState {
            installed: true,
            installable: true,
            ..Default::default()
        };
        assert_eq!(cover_action(installed), Some(GameAction::Play));
        let not_installed = GameState {
            installable: true,
            ..Default::default()
        };
        assert_eq!(cover_action(not_installed), Some(GameAction::Install));

        let playing = GameState {
            playing: true,
            busy: Some(StatusKind::Playing),
            ..installed
        };
        assert_eq!(cover_action(playing), None, "Stop stays on the page");
        let verifying = GameState {
            busy: Some(StatusKind::Repairing),
            ..installed
        };
        assert_eq!(cover_action(verifying), None);
        let downloading = GameState {
            in_queue: true,
            busy: Some(StatusKind::Installing),
            ..not_installed
        };
        assert_eq!(cover_action(downloading), None);
        assert_eq!(cover_action(GameState::default()), None, "not installable");
    }

    #[test]
    fn install_platforms_leave_out_the_browser() {
        let g = GameInfo {
            platforms: vec![
                InstallPlatform::Windows,
                InstallPlatform::Browser,
                InstallPlatform::Linux,
            ],
            ..Default::default()
        };
        assert_eq!(
            install_platforms(&g),
            vec![InstallPlatform::Windows, InstallPlatform::Linux]
        );
    }

    #[test]
    fn menu_offers_download_control_only_with_downloads() {
        assert_eq!(
            menu_items(
                false,
                false,
                100,
                HomeLayout::Shelves,
                SystemListLayout::List,
                (NavSounds::Off, true),
                (None, &[]),
            )[0],
            MenuItem::InterfaceSize(100)
        );
        assert_eq!(
            menu_items(
                true,
                false,
                100,
                HomeLayout::Shelves,
                SystemListLayout::List,
                (NavSounds::Off, true),
                (None, &[]),
            )[0],
            MenuItem::PauseDownloads
        );
        assert_eq!(
            menu_items(
                true,
                true,
                150,
                HomeLayout::Shelves,
                SystemListLayout::List,
                (NavSounds::Off, true),
                (None, &[]),
            )[0],
            MenuItem::ResumeDownloads
        );
        let items = menu_items(
            true,
            true,
            150,
            HomeLayout::Wall,
            SystemListLayout::List,
            (NavSounds::Off, true),
            (None, &[]),
        );
        assert_eq!(items[1], MenuItem::InterfaceSize(150));
        assert_eq!(items[2], MenuItem::Layout(HomeLayout::Wall));
        assert_eq!(items[3], MenuItem::SystemLayout(SystemListLayout::List));
        assert_eq!(items[4], MenuItem::Themes);
        assert_eq!(items[5], MenuItem::Sounds(NavSounds::Off));
        assert_eq!(items[6], MenuItem::ScreenshotsPng(true));
        assert_eq!(items[8], MenuItem::SoundOutput, "after Toggle fullscreen");
        assert_eq!(next_sounds(NavSounds::Off), NavSounds::Soft);
        assert_eq!(next_sounds(NavSounds::Classic), NavSounds::Off);
        assert_eq!(items.last(), Some(&MenuItem::QuitIrori));
    }

    #[test]
    fn menu_offers_power_modes_only_when_the_system_has_them() {
        let items = |modes: Option<&PowerModes>| {
            menu_items(
                false,
                false,
                100,
                HomeLayout::Shelves,
                SystemListLayout::List,
                (NavSounds::Off, true),
                (modes, &[]),
            )
        };
        assert!(
            !items(None)
                .iter()
                .any(|i| matches!(i, MenuItem::PowerMode(_)))
        );
        let items = items(Some(&PowerModes {
            available: PowerMode::ALL.to_vec(),
            active: Some(PowerMode::Balanced),
        }));
        let at = items
            .iter()
            .position(|i| *i == MenuItem::PowerMode(Some(PowerMode::Balanced)))
            .expect("offered");
        assert_eq!(items[at - 1], MenuItem::SoundOutput);
        assert_eq!(items[at + 1], MenuItem::SetUpEmulation);
    }

    #[test]
    fn menu_offers_the_power_actions_the_system_allows_last() {
        let items = menu_items(
            false,
            false,
            100,
            HomeLayout::Shelves,
            SystemListLayout::List,
            (NavSounds::Off, true),
            (None, &[PowerAction::PowerOff, PowerAction::Sleep]),
        );
        let quit = items
            .iter()
            .position(|i| *i == MenuItem::QuitIrori)
            .unwrap();
        assert_eq!(
            items[quit + 1..],
            [
                MenuItem::Power(PowerAction::PowerOff),
                MenuItem::Power(PowerAction::Sleep)
            ]
        );
        let none = menu_items(
            false,
            false,
            100,
            HomeLayout::Shelves,
            SystemListLayout::List,
            (NavSounds::Off, true),
            (None, &[]),
        );
        assert!(!none.iter().any(|i| matches!(i, MenuItem::Power(_))));
        let ids: std::collections::HashSet<_> = PowerAction::ALL
            .map(|a| MenuItem::Power(a).id())
            .into_iter()
            .collect();
        assert_eq!(ids.len(), 4, "every entry has its own id");
    }

    #[test]
    fn interface_size_cycles_through_the_offered_scales() {
        assert_eq!(next_scale(100), 125);
        assert_eq!(next_scale(175), 200);
        assert_eq!(next_scale(200), 100);
        assert_eq!(next_scale(130), 150);
        assert_eq!(next_scale(0), 100);
    }

    #[test]
    fn install_defaults() {
        let mut g = GameInfo {
            platforms: vec![InstallPlatform::Windows, InstallPlatform::Linux],
            ..Default::default()
        };
        assert_eq!(
            default_platform(&g),
            if cfg!(target_os = "linux") {
                InstallPlatform::Linux
            } else {
                InstallPlatform::Windows
            }
        );
        g.platforms = vec![InstallPlatform::Windows];
        assert_eq!(default_platform(&g), InstallPlatform::Windows);
        g.platforms.clear();
        g.is_linux_native = true;
        assert_eq!(
            default_platform(&g),
            if cfg!(target_os = "linux") {
                InstallPlatform::Linux
            } else {
                InstallPlatform::Windows
            }
        );

        let info = InstallInfo {
            sdl: vec![
                SdlOption {
                    tags: vec!["core".into()],
                    mandatory: true,
                    ..Default::default()
                },
                SdlOption {
                    tags: vec!["hd".into()],
                    default_selected: true,
                    ..Default::default()
                },
                SdlOption {
                    tags: vec!["extra".into()],
                    ..Default::default()
                },
            ],
            dependencies: vec!["vcredist".into()],
            ..Default::default()
        };
        let req = default_install_request(&info, Path::new("/games"), InstallPlatform::Linux);
        assert_eq!(req.sdl, vec!["core", "hd"]);
        assert_eq!(req.dependencies, vec!["vcredist"]);
        assert_eq!(req.path, Path::new("/games"));
        assert!(req.dlcs.is_empty());
    }

    #[test]
    fn page_pane_tabs_cycle_both_directions_with_unique_ids() {
        assert_eq!(PagePaneTab::default(), PagePaneTab::Overview);
        assert_eq!(PagePaneTab::Overview.step(1), PagePaneTab::Achievements);
        assert_eq!(
            PagePaneTab::Achievements.step(1),
            PagePaneTab::Compatibility
        );
        assert_eq!(PagePaneTab::Compatibility.step(1), PagePaneTab::Details);
        assert_eq!(PagePaneTab::Details.step(1), PagePaneTab::Overview);

        assert_eq!(PagePaneTab::Overview.step(-1), PagePaneTab::Details);
        assert_eq!(PagePaneTab::Details.step(-1), PagePaneTab::Compatibility);
        assert_eq!(
            PagePaneTab::Compatibility.step(-1),
            PagePaneTab::Achievements
        );
        assert_eq!(PagePaneTab::Achievements.step(-1), PagePaneTab::Overview);

        let ids: std::collections::HashSet<_> =
            PagePaneTab::ALL.into_iter().map(PagePaneTab::id).collect();
        assert_eq!(ids.len(), PagePaneTab::ALL.len());
    }
}
