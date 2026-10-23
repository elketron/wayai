use std::collections::VecDeque;
use std::time::{Duration, Instant};

use wayai_core::{AppId, FrameStats};

use crate::frame_record::FrameRecord;

/// The period frame rate and jank are measured over.
const WINDOW: Duration = Duration::from_secs(5);
/// How long frames are kept, which bounds how long a quiet period can be measured.
const RETAIN: Duration = Duration::from_secs(30);
/// At most this many frames are kept, whatever the period.
const MAX_FRAMES: usize = 4096;
/// A gap at least this long means the app was idle, not stalled.
const IDLE_GAP: Duration = Duration::from_secs(1);
/// A late frame only counts as jank if it is at least this late.
const MIN_JANK: Duration = Duration::from_millis(25);

/// The frames one app committed, for telemetry and for telling when the screen settled.
#[derive(Debug)]
pub struct FrameLog {
    started: Instant,
    first_frame: Option<Instant>,
    total: u64,
    recent: VecDeque<FrameRecord>,
}

impl FrameLog {
    pub fn new(started: Instant) -> Self {
        Self {
            started,
            first_frame: None,
            total: 0,
            recent: VecDeque::new(),
        }
    }

    pub fn record(&mut self, frame: FrameRecord) {
        self.first_frame.get_or_insert(frame.at);
        self.total += 1;
        self.recent.push_back(frame);
        while self.recent.len() > MAX_FRAMES
            || self
                .recent
                .front()
                .is_some_and(|oldest| frame.at.duration_since(oldest.at) > RETAIN)
        {
            self.recent.pop_front();
        }
    }

    /// How long since a frame that damaged at least `min_pixels`. Without one in the kept
    /// frames, the time since the app started, at most the period frames are kept.
    pub fn quiet_for(&self, now: Instant, min_pixels: u64) -> Duration {
        let last_change = self
            .recent
            .iter()
            .rev()
            .find(|frame| frame.damage >= min_pixels)
            .map(|frame| frame.at);
        match last_change {
            Some(at) => now.duration_since(at),
            None => now.duration_since(self.started).min(RETAIN),
        }
    }

    pub fn stats(&self, app: AppId, now: Instant) -> FrameStats {
        let in_window: Vec<Instant> = self
            .recent
            .iter()
            .map(|frame| frame.at)
            .filter(|&at| now.duration_since(at) <= WINDOW)
            .collect();
        let intervals: Vec<Duration> = in_window
            .windows(2)
            .map(|pair| pair[1].duration_since(pair[0]))
            .filter(|&gap| gap < IDLE_GAP)
            .collect();
        let median_interval = median(&intervals);
        let late = median_interval.map_or(Duration::MAX, |median| (median * 2).max(MIN_JANK));
        let stalls: Vec<Duration> = intervals
            .iter()
            .copied()
            .filter(|&gap| gap > late)
            .collect();
        FrameStats {
            app,
            uptime: now.duration_since(self.started),
            time_to_first_frame: self.first_frame.map(|at| at.duration_since(self.started)),
            total_frames: self.total,
            window: WINDOW,
            frames_in_window: in_window.len(),
            fps: self.fps(now, in_window.len()),
            median_interval,
            janky_frames: stalls.len(),
            longest_stall: stalls.iter().max().copied(),
            since_last_frame: self.recent.back().map(|frame| now.duration_since(frame.at)),
        }
    }

    /// Frames per second over the window, or over the time since the first frame if the
    /// app has drawn for less than that.
    fn fps(&self, now: Instant, frames: usize) -> f64 {
        let Some(first) = self.first_frame else {
            return 0.0;
        };
        let span = now
            .duration_since(first)
            .clamp(Duration::from_millis(1), WINDOW);
        #[expect(clippy::cast_precision_loss, reason = "frame counts are small")]
        let frames = frames as f64;
        frames / span.as_secs_f64()
    }
}

fn median(values: &[Duration]) -> Option<Duration> {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted.get(sorted.len() / 2).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> AppId {
        AppId::new(1)
    }

    /// A log whose app started at `start` and drew a frame at each offset, in ms.
    fn log_with(start: Instant, offsets_ms: &[u64], damage: u64) -> FrameLog {
        let mut log = FrameLog::new(start);
        for &ms in offsets_ms {
            log.record(FrameRecord {
                at: start + Duration::from_millis(ms),
                damage,
            });
        }
        log
    }

    #[test]
    fn steady_drawing_has_a_frame_rate_and_no_jank() {
        let start = Instant::now();
        let offsets: Vec<u64> = (0..60).map(|i| 500 + i * 16).collect();
        let log = log_with(start, &offsets, 100);

        let stats = log.stats(app(), start + Duration::from_millis(1460));

        assert_eq!(stats.time_to_first_frame, Some(Duration::from_millis(500)));
        assert_eq!(stats.total_frames, 60);
        assert!((stats.fps - 62.5).abs() < 1.0, "{}", stats.fps);
        assert_eq!(stats.median_interval, Some(Duration::from_millis(16)));
        assert_eq!(stats.janky_frames, 0);
    }

    #[test]
    fn late_frames_are_jank_but_idle_pauses_are_not() {
        let start = Instant::now();
        // Steady at 16 ms, one 100 ms stall, then a 2 s idle pause before more frames.
        let mut offsets: Vec<u64> = (0..20).map(|i| i * 16).collect();
        offsets.push(304 + 100);
        offsets.extend((0..10).map(|i| 2404 + i * 16));
        let log = log_with(start, &offsets, 100);

        let stats = log.stats(app(), start + Duration::from_millis(2600));

        assert_eq!(stats.janky_frames, 1);
        assert_eq!(stats.longest_stall, Some(Duration::from_millis(100)));
    }

    #[test]
    fn quiet_ignores_small_damage() {
        let start = Instant::now();
        let mut log = log_with(start, &[100], 10_000);
        log.record(FrameRecord {
            at: start + Duration::from_millis(900),
            damage: 20,
        });

        let now = start + Duration::from_secs(1);
        assert_eq!(log.quiet_for(now, 50), Duration::from_millis(900));
        assert_eq!(log.quiet_for(now, 10), Duration::from_millis(100));
    }

    #[test]
    fn an_app_that_never_drew_is_quiet_since_it_started() {
        let start = Instant::now();
        let log = FrameLog::new(start);
        let now = start + Duration::from_millis(300);

        assert_eq!(log.quiet_for(now, 1), Duration::from_millis(300));
        let stats = log.stats(app(), now);
        assert_eq!(stats.time_to_first_frame, None);
        assert!(stats.fps.abs() < f64::EPSILON);
    }
}
