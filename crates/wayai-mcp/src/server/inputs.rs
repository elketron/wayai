use crate::capture_plan::CapturePlan;
use crate::lookup::{Lookup, SourceChoice};
use crate::params::{
    Action, ButtonParam, ClickParams, ClickTextParams, DragParams, FindTextParams, KeyParams,
    PinchParams, PointParams, ScrollParams, SourceParam, SwipeParams, TypeTextParams,
};
use crate::tool_result::{ToolResult, failure, json, text};
use crate::{Shared, text_choice, views};
use serde_json::json as json_value;
use std::time::Duration;
use wayai_core::{
    Command, CommandError, InputAction, KeyCombo, MouseButton, ScreenPoint, TouchGesture, request,
};

const DEFAULT_SWIPE_MS: u64 = 300;
const DEFAULT_PINCH_MS: u64 = 400;

pub(super) async fn click(shared: &Shared, action: Action<ClickParams>) -> ToolResult {
    let params = action.params;
    let at = ScreenPoint::new(params.x, params.y);
    let button = mouse_button(params.button);
    let done = format!("Clicked {} at {at}.", button_name(params.button));
    input(
        shared,
        InputAction::Click { at, button },
        done,
        action.screenshot_ms,
    )
    .await
}

pub(super) async fn double_click(shared: &Shared, action: Action<ClickParams>) -> ToolResult {
    let params = action.params;
    let at = ScreenPoint::new(params.x, params.y);
    let button = mouse_button(params.button);
    let done = format!("Double-clicked {} at {at}.", button_name(params.button));
    input(
        shared,
        InputAction::DoubleClick { at, button },
        done,
        action.screenshot_ms,
    )
    .await
}

pub(super) async fn drag(shared: &Shared, action: Action<DragParams>) -> ToolResult {
    let params = action.params;
    let from = ScreenPoint::new(params.from_x, params.from_y);
    let to = ScreenPoint::new(params.to_x, params.to_y);
    let button = mouse_button(params.button);
    let done = format!("Dragged from {from} to {to}.");
    input(
        shared,
        InputAction::Drag { from, to, button },
        done,
        action.screenshot_ms,
    )
    .await
}

pub(super) async fn find_text(shared: &Shared, params: FindTextParams) -> ToolResult {
    let lookup = match lookup(shared, &params.text, params.role.as_deref(), params.source).await {
        Ok(lookup) => lookup,
        Err(err) => return failure(err),
    };
    let matches: Vec<views::FoundView> = lookup
        .found
        .iter()
        .enumerate()
        .map(|(i, found)| views::found_view(i + 1, found))
        .collect();
    json(&json_value!({
        "source": lookup.source.map(views::source_name),
        "matches": matches,
        "notes": lookup.notes,
    }))
}

pub(super) async fn click_text(shared: &Shared, action: Action<ClickTextParams>) -> ToolResult {
    // Refuse immediately, even if Drive might end during a slow OCR lookup.
    // `input` and the compositor check again before delivering the click.
    if shared.drive.is_driven() {
        return failure(CommandError::PersonHasControls);
    }
    let params = action.params;
    let lookup = match lookup(shared, &params.text, params.role.as_deref(), params.source).await {
        Ok(lookup) => lookup,
        Err(err) => return failure(err),
    };
    let chosen = match text_choice::choose(&lookup.found, params.index, &params.text) {
        Ok(chosen) => &lookup.found[chosen],
        Err(err) => return failure(with_notes(err, &lookup)),
    };
    let at = views::center(chosen.element.region);
    let button = mouse_button(params.button);
    let done = format!("Clicked {} at {at}.", views::describe(&chosen.element));
    input(
        shared,
        InputAction::Click { at, button },
        done,
        action.screenshot_ms,
    )
    .await
}

pub(super) async fn tap(shared: &Shared, action: Action<PointParams>) -> ToolResult {
    let params = action.params;
    let at = ScreenPoint::new(params.x, params.y);
    let gesture = TouchGesture::tap(at);
    input(
        shared,
        InputAction::Touch(gesture),
        format!("Tapped at {at}."),
        action.screenshot_ms,
    )
    .await
}

pub(super) async fn swipe(shared: &Shared, action: Action<SwipeParams>) -> ToolResult {
    let params = action.params;
    let from = ScreenPoint::new(params.from_x, params.from_y);
    let to = ScreenPoint::new(params.to_x, params.to_y);
    let duration = Duration::from_millis(params.duration_ms.unwrap_or(DEFAULT_SWIPE_MS));
    match TouchGesture::swipe(from, to, duration) {
        Ok(gesture) => {
            let done = format!("Swiped from {from} to {to} in {} ms.", duration.as_millis());
            input(
                shared,
                InputAction::Touch(gesture),
                done,
                action.screenshot_ms,
            )
            .await
        }
        Err(err) => failure(err),
    }
}

pub(super) async fn pinch(shared: &Shared, action: Action<PinchParams>) -> ToolResult {
    let params = action.params;
    let center = ScreenPoint::new(params.x, params.y);
    let duration = Duration::from_millis(params.duration_ms.unwrap_or(DEFAULT_PINCH_MS));
    let gesture = TouchGesture::pinch(center, params.from_distance, params.to_distance, duration);
    match gesture {
        Ok(gesture) => {
            let done = format!(
                "Pinched at {center} from {} to {} pixels apart.",
                params.from_distance, params.to_distance
            );
            input(
                shared,
                InputAction::Touch(gesture),
                done,
                action.screenshot_ms,
            )
            .await
        }
        Err(err) => failure(err),
    }
}

pub(super) async fn scroll(shared: &Shared, action: Action<ScrollParams>) -> ToolResult {
    let params = action.params;
    let at = ScreenPoint::new(params.x, params.y);
    let (dx, dy) = (params.dx, params.dy);
    let done = format!("Scrolled dx={dx} dy={dy} at {at}.");
    input(
        shared,
        InputAction::Scroll { at, dx, dy },
        done,
        action.screenshot_ms,
    )
    .await
}

pub(super) async fn move_pointer(shared: &Shared, action: Action<PointParams>) -> ToolResult {
    let params = action.params;
    let to = ScreenPoint::new(params.x, params.y);
    input(
        shared,
        InputAction::Move { to },
        format!("Moved to {to}."),
        action.screenshot_ms,
    )
    .await
}

pub(super) async fn type_text(shared: &Shared, action: Action<TypeTextParams>) -> ToolResult {
    let params = action.params;
    let done = format!("Typed {} characters.", params.text.chars().count());
    input(
        shared,
        InputAction::TypeText { text: params.text },
        done,
        action.screenshot_ms,
    )
    .await
}

pub(super) async fn key(shared: &Shared, action: Action<KeyParams>) -> ToolResult {
    let params = action.params;
    let combo: KeyCombo = match params.key.parse() {
        Ok(combo) => combo,
        Err(err) => return failure(err),
    };
    let done = format!("Pressed {combo}.");
    input(
        shared,
        InputAction::Key { combo },
        done,
        action.screenshot_ms,
    )
    .await
}

/// Looks `text` up and keeps the matches with `role`, if given.
async fn lookup(
    shared: &Shared,
    text: &str,
    role: Option<&str>,
    source: SourceParam,
) -> Result<Lookup, String> {
    if text.trim().is_empty() {
        return Err("text is empty; give the label to look for".to_owned());
    }
    let choice = match source {
        SourceParam::Auto => SourceChoice::Auto,
        SourceParam::Accessibility => SourceChoice::Accessibility,
        SourceParam::Ocr => SourceChoice::Ocr,
    };
    let mut lookup = shared
        .finder
        .find(shared.sink.as_ref(), text, choice)
        .await?;
    if let Some(role) = role {
        let role = role.trim();
        lookup.found.retain(|found| {
            found
                .element
                .role
                .as_deref()
                .is_some_and(|r| r.eq_ignore_ascii_case(role))
        });
    }
    Ok(lookup)
}

async fn input(
    shared: &Shared,
    action: InputAction,
    done: String,
    capture: CapturePlan,
) -> ToolResult {
    if shared.drive.is_driven() {
        return failure(CommandError::PersonHasControls);
    }
    match request(shared.sink.as_ref(), |reply| Command::Input(action, reply)).await {
        Ok(()) => capture.finish(shared, text(done)).await,
        Err(err) => failure(err),
    }
}

/// `message`, followed by how the lookup went when that explains it.
fn with_notes(message: String, lookup: &Lookup) -> String {
    if lookup.notes.is_empty() {
        return message;
    }
    format!("{message} ({})", lookup.notes.join("; "))
}

fn mouse_button(button: ButtonParam) -> MouseButton {
    match button {
        ButtonParam::Left => MouseButton::Left,
        ButtonParam::Right => MouseButton::Right,
        ButtonParam::Middle => MouseButton::Middle,
    }
}

fn button_name(button: ButtonParam) -> &'static str {
    match button {
        ButtonParam::Left => "left",
        ButtonParam::Right => "right",
        ButtonParam::Middle => "middle",
    }
}
