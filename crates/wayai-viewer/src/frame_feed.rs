use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::watch;
use wayai_core::{Command, CommandSink, DriveControl, Screenshot, request};

use crate::frame::Frame;

/// How often the screen is captured while someone is watching.
const INTERVAL: Duration = Duration::from_millis(100);
/// Target one capture per display frame during Drive.
const DRIVE_INTERVAL: Duration = Duration::from_millis(16);
/// Recent frames kept so annotations can be stored with the frame they were drawn on.
const KEPT_FRAMES: usize = 32;

/// The latest encoded frame, shared by every viewer. Captures only while at least one
/// viewer is subscribed, and publishes only frames that differ from the previous one.
#[derive(Clone)]
pub struct FrameFeed {
    frames: watch::Receiver<Arc<Frame>>,
    recent: Arc<Mutex<VecDeque<(u64, Screenshot)>>>,
}

impl FrameFeed {
    /// Starts the capture task on the current tokio runtime.
    pub fn start(sink: Arc<dyn CommandSink>, drive: Arc<DriveControl>) -> Self {
        Self::start_until(sink, drive, std::future::pending())
    }

    pub fn start_until(
        sink: Arc<dyn CommandSink>,
        drive: Arc<DriveControl>,
        closed: impl Future<Output = ()> + Send + 'static,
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
        });
        feed
    }

    pub fn subscribe(&self) -> watch::Receiver<Arc<Frame>> {
        self.frames.clone()
    }

    /// The screenshot streamed as frame `seq`, if it is still kept.
    pub fn frame(&self, seq: u64) -> Option<Screenshot> {
        let recent = self.recent.lock().unwrap_or_else(PoisonError::into_inner);
        recent
            .iter()
            .find(|(kept, _)| *kept == seq)
            .map(|(_, shot)| shot.clone())
    }
}

async fn capture(
    sink: Arc<dyn CommandSink>,
    drive: Arc<DriveControl>,
    frames: watch::Sender<Arc<Frame>>,
    recent: Arc<Mutex<VecDeque<(u64, Screenshot)>>>,
) {
    let mut previous: Option<Screenshot> = None;
    let mut seq = 0;
    let mut period = INTERVAL;
    let mut ticker = tokio::time::interval(period);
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
        let capture = if drive.is_driven() {
            Command::CleanScreenshot
        } else {
            Command::Screenshot
        };
        let Ok(shot) = request(sink.as_ref(), capture).await else {
            return;
        };
        if previous.as_ref() == Some(&shot) {
            continue;
        }
        let jpeg = match wayai_record::jpeg(&shot) {
            Ok(jpeg) => jpeg,
            Err(err) => {
                tracing::warn!(%err, "could not encode a viewer frame");
                continue;
            }
        };
        seq += 1;
        {
            let mut recent = recent.lock().unwrap_or_else(PoisonError::into_inner);
            recent.push_back((seq, shot.clone()));
            if recent.len() > KEPT_FRAMES {
                recent.pop_front();
            }
        }
        frames.send_replace(Arc::new(Frame { seq, jpeg }));
        previous = Some(shot);
    }
}
