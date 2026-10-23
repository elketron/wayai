//! Matching a query against element texts, and ranking the matches.

use wayai_core::{Region, Resolution, ScreenPoint};

use crate::ocr::Word;
use crate::{Element, Found, MatchKind, Source};

/// Text compared case-insensitively with spaces collapsed, ignoring a trailing ellipsis or
/// colon and the `&` some toolkits use to mark access keys.
#[must_use]
pub fn normalize(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let joined = words.join(" ").replace('&', "").to_lowercase();
    joined
        .trim_end_matches(['…', ':'])
        .trim_end_matches("...")
        .trim()
        .to_owned()
}

/// How `text` matches the normalized `query`, if it does.
#[must_use]
pub fn match_kind(query: &str, text: &str) -> Option<MatchKind> {
    let text = normalize(text);
    if text == query {
        return Some(MatchKind::Exact);
    }
    (!query.is_empty() && text.contains(query)).then_some(MatchKind::Partial)
}

/// The elements whose text matches `query`, best first.
#[must_use]
pub fn in_elements(query: &str, elements: &[Element]) -> Vec<Found> {
    let query = normalize(query);
    let mut found: Vec<Found> = elements
        .iter()
        .filter_map(|element| {
            let kind = match_kind(&query, &element.text)?;
            Some(Found {
                element: element.clone(),
                kind,
            })
        })
        .collect();
    rank(&mut found);
    found
}

/// Spans of recognized words matching `query`, best first. A run of words (one label, as
/// far as OCR can tell) that spells the query is an exact match; consecutive words spelling
/// it inside a longer run are a partial match with their own box; a run merely containing
/// the query (inside a word) is a partial match of the whole run.
#[must_use]
pub fn in_ocr(query: &str, runs: &[Vec<Word>]) -> Vec<Found> {
    let query = normalize(query);
    let span = query.split(' ').count();
    let mut found = Vec::new();
    for run in runs {
        let spans: Vec<Found> = (0..run.len())
            .filter_map(|start| {
                let words = run.get(start..start + span)?;
                let text = joined(words);
                let kind = if words.len() == run.len() {
                    MatchKind::Exact
                } else {
                    MatchKind::Partial
                };
                (normalize(&text) == query).then(|| ocr_found(text, words, kind))
            })
            .collect();
        if !spans.is_empty() {
            found.extend(spans);
            continue;
        }
        let text = joined(run);
        if match_kind(&query, &text).is_some() {
            found.push(ocr_found(text, run, MatchKind::Partial));
        }
    }
    rank(&mut found);
    found
}

/// Exact matches first, then those in an open popup menu, then top to bottom, left to
/// right.
pub fn rank(found: &mut [Found]) {
    found.sort_by_key(|found| {
        let origin = found.element.region.origin();
        (found.kind, !found.element.in_popup, origin.y(), origin.x())
    });
}

/// The words' text, space separated.
#[must_use]
pub fn joined(words: &[Word]) -> String {
    let texts: Vec<&str> = words.iter().map(|word| word.text.as_str()).collect();
    texts.join(" ")
}

fn ocr_found(text: String, words: &[Word], kind: MatchKind) -> Found {
    Found {
        element: Element {
            text,
            role: None,
            region: bounds(words),
            in_popup: false,
            source: Source::Ocr,
        },
        kind,
    }
}

/// The box around `words` (never empty).
///
/// # Panics
/// Never: a 1x1 size, the fallback for no words, is always valid.
#[must_use]
pub fn bounds(words: &[Word]) -> Region {
    let left = words
        .iter()
        .map(|w| w.region.origin().x())
        .min()
        .unwrap_or(0);
    let top = words
        .iter()
        .map(|w| w.region.origin().y())
        .min()
        .unwrap_or(0);
    let right = words
        .iter()
        .map(|w| w.region.origin().x() + w.region.size().width())
        .max()
        .unwrap_or(left + 1);
    let bottom = words
        .iter()
        .map(|w| w.region.origin().y() + w.region.size().height())
        .max()
        .unwrap_or(top + 1);
    let size = Resolution::new(right - left, bottom - top)
        .unwrap_or_else(|_| Resolution::new(1, 1).expect("1x1 is valid"));
    Region::new(ScreenPoint::new(left, top), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(x: u32, y: u32, w: u32, h: u32) -> Region {
        Region::new(ScreenPoint::new(x, y), Resolution::new(w, h).unwrap())
    }

    fn element(text: &str, y: u32, in_popup: bool) -> Element {
        Element {
            text: text.to_owned(),
            role: Some("menu item".to_owned()),
            region: region(0, y, 50, 20),
            in_popup,
            source: Source::Accessibility,
        }
    }

    fn word(text: &str, x: u32) -> Word {
        Word {
            text: text.to_owned(),
            region: region(x, 10, 30, 12),
        }
    }

    #[test]
    fn normalizing_ignores_case_spacing_ellipses_and_access_keys() {
        assert_eq!(normalize("  &Open   File…"), "open file");
        assert_eq!(normalize("Save As..."), "save as");
        assert_eq!(normalize("Name:"), "name");
    }

    #[test]
    fn exact_and_popup_matches_rank_first() {
        let elements = [
            element("New Window", 0, false),
            element("New", 40, false),
            element("New", 80, true),
        ];

        let found = in_elements("new", &elements);

        let order: Vec<(&str, u32)> = found
            .iter()
            .map(|f| (f.element.text.as_str(), f.element.region.origin().y()))
            .collect();
        assert_eq!(order, [("New", 80), ("New", 40), ("New Window", 0)]);
        assert_eq!(found[2].kind, MatchKind::Partial);
    }

    #[test]
    fn ocr_spans_spell_multi_word_queries() {
        let runs = [vec![word("Open", 10), word("File", 44)]];

        let found = in_ocr("open file", &runs);

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, MatchKind::Exact);
        assert_eq!(found[0].element.region, region(10, 10, 64, 12));
    }

    #[test]
    fn a_whole_label_beats_the_same_words_in_a_longer_one() {
        let runs = [
            vec![word("Save", 10), word("As", 44)],
            vec![word("Save", 200)],
        ];

        let found = in_ocr("save", &runs);

        let kinds: Vec<(MatchKind, u32)> = found
            .iter()
            .map(|f| (f.kind, f.element.region.origin().x()))
            .collect();
        assert_eq!(kinds, [(MatchKind::Exact, 200), (MatchKind::Partial, 10)]);
        assert_eq!(
            found[1].element.region,
            region(10, 10, 30, 12),
            "just the matching word"
        );
    }
}
