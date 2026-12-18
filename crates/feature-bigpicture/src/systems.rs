//! The Systems page's data: the systems (or collections) shown as tiles, the
//! games of the one that is open with its filter chip and sort, the letters
//! they jump by, and the focus through all of it. Pure functions and state
//! over snapshots, so they are tested without a window; the views in
//! `view::systems` draw it.
//!
//! Hidden games are never listed here, so the hidden games PIN needs no
//! check of its own.

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use gpui_kit::SharedString;
use irori_core::{GameInfo, GameMode};
use irori_services::{CategoryIndex, CategoryRef, LibrarySnapshot, UserData};
use irori_ui::i18n::t;

use crate::model::{LibraryFilter, Sort, library_games, sort_key};

/// Games last played within this many days are "recently played".
const RECENT_DAYS: i64 = 30;
/// Covers shown for a system: its tile and its "Last played" strip.
pub const RECENT_COVERS: usize = 4;

/// What the tiles are: consoles, or the user's categories.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Consoles,
    Collections,
}

impl Kind {
    pub const ALL: [Kind; 2] = [Kind::Collections, Kind::Consoles];

    pub fn label(self) -> SharedString {
        t(match self {
            Kind::Consoles => "bigpicture.systems.consoles",
            Kind::Collections => "bigpicture.systems.collections",
        })
    }

    /// The other kind, which LB and RB switch to.
    pub fn other(self) -> Kind {
        match self {
            Kind::Consoles => Kind::Collections,
            Kind::Collections => Kind::Consoles,
        }
    }
}

/// Where a tile's games come from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    System(String),
    Category(CategoryRef),
}

/// One tile.
#[derive(Debug, Clone)]
pub struct Entry {
    pub source: Source,
    pub name: String,
    /// The system's short name, for the tile's logo slot.
    pub short: String,
    pub maker: Option<String>,
    pub year: Option<u16>,
    /// The system's two colours (background, accent) as `#rrggbb`.
    pub colors: Option<[String; 2]>,
    /// A collection's colour name.
    pub colour: Option<String>,
    pub games: usize,
    pub favourites: usize,
    pub minutes: u64,
    /// The last played games, newest first.
    pub recent: Vec<Arc<GameInfo>>,
}

impl Entry {
    /// The filter that lists this entry's games.
    pub fn filter(&self) -> LibraryFilter {
        let mut filter = LibraryFilter::default();
        match &self.source {
            Source::System(id) => filter.system = Some(id.clone()),
            Source::Category(c) => filter.category = Some(c.clone()),
        }
        filter
    }
}

fn last_played<'a>(user: &'a UserData, game: &GameInfo) -> Option<&'a str> {
    user.playtime
        .get(&game.id().key())
        .and_then(|p| p.last_played.as_deref())
}

fn summarise(
    games: Vec<Arc<GameInfo>>,
    user: &UserData,
) -> (usize, usize, u64, Vec<Arc<GameInfo>>) {
    let favourites = games
        .iter()
        .filter(|g| user.favourites.contains(&g.id().key()))
        .count();
    let minutes = games
        .iter()
        .filter_map(|g| user.playtime.get(&g.id().key()))
        .map(|p| p.total_minutes)
        .sum();
    let mut played: Vec<&Arc<GameInfo>> = games
        .iter()
        .filter(|g| last_played(user, g).is_some())
        .collect();
    played.sort_by(|a, b| last_played(user, b).cmp(&last_played(user, a)));
    let recent = played.into_iter().take(RECENT_COVERS).cloned().collect();
    (games.len(), favourites, minutes, recent)
}

/// The tiles of `kind`: systems that have games (in the catalog's order), or
/// the user's categories (pinned first) that have any.
pub fn entries(
    kind: Kind,
    library: &LibrarySnapshot,
    user: &UserData,
    index: &CategoryIndex,
) -> Vec<Entry> {
    match kind {
        Kind::Consoles => irori_engines::systems::all()
            .iter()
            .filter_map(|system| {
                let games: Vec<Arc<GameInfo>> = library
                    .games
                    .iter()
                    .filter(|g| g.system.as_deref() == Some(system.id.as_str()))
                    .filter(|g| !user.hidden.contains(&g.id().key()))
                    .cloned()
                    .collect();
                if games.is_empty() {
                    return None;
                }
                let (games, favourites, minutes, recent) = summarise(games, user);
                Some(Entry {
                    source: Source::System(system.id.clone()),
                    name: system.name.clone(),
                    short: system.short.clone(),
                    maker: Some(system.maker.clone()),
                    year: Some(system.year),
                    colors: Some(system.colors.clone()),
                    colour: None,
                    games,
                    favourites,
                    minutes,
                    recent,
                })
            })
            .collect(),
        Kind::Collections => irori_ui::categories::entries(user, index)
            .into_iter()
            .filter(|c| c.count > 0)
            .map(|c| {
                let games = irori_ui::categories::games_in(&c.category, library, user, index);
                let (games, favourites, minutes, recent) = summarise(games, user);
                Entry {
                    source: Source::Category(c.category),
                    short: c.name.clone(),
                    name: c.name,
                    maker: None,
                    year: None,
                    colors: None,
                    colour: c.colour,
                    games,
                    favourites,
                    minutes,
                    recent,
                }
            })
            .collect(),
    }
}

/// A filter chip of a system's game list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum SystemChip {
    #[default]
    All,
    Favourites,
    Recent,
    Never,
    /// Games for two or more players at one computer.
    Multiplayer,
}

impl SystemChip {
    pub const ALL: [SystemChip; 5] = [
        SystemChip::All,
        SystemChip::Favourites,
        SystemChip::Recent,
        SystemChip::Never,
        SystemChip::Multiplayer,
    ];

    pub fn label(self) -> SharedString {
        t(match self {
            SystemChip::All => "bigpicture.systems.chip.all",
            SystemChip::Favourites => "bigpicture.systems.chip.favourites",
            SystemChip::Recent => "bigpicture.systems.chip.recent",
            SystemChip::Never => "bigpicture.systems.chip.never",
            SystemChip::Multiplayer => "bigpicture.systems.chip.multiplayer",
        })
    }

    fn keeps(self, game: &GameInfo, user: &UserData, since: DateTime<Utc>) -> bool {
        let key = game.id().key();
        match self {
            SystemChip::All => true,
            SystemChip::Favourites => user.favourites.contains(&key),
            SystemChip::Recent => last_played(user, game)
                .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
                .is_some_and(|at| at >= since),
            SystemChip::Never => last_played(user, game).is_none(),
            SystemChip::Multiplayer => game
                .game_modes
                .iter()
                .any(|m| matches!(m, GameMode::Local | GameMode::Coop)),
        }
    }
}

/// The games of `entry`, in `sort` order, of which `chip` keeps some.
pub fn games(
    entry: &Entry,
    library: &LibrarySnapshot,
    user: &UserData,
    index: &CategoryIndex,
    chip: SystemChip,
    sort: Sort,
    now: DateTime<Utc>,
) -> Vec<Arc<GameInfo>> {
    let mut filter = entry.filter();
    filter.sort = sort;
    let since = now - Duration::days(RECENT_DAYS);
    // A system's games are never filtered by achievements.
    let mut games = library_games(
        library,
        user,
        &irori_services::AchievementIndex::default(),
        &filter,
        index,
    );
    games.retain(|g| chip.keeps(g, user, since));
    games
}

/// The chips worth showing for `entry` with how many games each keeps: all
/// of them, and the others only when they keep something and not everything.
pub fn chip_counts(
    entry: &Entry,
    library: &LibrarySnapshot,
    user: &UserData,
    index: &CategoryIndex,
    now: DateTime<Utc>,
) -> Vec<(SystemChip, usize)> {
    let all = games(
        entry,
        library,
        user,
        index,
        SystemChip::All,
        Sort::Title,
        now,
    );
    let since = now - Duration::days(RECENT_DAYS);
    SystemChip::ALL
        .into_iter()
        .filter_map(|chip| {
            let count = all.iter().filter(|g| chip.keeps(g, user, since)).count();
            (chip == SystemChip::All || (count > 0 && count < all.len())).then_some((chip, count))
        })
        .collect()
}

// ---- letters --------------------------------------------------------------------

/// The letter a game files under: its sort title's first letter or digit
/// (digits share `#`).
pub fn letter(game: &GameInfo) -> char {
    sort_key(game)
        .chars()
        .find(|c| c.is_alphanumeric())
        .map_or('#', |c| {
            if c.is_ascii_digit() {
                '#'
            } else {
                c.to_uppercase().next().unwrap_or(c)
            }
        })
}

/// The letters of `games` in order, each with the index of its first game.
/// Only meaningful for a list sorted by title.
pub fn letters(games: &[Arc<GameInfo>]) -> Vec<(char, usize)> {
    let mut out: Vec<(char, usize)> = Vec::new();
    for (ix, game) in games.iter().enumerate() {
        let l = letter(game);
        if out.last().is_none_or(|(last, _)| *last != l) {
            out.push((l, ix));
        }
    }
    out
}

/// Games a jump moves by when the list isn't sorted by title.
pub const PAGE_JUMP: usize = 10;

/// Where a jump from `ix` leads: the first game of the previous or next
/// letter when the list is `alphabetical`, else a page of games. The previous
/// letter is the current one's start when `ix` is further in.
pub fn jump(
    games: &[Arc<GameInfo>],
    ix: usize,
    forward: bool,
    alphabetical: bool,
) -> Option<usize> {
    if games.is_empty() {
        return None;
    }
    let ix = ix.min(games.len() - 1);
    let target = if alphabetical {
        let letters = letters(games);
        let at = letters.iter().rposition(|(_, first)| *first <= ix)?;
        if forward {
            letters.get(at + 1)?.1
        } else if letters[at].1 < ix {
            letters[at].1
        } else {
            letters.get(at.checked_sub(1)?)?.1
        }
    } else if forward {
        (ix + PAGE_JUMP).min(games.len() - 1)
    } else {
        ix.saturating_sub(PAGE_JUMP)
    };
    (target != ix).then_some(target)
}

/// A pseudo-random index below `len` from `seed`.
pub fn pick(len: usize, seed: u64) -> Option<usize> {
    // SplitMix64's finalizer spreads a clock's low bits over the range.
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (len > 0).then(|| (z % len as u64) as usize)
}

// ---- state ------------------------------------------------------------------------

/// A system's game list: what it shows and where the focus is.
#[derive(Debug, Clone)]
pub struct OpenList {
    pub source: Source,
    pub chip: SystemChip,
    pub sort: Sort,
    pub ix: usize,
    pub games: Vec<Arc<GameInfo>>,
    /// The chips to show with their counts, for the entry's whole list.
    pub chips: Vec<(SystemChip, usize)>,
}

impl OpenList {
    pub fn new(source: Source) -> Self {
        Self {
            source,
            chip: SystemChip::default(),
            sort: Sort::default(),
            ix: 0,
            games: Vec::new(),
            chips: Vec::new(),
        }
    }

    pub fn game(&self) -> Option<&Arc<GameInfo>> {
        self.games.get(self.ix)
    }

    /// Whether the list is in title order, which the letters follow.
    pub fn alphabetical(&self) -> bool {
        self.sort == Sort::Title
    }

    /// Replace the games, keeping the focus on the same game when it is
    /// still there.
    pub fn set_games(&mut self, games: Vec<Arc<GameInfo>>) {
        let previous = self.game().map(|g| g.id());
        self.games = games;
        self.ix = previous
            .and_then(|id| self.games.iter().position(|g| g.id() == id))
            .unwrap_or_else(|| self.ix.min(self.games.len().saturating_sub(1)));
    }
}

/// The Systems tab's state.
#[derive(Debug, Clone, Default)]
pub struct SystemsTab {
    pub kind: Kind,
    /// The focused tile.
    pub tile: usize,
    pub entries: Vec<Entry>,
    /// The open system's games, when a tile was chosen.
    pub open: Option<OpenList>,
}

impl SystemsTab {
    pub fn entry(&self) -> Option<&Entry> {
        self.entries.get(self.tile)
    }

    /// The entry the open list belongs to.
    pub fn open_entry(&self) -> Option<&Entry> {
        let open = self.open.as_ref()?;
        self.entries.iter().find(|e| e.source == open.source)
    }

    /// The `ix`-th game of the open list.
    pub fn open_game(&self, ix: usize) -> Option<Arc<GameInfo>> {
        self.open.as_ref()?.games.get(ix).cloned()
    }

    /// Take new tiles, keeping the focus on the same one.
    pub fn set_entries(&mut self, entries: Vec<Entry>) {
        let previous = self.entry().map(|e| e.source.clone());
        self.entries = entries;
        self.tile = previous
            .and_then(|s| self.entries.iter().position(|e| e.source == s))
            .unwrap_or_else(|| self.tile.min(self.entries.len().saturating_sub(1)));
    }

    /// Show the other kind of tile.
    pub fn switch_kind(&mut self, kind: Kind) {
        if self.kind != kind {
            self.kind = kind;
            self.tile = 0;
            self.open = None;
        }
    }

    /// Move the focus by `step` tiles; false at an end.
    pub fn move_tile(&mut self, step: isize) -> bool {
        let next = self
            .tile
            .checked_add_signed(step)
            .filter(|n| *n < self.entries.len());
        match next {
            Some(n) => {
                self.tile = n;
                true
            }
            None => false,
        }
    }

    /// Open the focused tile's games; the list is filled by the next
    /// refresh.
    pub fn open_focused(&mut self) -> bool {
        match self.entry().map(|e| e.source.clone()) {
            Some(source) => {
                self.open = Some(OpenList::new(source));
                true
            }
            None => false,
        }
    }

    /// Open the previous or next tile's list (LB and RB on a list), keeping
    /// the layout's focus rules by starting at the first game.
    pub fn step_open(&mut self, step: isize) -> bool {
        if self.open.is_none() || !self.move_tile(step) {
            return false;
        }
        self.open_focused()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(app: &str, title: &str) -> Arc<GameInfo> {
        Arc::new(GameInfo {
            runner: Some(irori_core::Runner::Emulation),
            app_name: app.into(),
            title: title.into(),
            system: Some("sms".into()),
            ..Default::default()
        })
    }

    fn titled(titles: &[&str]) -> Vec<Arc<GameInfo>> {
        titles
            .iter()
            .enumerate()
            .map(|(i, t)| game(&i.to_string(), t))
            .collect()
    }

    #[test]
    fn letters_start_where_the_first_letter_changes() {
        let games = titled(&[
            "Action Fighter",
            "Aerial Assault",
            "Alex Kidd",
            "Bonk",
            "1942",
            "Zillion",
        ]);
        assert_eq!(letter(&games[4]), '#');
        let letters = letters(&games);
        assert_eq!(letters, vec![('A', 0), ('B', 3), ('#', 4), ('Z', 5)]);
    }

    #[test]
    fn a_jump_goes_to_the_start_of_a_letter() {
        let games = titled(&["Aa", "Ab", "Ac", "Ba", "Bb", "Ca"]);
        assert_eq!(jump(&games, 1, true, true), Some(3));
        assert_eq!(jump(&games, 3, true, true), Some(5));
        assert_eq!(jump(&games, 5, true, true), None);
        // Back within a letter goes to its start, then to the letter before.
        assert_eq!(jump(&games, 4, false, true), Some(3));
        assert_eq!(jump(&games, 3, false, true), Some(0));
        assert_eq!(jump(&games, 0, false, true), None);
        assert_eq!(jump(&[], 0, true, true), None);
    }

    #[test]
    fn jumps_by_page_when_not_alphabetical() {
        let games = titled(&["a"; 25]);
        assert_eq!(jump(&games, 3, true, false), Some(13));
        assert_eq!(jump(&games, 20, true, false), Some(24));
        assert_eq!(jump(&games, 24, true, false), None);
        assert_eq!(jump(&games, 4, false, false), Some(0));
        assert_eq!(jump(&games, 0, false, false), None);
    }

    #[test]
    fn a_random_pick_stays_inside_the_list() {
        assert_eq!(pick(0, 7), None);
        for seed in 0..200 {
            assert!(pick(7, seed).unwrap() < 7);
        }
        // Different seeds reach more than one game.
        let picks: std::collections::BTreeSet<_> = (0..50).filter_map(|s| pick(5, s)).collect();
        assert!(picks.len() > 1);
    }

    #[test]
    fn the_list_keeps_its_focused_game_when_games_change() {
        let mut open = OpenList::new(Source::System("sms".into()));
        open.set_games(titled(&["A", "B", "C"]));
        open.ix = 2;
        let c = open.game().unwrap().id();
        // A game before it goes away.
        open.set_games(vec![game("1", "B"), game("2", "C")]);
        assert_eq!(open.game().unwrap().id(), c);
        // The focused game goes away: the focus stays in range.
        open.set_games(vec![game("1", "B")]);
        assert_eq!(open.ix, 0);
        open.set_games(Vec::new());
        assert_eq!(open.ix, 0);
        assert!(open.game().is_none());
    }

    #[test]
    fn tiles_move_within_their_ends_and_lists_step_between_systems() {
        let entry = |id: &str| Entry {
            source: Source::System(id.into()),
            name: id.into(),
            short: id.into(),
            maker: None,
            year: None,
            colors: None,
            colour: None,
            games: 1,
            favourites: 0,
            minutes: 0,
            recent: Vec::new(),
        };
        let mut tab = SystemsTab::default();
        tab.set_entries(vec![entry("nes"), entry("snes"), entry("sms")]);
        assert!(!tab.move_tile(-1));
        assert!(tab.move_tile(1));
        assert!(tab.open_focused());
        assert_eq!(
            tab.open.as_ref().unwrap().source,
            Source::System("snes".into())
        );
        assert!(tab.step_open(1));
        assert_eq!(
            tab.open.as_ref().unwrap().source,
            Source::System("sms".into())
        );
        assert!(!tab.step_open(1));
        // New tiles keep the focus on the same system.
        tab.set_entries(vec![entry("snes"), entry("sms")]);
        assert_eq!(tab.entry().unwrap().name, "sms");
        // Another kind starts over and closes the list.
        tab.switch_kind(Kind::Collections);
        assert!(tab.open.is_none());
        assert_eq!(tab.tile, 0);
    }
}
