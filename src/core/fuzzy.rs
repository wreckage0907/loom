//! Fuzzy ranking for the artifact menu.
//!
//! A thin, deterministic wrapper over `nucleo-matcher` (the matcher behind
//! Helix): smart case, Unicode normalization, and plain fuzzy atoms only, so
//! fzf operators such as `!` or `^` are ordinary characters. Each
//! whitespace-separated word must match on its own.

use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

/// Rank `haystacks` against `query`, best first. Ties keep input order. A
/// query with no words returns every index in input order with score 0.
pub fn rank<S: AsRef<str>>(query: &str, haystacks: &[S]) -> Vec<(usize, u32)> {
    if query.split_whitespace().next().is_none() {
        return (0..haystacks.len()).map(|index| (index, 0)).collect();
    }
    let pattern = Pattern::new(
        query,
        CaseMatching::Smart,
        Normalization::Smart,
        AtomKind::Fuzzy,
    );
    let mut matcher = Matcher::new(Config::DEFAULT);
    let mut buf = Vec::new();
    let mut ranked: Vec<(usize, u32)> = haystacks
        .iter()
        .enumerate()
        .filter_map(|(index, haystack)| {
            pattern
                .score(Utf32Str::new(haystack.as_ref(), &mut buf), &mut matcher)
                .map(|score| (index, score))
        })
        .collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    ranked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_closer_matches_first() {
        let haystacks = [
            "order states diagram",
            "release notes doc",
            "onboarding notes",
        ];
        let ranked = rank("notes", &haystacks);
        let order: Vec<usize> = ranked.iter().map(|(index, _)| *index).collect();
        assert_eq!(order.len(), 2);
        assert!(order.contains(&1) && order.contains(&2));
        assert_eq!(rank("rlsnt", &haystacks)[0].0, 1);
        assert!(rank("zzz", &haystacks).is_empty());
    }

    #[test]
    fn every_word_must_match_and_case_is_smart() {
        let haystacks = ["Checkout flow · penny", "checkout · frappe-ui"];
        assert_eq!(rank("checkout penny", &haystacks).len(), 1);
        assert_eq!(rank("checkout", &haystacks).len(), 2);
        assert_eq!(rank("Checkout", &haystacks).len(), 1);
        assert_eq!(rank("!penny", &haystacks).len(), 0, "operators are literal");
    }

    #[test]
    fn blank_query_keeps_order() {
        assert_eq!(rank("  ", &["b", "a"]), vec![(0, 0), (1, 0)]);
    }
}
