use super::{MAX_WAIT_MS, visual::region};
use crate::params::{FrameStatsParams, WaitForChangeParams, WaitUntilSettledParams};
use crate::tool_result::{ToolResult, failure, json, text};
use crate::wait::{self, SettleOutcome, WaitOutcome};
use crate::{Shared, views};
use std::time::Duration;
use wayai_core::{AppId, Command, request};

const DEFAULT_CHANGE_TIMEOUT_MS: u64 = 5_000;
const DEFAULT_MIN_CHANGED_PIXELS: usize = 50;
const DEFAULT_QUIET_MS: u64 = 300;
const MAX_QUIET_MS: u64 = 10_000;
const DEFAULT_SETTLE_TIMEOUT_MS: u64 = 10_000;

pub(super) async fn wait_until_settled(
    shared: &Shared,
    params: WaitUntilSettledParams,
) -> ToolResult {
    let quiet_ms = params.quiet_ms.unwrap_or(DEFAULT_QUIET_MS);
    let timeout_ms = params.timeout_ms.unwrap_or(DEFAULT_SETTLE_TIMEOUT_MS);
    if quiet_ms > MAX_QUIET_MS || timeout_ms > MAX_WAIT_MS {
        return failure(format!(
            "quiet_ms can be at most {MAX_QUIET_MS} and timeout_ms at most {MAX_WAIT_MS}"
        ));
    }
    let min_pixels = params
        .min_changed_pixels
        .unwrap_or(DEFAULT_MIN_CHANGED_PIXELS as u64)
        .max(1);
    let quiet = Duration::from_millis(quiet_ms);
    let timeout = Duration::from_millis(timeout_ms);
    match wait::until_settled(shared.sink.as_ref(), quiet, min_pixels, timeout).await {
        Ok(SettleOutcome::Settled { waited }) => text(format!(
            "Settled: nothing changed for {quiet_ms} ms (waited {} ms).",
            waited.as_millis()
        )),
        Ok(SettleOutcome::TimedOut) => text(still_changing(shared, timeout_ms).await),
        Err(err) => failure(err),
    }
}

pub(super) async fn frame_stats(shared: &Shared, params: FrameStatsParams) -> ToolResult {
    let app = params.id.map(AppId::new);
    match request(shared.sink.as_ref(), |reply| {
        Command::FrameStats(app, reply)
    })
    .await
    {
        Ok(stats) => json(&views::frame_stats_view(&stats)),
        Err(err) => failure(err),
    }
}

pub(super) async fn wait_for_change(shared: &Shared, params: WaitForChangeParams) -> ToolResult {
    let timeout_ms = params.timeout_ms.unwrap_or(DEFAULT_CHANGE_TIMEOUT_MS);
    if timeout_ms > MAX_WAIT_MS {
        return failure(format!("timeout_ms can be at most {MAX_WAIT_MS}"));
    }
    let region = match params.region.map(|r| region(r.x, r.y, r.width, r.height)) {
        Some(Ok(region)) => Some(region),
        Some(Err(err)) => return failure(err),
        None => None,
    };
    let threshold = params
        .min_changed_pixels
        .unwrap_or(DEFAULT_MIN_CHANGED_PIXELS)
        .max(1);
    let timeout = Duration::from_millis(timeout_ms);
    match wait::for_change(shared.sink.as_ref(), region, threshold, timeout).await {
        Ok(WaitOutcome::Changed { after, pixels }) => text(format!(
            "Screen changed after {} ms ({pixels} pixels differ).",
            after.as_millis()
        )),
        Ok(WaitOutcome::Resized { after, from, to }) => text(format!(
            "Screen changed size from {from} to {to} after {} ms.",
            after.as_millis()
        )),
        Ok(WaitOutcome::TimedOut { most }) => text(format!(
            "No change within {timeout_ms} ms (at most {most} pixels differed; the \
         threshold is {threshold})."
        )),
        Err(err) => failure(err),
    }
}

/// Why the screen did not settle, for the agent.
async fn still_changing(shared: &Shared, timeout_ms: u64) -> String {
    let stats = request(shared.sink.as_ref(), |reply| {
        Command::FrameStats(None, reply)
    })
    .await;
    let rate = match stats {
        Ok(stats) => format!(" The visible app is drawing at {:.1} frames/s.", stats.fps),
        Err(_) => String::new(),
    };
    format!(
        "Still changing after {timeout_ms} ms.{rate} It may be animating; take a \
         screenshot, or raise min_changed_pixels to ignore small animations."
    )
}
