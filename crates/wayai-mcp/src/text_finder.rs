use wayai_core::{Command, CommandSink, request};
use wayai_find::{Found, Source, a11y_tree, matching, ocr};

use crate::image;
use crate::lookup::{Lookup, SourceChoice};

/// Finds UI elements by text: in the visible app's accessibility tree on wayai's private
/// AT-SPI bus, or by OCR of the screen.
#[derive(Debug, Clone)]
pub struct TextFinder {
    /// The private AT-SPI bus; `None` if it could not start.
    a11y_address: Option<String>,
    /// Tesseract language, e.g. "eng".
    ocr_lang: String,
}

impl TextFinder {
    #[must_use]
    pub fn new(a11y_address: Option<String>, ocr_lang: impl Into<String>) -> Self {
        Self {
            a11y_address,
            ocr_lang: ocr_lang.into(),
        }
    }

    /// Looks for `query`, the accessibility tree first unless `choice` says otherwise.
    ///
    /// # Errors
    /// The screen cannot be captured, or OCR was needed and failed.
    pub async fn find(
        &self,
        sink: &dyn CommandSink,
        query: &str,
        choice: SourceChoice,
    ) -> Result<Lookup, String> {
        let screen = request(sink, Command::CleanScreenshot)
            .await
            .map_err(|err| err.to_string())?;
        let mut notes = Vec::new();
        if choice != SourceChoice::Ocr {
            let found = self
                .in_tree(sink, query, screen.resolution(), &mut notes)
                .await;
            if !found.is_empty() || choice == SourceChoice::Accessibility {
                let source = (!found.is_empty()).then_some(Source::Accessibility);
                return Ok(Lookup {
                    found,
                    source,
                    notes,
                });
            }
        }
        let png = image::encode_png(&screen).map_err(|err| err.to_string())?;
        match ocr::read(&png, &self.ocr_lang).await {
            Ok(runs) => {
                let found = matching::in_ocr(query, &runs);
                let source = (!found.is_empty()).then_some(Source::Ocr);
                Ok(Lookup {
                    found,
                    source,
                    notes,
                })
            }
            Err(err) if notes.is_empty() => Err(err.to_string()),
            Err(err) => {
                notes.push(err.to_string());
                Ok(Lookup {
                    found: Vec::new(),
                    source: None,
                    notes,
                })
            }
        }
    }

    /// Matches in the visible app's accessibility tree; explains in `notes` when there are
    /// none to look at.
    async fn in_tree(
        &self,
        sink: &dyn CommandSink,
        query: &str,
        screen: wayai_core::Resolution,
        notes: &mut Vec<String>,
    ) -> Vec<Found> {
        let Some(address) = &self.a11y_address else {
            notes.push("the accessibility bus is not running, so OCR was used".to_owned());
            return Vec::new();
        };
        let apps = match request(sink, Command::ListApps).await {
            Ok(apps) => apps,
            Err(err) => {
                notes.push(err.to_string());
                return Vec::new();
            }
        };
        let Some(app) = apps.into_iter().find(|app| app.visible) else {
            notes.push("no app is visible".to_owned());
            return Vec::new();
        };
        match a11y_tree::elements(address, app.pid, screen).await {
            Ok(elements) if elements.is_empty() => notes.push(format!(
                "app {} exposes no accessibility tree (toolkits such as Chromium and Java need \
                 it switched on), so OCR was used",
                app.id
            )),
            Ok(elements) => return matching::in_elements(query, &elements),
            Err(err) => notes.push(err.to_string()),
        }
        Vec::new()
    }
}
