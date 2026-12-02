//! Rules shared by the Deals tab and the price watcher: which deals the user
//! already owns, and whether a price is at its historical low.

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
            && key.starts_with(o.as_str())
            && key[o.len()..].starts_with([' ', ':', '-', '—', '–'])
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

#[cfg(test)]
mod tests {
    use super::*;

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
