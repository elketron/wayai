//! Visual assertions: comparing the screen with a golden screenshot, retrying until it
//! matches or the timeout passes.

use std::time::Duration;

use tokio::time::{Instant, sleep};
use wayai_core::{
    Command, CommandSink, Region, Resolution, ScreenDiff, ScreenPoint, Screenshot, request,
    visual_diff,
};

use crate::golden::Golden;

/// Pause between comparisons while waiting for a match.
const RETRY_INTERVAL: Duration = Duration::from_millis(100);

/// What to compare and how strictly.
pub struct Expectation<'a> {
    pub golden: &'a Golden,
    /// Allowed difference per color channel.
    pub tolerance: u8,
    /// Differing pixels that still count as a match.
    pub max_differing: usize,
    /// Screen regions left out of the comparison.
    pub ignore: &'a [Region],
    pub timeout: Duration,
}

pub enum Verdict {
    Match {
        diff: ScreenDiff,
    },
    Mismatch {
        diff: ScreenDiff,
        /// The current screen, cut to the golden's region.
        current: Screenshot,
    },
    /// The screen is not the size the golden was saved at, e.g. another app is visible.
    WrongScreen {
        actual: Resolution,
    },
}

/// Compares the screen (without the agent cursor) with the golden until it matches or
/// `timeout` passes, and returns the last comparison.
pub async fn check(sink: &dyn CommandSink, expected: &Expectation<'_>) -> Result<Verdict, String> {
    let started = Instant::now();
    let golden = expected.golden;
    let ignore = local_ignore(golden.region, expected.ignore);
    loop {
        let verdict = compare_once(sink, expected, &ignore).await?;
        let matched = matches!(verdict, Verdict::Match { .. });
        if matched || started.elapsed() >= expected.timeout {
            return Ok(verdict);
        }
        sleep(RETRY_INTERVAL).await;
    }
}

async fn compare_once(
    sink: &dyn CommandSink,
    expected: &Expectation<'_>,
    ignore: &[Region],
) -> Result<Verdict, String> {
    let golden = expected.golden;
    let screen = request(sink, Command::CleanScreenshot)
        .await
        .map_err(|err| err.to_string())?;
    if screen.resolution() != golden.screen {
        return Ok(Verdict::WrongScreen {
            actual: screen.resolution(),
        });
    }
    let current = match golden.region {
        Some(region) => screen.crop(region).map_err(|err| err.to_string())?,
        None => screen,
    };
    let diff = visual_diff::compare(&golden.image, &current, expected.tolerance, ignore)
        .map_err(|err| err.to_string())?;
    if diff.differing <= expected.max_differing {
        return Ok(Verdict::Match { diff });
    }
    Ok(Verdict::Mismatch { diff, current })
}

/// `ignore` (screen coordinates) clipped to the golden's region and moved into its
/// coordinates.
fn local_ignore(golden_region: Option<Region>, ignore: &[Region]) -> Vec<Region> {
    let Some(area) = golden_region else {
        return ignore.to_vec();
    };
    ignore
        .iter()
        .filter_map(|region| intersect(*region, area))
        .map(|region| {
            let origin = ScreenPoint::new(
                region.origin().x() - area.origin().x(),
                region.origin().y() - area.origin().y(),
            );
            Region::new(origin, region.size())
        })
        .collect()
}

fn intersect(a: Region, b: Region) -> Option<Region> {
    let left = a.origin().x().max(b.origin().x());
    let top = a.origin().y().max(b.origin().y());
    let right = (a.origin().x() + a.size().width()).min(b.origin().x() + b.size().width());
    let bottom = (a.origin().y() + a.size().height()).min(b.origin().y() + b.size().height());
    let size = Resolution::new(right.checked_sub(left)?, bottom.checked_sub(top)?).ok()?;
    Some(Region::new(ScreenPoint::new(left, top), size))
}

/// A region of the golden's image, in screen coordinates.
pub fn on_screen(golden_region: Option<Region>, local: Region) -> Region {
    let Some(area) = golden_region else {
        return local;
    };
    let origin = ScreenPoint::new(
        local.origin().x() + area.origin().x(),
        local.origin().y() + area.origin().y(),
    );
    Region::new(origin, local.size())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(x: u32, y: u32, width: u32, height: u32) -> Region {
        Region::new(
            ScreenPoint::new(x, y),
            Resolution::new(width, height).unwrap(),
        )
    }

    #[test]
    fn ignored_regions_move_into_the_golden_and_are_clipped_to_it() {
        let golden = region(100, 50, 200, 100);
        let ignore = [region(80, 60, 40, 10), region(0, 0, 10, 10)];

        let local = local_ignore(Some(golden), &ignore);

        assert_eq!(local, [region(0, 10, 20, 10)]);
        assert_eq!(on_screen(Some(golden), local[0]), region(100, 60, 20, 10));
    }
}
