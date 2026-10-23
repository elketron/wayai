//! Picking the element `click_text` clicks among the matches of a lookup.

use wayai_find::{Found, MatchKind};

use crate::views;

/// The position in `found` (ranked, best first) to click: `index` (from 1) if given;
/// otherwise the only exact match, preferring those in an open popup menu, or the only
/// partial one. Several equally good matches are an error listing them, so the agent can
/// pass `index` or `role`.
pub fn choose(found: &[Found], index: Option<usize>, text: &str) -> Result<usize, String> {
    if found.is_empty() {
        return Err(format!("no element with the text {text:?} is on screen"));
    }
    if let Some(index) = index {
        return (1..=found.len())
            .contains(&index)
            .then(|| index - 1)
            .ok_or_else(|| {
                format!(
                    "index {index} is out of range; there are {} matches",
                    found.len()
                )
            });
    }
    let best = if found.iter().any(|f| f.kind == MatchKind::Exact) {
        MatchKind::Exact
    } else {
        MatchKind::Partial
    };
    let any_popup = found.iter().any(|f| f.kind == best && f.element.in_popup);
    let candidates: Vec<usize> = (0..found.len())
        .filter(|&i| found[i].kind == best && (!any_popup || found[i].element.in_popup))
        .collect();
    if let [only] = candidates[..] {
        return Ok(only);
    }
    let listed: Vec<String> = candidates
        .iter()
        .take(10)
        .map(|&i| views::found_line(i + 1, &found[i]))
        .collect();
    Err(format!(
        "{} elements match {text:?}; pass index (or role) to pick one:\n{}",
        candidates.len(),
        listed.join("\n")
    ))
}

#[cfg(test)]
mod tests {
    use wayai_core::{Region, Resolution, ScreenPoint};
    use wayai_find::{Element, Source};

    use super::*;

    fn found(text: &str, kind: MatchKind, in_popup: bool) -> Found {
        Found {
            element: Element {
                text: text.to_owned(),
                role: Some("menu item".to_owned()),
                region: Region::new(ScreenPoint::new(0, 0), Resolution::new(10, 10).unwrap()),
                in_popup,
                source: Source::Accessibility,
            },
            kind,
        }
    }

    #[test]
    fn a_single_exact_match_wins_over_partial_ones() {
        let matches = [
            found("Save", MatchKind::Exact, false),
            found("Save As", MatchKind::Partial, false),
        ];
        assert_eq!(choose(&matches, None, "save"), Ok(0));
    }

    #[test]
    fn an_open_menu_breaks_a_tie() {
        let matches = [
            found("New", MatchKind::Exact, true),
            found("New", MatchKind::Exact, false),
        ];
        assert_eq!(choose(&matches, None, "new"), Ok(0));
    }

    #[test]
    fn ties_are_listed_and_index_picks_one() {
        let matches = [
            found("Close Tab", MatchKind::Partial, false),
            found("Close Window", MatchKind::Partial, false),
        ];

        let tie = choose(&matches, None, "close").unwrap_err();

        assert!(tie.starts_with("2 elements match"), "{tie}");
        assert!(tie.contains("2. menu item \"Close Window\""), "{tie}");
        assert_eq!(choose(&matches, Some(2), "close"), Ok(1));
        assert!(choose(&matches, Some(3), "close").is_err());
        assert!(choose(&[], None, "close").is_err());
    }
}
