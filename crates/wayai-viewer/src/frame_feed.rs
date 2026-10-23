use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use wayai_core::{Command, CommandSink, Screenshot, request};

use crate::encode;

/// How often the screen is captured while someone is watching.
const INTERVAL: Duration = Duration::from_millis(100);

/// The latest encoded frame, shared by every viewer. Captures only while at least one
/// viewer is subscribed, and publishes only frames that differ from the previous one.
#[derive(Clone)]
pub struct FrameFeed {
    frames: watch::Sender<Arc<Vec<u8>>>,
}

impl FrameFeed {
    /// Starts the capture task on the current tokio runtime.
    pub fn start(sink: Arc<dyn CommandSink>) -> Self {
        let (frames, _) = watch::channel(Arc::new(Vec::new()));
        tokio::spawn(capture(sink, frames.clone()));
        Self { frames }
    }

    pub fn subscribe(&self) -> watch::Receiver<Arc<Vec<u8>>> {
        self.frames.subscribe()
    }
}

async fn capture(sink: Arc<dyn CommandSink>, frames: watch::Sender<Arc<Vec<u8>>>) {
    let mut previous: Option<Screenshot> = None;
    let mut ticker = tokio::time::interval(INTERVAL);
    loop {
        ticker.tick().await;
        if frames.receiver_count() == 0 {
            previous = None;
            continue;
        }
        let Ok(shot) = request(sink.as_ref(), Command::Screenshot).await else {
            return;
        };
        if previous.as_ref() == Some(&shot) {
            continue;
        }
        match encode::jpeg(&shot) {
            Ok(jpeg) => frames.send_replace(Arc::new(jpeg)),
            Err(err) => {
                tracing::warn!(%err, "could not encode a viewer frame");
                continue;
            }
        };
        previous = Some(shot);
    }
}
