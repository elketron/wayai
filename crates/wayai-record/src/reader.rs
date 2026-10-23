//! Reading recordings back, for the player and for replay.

use std::fs;
use std::io::BufRead;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use wayai_core::RecordingName;

use crate::error::RecordError;
use crate::timeline::{FrameEntry, RecordingMeta, RecordingSummary, Timeline, TimelineEvent};

/// Every recording under `root`, oldest first. A missing `root` means there are none.
///
/// # Errors
/// `root` exists but cannot be read.
pub fn list(root: &Path) -> Result<Vec<RecordingSummary>, RecordError> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(RecordError::Io {
                path: root.to_path_buf(),
                source,
            });
        }
    };
    let mut summaries: Vec<RecordingSummary> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| RecordingName::new(entry.file_name().to_str()?).ok())
        .filter_map(|name| {
            load(root, &name)
                .ok()
                .map(|timeline| summary(&name, &timeline))
        })
        .collect();
    summaries.sort_by_key(|summary| summary.started_unix);
    Ok(summaries)
}

/// A recording's metadata, frames and events. Lines cut off by a crash are skipped.
///
/// # Errors
/// There is no such recording, or its metadata is unreadable.
pub fn load(root: &Path, name: &RecordingName) -> Result<Timeline, RecordError> {
    let dir = recording_dir(root, name)?;
    let meta: RecordingMeta =
        serde_json::from_slice(&read(&dir.join("meta.json"))?).map_err(|err| {
            RecordError::Corrupt {
                name: name.clone(),
                reason: err.to_string(),
            }
        })?;
    Ok(Timeline {
        meta,
        frames: read_lines::<FrameEntry>(&dir.join("frames.jsonl"))?,
        events: read_lines::<TimelineEvent>(&dir.join("events.jsonl"))?,
    })
}

/// The JPEG of frame `index`.
///
/// # Errors
/// There is no such recording or frame.
pub fn frame(root: &Path, name: &RecordingName, index: u32) -> Result<Vec<u8>, RecordError> {
    let dir = recording_dir(root, name)?;
    read(&dir.join("frames").join(format!("{index:06}.jpg")))
}

/// A checkpoint PNG, by the path the timeline gives (`checkpoints/NNNN.png`).
///
/// # Errors
/// There is no such recording or checkpoint, or the path is not a checkpoint's.
pub fn checkpoint(root: &Path, name: &RecordingName, path: &str) -> Result<Vec<u8>, RecordError> {
    let dir = recording_dir(root, name)?;
    let file = path
        .strip_prefix("checkpoints/")
        .filter(|file| file.chars().all(|c| c.is_ascii_alphanumeric() || c == '.'))
        .filter(|file| !file.starts_with('.'))
        .ok_or_else(|| RecordError::Corrupt {
            name: name.clone(),
            reason: format!("{path:?} is not a checkpoint"),
        })?;
    read(&dir.join("checkpoints").join(file))
}

fn recording_dir(root: &Path, name: &RecordingName) -> Result<PathBuf, RecordError> {
    let dir = root.join(name.as_str());
    if !dir.join("meta.json").exists() {
        return Err(RecordError::NotFound {
            name: name.clone(),
            dir: root.to_path_buf(),
        });
    }
    Ok(dir)
}

fn summary(name: &RecordingName, timeline: &Timeline) -> RecordingSummary {
    RecordingSummary {
        name: name.to_string(),
        started_unix: timeline.meta.started_unix,
        duration_ms: timeline.meta.duration_ms,
        frames: timeline.frames.len(),
        events: timeline.events.len(),
    }
}

fn read(path: &Path) -> Result<Vec<u8>, RecordError> {
    fs::read(path).map_err(|source| RecordError::Io {
        path: path.to_path_buf(),
        source,
    })
}

fn read_lines<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, RecordError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(RecordError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    Ok(bytes
        .lines()
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_str(&line).ok())
        .collect())
}
