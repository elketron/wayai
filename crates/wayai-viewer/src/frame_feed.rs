use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use tokio::sync::watch;
use wayai_core::{Command, CommandSink, DriveControl, Screenshot, request};

use crate::frame::{Frame, ViewedFrame};

/// How often the screen is captured while someone is watching.
const INTERVAL: Duration = Duration::from_millis(100);
/// Target one capture per display frame during Drive.
const DRIVE_INTERVAL: Duration = Duration::from_millis(16);
/// Recent frames kept so annotations can be stored with the frame they were drawn on.
const KEPT_FRAMES: usize = 32;
const MAX_RECENT_BYTES: usize = 96 * 1024 * 1024;
const MAX_PINNED_BYTES: usize = 128 * 1024 * 1024;
// Share the counter across sessions and avoid reissuing frame 1 on server
// restart. Epoch microseconds fit exactly in JavaScript's safe integer range.
static NEXT_SEQ: LazyLock<AtomicU64> = LazyLock::new(|| {
    let epoch = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    AtomicU64::new(u64::try_from(epoch.as_micros()).unwrap_or(1).max(1))
});
type History = Arc<Mutex<VecDeque<Arc<ViewedFrame>>>>;

/// The latest encoded frame, shared by every viewer. Captures only while at least one
/// viewer is subscribed, and publishes only frames that differ from the previous one.
#[derive(Clone)]
pub struct FrameFeed {
    frames: watch::Receiver<Arc<Frame>>,
    recent: History,
}

impl FrameFeed {
    /// Starts the capture task on the current tokio runtime.
    pub fn start(sink: Arc<dyn CommandSink>, drive: Arc<DriveControl>) -> Self {
        Self::start_until(sink, drive, std::future::pending(), || {})
    }

    pub fn start_until(
        sink: Arc<dyn CommandSink>,
        drive: Arc<DriveControl>,
        closed: impl Future<Output = ()> + Send + 'static,
        on_stop: impl FnOnce() + Send + 'static,
    ) -> Self {
        let (sender, frames) = watch::channel(Arc::new(Frame::default()));
        let feed = Self {
            frames,
            recent: Arc::default(),
        };
        let recent = Arc::clone(&feed.recent);
        tokio::spawn(async move {
            tokio::select! {
                () = closed => {},
                () = capture(sink, drive, sender, recent) => {},
            }
            on_stop();
        });
        feed
    }

    pub fn subscribe(&self) -> watch::Receiver<Arc<Frame>> {
        self.frames.clone()
    }

    /// The screenshot streamed as frame `seq`, if it is still kept.
    pub fn frame(&self, seq: u64) -> Option<ViewedFrame> {
        let recent = self.recent.lock().unwrap_or_else(PoisonError::into_inner);
        // Clone the shared pixels without reserving a pin for an HTTP or OCR request.
        recent
            .iter()
            .find(|f| f.seq == seq)
            .map(|f| f.as_ref().clone())
    }

    /// One strong reference per editing socket, dropped on clear/send/disconnect.
    pub fn pin(&self, seq: u64) -> Option<Arc<ViewedFrame>> {
        let recent = self.recent.lock().unwrap_or_else(PoisonError::into_inner);
        let frame = recent.iter().find(|f| f.seq == seq)?;
        let bytes: usize = recent
            .iter()
            .filter(|f| Arc::strong_count(f) > 1)
            .map(|f| f.image.rgba().len())
            .sum();
        (Arc::strong_count(frame) > 1 || bytes + frame.image.rgba().len() <= MAX_PINNED_BYTES)
            .then(|| frame.clone())
    }
}

fn remember(recent: &History, frame: ViewedFrame) {
    let mut recent = recent.lock().unwrap_or_else(PoisonError::into_inner);
    recent.push_front(Arc::new(frame));
    let mut bytes = 0;
    let mut count = 0;
    recent.retain(|f| {
        if Arc::strong_count(f) > 1 {
            return true;
        }
        count += 1;
        bytes += f.image.rgba().len();
        count == 1 || (count <= KEPT_FRAMES && bytes <= MAX_RECENT_BYTES)
    });
}

async fn capture(
    sink: Arc<dyn CommandSink>,
    drive: Arc<DriveControl>,
    frames: watch::Sender<Arc<Frame>>,
    recent: History,
) {
    let mut previous: Option<(Option<wayai_core::AppId>, Screenshot)> = None;
    let mut period = INTERVAL;
    let mut ticker = tokio::time::interval(period);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        ticker.tick().await;
        let wanted = if drive.is_driven() {
            DRIVE_INTERVAL
        } else {
            INTERVAL
        };
        if wanted != period {
            period = wanted;
            ticker = tokio::time::interval(period);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            ticker.tick().await;
        }
        if frames.is_closed() {
            return;
        }
        // The cached feed owns one receiver even when no viewer is watching.
        if frames.receiver_count() == 1 {
            previous = None;
            continue;
        }
        // The driver sees the native browser cursor. A second cursor in the
        // JPEG would lag behind it and force a re-encode on every motion.
        let Ok(frame) = request(sink.as_ref(), |reply| Command::Snapshot {
            cursor: !drive.is_driven(),
            reply,
        })
        .await
        else {
            return;
        };
        let shot = frame.image;
        if previous
            .as_ref()
            .is_some_and(|(app, old)| *app == frame.app && *old == shot)
        {
            continue;
        }
        let jpeg = match wayai_record::jpeg(&shot) {
            Ok(jpeg) => jpeg,
            Err(err) => {
                tracing::warn!(%err, "could not encode a viewer frame");
                continue;
            }
        };
        let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
        remember(
            &recent,
            ViewedFrame {
                seq,
                app: frame.app,
                image: shot.clone(),
            },
        );
        frames.send_replace(Arc::new(Frame { seq, jpeg }));
        previous = Some((frame.app, shot));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wayai_core::{AppId, Resolution};

    #[test]
    fn editing_connections_keep_a_frame_until_the_last_pin_is_released() {
        let (_, frames) = watch::channel(Arc::new(Frame::default()));
        let feed = FrameFeed {
            frames,
            recent: Arc::default(),
        };
        let push = |seq| {
            let image =
                Screenshot::new(Resolution::new(1, 1).unwrap(), vec![0, 0, 0, 255]).unwrap();
            remember(
                &feed.recent,
                ViewedFrame {
                    seq,
                    app: Some(AppId::new(1)),
                    image,
                },
            );
        };
        push(1);
        let first = feed.pin(1).unwrap();
        let second = feed.pin(1).unwrap();
        for seq in 2..=40 {
            push(seq);
        }
        assert!(feed.frame(2).is_none());
        drop(first);
        push(41);
        assert_eq!(feed.frame(1).unwrap().app, Some(AppId::new(1)));
        drop(second);
        push(42);
        assert!(feed.frame(1).is_none());
    }
}
