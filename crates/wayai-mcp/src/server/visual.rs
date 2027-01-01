use super::{DEFAULT_TOLERANCE, MAX_WAIT_MS};
use crate::assertion::{self, Expectation, Verdict};
use crate::golden::Golden;
use crate::params::{AssertScreenParams, SaveGoldenParams, ScreenshotParams};
use crate::record_call::Checkpoint;
use crate::tool_result::{ToolResult, failure, json, text};
use crate::{Shared, golden_store, image};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rmcp::{
    ErrorData,
    model::{CallToolResult, ContentBlock},
};
use serde_json::{Value, json as json_value};
use std::fmt::Write;
use std::time::{Duration, SystemTime};
use wayai_core::{
    Command, GoldenName, Region, Resolution, Scale, ScreenPoint, Screenshot, request, visual_diff,
};

pub(super) async fn screenshot(
    shared: &Shared,
    params: ScreenshotParams,
    extensions: rmcp::model::Extensions,
) -> ToolResult {
    let scale = match params.scale.map(Scale::new).transpose() {
        Ok(scale) => scale.unwrap_or(Scale::FULL),
        Err(err) => return failure(err),
    };
    let region = match params.region.map(|r| region(r.x, r.y, r.width, r.height)) {
        Some(Ok(region)) => Some(region),
        Some(Err(err)) => return failure(err),
        None => None,
    };
    let frame = match request(shared.sink.as_ref(), |reply| Command::Snapshot {
        cursor: true,
        reply,
    })
    .await
    {
        Ok(frame) => frame,
        Err(err) => return failure(err),
    };
    let checkpoint = extensions.get::<Checkpoint>().cloned();
    let shot = frame.image;
    let markup = if params.annotations.unwrap_or(true) {
        shared
            .annotations
            .unread_markup(frame.app, shot.resolution())
    } else {
        Vec::new()
    };
    let shot = shot.annotated(&markup);
    let shot = match region.map(|region| shot.crop(region)).transpose() {
        Ok(cropped) => cropped.unwrap_or(shot),
        Err(err) => return failure(err),
    };
    let shot = shot.downscale(scale);
    let mut note = screenshot_note(shot.resolution(), scale, region);
    let png = tokio::task::spawn_blocking(move || encode_capture(&shot, &frame.clean, checkpoint))
        .await
        .map_err(|err| ErrorData::internal_error(err.to_string(), None))?
        .map_err(|err| ErrorData::internal_error(err.to_string(), None))?;
    if !markup.is_empty() {
        note.push_str(" The user's unread annotations are drawn on it in red.");
    }
    Ok(CallToolResult::success(vec![
        ContentBlock::image(png, "image/png"),
        ContentBlock::text(note),
    ]))
}

/// An unmodified full-size image needs just one PNG encode for both outputs.
fn encode_capture(
    shown: &Screenshot,
    clean: &Screenshot,
    checkpoint: Option<Checkpoint>,
) -> Result<String, png::EncodingError> {
    let png = image::encode_png(shown)?;
    let encoded = STANDARD.encode(&png);
    if let Some(slot) = checkpoint {
        let bytes = if std::ptr::eq(shown.rgba(), clean.rgba()) {
            png
        } else {
            image::encode_png(clean)?
        };
        let _ = slot.set(bytes);
    }
    Ok(encoded)
}

pub(super) async fn save_golden(shared: &Shared, params: SaveGoldenParams) -> ToolResult {
    let name = match GoldenName::new(&params.name) {
        Ok(name) => name,
        Err(err) => return failure(err),
    };
    let region = match params.region.map(|r| region(r.x, r.y, r.width, r.height)) {
        Some(Ok(region)) => Some(region),
        Some(Err(err)) => return failure(err),
        None => None,
    };
    let screen = match request(shared.sink.as_ref(), Command::CleanScreenshot).await {
        Ok(screen) => screen,
        Err(err) => return failure(err),
    };
    let image = match region.map(|region| screen.crop(region)) {
        Some(Ok(cropped)) => cropped,
        Some(Err(err)) => return failure(err),
        None => screen.clone(),
    };
    let golden = Golden {
        name,
        image,
        screen: screen.resolution(),
        region,
        saved_at: SystemTime::now(),
    };
    let replaced = match shared.goldens.save(&golden) {
        Ok(replaced) => replaced,
        Err(err) => return failure(err),
    };
    let png = image::png_base64(&golden.image)
        .map_err(|err| ErrorData::internal_error(err.to_string(), None))?;
    let what = golden
        .region
        .map_or_else(|| "the whole screen".to_owned(), |r| format!("region {r}"));
    let verb = if replaced { "Replaced" } else { "Saved" };
    Ok(CallToolResult::success(vec![
        ContentBlock::text(format!(
            "{verb} golden {:?}: {what} of the {} screen. This is what it holds.",
            golden.name.as_str(),
            golden.screen
        )),
        ContentBlock::image(png, "image/png"),
    ]))
}

pub(super) async fn assert_screen(shared: &Shared, params: AssertScreenParams) -> ToolResult {
    let timeout_ms = params.timeout_ms.unwrap_or(0);
    if timeout_ms > MAX_WAIT_MS {
        return failure(format!("timeout_ms can be at most {MAX_WAIT_MS}"));
    }
    let golden = match GoldenName::new(&params.name)
        .map_err(|err| err.to_string())
        .and_then(|name| shared.goldens.load(&name).map_err(|err| err.to_string()))
    {
        Ok(golden) => golden,
        Err(err) => return failure(err),
    };
    let ignore: Result<Vec<Region>, String> = params
        .ignore
        .unwrap_or_default()
        .iter()
        .map(|r| region(r.x, r.y, r.width, r.height))
        .collect();
    let ignore = match ignore {
        Ok(ignore) => ignore,
        Err(err) => return failure(err),
    };
    let expectation = Expectation {
        golden: &golden,
        tolerance: params.tolerance.unwrap_or(DEFAULT_TOLERANCE),
        max_differing: params.max_differing_pixels.unwrap_or(0),
        ignore: &ignore,
        timeout: Duration::from_millis(timeout_ms),
    };
    match assertion::check(shared.sink.as_ref(), &expectation).await {
        Ok(verdict) => verdict_result(&expectation, verdict),
        Err(err) => failure(err),
    }
}

pub(super) fn list_goldens(shared: &Shared) -> ToolResult {
    let goldens = match shared.goldens.list() {
        Ok(goldens) => goldens,
        Err(err) => return failure(err),
    };
    let dir = shared.goldens.dir().display().to_string();
    if goldens.is_empty() {
        return text(format!(
            "No goldens in {dir} yet; save one with save_golden."
        ));
    }
    let listed: Vec<Value> = goldens
        .iter()
        .map(|golden| {
            json_value!({
                "name": golden.name.as_str(),
                "screen": golden.screen.to_string(),
                "region": golden.region.map(|r| r.to_string()),
                "saved_secs_ago": golden_store::age_secs(golden.saved_at),
            })
        })
        .collect();
    json(&json_value!({ "dir": dir, "goldens": listed }))
}

/// The tool result for a visual assertion: success on a match, a tool error with the diff
/// image otherwise.
fn verdict_result(expected: &Expectation<'_>, verdict: Verdict) -> ToolResult {
    let golden = expected.golden;
    let name = golden.name.as_str();
    let limits = format!(
        "allowed {}, tolerance {}",
        expected.max_differing, expected.tolerance
    );
    match verdict {
        Verdict::Match { diff } => text(format!(
            "Matches golden {name:?}: {} of {} compared pixels differ ({limits}).",
            diff.differing, diff.compared
        )),
        Verdict::WrongScreen { actual } => failure(format!(
            "The screen is {actual} but golden {name:?} was saved on a {} screen; switch \
             to the app it was taken from, or save the golden again.",
            golden.screen
        )),
        Verdict::Mismatch { diff, current } => {
            let place = diff.bounds.map_or_else(String::new, |bounds| {
                format!(
                    ", all within {}",
                    assertion::on_screen(golden.region, bounds)
                )
            });
            let picture = visual_diff::diff_image(&golden.image, &current, &diff);
            let png = image::png_base64(&picture)
                .map_err(|err| ErrorData::internal_error(err.to_string(), None))?;
            Ok(CallToolResult::error(vec![
                ContentBlock::text(format!(
                    "Does not match golden {name:?}: {} of {} compared pixels differ \
                     ({limits}){place} (screen coordinates). The image shows golden | \
                     current | differences in red. If the change is intended, save_golden \
                     again.",
                    diff.differing, diff.compared
                )),
                ContentBlock::image(png, "image/png"),
            ]))
        }
    }
}

pub(super) fn region(x: u32, y: u32, width: u32, height: u32) -> Result<Region, String> {
    let size = Resolution::new(width, height).map_err(|err| format!("region size: {err}"))?;
    Ok(Region::new(ScreenPoint::new(x, y), size))
}

/// Tells the agent how image pixels map back to input coordinates.
fn screenshot_note(size: Resolution, scale: Scale, region: Option<Region>) -> String {
    let mut note = format!("{size} screenshot.");
    if let Some(region) = region {
        let origin = region.origin();
        let _ = write!(
            note,
            " Cropped to {region}: add ({}, {}) to image coordinates.",
            origin.x(),
            origin.y()
        );
    }
    if scale != Scale::FULL {
        let factor = scale.get();
        let _ = write!(
            note,
            " Scaled by {factor}: divide image coordinates by {factor} before clicking."
        );
    }
    if region.is_none() && scale == Scale::FULL {
        note.push_str(" Image pixels are input coordinates.");
    }
    note
}
