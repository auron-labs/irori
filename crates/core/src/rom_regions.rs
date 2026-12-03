//! Which regions' ROM versions the user prefers, named as ROM badges name
//! them (`USA`, `Europe`).

use crate::age_rating::split_locale;

/// The order every derived preference ends with.
const FALLBACK: &[&str] = &["World", "USA", "Europe", "Japan"];

/// The regions a country (ISO 3166 code) gets its releases under, best first.
fn of_country(country: &str) -> &'static [&'static str] {
    match country {
        "US" => &["USA"],
        "CA" => &["Canada", "USA"],
        "AR" | "BO" | "CL" | "CO" | "CR" | "DO" | "EC" | "GT" | "HN" | "MX" | "NI" | "PA"
        | "PE" | "PR" | "PY" | "SV" | "UY" | "VE" => &["Latin America", "USA"],
        "BR" => &["Brazil"],
        "JP" => &["Japan"],
        "KR" => &["Korea"],
        "CN" => &["China", "Asia"],
        "TW" => &["Taiwan", "Asia"],
        "HK" => &["Hong Kong", "Asia"],
        "AU" | "NZ" => &["Australia", "Europe"],
        "GB" => &["Europe", "UK"],
        "FR" => &["Europe", "France"],
        "AT" | "DE" => &["Europe", "Germany"],
        "ES" => &["Europe", "Spain"],
        "IT" => &["Europe", "Italy"],
        "NL" => &["Europe", "Netherlands"],
        "SE" => &["Europe", "Sweden", "Scandinavia"],
        "DK" | "FI" | "NO" => &["Europe", "Scandinavia"],
        "RU" => &["Russia", "Europe"],
        "AL" | "BA" | "BE" | "BG" | "CH" | "CY" | "CZ" | "EE" | "GR" | "HR" | "HU" | "IE"
        | "IS" | "LT" | "LU" | "LV" | "MD" | "ME" | "MK" | "MT" | "PL" | "PT" | "RO" | "RS"
        | "SI" | "SK" | "TR" | "UA" => &["Europe"],
        _ => &[],
    }
}

/// The regions with releases in a language (ISO 639 code), for after the
/// country's, or when the locale names none.
fn of_language(language: &str) -> &'static [&'static str] {
    match language {
        "fr" => &["Europe", "France"],
        "de" => &["Europe", "Germany"],
        "es" => &["Europe", "Spain"],
        "it" => &["Europe", "Italy"],
        "nl" => &["Europe", "Netherlands"],
        "sv" => &["Europe", "Sweden", "Scandinavia"],
        "da" | "fi" | "nb" | "nn" | "no" => &["Europe", "Scandinavia"],
        "ru" => &["Russia", "Europe"],
        "ja" => &["Japan"],
        "ko" => &["Korea"],
        "zh" => &["China", "Asia"],
        "sr" | "tr" | "uk" => &["Europe"],
        _ => &[],
    }
}

/// The regions whose ROM version plays by default, best first: `chosen`
/// (`iroriPreferredRegions`) as it is, or when empty the order the system's
/// `locale` (`en-GB`, `pt_BR.UTF-8`) suggests.
pub fn preferred_regions(chosen: &[String], locale: Option<&str>) -> Vec<String> {
    if !chosen.is_empty() {
        return chosen.to_vec();
    }
    let locale = locale.unwrap_or_default();
    let (language, country) = split_locale(locale);
    // `es-419` is Latin America's Spanish: a numbered area, not a country,
    // and not Spain's releases.
    let (country, language) = if locale.split(['.', '@', '_', '-']).any(|p| p == "419") {
        (of_country("MX"), &[][..])
    } else {
        let country = country.as_deref().map_or(&[][..], of_country);
        (country, of_language(&language))
    };
    let mut order: Vec<String> = Vec::new();
    for region in country.iter().chain(language).chain(FALLBACK) {
        if !order.iter().any(|r| r == region) {
            order.push((*region).to_string());
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_follows_the_locale_unless_the_user_set_one() {
        let order = |locale| preferred_regions(&[], Some(locale));
        assert_eq!(order("en-GB"), ["Europe", "UK", "World", "USA", "Japan"]);
        assert_eq!(order("en_US.UTF-8"), ["USA", "World", "Europe", "Japan"]);
        assert_eq!(order("ja-JP"), ["Japan", "World", "USA", "Europe"]);
        assert_eq!(
            order("pt-BR"),
            ["Brazil", "World", "USA", "Europe", "Japan"]
        );
        // The country's release region, then its language's own releases.
        assert_eq!(
            order("fr-FR"),
            ["Europe", "France", "World", "USA", "Japan"]
        );
        assert_eq!(
            order("fr-CA"),
            ["Canada", "USA", "Europe", "France", "World", "Japan"]
        );
        // No country: the language alone.
        assert_eq!(order("de"), ["Europe", "Germany", "World", "USA", "Japan"]);
        for locale in ["tr-TR", "uk-UA"] {
            assert_eq!(order(locale), ["Europe", "World", "USA", "Japan"]);
        }
        assert_eq!(
            order("es-419"),
            ["Latin America", "USA", "World", "Europe", "Japan"]
        );
        let fallback = ["World", "USA", "Europe", "Japan"];
        assert_eq!(order("C"), fallback);
        assert_eq!(preferred_regions(&[], None), fallback);

        let set = ["Japan".to_string(), "USA".to_string()];
        assert_eq!(preferred_regions(&set, Some("en-GB")), set);
    }
}
