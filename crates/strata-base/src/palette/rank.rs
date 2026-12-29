//! Fuzzy matching and ranking for the palette.
//!
//! The UI sends the query with every entry it can show (a few hundred) and
//! gets back the best matches in order. Matching is a subsequence match
//! scored by an exact dynamic program (so "gc" prefers the word starts of
//! "git commit" over scattered letters), then combined with the entry's
//! frecency. Ranking lives here, not in QML, so it is tested and so the
//! frecency data never has to leave the daemon.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

const MATCH: f64 = 16.0;
const BOUNDARY_BONUS: f64 = 10.0;
const CONSECUTIVE_BONUS: f64 = 8.0;
const GAP_PENALTY: f64 = 1.0;
const LEADING_PENALTY: f64 = 0.5;
const PREFIX_BONUS: f64 = 30.0;
const EXACT_BONUS: f64 = 50.0;
/// A hit in the secondary text (description, keywords) counts for less than
/// one in the label.
const EXTRA_WEIGHT: f64 = 0.5;

/// One frecency use is worth this many match points...
const FRECENCY_WEIGHT: f64 = 40.0;
/// ...on a log scale, capped, so a favourite wins between comparable matches
/// but never beats a clearly better match.
const FRECENCY_CAP: f64 = 120.0;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub kind: String,
    /// Identifies the entry within its kind; the key frecency is stored under.
    pub key: String,
    pub label: String,
    /// Secondary text that can match too (an app's description and keywords).
    #[serde(default)]
    pub extra: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Ranked {
    /// Index into the items the caller sent.
    pub index: usize,
    pub score: f64,
    /// Character positions in the label that matched, for highlighting.
    pub positions: Vec<usize>,
}

fn is_boundary(prev: Option<char>, c: char) -> bool {
    match prev {
        None => true,
        Some(p) => !p.is_alphanumeric() || (p.is_lowercase() && c.is_uppercase()),
    }
}

/// Case folding for matching: one character in, one out, applied to the query
/// and the text alike, so positions stay aligned with the original text and a
/// character whose lowercase form is longer (`İ`) still matches itself.
fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Scores `query` as a case-insensitive subsequence of `text`; `None` if it
/// is not one. Returns the score and the matched character positions.
pub fn fuzzy(query: &str, text: &str) -> Option<(f64, Vec<usize>)> {
    let q: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(fold)
        .collect();
    if q.is_empty() {
        return Some((0.0, Vec::new()));
    }
    let t: Vec<char> = text.chars().collect();
    let lower: Vec<char> = t.iter().copied().map(fold).collect();
    let (n, m) = (t.len(), q.len());
    if m > n {
        return None;
    }
    let bonus: Vec<f64> = (0..n)
        .map(|i| {
            if is_boundary(i.checked_sub(1).map(|p| t[p]), t[i]) {
                BOUNDARY_BONUS
            } else {
                0.0
            }
        })
        .collect();

    // best[j][i]: the best score with q[j] matched at text[i]; from[j][i]:
    // where q[j-1] matched on that path.
    const NONE: f64 = f64::NEG_INFINITY;
    let mut best = vec![vec![NONE; n]; m];
    let mut from = vec![vec![usize::MAX; n]; m];
    for i in 0..n {
        if lower[i] == q[0] {
            best[0][i] = MATCH + bonus[i] - LEADING_PENALTY * i as f64;
        }
    }
    for j in 1..m {
        // The best earlier match of q[j-1], discounted by the gap to here.
        let mut run = NONE;
        let mut run_at = usize::MAX;
        for i in j..n {
            run -= GAP_PENALTY;
            if best[j - 1][i - 1] > run {
                run = best[j - 1][i - 1];
                run_at = i - 1;
            }
            if lower[i] != q[j] || run == NONE {
                continue;
            }
            let mut prev = (run, run_at);
            let consecutive = best[j - 1][i - 1] + CONSECUTIVE_BONUS;
            if consecutive > prev.0 {
                prev = (consecutive, i - 1);
            }
            best[j][i] = MATCH + bonus[i] + prev.0;
            from[j][i] = prev.1;
        }
    }

    let (mut at, mut score) = (usize::MAX, NONE);
    for (i, &candidate) in best[m - 1].iter().enumerate() {
        if candidate > score {
            score = candidate;
            at = i;
        }
    }
    if at == usize::MAX {
        return None;
    }
    let mut positions = vec![0; m];
    for j in (0..m).rev() {
        positions[j] = at;
        if j > 0 {
            at = from[j][at];
        }
    }

    if positions[0] == 0 && positions.windows(2).all(|w| w[1] == w[0] + 1) {
        score += PREFIX_BONUS;
        if m == n {
            score += EXACT_BONUS;
        }
    }
    Some((score, positions))
}

/// The frecency contribution to a rank.
pub fn boost(frecency: f64) -> f64 {
    (FRECENCY_WEIGHT * (1.0 + frecency.max(0.0)).ln()).min(FRECENCY_CAP)
}

/// Orders `items` for `query`, best first, dropping non-matches. With an
/// empty query everything matches and frecency alone decides, then the order
/// the caller gave (so the UI controls the kind order for never-used entries).
pub fn rank(
    query: &str,
    items: &[Item],
    frecency: &HashMap<(String, String), f64>,
    limit: usize,
) -> Vec<Ranked> {
    let mut out: Vec<Ranked> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let (matched, positions) = match fuzzy(query, &item.label) {
                Some(hit) => hit,
                None if !item.extra.is_empty() => {
                    let (score, _) = fuzzy(query, &item.extra)?;
                    (score * EXTRA_WEIGHT, Vec::new())
                }
                None => return None,
            };
            let used = frecency
                .get(&(item.kind.clone(), item.key.clone()))
                .copied()
                .unwrap_or(0.0);
            Some(Ranked {
                index,
                score: matched + boost(used),
                positions,
            })
        })
        .collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.index.cmp(&b.index)));
    out.truncate(limit);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: &str, key: &str, label: &str) -> Item {
        Item {
            kind: kind.into(),
            key: key.into(),
            label: label.into(),
            extra: String::new(),
        }
    }

    fn labels<'a>(items: &'a [Item], ranked: &[Ranked]) -> Vec<&'a str> {
        ranked
            .iter()
            .map(|r| items[r.index].label.as_str())
            .collect()
    }

    #[test]
    fn subsequence_or_nothing() {
        assert!(fuzzy("fx", "Firefox").is_some());
        assert!(fuzzy("xf", "Firefox").is_none());
        assert!(fuzzy("firefoxx", "Firefox").is_none());
        assert!(fuzzy("FIRE", "firefox").is_some());
    }

    #[test]
    fn positions_point_at_the_matched_letters() {
        let (_, positions) = fuzzy("gc", "Git Commit").unwrap();
        // Word starts, not the scattered "i".."c".
        assert_eq!(positions, vec![0, 4]);
    }

    #[test]
    fn word_starts_and_runs_beat_scatter() {
        let (word_starts, _) = fuzzy("gc", "git commit").unwrap();
        let (scatter, _) = fuzzy("gc", "magic").unwrap();
        assert!(word_starts > scatter);
        let (run, _) = fuzzy("fire", "firefox").unwrap();
        let (apart, _) = fuzzy("fire", "file reader").unwrap();
        assert!(run > apart);
    }

    #[test]
    fn exact_and_prefix_matches_lead() {
        let items = [
            item("app", "a", "Terminal emulator"),
            item("app", "b", "Term"),
            item("app", "c", "Alacritty term"),
        ];
        let ranked = rank("term", &items, &HashMap::new(), 10);
        assert_eq!(
            labels(&items, &ranked),
            ["Term", "Terminal emulator", "Alacritty term"]
        );
    }

    #[test]
    fn camel_case_humps_count_as_word_starts() {
        assert!(fuzzy("vc", "VisualCode").unwrap().0 > fuzzy("vc", "vivace").unwrap().0);
    }

    #[test]
    fn non_matches_are_dropped_and_extra_text_can_match() {
        let mut browser = item("app", "ff", "Firefox");
        browser.extra = "Web Browser internet".into();
        let items = [browser, item("app", "t", "Terminal")];
        let ranked = rank("browser", &items, &HashMap::new(), 10);
        assert_eq!(labels(&items, &ranked), ["Firefox"]);
        assert!(ranked[0].positions.is_empty());
    }

    #[test]
    fn frecency_breaks_ties_between_comparable_matches() {
        let items = [item("app", "a", "Files"), item("app", "b", "Firefox")];
        let mut used = HashMap::new();
        assert_eq!(
            labels(&items, &rank("fi", &items, &used, 10)),
            ["Files", "Firefox"]
        );
        used.insert(("app".to_string(), "b".to_string()), 5.0);
        assert_eq!(
            labels(&items, &rank("fi", &items, &used, 10)),
            ["Firefox", "Files"]
        );
    }

    #[test]
    fn frecency_never_beats_a_much_better_match() {
        let items = [item("app", "a", "Zathura"), item("app", "b", "Firefox")];
        let mut used = HashMap::new();
        used.insert(("app".to_string(), "a".to_string()), 1.0e6);
        let ranked = rank("fire", &items, &used, 10);
        assert_eq!(labels(&items, &ranked), ["Firefox"]);
        // Even an enormous count adds a bounded amount.
        assert!(boost(1.0e12) <= FRECENCY_CAP);
        assert_eq!(boost(0.0), 0.0);
    }

    #[test]
    fn empty_query_orders_by_frecency_then_caller_order() {
        let items = [
            item("project", "p", "alpha"),
            item("app", "a", "Beta"),
            item("app", "c", "Gamma"),
        ];
        let mut used = HashMap::new();
        used.insert(("app".to_string(), "c".to_string()), 2.0);
        let ranked = rank("", &items, &used, 10);
        assert_eq!(labels(&items, &ranked), ["Gamma", "alpha", "Beta"]);
    }

    #[test]
    fn limit_truncates() {
        let items: Vec<Item> = (0..20)
            .map(|i| item("app", &i.to_string(), "app"))
            .collect();
        assert_eq!(rank("a", &items, &HashMap::new(), 5).len(), 5);
    }

    #[test]
    fn a_few_hundred_entries_rank_quickly() {
        let items: Vec<Item> = (0..600)
            .map(|i| {
                item(
                    "app",
                    &i.to_string(),
                    &format!("Some Application Name {i} with words"),
                )
            })
            .collect();
        let start = std::time::Instant::now();
        for _ in 0..20 {
            rank("sanw", &items, &HashMap::new(), 50);
        }
        // 20 full rankings of 600 entries; generous, to stay unflaky in CI.
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn non_ascii_labels_do_not_panic() {
        assert!(fuzzy("İ", "İstanbul").is_some());
        assert!(fuzzy("ü", "Übung").is_some());
        assert!(fuzzy("日", "日本語").is_some());
    }
}
