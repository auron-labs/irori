//! Copies of one game owned on several stores, shown as one library entry.
//!
//! Irori matches copies by itself only where a mistake is unlikely: the same
//! title once folded ([`crate::search::fold`]), on different stores, with no
//! store holding two games of that title (two editions, a remake) and no
//! release years more than a year apart (DOOM and DOOM). Games the user
//! added and DLC are never matched. ROMs are never matched with store games;
//! versions of one ROM (regions, revisions, translations, hacks) match when one ROM store lists
//! them with the same folded title and system, and are the same disc when
//! discs are kept apart. ROM updates and DLC are never matched. The user
//! combines other copies and separates wrong ones (`GameOverrides::copy_of`),
//! which wins over the matching and travels with sync like the other
//! overrides.
//!
//! Each entry shows its default copy: an installed one first, then the one
//! the user picked (`GameOverrides::default_copy`), then the one played last,
//! then the first store in Irori's order. An entry of ROMs only also ranks,
//! after the installed and picked ones, official versions before translations
//! before hacks, then releases before pre-releases ([`PRE_RELEASES`]), then
//! the best of the user's preferred regions
//! ([`irori_core::rom_regions::preferred_regions`]), then the newest
//! revision. Every copy keeps its own [`GameId`], playtime and
//! achievements; only the list shows them as one.
//!
//! Games Irori leaves apart that are linked to the same Steam app (another
//! edition, a remaster sold under the same app) are offered as *possible
//! copies* (`possible`); the user links them or keeps them apart, which
//! stands like a separation.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use irori_core::{GameId, GameInfo, Runner};
use irori_engines::rom_names::{HACK, TRANSLATION};

use crate::userdata::UserData;

/// The library's games, sorted into entries.
#[derive(Debug, Default)]
pub struct Grouped {
    /// One game per entry: its default copy, or the game itself.
    pub entries: Vec<Arc<GameInfo>>,
    /// The copies an entry's default copy stands for.
    pub others: Vec<Arc<GameInfo>>,
    /// Each entry of several copies: its copies, the default one first.
    pub groups: Vec<Arc<[GameId]>>,
}

/// The badges of ROMs that are not the finished release.
const PRE_RELEASES: &[&str] = &["Beta", "Proto", "Demo", "Sample"];

fn has_tag(tags: &[String], any: &[&str]) -> bool {
    tags.iter().any(|tag| any.contains(&tag.as_str()))
}

/// How far a ROM is from the official release: a translation, then a hack.
fn patch_rank(tags: &[String]) -> u8 {
    if has_tag(tags, &[HACK]) {
        2
    } else {
        u8::from(has_tag(tags, &[TRANSLATION]))
    }
}

/// The disc badge ("Disc 2") of a ROM that is one disc of a game on its own.
fn disc(tags: &[String]) -> Option<&str> {
    tags.iter()
        .map(String::as_str)
        .find(|tag| tag.starts_with("Disc "))
}

/// The place of the best of a ROM's regions in `preferred`; past its end when
/// none is listed.
fn region_rank(tags: &[String], preferred: &[String]) -> usize {
    tags.iter()
        .flat_map(|tag| tag.split(','))
        .filter_map(|region| {
            preferred
                .iter()
                .position(|r| r.eq_ignore_ascii_case(region.trim()))
        })
        .min()
        .unwrap_or(preferred.len())
}

/// A ROM's revision from its tags, greater when newer; `None` for the
/// original release. Reads "Rev 2", "Rev A", "V1.1" and the bare "2" or "A"
/// RomM reports.
fn revision(tags: &[String]) -> Option<Vec<(u32, String)>> {
    tags.iter().find_map(|tag| {
        let tag = tag.to_ascii_lowercase();
        let digit = |c: char| c.is_ascii_digit();
        let value = if let Some(rest) = tag.strip_prefix("rev") {
            rest.trim_start()
        } else if let Some(rest) = tag.strip_prefix('v').filter(|v| v.starts_with(digit)) {
            rest
        } else if tag.len() == 1 || tag.starts_with(digit) {
            tag.as_str()
        } else {
            return None;
        };
        let part = |p: &str| {
            let (number, letters) = p.split_at(p.find(|c| !digit(c)).unwrap_or(p.len()));
            (number.parse().unwrap_or(0), letters.to_string())
        };
        Some(value.split('.').map(part).collect())
    })
}

/// Default runners excluded from automatic title-based copy grouping.
fn default_non_auto_group() -> HashSet<Runner> {
    HashSet::from([Runner::Sideload, Runner::Emulation])
}

/// The year a release date starts with.
fn release_year(
    game: &GameInfo,
    enrichment: &HashMap<GameId, crate::library::GameEnrichment>,
) -> Option<i32> {
    let date = enrichment
        .get(&game.id())
        .and_then(|e| e.release_date.as_deref())
        .or(game.release_date.as_deref())?;
    date.get(..4)?.parse().ok()
}

/// Union-find over the games' positions.
struct Sets(Vec<usize>);

impl Sets {
    fn find(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[b.max(a)] = a.min(b);
        }
    }
}

/// Sort `games` into entries. With `enabled` false every game is its own.
/// Copies in `store_priority` break ties in that order ahead of remaining
/// stores in [`Runner::ALL`] order (still below installed, manual
/// `default_copy`, and `last_played`). `regions` are the ROM regions the user
/// prefers, best first.
pub fn group(
    games: Vec<Arc<GameInfo>>,
    user: &UserData,
    enabled: bool,
    store_priority: &[Runner],
    regions: &[String],
) -> Grouped {
    let non_auto_group = default_non_auto_group();
    group_with_enrichment(
        games,
        user,
        enabled,
        store_priority,
        regions,
        &non_auto_group,
        &HashMap::new(),
    )
}

/// [`group`] reading enriched release dates from `enrichment` without cloning `GameInfo`.
pub(crate) fn group_with_enrichment(
    games: Vec<Arc<GameInfo>>,
    user: &UserData,
    enabled: bool,
    store_priority: &[Runner],
    regions: &[String],
    non_auto_group: &HashSet<Runner>,
    enrichment: &HashMap<GameId, crate::library::GameEnrichment>,
) -> Grouped {
    if !enabled || games.len() < 2 {
        return Grouped {
            entries: games,
            ..Default::default()
        };
    }
    let keys: Vec<String> = games.iter().map(|g| g.id().key()).collect();
    let position: HashMap<&str, usize> = keys
        .iter()
        .enumerate()
        .map(|(i, k)| (k.as_str(), i))
        .collect();
    let copy_of = |i: usize| {
        user.overrides
            .get(&keys[i])
            .and_then(|o| o.copy_of.as_deref())
    };
    let mut sets = Sets((0..games.len()).collect());

    // Irori's own matches, by folded title: store games across stores, ROM
    // versions within one ROM store and system.
    let mut by_title: HashMap<String, Vec<usize>> = HashMap::new();
    let mut by_version: HashMap<(Runner, &str, Option<&str>, String), Vec<usize>> = HashMap::new();
    for (i, g) in games.iter().enumerate() {
        let grouped_elsewhere = non_auto_group.contains(g.runner_ref()) && !g.runner().plays_roms();
        if grouped_elsewhere || g.is_dlc || copy_of(i) == Some("") {
            continue;
        }
        let title = crate::search::fold(&g.title);
        if title.is_empty() {
            continue;
        }
        if !g.runner().plays_roms() {
            by_title.entry(title).or_default().push(i);
        } else if let Some(system) = g.system.as_deref()
            && !has_tag(&g.tags, &["Update", "DLC"])
        {
            by_version
                .entry((g.runner(), system, disc(&g.tags), title))
                .or_default()
                .push(i);
        }
    }
    for same in by_version.values() {
        for &i in &same[1..] {
            sets.union(same[0], i);
        }
    }
    for same in by_title.values().filter(|s| s.len() > 1) {
        let mut runners: Vec<&Runner> = same.iter().map(|&i| games[i].runner_ref()).collect();
        runners.sort();
        let one_per_store = runners.windows(2).all(|w| w[0] != w[1]);
        let years: Vec<i32> = same
            .iter()
            .filter_map(|&i| release_year(&games[i], enrichment))
            .collect();
        let same_years = match (years.iter().min(), years.iter().max()) {
            (Some(lo), Some(hi)) => hi - lo <= 1,
            _ => true,
        };
        if one_per_store && same_years {
            for &i in &same[1..] {
                sets.union(same[0], i);
            }
        }
    }
    // The user's own, which win.
    for i in 0..games.len() {
        if let Some(target) = copy_of(i).filter(|t| !t.is_empty())
            && let Some(&j) = position.get(target)
        {
            sets.union(i, j);
        }
    }

    let mut members: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..games.len() {
        let root = sets.find(i);
        members.entry(root).or_default().push(i);
    }
    let last_played = |i: usize| {
        user.playtime
            .get(&keys[i])
            .and_then(|p| p.last_played.as_deref())
            .and_then(irori_core::util::parse_rfc3339)
            .unwrap_or(i64::MIN)
    };
    let chosen = |i: usize| user.overrides.get(&keys[i]).is_some_and(|o| o.default_copy);
    let store_order = |i: usize| {
        let runner = games[i].runner_ref();
        if let Some(pos) = store_priority.iter().position(|r| r == runner) {
            return (pos, "");
        }
        let fallback = Runner::ALL
            .iter()
            .position(|r| r == runner)
            .unwrap_or(Runner::ALL.len());
        (store_priority.len() + fallback, runner.id())
    };

    let mut out = Grouped::default();
    let mut roots: Vec<usize> = members.keys().copied().collect();
    roots.sort_unstable();
    for root in roots {
        let mut copies = members.remove(&root).unwrap_or_default();
        if copies.len() == 1 {
            out.entries.push(games[copies[0]].clone());
            continue;
        }
        let all_roms = copies.iter().all(|&i| games[i].runner().plays_roms());
        irori_core::util::sort_by_cached_key(&mut copies, |&i| {
            let tags = &games[i].tags;
            let version = all_roms.then(|| {
                (
                    patch_rank(tags),
                    has_tag(tags, PRE_RELEASES),
                    region_rank(tags, regions),
                    Reverse(revision(tags)),
                )
            });
            (
                !games[i].is_installed,
                !chosen(i),
                version,
                Reverse(last_played(i)),
                store_order(i),
                i,
            )
        });
        out.groups.push(
            copies
                .iter()
                .map(|&i| games[i].id())
                .collect::<Vec<_>>()
                .into(),
        );
        out.entries.push(games[copies[0]].clone());
        out.others
            .extend(copies[1..].iter().map(|&i| games[i].clone()));
    }
    out
}

/// One game that might be another copy of an entry: the game, the Steam
/// app it is linked to, and whether the user keeps it apart.
pub struct Candidate {
    pub game: Arc<GameInfo>,
    pub steam_app: Option<u32>,
    pub kept_apart: bool,
}

/// The games among `candidates` that may be copies of the entry whose
/// copies are `group` and whose Steam apps are `apps`: linked to one of
/// those apps, not DLC, not in the entry already and not kept apart by the
/// user. Each other entry is offered once, by the first of its copies
/// (`entry_of` names a game's entry).
pub(crate) fn possible(
    group: &[GameId],
    apps: &[u32],
    candidates: impl IntoIterator<Item = Candidate>,
    entry_of: impl Fn(&GameId) -> GameId,
) -> Vec<Arc<GameInfo>> {
    let mut seen: Vec<GameId> = Vec::new();
    let mut out = Vec::new();
    for c in candidates {
        let id = c.game.id();
        if c.game.is_dlc
            || c.kept_apart
            || group.contains(&id)
            || !c.steam_app.is_some_and(|app| apps.contains(&app))
        {
            continue;
        }
        let entry = entry_of(&id);
        if seen.contains(&entry) || group.contains(&entry) {
            continue;
        }
        seen.push(entry);
        out.push(c.game);
    }
    out
}

#[cfg(test)]
#[path = "copies_tests.rs"]
mod tests;
