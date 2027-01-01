use super::{DEFAULT_TOLERANCE, MAX_WAIT_MS};
use crate::params::{RecordingParams, ReplayParams};
use crate::replay::{self, ReplayOptions, ReplayReport};
use crate::tool_result::{ToolResult, failure, json, text};
use crate::{Shared, WayaiServer};
use rmcp::model::{CallToolResult, ContentBlock};
use serde_json::json as json_value;
use std::fmt::Write;
use std::sync::Arc;
use std::time::Duration;
use wayai_core::{Command, RecordingName, request};
use wayai_record::RecordError;

const DEFAULT_CHECKPOINT_TIMEOUT_MS: u64 = 5_000;
/// Default safety cap for MCP recordings (2 minutes), in case the agent forgets to stop.
const DEFAULT_RECORDING_MAX_SECS: u64 = 120;
/// Hard ceiling for `max_duration_secs` on `start_recording` (1 hour).
const MAX_RECORDING_SECS: u64 = 3_600;

pub(super) async fn start_recording(shared: &Shared, params: RecordingParams) -> ToolResult {
    let max_secs = params
        .max_duration_secs
        .unwrap_or(DEFAULT_RECORDING_MAX_SECS);
    if max_secs == 0 || max_secs > MAX_RECORDING_SECS {
        return failure(format!(
            "max_duration_secs must be between 1 and {MAX_RECORDING_SECS}"
        ));
    }
    let name = match RecordingName::new(&params.name) {
        Ok(name) => name,
        Err(err) => return failure(err),
    };
    let screen = match request(shared.sink.as_ref(), Command::CleanScreenshot).await {
        Ok(screen) => screen.resolution(),
        Err(err) => return failure(err),
    };
    let apps = match request(shared.sink.as_ref(), Command::ListApps).await {
        Ok(apps) => apps.into_iter().map(|app| app.command).collect(),
        Err(err) => return failure(err),
    };
    match shared.recorder.start(
        name.clone(),
        Arc::clone(&shared.sink),
        screen,
        apps,
        Some(Duration::from_secs(max_secs)),
    ) {
        Ok(dir) => text(format!(
            "Recording {:?} into {} (auto-stops after {max_secs} s). Stop it with \
         stop_recording.",
            name.as_str(),
            dir.display()
        )),
        Err(err) => failure(err),
    }
}

pub(super) fn stop_recording(shared: &Shared) -> ToolResult {
    match shared.recorder.stop() {
        Ok(summary) => text(format!(
            "Stopped recording {:?}: {}, {} frames, {} timeline events. Watch it in \
         the viewer at /view/recordings/{}, or replay it with replay.",
            summary.name,
            seconds(summary.duration_ms.unwrap_or(0)),
            summary.frames,
            summary.events,
            summary.name
        )),
        Err(RecordError::NotRecording) => stop_recording_idle(&shared.recorder),
        Err(err) => failure(err),
    }
}

pub(super) fn list_recordings(shared: &Shared) -> ToolResult {
    match wayai_record::list(shared.recorder.root()) {
        Ok(recordings) => json(&json_value!({
            "dir": shared.recorder.root().display().to_string(),
            "recording_now": shared.recorder.active().map(|name| name.to_string()),
            "recordings": recordings,
        })),
        Err(err) => failure(err),
    }
}

pub(super) async fn replay(
    server: &WayaiServer,
    shared: &Shared,
    params: ReplayParams,
) -> ToolResult {
    let timeout_ms = params
        .checkpoint_timeout_ms
        .unwrap_or(DEFAULT_CHECKPOINT_TIMEOUT_MS);
    if timeout_ms > MAX_WAIT_MS {
        return failure(format!(
            "checkpoint_timeout_ms can be at most {MAX_WAIT_MS}"
        ));
    }
    let name = match RecordingName::new(&params.name) {
        Ok(name) => name,
        Err(err) => return failure(err),
    };
    if shared.recorder.active().as_ref() == Some(&name) {
        return failure("that recording is still running; stop_recording first");
    }
    let timeline = match wayai_record::load_for_replay(shared.recorder.root(), &name) {
        Ok(timeline) => timeline,
        Err(err) => return failure(err),
    };
    if let Err(err) = clear_screen(shared, params.kill_running.unwrap_or(false)).await {
        return failure(err);
    }
    let options = ReplayOptions {
        checkpoint_timeout: Duration::from_millis(timeout_ms),
        tolerance: params.tolerance.unwrap_or(DEFAULT_TOLERANCE),
    };
    let root = shared.recorder.root();
    let report = replay::run(
        server,
        shared.sink.as_ref(),
        root,
        &name,
        &timeline,
        &options,
    )
    .await;
    Ok(report_result(&name, &report))
}

/// Makes sure no app is running before a replay: kills them if `kill`, else refuses.
async fn clear_screen(shared: &Shared, kill: bool) -> Result<(), String> {
    let apps = request(shared.sink.as_ref(), Command::ListApps)
        .await
        .map_err(|err| err.to_string())?;
    if apps.is_empty() {
        return Ok(());
    }
    if !kill {
        let running: Vec<String> = apps
            .iter()
            .map(|app| format!("{} ({})", app.id, app.command))
            .collect();
        return Err(format!(
            "apps are running: {}. A replay starts from an empty screen; kill them, or \
             pass kill_running: true.",
            running.join(", ")
        ));
    }
    for app in apps {
        request(shared.sink.as_ref(), |reply| Command::Kill(app.id, reply))
            .await
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

fn stop_recording_idle(recorder: &wayai_record::Recorder) -> ToolResult {
    let Some(auto) = recorder.take_auto_stopped() else {
        return failure(RecordError::NotRecording);
    };
    let s = auto.summary;
    text(format!(
        "Recording {:?} already stopped automatically after reaching its {} s limit \
         ({}, {} frames, {} timeline events). Watch it in the viewer at \
         /view/recordings/{}, or replay it with replay.",
        s.name,
        auto.limit.as_secs(),
        seconds(s.duration_ms.unwrap_or(0)),
        s.frames,
        s.events,
        s.name
    ))
}

/// `ms` as seconds with one decimal, e.g. "12.3 s".
fn seconds(ms: u64) -> String {
    format!("{}.{} s", ms / 1000, ms % 1000 / 100)
}

/// The tool result for a replay: success if every check passed, else a tool error listing
/// the failures with an image of the first one that has a picture.
fn report_result(name: &RecordingName, report: &ReplayReport) -> CallToolResult {
    let mut summary = format!(
        "Replayed {:?}: {} actions run, {} checks, {} failed, {} recorded calls skipped.",
        name.as_str(),
        report.actions,
        report.checks,
        report.failures.len(),
        report.skipped
    );
    for note in &report.notes {
        let _ = write!(summary, "\nNote: {note}");
    }
    for failure in &report.failures {
        let _ = write!(
            summary,
            "\nStep {} ({} at {}): {}",
            failure.step,
            failure.tool,
            seconds(failure.t_ms),
            failure.message
        );
    }
    if report.failures.is_empty() {
        return CallToolResult::success(vec![ContentBlock::text(summary)]);
    }
    let mut content = vec![ContentBlock::text(summary)];
    if let Some(image) = report
        .failures
        .iter()
        .find_map(|failure| failure.image.clone())
    {
        content.push(ContentBlock::image(image, "image/png"));
    }
    CallToolResult::error(content)
}
