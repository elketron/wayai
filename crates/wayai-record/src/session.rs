use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::Serialize;
use tokio_util::sync::CancellationToken;
use wayai_core::RecordingName;

use crate::error::RecordError;
use crate::timeline::{FrameEntry, RecordingMeta, RecordingSummary, TimelineEvent};

/// A recording in progress: its open files and counters.
#[derive(Debug)]
pub struct Session {
    run_id: u64,
    name: RecordingName,
    dir: PathBuf,
    started: Instant,
    meta: RecordingMeta,
    events: File,
    frames: File,
    frame_count: u32,
    event_count: usize,
    /// Ordered at dispatch. A slow call must not move behind later events.
    pending: VecDeque<(TimelineEvent, bool)>,
    checkpoint_count: u32,
    /// Cancelled when the session stops, which ends its frame capture.
    cancel: CancellationToken,
}

impl Session {
    pub fn create(
        run_id: u64,
        name: RecordingName,
        dir: PathBuf,
        meta: RecordingMeta,
        cancel: CancellationToken,
    ) -> Result<Self, RecordError> {
        for sub in ["frames", "checkpoints"] {
            let path = dir.join(sub);
            fs::create_dir_all(&path).map_err(io(&path))?;
        }
        write_json(&dir.join("meta.json"), &meta)?;
        let events = append_file(&dir.join("events.jsonl"))?;
        let frames = append_file(&dir.join("frames.jsonl"))?;
        Ok(Self {
            run_id,
            name,
            dir,
            started: Instant::now(),
            meta,
            events,
            frames,
            frame_count: 0,
            event_count: 0,
            pending: VecDeque::new(),
            checkpoint_count: 0,
            cancel,
        })
    }

    pub fn run_id(&self) -> u64 {
        self.run_id
    }

    pub fn name(&self) -> &RecordingName {
        &self.name
    }

    /// Milliseconds from the start of the recording to `at` (0 if before it).
    pub fn ms_at(&self, at: Instant) -> u64 {
        millis(at.saturating_duration_since(self.started))
    }

    pub fn reserve(&mut self, event: TimelineEvent) -> usize {
        let sequence = self.event_count + self.pending.len();
        self.pending.push_back((event, false));
        sequence
    }

    pub fn complete(
        &mut self,
        sequence: usize,
        update: impl FnOnce(&mut TimelineEvent),
    ) -> Result<(), RecordError> {
        if let Some((event, ready)) = self.pending.get_mut(sequence - self.event_count) {
            update(event);
            *ready = true;
        }
        self.flush_ready(false)
    }

    pub fn append_event(&mut self, event: TimelineEvent) -> Result<(), RecordError> {
        self.pending.push_back((event, true));
        self.flush_ready(false)
    }

    fn flush_ready(&mut self, stopping: bool) -> Result<(), RecordError> {
        while let Some((event, ready)) = self.pending.front() {
            if !ready && !stopping {
                break;
            }
            append_line(&mut self.events, &self.dir.join("events.jsonl"), event)?;
            self.pending.pop_front();
            self.event_count += 1;
        }
        Ok(())
    }

    pub fn write_frame(&mut self, jpeg: &[u8]) -> Result<(), RecordError> {
        let index = self.frame_count + 1;
        let path = self.dir.join("frames").join(format!("{index:06}.jpg"));
        fs::write(&path, jpeg).map_err(io(&path))?;
        let entry = FrameEntry {
            index,
            t_ms: self.ms_at(Instant::now()),
        };
        append_line(&mut self.frames, &self.dir.join("frames.jsonl"), &entry)?;
        self.frame_count = index;
        Ok(())
    }

    /// Saves a checkpoint PNG and returns its path relative to the recording.
    pub fn write_checkpoint(&mut self, png: &[u8]) -> Result<String, RecordError> {
        self.checkpoint_count += 1;
        let relative = format!("checkpoints/{:04}.png", self.checkpoint_count);
        let path = self.dir.join(&relative);
        fs::write(&path, png).map_err(io(&path))?;
        Ok(relative)
    }

    /// Stops frame capture and records the duration.
    pub fn finish(mut self) -> Result<RecordingSummary, RecordError> {
        self.cancel.cancel();
        self.flush_ready(true)?;
        let duration = millis(self.started.elapsed());
        self.meta.duration_ms = Some(duration);
        self.meta.event_count = Some(self.event_count);
        write_json(&self.dir.join("meta.json"), &self.meta)?;
        Ok(RecordingSummary {
            name: self.name.to_string(),
            started_unix: self.meta.started_unix,
            duration_ms: Some(duration),
            frames: self.frame_count as usize,
            events: self.event_count,
        })
    }
}

fn millis(duration: std::time::Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> RecordError + '_ {
    move |source| RecordError::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn append_file(path: &Path) -> Result<File, RecordError> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(io(path))
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), RecordError> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|err| RecordError::Io {
        path: path.to_path_buf(),
        source: err.into(),
    })?;
    fs::write(path, bytes).map_err(io(path))
}

/// Appends `value` as one JSON line, so a crash loses at most the last line.
fn append_line(file: &mut File, path: &Path, value: &impl Serialize) -> Result<(), RecordError> {
    let mut line = serde_json::to_vec(value).map_err(|err| RecordError::Io {
        path: path.to_path_buf(),
        source: err.into(),
    })?;
    line.push(b'\n');
    file.write_all(&line).map_err(io(path))
}
