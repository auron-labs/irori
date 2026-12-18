//! Clean titles from ROM file names, locally. No-Intro and Redump names
//! carry their details in brackets — `Chrono Trigger (USA) (Rev 1) [!]` —
//! which become a clean title plus badges: the region, the revision and the
//! release kind, such as a translation or a hack. Disc numbers group the discs
//! of one game, and Switch title ids tell updates and DLC from the game.

use once_cell::sync::Lazy;
use regex::Regex;

/// What a ROM file's name says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomName {
    pub title: String,
    /// Region, revision and release kind badges, in name order.
    pub tags: Vec<String>,
    /// Disc number of a multi-disc game.
    pub disc: Option<u32>,
    /// The name without its disc marker, to group the discs of one game.
    pub group: String,
}

impl RomName {
    /// The badges of an entry that is this file alone: a disc not merged with
    /// the game's others also says which one it is.
    pub fn lone_tags(&self) -> Vec<String> {
        let mut tags = self.tags.clone();
        tags.extend(self.disc_tag());
        tags
    }

    /// The "Disc 2" badge of a name that carries a disc number.
    pub fn disc_tag(&self) -> Option<String> {
        self.disc.map(|n| format!("Disc {n}"))
    }

    /// The release kind badges ("Beta", "Update"), without region and
    /// revision.
    pub fn kinds(&self) -> impl Iterator<Item = &str> {
        self.tags
            .iter()
            .map(String::as_str)
            .filter(|tag| KINDS.contains(tag))
    }
}

/// A round or square bracket; the other kind may sit inside it
/// (`[T+Eng (Author)]`).
#[expect(clippy::expect_used, reason = "valid regex")]
static BRACKETS: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\s*(?:\(([^\)]*)\)|\[([^\]]*)\])").expect("valid regex"));
#[expect(clippy::expect_used, reason = "valid regex")]
static DISC: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:disc|disk|cd)\s*([0-9]+|[a-d])(?:\s+of\s+[0-9]+)?$").expect("valid regex")
});
#[expect(clippy::expect_used, reason = "valid regex")]
static REVISION: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:rev\s*[0-9a-z.]+|v[0-9]+(?:\.[0-9a-z]+)*)$").expect("valid regex")
});

/// A Switch title id. Other consoles' ids start differently and number their
/// updates and DLC differently.
#[expect(clippy::expect_used, reason = "valid regex")]
static SWITCH_ID: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^01[0-9A-Fa-f]{14}$").expect("valid regex"));

/// Regions and languages No-Intro and Redump use in names.
const REGIONS: &[&str] = &[
    "World",
    "USA",
    "Europe",
    "Japan",
    "Asia",
    "Australia",
    "Brazil",
    "Canada",
    "China",
    "France",
    "Germany",
    "Hong Kong",
    "Italy",
    "Korea",
    "Netherlands",
    "Russia",
    "Spain",
    "Sweden",
    "Taiwan",
    "UK",
    "Scandinavia",
    "Latin America",
];

/// The badge of a fan translation.
pub const TRANSLATION: &str = "Translation";
/// The badge of a hacked ROM.
pub const HACK: &str = "Hack";

/// Release kinds worth a badge.
const KINDS: &[&str] = &[
    "Beta",
    "Proto",
    "Demo",
    "Sample",
    "Unl",
    "Pirate",
    TRANSLATION,
    HACK,
    "Update",
    "DLC",
];

/// What a Switch title id marks: the game's own ends in `000`, its update's
/// in `800`, and any other is an add-on's.
fn switch_kind(id: &str) -> Option<&'static str> {
    match id.get(13..)? {
        "000" => None,
        "800" => Some("Update"),
        _ => Some("DLC"),
    }
}

/// The release kind a bracket names, numbered or not (`Beta 2`).
fn kind(inner: &str) -> Option<&'static str> {
    if SWITCH_ID.is_match(inner) {
        return switch_kind(inner);
    }
    let word = inner
        .trim_end_matches(|c: char| c.is_ascii_digit())
        .trim_end();
    KINDS.iter().find(|k| word.eq_ignore_ascii_case(k)).copied()
}

/// What a square bracket marks as patched: a translation (`[T+Eng1.0]`,
/// `[T-Spa]`) or a hack (`[h]`, `[h1C]`, `[Hack by X]`; not a word such as
/// `[homebrew]`).
fn patch_kind(inner: &str) -> Option<&'static str> {
    if inner.starts_with("T+") || inner.starts_with("T-") {
        return Some(TRANSLATION);
    }
    if inner
        .get(..8)
        .is_some_and(|start| start.eq_ignore_ascii_case("hack by "))
    {
        return Some(HACK);
    }
    let code = inner.strip_prefix('h')?;
    (!code.starts_with(|c: char| c.is_ascii_lowercase())).then_some(HACK)
}

/// Parse the stem of a ROM file name (no extension).
pub fn parse(stem: &str) -> RomName {
    let mut tags = Vec::new();
    let mut disc = None;
    let mut group = String::with_capacity(stem.len());
    let mut last = 0;
    for m in BRACKETS.captures_iter(stem) {
        let Some(whole) = m.get(0) else {
            continue;
        };
        let square = m.get(2);
        let inner = square
            .or_else(|| m.get(1))
            .map_or("", |g| g.as_str().trim());
        if let Some(d) = DISC.captures(inner) {
            let n = &d[1];
            disc = n.parse().ok().or_else(|| {
                n.chars()
                    .next()
                    .map(|c| (c.to_ascii_lowercase() as u32) - 96)
            });
            group.push_str(stem.get(last..whole.start()).unwrap_or_default());
            last = whole.end();
            continue;
        }
        let classified = square
            .and_then(|_| patch_kind(inner))
            .or_else(|| kind(inner));
        if inner
            .split(',')
            .map(str::trim)
            .any(|p| REGIONS.iter().any(|r| r.eq_ignore_ascii_case(p)))
        {
            tags.push(inner.to_string());
        } else if REVISION.is_match(inner) {
            tags.push(capitalize(inner));
        } else if let Some(kind) = classified
            && !tags.iter().any(|t| t == kind)
        {
            tags.push(kind.to_string());
        }
    }
    group.push_str(stem.get(last..).unwrap_or_default());
    let base = BRACKETS.replace_all(stem, "");
    RomName {
        title: tidy_title(&base),
        tags,
        disc,
        group: group.trim().to_lowercase(),
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Underscores and dots as spaces, collapsed spaces, and a trailing article
/// moved to the front ("Legend of Zelda, The - …" → "The Legend of Zelda - …").
fn tidy_title(raw: &str) -> String {
    let spaced: String = if raw.contains(' ') {
        raw.to_string()
    } else {
        raw.replace(['_', '.'], " ")
    };
    let title = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let (head, tail) = match title.split_once(" - ") {
        Some((h, t)) => (h.to_string(), Some(t.to_string())),
        None => (title.clone(), None),
    };
    let head = ["The", "A", "An"]
        .iter()
        .find_map(|article| {
            head.strip_suffix(&format!(", {article}"))
                .map(|rest| format!("{article} {rest}"))
        })
        .unwrap_or(head);
    match tail {
        Some(t) => format!("{head} - {t}"),
        None => head,
    }
}

/// The libretro-thumbnails file name of a title: these characters become
/// underscores there.
pub fn thumbnail_name(stem: &str) -> String {
    stem.chars()
        .map(|c| if "&*/:`<>?\\|\"".contains(c) { '_' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_no_intro_names() {
        let n = parse("Chrono Trigger (USA) (Rev 1) [!]");
        assert_eq!(n.title, "Chrono Trigger");
        assert_eq!(n.tags, ["USA", "Rev 1"]);
        assert_eq!(n.disc, None);

        let n = parse("Legend of Zelda, The - A Link to the Past (USA, Europe)");
        assert_eq!(n.title, "The Legend of Zelda - A Link to the Past");
        assert_eq!(n.tags, ["USA, Europe"]);

        let n = parse("super_mario_world");
        assert_eq!(n.title, "super mario world");
        let n = parse("Pokemon - Red Version (USA, Europe) (SGB Enhanced)");
        assert_eq!(n.title, "Pokemon - Red Version");
        let n = parse("Star Fox 2 (Japan) (Proto)");
        assert_eq!(n.tags, ["Japan", "Proto"]);
    }

    #[test]
    fn marks_translations_and_hacks() {
        let n = parse("Chrono Trigger (Japan) [T+Eng1.0_Author]");
        assert_eq!(n.title, "Chrono Trigger");
        assert_eq!(n.tags, ["Japan", "Translation"]);
        assert_eq!(n.kinds().collect::<Vec<_>>(), ["Translation"]);

        let tags = |stem: &str| parse(stem).tags;
        assert_eq!(tags("Game [T-Spa]"), ["Translation"]);
        for hack in ["[h]", "[h1]", "[h1C]", "[hM04]"] {
            assert_eq!(tags(&format!("Game (USA) {hack}")), ["USA", "Hack"]);
        }
        assert_eq!(tags("Game [h1] [h2] (Hack)"), ["Hack"], "marked once");
        assert_eq!(tags("Game [T+Eng] [h1]"), ["Translation", "Hack"]);
        assert_eq!(tags("Game [Hack by Author]"), ["Hack"]);
        // Round brackets inside a square one stay inside it.
        for stem in [
            "Legend of Zelda, The [T+Eng(partial)]",
            "Legend of Zelda, The [T+Eng1.0 (Author)]",
            "Legend of Zelda, The [T+Eng (x)]",
        ] {
            let n = parse(stem);
            assert_eq!(n.title, "The Legend of Zelda", "{stem}");
            assert_eq!(n.tags, ["Translation"], "{stem}");
        }
        // Trainers, other words and round brackets say neither.
        for other in ["[t1]", "[!]", "[homebrew]", "(h1)", "(T-En)"] {
            assert!(tags(&format!("Game {other}")).is_empty(), "{other}");
        }
    }

    #[test]
    fn marks_switch_updates_dlc_and_numbered_pre_releases() {
        let tags = |stem: &str| parse(stem).tags;
        assert_eq!(tags("Game [0100ABCD12340000][v0]"), ["V0"]);
        assert_eq!(
            tags("Game [0100ABCD12340800][v131072]"),
            ["Update", "V131072"]
        );
        assert_eq!(tags("Game [0100abcd12341001][v0]"), ["DLC", "V0"]);
        assert_eq!(
            tags("Game (Update) [0100ABCD12340800]"),
            ["Update"],
            "marked once"
        );
        assert_eq!(tags("Game (DLC)"), ["DLC"]);
        // Other consoles' title ids say nothing this way.
        assert!(tags("Game [0004000000030800]").is_empty());
        assert_eq!(tags("Game (USA) (Beta 2)"), ["USA", "Beta"]);
        assert_eq!(parse("Game [0100ABCD12340800]").title, "Game");
    }

    #[test]
    fn finds_discs_and_groups_them() {
        let a = parse("Final Fantasy VII (USA) (Disc 1)");
        let b = parse("Final Fantasy VII (USA) (Disc 2)");
        assert_eq!(a.disc, Some(1));
        assert_eq!(b.disc, Some(2));
        assert_eq!(a.group, b.group);
        assert_eq!(a.title, "Final Fantasy VII");
        let c = parse("Riven (Disk 3 of 5)");
        assert_eq!(c.disc, Some(3));
        let d = parse("Game (Disc B)");
        assert_eq!(d.disc, Some(2));
    }

    #[test]
    fn thumbnail_names_replace_reserved_characters() {
        assert_eq!(thumbnail_name("Q*bert: Qubes"), "Q_bert_ Qubes");
    }
}
