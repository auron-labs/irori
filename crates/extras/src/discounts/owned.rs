//! Rules shared by the Deals tab and the price watcher: which deals the user
//! already owns, whether a price is at its historical low, and the key a
//! watched game is kept under.

use std::collections::HashSet;

use irori_core::sort_key;

/// Whether a deal relates to a library title: exact match or edition/DLC prefix match.
/// `owned` holds [`sort_key`]s of the library's titles.
pub fn relates_to_library(title: &str, owned: &HashSet<String>) -> bool {
    let key = sort_key(title);
    if owned.contains(&key) {
        return true;
    }
    owned.iter().any(|o| {
        o.chars().count() >= 4
            && key
                .strip_prefix(o.as_str())
                .is_some_and(|rest| rest.starts_with([' ', ':', '-', '—', '–']))
    })
}

/// Whether a deal is exactly a game in the library (not an edition or DLC of one).
pub fn is_owned_base_game(title: &str, owned: &HashSet<String>) -> bool {
    owned.contains(&sort_key(title))
}

/// Whether `current_cents` is at (within one cent of) a known, non-zero historical low.
pub fn is_at_historical_low(current_cents: Option<u64>, historical_cents: Option<u64>) -> bool {
    let (Some(cur), Some(low)) = (current_cents, historical_cents) else {
        return false;
    };
    low > 0 && cur <= low.saturating_add(1)
}

/// The key a game is watched under: its Steam app id when known (GG.deals
/// prices by it), else its GOG product id, else its normalised title.
/// Empty ids count as unknown. The Deals tab and the price check agree on it.
pub fn watch_key(steam_app_id: Option<&str>, gog_id: Option<&str>, title: &str) -> String {
    fn known(id: Option<&str>) -> Option<&str> {
        id.map(str::trim).filter(|id| !id.is_empty())
    }
    match (known(steam_app_id), known(gog_id)) {
        (Some(steam), _) => format!("steam:{steam}"),
        (None, Some(gog)) => format!("gog:{gog}"),
        (None, None) => format!("title:{}", sort_key(title)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watch_key_prefers_steam_then_gog_then_title() {
        assert_eq!(
            watch_key(Some("1145360"), Some("1"), "Hades"),
            "steam:1145360"
        );
        assert_eq!(
            watch_key(None, Some("1207658924"), "Hades"),
            "gog:1207658924"
        );
        assert_eq!(
            watch_key(Some(" "), None, "Hades II"),
            format!("title:{}", sort_key("Hades II"))
        );
        assert_eq!(
            watch_key(Some(""), Some(""), "HADES"),
            watch_key(None, None, "hades")
        );
    }

    #[test]
    fn detects_historical_low_matches_safely() {
        assert!(is_at_historical_low(Some(1999), Some(1999)));
        assert!(is_at_historical_low(Some(2000), Some(1999)));
        assert!(!is_at_historical_low(Some(2499), Some(1999)));
        assert!(!is_at_historical_low(Some(289), Some(0)));
        assert!(!is_at_historical_low(None, Some(1999)));
    }

    #[test]
    fn owned_titles_match_exactly_or_as_editions() {
        let owned: HashSet<String> = ["The Witcher 3: Wild Hunt", "Hades"]
            .into_iter()
            .map(sort_key)
            .collect();
        assert!(is_owned_base_game("Hades", &owned));
        assert!(!is_owned_base_game("Hades II", &owned));
        assert!(relates_to_library(
            "The Witcher 3: Wild Hunt - Hearts of Stone",
            &owned
        ));
        assert!(!relates_to_library("Witchery", &owned));
        assert!(!relates_to_library("Unrelated Game", &owned));
    }
}
