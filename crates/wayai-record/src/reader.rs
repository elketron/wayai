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

/// Read just the recording metadata, for example to size a fresh compositor.
///
/// # Errors
/// There is no such recording, or its metadata is unreadable.
pub fn metadata(root: &Path, name: &RecordingName) -> Result<RecordingMeta, RecordError> {
    let dir = recording_dir(root, name)?;
    serde_json::from_slice(&read(&dir.join("meta.json"))?).map_err(|err| RecordError::Corrupt {
        name: name.clone(),
        reason: err.to_string(),
    })
}

/// Best-effort playback, including live recordings and lines cut off by a crash.
///
/// # Errors
/// There is no such recording, or the files are unreadable.
pub fn load(root: &Path, name: &RecordingName) -> Result<Timeline, RecordError> {
    let meta = metadata(root, name)?;
    let dir = root.join(name.as_str());
    let events = read_lines(&dir.join("events.jsonl"))?;
    timeline(&dir, meta, events)
}

/// Read every event before any replay action can run, including clearing running apps.
///
/// # Errors
/// The recording is unfinished, unreadable or has missing or malformed events.
pub fn load_for_replay(root: &Path, name: &RecordingName) -> Result<Timeline, RecordError> {
    let meta = metadata(root, name)?;
    if meta.duration_ms.is_none() {
        return Err(RecordError::Unfinished(name.clone()));
    }
    let dir = root.join(name.as_str());
    let bytes = read(&dir.join("events.jsonl"))?;
    let mut events = Vec::new();
    for (index, line) in bytes.split_inclusive(|&byte| byte == b'\n').enumerate() {
        let event = serde_json::from_slice(line).map_err(|err| RecordError::Corrupt {
            name: name.clone(),
            reason: format!("events.jsonl line {}: {err}", index + 1),
        })?;
        events.push(event);
    }
    if let Some(expected) = meta.event_count
        && expected != events.len()
    {
        return Err(RecordError::Corrupt {
            name: name.clone(),
            reason: format!(
                "events.jsonl: expected {expected} events, found {}",
                events.len()
            ),
        });
    }
    timeline(&dir, meta, events)
}

fn timeline(
    dir: &Path,
    meta: RecordingMeta,
    mut events: Vec<TimelineEvent>,
) -> Result<Timeline, RecordError> {
    // Older versions appended in completion order. Preserve file order for ties.
    events.sort_by_key(|event| match event {
        TimelineEvent::ToolCall { t_ms, .. }
        | TimelineEvent::Annotation { t_ms, .. }
        | TimelineEvent::PersonDrove { t_ms } => *t_ms,
    });
    Ok(Timeline {
        meta,
        frames: read_lines::<FrameEntry>(&dir.join("frames.jsonl"))?,
        events,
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
