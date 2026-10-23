//! Waiting for the screen to change, by comparing screenshots.

use std::time::Duration;

use tokio::time::{Instant, sleep};
use wayai_core::{Command, CommandSink, Region, Resolution, Screenshot, request};

/// How often the screen is compared while waiting.
const POLL_INTERVAL: Duration = Duration::from_millis(50);
/// How often the compositor is asked whether the screen settled.
const SETTLE_POLL_INTERVAL: Duration = Duration::from_millis(20);

pub enum WaitOutcome {
    Changed {
        after: Duration,
        pixels: usize,
    },
    /// The screen changed size, e.g. because another app with its own resolution came up.
    Resized {
        after: Duration,
        from: Resolution,
        to: Resolution,
    },
    /// Nothing changed enough; `most` is the largest difference seen.
    TimedOut {
        most: usize,
    },
}

pub enum SettleOutcome {
    /// Nothing changed for the quiet period; `waited` is how long that took to happen.
    Settled {
        waited: Duration,
    },
    TimedOut,
}

/// Polls the compositor until the screen has been still for `quiet`: no app frame that
/// changed at least `min_pixels`, and no other app shown.
pub async fn until_settled(
    sink: &dyn CommandSink,
    quiet: Duration,
    min_pixels: u64,
    timeout: Duration,
) -> Result<SettleOutcome, String> {
    let started = Instant::now();
    loop {
        let still = request(sink, |reply| Command::QuietFor { min_pixels, reply })
            .await
            .map_err(|err| err.to_string())?;
        if still >= quiet {
            return Ok(SettleOutcome::Settled {
                waited: started.elapsed(),
            });
        }
        if started.elapsed() >= timeout {
            return Ok(SettleOutcome::TimedOut);
        }
        sleep(SETTLE_POLL_INTERVAL.min(quiet.saturating_sub(still))).await;
    }
}

/// Polls until at least `threshold` pixels (inside `region`, if given) differ from the screen
/// at the time of the call, or `timeout` passes.
pub async fn for_change(
    sink: &dyn CommandSink,
    region: Option<Region>,
    threshold: usize,
    timeout: Duration,
) -> Result<WaitOutcome, String> {
    let started = Instant::now();
    let baseline = capture(sink, region).await?;
    let mut most = 0;
    while started.elapsed() < timeout {
        sleep(POLL_INTERVAL).await;
        let current = capture(sink, region).await?;
        let Some(pixels) = baseline.changed_pixels(&current) else {
            let (from, to) = (baseline.resolution(), current.resolution());
            let after = started.elapsed();
            return Ok(WaitOutcome::Resized { after, from, to });
        };
        if pixels >= threshold {
            let after = started.elapsed();
            return Ok(WaitOutcome::Changed { after, pixels });
        }
        most = most.max(pixels);
    }
    Ok(WaitOutcome::TimedOut { most })
}

async fn capture(sink: &dyn CommandSink, region: Option<Region>) -> Result<Screenshot, String> {
    let shot = request(sink, Command::Screenshot)
        .await
        .map_err(|err| err.to_string())?;
    match region {
        Some(region) => shot.crop(region).map_err(|err| err.to_string()),
        None => Ok(shot),
    }
}
