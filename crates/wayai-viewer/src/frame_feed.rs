use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::watch;
use wayai_core::{Command, CommandSink, DriveControl, Screenshot, request};

use crate::frame::Frame;

/// How often the screen is captured while someone is watching.
const INTERVAL: Duration = Duration::from_millis(100);
/// How often while a viewer drives: about 30 frames per second.
const DRIVE_INTERVAL: Duration = Duration::from_millis(33);
/// Recent frames kept so annotations can be stored with the frame they were drawn on.
const KEPT_FRAMES: usize = 32;

/// The latest encoded frame, shared by every viewer. Captures only while at least one
/// viewer is subscribed, and publishes only frames that differ from the previous one.
#[derive(Clone)]
pub struct FrameFeed {
    frames: watch::Sender<Arc<Frame>>,
    recent: Arc<Mutex<VecDeque<(u64, Screenshot)>>>,
}

impl FrameFeed {
    /// Starts the capture task on the current tokio runtime.
    pub fn start(sink: Arc<dyn CommandSink>, drive: Arc<DriveControl>) -> Self {
        let (frames, _) = watch::channel(Arc::new(Frame::default()));
        let feed = Self {
            frames,
            recent: Arc::default(),
        };
        tokio::spawn(capture(sink, drive, feed.clone()));
        feed
    }

    pub fn subscribe(&self) -> watch::Receiver<Arc<Frame>> {
        self.frames.subscribe()
    }

    /// The screenshot streamed as frame `seq`, if it is still kept.
    pub fn frame(&self, seq: u64) -> Option<Screenshot> {
        let recent = self.recent.lock().unwrap_or_else(PoisonError::into_inner);
        recent
            .iter()
            .find(|(kept, _)| *kept == seq)
            .map(|(_, shot)| shot.clone())
    }

    fn publish(&self, seq: u64, shot: Screenshot, jpeg: Vec<u8>) {
        let mut recent = self.recent.lock().unwrap_or_else(PoisonError::into_inner);
        recent.push_back((seq, shot));
        if recent.len() > KEPT_FRAMES {
            recent.pop_front();
        }
        drop(recent);
        self.frames.send_replace(Arc::new(Frame { seq, jpeg }));
    }
}

async fn capture(sink: Arc<dyn CommandSink>, drive: Arc<DriveControl>, feed: FrameFeed) {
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
            ticker.tick().await;
        }
        if feed.frames.receiver_count() == 0 {
            previous = None;
            continue;
        }
        let Ok(shot) = request(sink.as_ref(), Command::Screenshot).await else {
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
        feed.publish(seq, shot.clone(), jpeg);
        previous = Some(shot);
    }
}
