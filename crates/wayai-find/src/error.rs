use thiserror::Error;

/// Why elements could not be looked up. Written for the agent.
#[derive(Debug, Error)]
pub enum FindError {
    #[error("the accessibility bus could not start: {0}")]
    BusStart(String),
    #[error("could not read the accessibility tree: {0}")]
    Accessibility(String),
    #[error("tesseract is not installed, so text cannot be found by OCR")]
    OcrMissing,
    #[error(
        "tesseract has no {lang:?} language data; install it (e.g. the tesseract-data-{lang} \
         package)"
    )]
    OcrLanguageMissing { lang: String },
    #[error("OCR failed: {0}")]
    Ocr(String),
}
