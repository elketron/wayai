//! OCR on a real screen crop (Android settings in the emulator). Needs `tesseract` with
//! English data; passes trivially without them.

use wayai_find::{FindError, MatchKind, matching, ocr};

const SETTINGS: &[u8] = include_bytes!("fixtures/android-settings.png");

async fn runs() -> Option<Vec<Vec<ocr::Word>>> {
    match ocr::read(SETTINGS, "eng").await {
        Ok(runs) => Some(runs),
        Err(FindError::OcrMissing | FindError::OcrLanguageMissing { .. }) => None,
        Err(err) => panic!("OCR failed: {err}"),
    }
}

#[tokio::test]
async fn labels_are_found_with_their_boxes() {
    let Some(runs) = runs().await else {
        return;
    };

    let found = matching::in_ocr("display size and text", &runs);

    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, MatchKind::Exact);
    let region = found[0].element.region;
    // The label spans about x 24-206, y 179-197 in the crop.
    assert!((20..30).contains(&region.origin().x()), "{region}");
    assert!((172..186).contains(&region.origin().y()), "{region}");
    assert!((170..200).contains(&region.size().width()), "{region}");
}

#[tokio::test]
async fn part_of_a_line_matches_partially() {
    let Some(runs) = runs().await else {
        return;
    };

    let found = matching::in_ocr("bedtime", &runs);

    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, MatchKind::Partial);
    assert_eq!(found[0].element.text, "Bedtime", "the box is just the word");
}
